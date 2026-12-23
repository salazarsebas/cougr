use crate::{AngryBirdsContract, AngryBirdsContractClient, BirdType, GameStatus, Material};
use cougr_core::component::ComponentTrait;
use soroban_sdk::{
    symbol_short,
    testutils::{Address as _, MockAuth, MockAuthInvoke},
    Address, Env, IntoVal,
};

/// `shoot` returns `ShotOutcome`, whose `TryFromVal` is unimplemented, so the
/// typed client cannot decode a successful call. Invoke it raw and ignore the
/// returned `Val`.
fn shoot_raw(env: &Env, contract_id: &Address, player: &Address) {
    let args = soroban_sdk::Vec::from_array(
        env,
        [
            player.into_val(env),
            45000i32.into_val(env),
            500000i32.into_val(env),
        ],
    );
    env.invoke_contract::<soroban_sdk::Val>(contract_id, &symbol_short!("shoot"), args);
}

fn setup() -> (Env, Address, AngryBirdsContractClient<'static>, Address) {
    let env = Env::default();
    let contract_id = env.register(AngryBirdsContract, ());
    let client = AngryBirdsContractClient::new(&env, &contract_id);
    let player = Address::generate(&env);
    (env, contract_id, client, player)
}

fn auth_init(env: &Env, contract_id: &Address, player: &Address, level_id: u32) {
    env.mock_auths(&[MockAuth {
        address: player,
        invoke: &MockAuthInvoke {
            contract: contract_id,
            fn_name: "init_level",
            args: (player, level_id).into_val(env),
            sub_invokes: &[],
        },
    }]);
}

fn auth_shoot(env: &Env, contract_id: &Address, player: &Address) {
    env.mock_auths(&[MockAuth {
        address: player,
        invoke: &MockAuthInvoke {
            contract: contract_id,
            fn_name: "shoot",
            args: (player, 45000i32, 500000i32).into_val(env),
            sub_invokes: &[],
        },
    }]);
}

fn auth_reset(env: &Env, contract_id: &Address, player: &Address) {
    env.mock_auths(&[MockAuth {
        address: player,
        invoke: &MockAuthInvoke {
            contract: contract_id,
            fn_name: "reset_level",
            args: (player,).into_val(env),
            sub_invokes: &[],
        },
    }]);
}

#[test]
#[should_panic(expected = "HostError: Error(Auth, InvalidAction)")]
fn test_init_level_requires_auth() {
    let (env, _, client, player) = setup();

    env.mock_auths(&[]);
    client.init_level(&player, &1);
}

#[test]
#[should_panic(expected = "level already in progress")]
fn test_init_level_rejects_reinit_while_in_progress() {
    let (env, contract_id, client, player) = setup();

    auth_init(&env, &contract_id, &player, 1);
    client.init_level(&player, &1);

    auth_init(&env, &contract_id, &player, 2);
    client.init_level(&player, &2);
}

#[test]
#[should_panic(expected = "level already in progress")]
fn test_init_level_rejects_second_player_on_live_run() {
    let (env, contract_id, client, player) = setup();
    let stranger = Address::generate(&env);

    auth_init(&env, &contract_id, &player, 1);
    client.init_level(&player, &1);

    auth_init(&env, &contract_id, &stranger, 2);
    client.init_level(&stranger, &2);
}

#[test]
fn test_init_level_allowed_after_run_is_won() {
    let (env, contract_id, client, player) = setup();

    auth_init(&env, &contract_id, &player, 1);
    client.init_level(&player, &1);
    auth_shoot(&env, &contract_id, &player);
    shoot_raw(&env, &contract_id, &player);
    assert_eq!(client.get_state().status, GameStatus::Won);

    auth_init(&env, &contract_id, &player, 1);
    let state = client.init_level(&player, &1);
    assert_eq!(state.status, GameStatus::InProgress);
    assert_eq!(state.birds_remaining, 3);
}

#[test]
fn test_reset_level_allows_owner_restart() {
    let (env, contract_id, client, player) = setup();

    auth_init(&env, &contract_id, &player, 1);
    client.init_level(&player, &1);
    auth_shoot(&env, &contract_id, &player);
    shoot_raw(&env, &contract_id, &player);
    assert_eq!(client.get_state().status, GameStatus::Won);

    auth_reset(&env, &contract_id, &player);
    let state = client.reset_level(&player);
    assert_eq!(state.status, GameStatus::InProgress);
    assert_eq!(state.birds_remaining, 3);
    assert_eq!(state.score, 0);
}

#[test]
#[should_panic(expected = "HostError: Error(Auth, InvalidAction)")]
fn test_shoot_rejects_unauthenticated() {
    let (env, contract_id, client, player) = setup();

    auth_init(&env, &contract_id, &player, 1);
    client.init_level(&player, &1);

    env.mock_auths(&[]);
    client.shoot(&player, &45000, &500000);
}

#[test]
#[should_panic(expected = "Not authorized")]
fn test_shoot_rejects_foreign_player() {
    let (env, contract_id, client, player) = setup();
    let stranger = Address::generate(&env);

    auth_init(&env, &contract_id, &player, 1);
    client.init_level(&player, &1);

    auth_shoot(&env, &contract_id, &stranger);
    client.shoot(&stranger, &45000, &500000);
}

#[test]
#[should_panic(expected = "Not authorized")]
fn test_reset_level_rejects_foreign_player() {
    let (env, contract_id, client, player) = setup();
    let stranger = Address::generate(&env);

    auth_init(&env, &contract_id, &player, 1);
    client.init_level(&player, &1);

    auth_reset(&env, &contract_id, &stranger);
    client.reset_level(&stranger);
}

#[test]
fn test_material_damage_resistance() {
    let env = Env::default();

    // Test material serialization/deserialization
    let wood_material = crate::MaterialComponent {
        kind: Material::Wood,
    };
    let glass_material = crate::MaterialComponent {
        kind: Material::Glass,
    };
    let stone_material = crate::MaterialComponent {
        kind: Material::Stone,
    };

    // Serialize and deserialize wood
    let wood_bytes = wood_material.serialize(&env);
    let wood_deserialized = crate::MaterialComponent::deserialize(&env, &wood_bytes).unwrap();
    assert_eq!(wood_material.kind, wood_deserialized.kind);

    // Serialize and deserialize glass
    let glass_bytes = glass_material.serialize(&env);
    let glass_deserialized = crate::MaterialComponent::deserialize(&env, &glass_bytes).unwrap();
    assert_eq!(glass_material.kind, glass_deserialized.kind);

    // Serialize and deserialize stone
    let stone_bytes = stone_material.serialize(&env);
    let stone_deserialized = crate::MaterialComponent::deserialize(&env, &stone_bytes).unwrap();
    assert_eq!(stone_material.kind, stone_deserialized.kind);
}

#[test]
fn test_projectile_component() {
    let env = Env::default();

    // Test projectile serialization/deserialization
    let projectile = crate::ProjectileComponent {
        bird_type: BirdType::Yellow,
        angle: 45000,  // 45 degrees scaled by 1000
        power: 750000, // 0.75 scaled by 1000
        active: true,
    };

    // Serialize and deserialize
    let bytes = projectile.serialize(&env);
    let deserialized = crate::ProjectileComponent::deserialize(&env, &bytes).unwrap();

    assert_eq!(projectile.bird_type, deserialized.bird_type);
    assert_eq!(projectile.angle, deserialized.angle);
    assert_eq!(projectile.power, deserialized.power);
    assert_eq!(projectile.active, deserialized.active);
}

#[test]
fn test_health_component() {
    let env = Env::default();

    // Test health serialization/deserialization
    let health = crate::HealthComponent {
        hp: 75,
        max_hp: 100,
    };

    // Serialize and deserialize
    let bytes = health.serialize(&env);
    let deserialized = crate::HealthComponent::deserialize(&env, &bytes).unwrap();

    assert_eq!(health.hp, deserialized.hp);
    assert_eq!(health.max_hp, deserialized.max_hp);
}

#[test]
fn test_position_component() {
    let env = Env::default();

    // Test position serialization/deserialization
    let position = crate::PositionComponent {
        x: 500000, // 0.5 scaled by 1000
        y: 750000, // 0.75 scaled by 1000
    };

    // Serialize and deserialize
    let bytes = position.serialize(&env);
    let deserialized = crate::PositionComponent::deserialize(&env, &bytes).unwrap();

    assert_eq!(position.x, deserialized.x);
    assert_eq!(position.y, deserialized.y);
}
