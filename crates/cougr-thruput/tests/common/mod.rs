//! Behaviour checks shared by the native tests (`tests/test.rs`) and the
//! RV32 guest tests (`tests/test_rv32.rs`). Every function here runs in
//! both modes against the fixture contract.

use cougr_thruput::{CougrThruputError, CougrThruputFixtureClient};
use thruput_sdk::*;

static NONCE: SHA256Hash = thruput_sdk::sha256_static!("COUGR_THRUPUT_NONCE");

fn caller() -> ContractAddress {
    ContractAddress::named("caller")
}

/// Deploys the fixture and commits the block, so later transactions see it.
fn deploy(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) -> ContractAddress {
    let hash = *contract_hash;
    let address = env
        .transact(|tx| {
            tx.call(&caller())
                .run(move || deploy_contract(&NONCE, &hash))
        })
        .assert_return_as::<ContractAddress>();
    env.advance_block();
    address
}

fn deploy_initialized(
    env: &TestEnvironmentHandle,
    contract_hash: &SHA256Hash,
    max_entities: u32,
    max_components_per_entity: u32,
) -> ContractAddress {
    let address = deploy(env, contract_hash);
    transact(env, address, move |client| {
        client.initialize(max_entities, max_components_per_entity);
    });
    address
}

/// Runs `check` against the fixture in its own transaction and block.
/// Assertions inside `check` fail the test if they do not hold.
fn transact(
    env: &TestEnvironmentHandle,
    address: ContractAddress,
    check: impl FnOnce(CougrThruputFixtureClient) + std::panic::UnwindSafe + 'static,
) {
    env.transact(|tx| {
        tx.call(&caller())
            .run(move || check(CougrThruputFixtureClient::new(&address)))
    })
    .assert_success();
    env.advance_block();
}

pub fn spawn_set_get_remove_despawn(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy_initialized(env, contract_hash, 8, 4);

    transact(env, address, |client| {
        assert_eq!(client.entity_count(), 0);
        assert_eq!(client.spawn(), 1);
    });
    transact(env, address, |client| {
        assert_eq!(client.entity_count(), 1);
        assert!(client.is_alive(1));
        assert_eq!(client.component_count(1), Some(0));
        client.set_position(1, 10, -3);
        client.set_velocity(1, 1, 2);
        client.set_health(1, 90);
    });
    transact(env, address, |client| {
        assert_eq!(client.get_position(1), Some((10, -3)));
        assert_eq!(client.get_velocity(1), Some((1, 2)));
        assert_eq!(client.get_health(1), Some(90));
        assert!(client.has_component(1, 1));
        assert_eq!(client.component_count(1), Some(3));
        // Replacing a component keeps the count and the other components.
        client.set_position(1, 11, -4);
        assert_eq!(client.get_position(1), Some((11, -4)));
        assert_eq!(client.component_count(1), Some(3));
    });
    transact(env, address, |client| {
        client.remove_component(1, 2);
        assert_eq!(client.get_velocity(1), None);
        assert!(!client.has_component(1, 2));
        assert_eq!(client.get_position(1), Some((11, -4)));
        assert_eq!(client.component_count(1), Some(2));
        // Removing it again is an error, not a silent no-op.
        assert_eq!(
            client.try_remove_component(1, 2).unwrap_err().try_as(),
            Some(CougrThruputError::ComponentNotFound)
        );
    });
    transact(env, address, |client| {
        client.despawn(1);
        assert_eq!(client.entity_count(), 0);
        assert!(!client.is_alive(1));
        assert_eq!(client.component_count(1), None);
        // No component of a despawned entity is still readable.
        assert_eq!(client.get_position(1), None);
        assert_eq!(client.get_health(1), None);
        assert!(!client.has_component(1, 1));
        assert!(!client.has_component(1, 3));
        assert_eq!(client.get_raw(1, 1), None);
    });
    // Ids are never reused: the next spawn gets a fresh id.
    transact(env, address, |client| {
        assert_eq!(client.spawn(), 2);
        assert!(!client.is_alive(1));
    });
}

pub fn two_spawns_in_one_block(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy_initialized(env, contract_hash, 8, 4);

    // Two spawn transactions in the same block read the same snapshot.
    // The exclusive id allocation lets only one of them land, so they can
    // never both come back with the same id.
    let first = env.transact(|tx| {
        tx.call(&caller())
            .run(move || CougrThruputFixtureClient::new(&address).spawn())
    });
    first.assert_success();
    assert_eq!(first.assert_return_as::<u32>(), 1);

    let second = env.transact(|tx| {
        tx.call(&ContractAddress::named("other_caller"))
            .run(move || CougrThruputFixtureClient::new(&address).spawn())
    });
    second.assert_commit_failed_nondeterministically();
    env.advance_block();

    transact(env, address, |client| {
        assert_eq!(client.entity_count(), 1);
        // The excluded spawn retries in the next block and gets the next id.
        assert_eq!(client.spawn(), 2);
        assert_eq!(client.entity_count(), 2);
    });
}

pub fn entity_cap(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy_initialized(env, contract_hash, 2, 4);

    transact(env, address, |client| assert_eq!(client.spawn(), 1));
    transact(env, address, |client| assert_eq!(client.spawn(), 2));
    transact(env, address, |client| {
        assert_eq!(
            client.try_spawn().unwrap_err().try_as(),
            Some(CougrThruputError::EntityLimitReached)
        );
        assert_eq!(client.entity_count(), 2);
    });
    // Despawning frees a slot under the cap.
    transact(env, address, |client| client.despawn(1));
    transact(env, address, |client| {
        assert_eq!(client.spawn(), 3);
        assert_eq!(client.entity_count(), 2);
    });
}

pub fn component_cap(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy_initialized(env, contract_hash, 4, 2);

    transact(env, address, |client| assert_eq!(client.spawn(), 1));
    transact(env, address, |client| {
        client.set_position(1, 1, 1);
        client.set_health(1, 50);
        assert_eq!(client.component_count(1), Some(2));
        // A third distinct component type is refused at the cap.
        assert_eq!(
            client.try_set_velocity(1, 0, 0).unwrap_err().try_as(),
            Some(CougrThruputError::TooManyComponents)
        );
        assert_eq!(client.get_velocity(1), None);
        // Replacing a held type still works at the cap.
        client.set_health(1, 60);
        assert_eq!(client.get_health(1), Some(60));
    });
    // Removing a component frees a slot for a new type.
    transact(env, address, |client| {
        client.remove_component(1, 3);
        client.set_velocity(1, 5, 6);
        assert_eq!(client.get_velocity(1), Some((5, 6)));
        assert_eq!(client.component_count(1), Some(2));
    });
}

pub fn set_on_dead_entity(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy_initialized(env, contract_hash, 4, 4);

    // Never spawned.
    transact(env, address, |client| {
        assert_eq!(
            client.try_set_position(7, 0, 0).unwrap_err().try_as(),
            Some(CougrThruputError::EntityNotFound)
        );
        assert_eq!(
            client.try_despawn(7).unwrap_err().try_as(),
            Some(CougrThruputError::EntityNotFound)
        );
        assert_eq!(
            client.try_remove_component(7, 1).unwrap_err().try_as(),
            Some(CougrThruputError::EntityNotFound)
        );
        assert_eq!(client.get_position(7), None);
    });

    transact(env, address, |client| {
        assert_eq!(client.spawn(), 1);
        client.set_position(1, 3, 4);
    });
    transact(env, address, |client| client.despawn(1));

    // Despawned: set, remove and a second despawn are all refused, and
    // nothing is readable.
    transact(env, address, |client| {
        assert_eq!(
            client.try_set_position(1, 0, 0).unwrap_err().try_as(),
            Some(CougrThruputError::EntityNotFound)
        );
        assert_eq!(
            client.try_set_raw(1, 9, 1).unwrap_err().try_as(),
            Some(CougrThruputError::EntityNotFound)
        );
        assert_eq!(
            client.try_despawn(1).unwrap_err().try_as(),
            Some(CougrThruputError::EntityNotFound)
        );
        assert_eq!(client.get_position(1), None);
        assert_eq!(client.entity_count(), 0);
    });
}

pub fn initialize_guards(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy(env, contract_hash);

    transact(env, address, |client| {
        assert_eq!(
            client.try_spawn().unwrap_err().try_as(),
            Some(CougrThruputError::NotInitialized)
        );
        assert_eq!(
            client.try_initialize(0, 4).unwrap_err().try_as(),
            Some(CougrThruputError::InvalidConfiguration)
        );
        assert_eq!(
            client.try_initialize(4, 0).unwrap_err().try_as(),
            Some(CougrThruputError::InvalidConfiguration)
        );
        assert_eq!(
            client.try_initialize(4, 10_000).unwrap_err().try_as(),
            Some(CougrThruputError::InvalidConfiguration)
        );
        client.initialize(4, 4);
        assert_eq!(
            client.try_initialize(4, 4).unwrap_err().try_as(),
            Some(CougrThruputError::AlreadyInitialized)
        );
    });
}

pub fn error_codes_are_pinned(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy_initialized(env, contract_hash, 4, 4);

    transact(env, address, |client| {
        // Codes 1 to 7 mirror cougr-core's CougrError; 8 and up are the
        // adapter's own. Pinning every code keeps them from drifting.
        assert_eq!(
            client.error_codes(),
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
        );
        assert_eq!(CougrThruputError::EntityNotFound as u32, 1);
        assert_eq!(CougrThruputError::ComponentNotFound as u32, 2);
        assert_eq!(CougrThruputError::DeserializationFailed as u32, 3);
        assert_eq!(CougrThruputError::InvalidDataLength as u32, 4);
        assert_eq!(CougrThruputError::IndexOutOfBounds as u32, 5);
        assert_eq!(CougrThruputError::ResourceNotFound as u32, 6);
        assert_eq!(CougrThruputError::StorageError as u32, 7);
        assert_eq!(CougrThruputError::EntityLimitReached as u32, 8);
        assert_eq!(CougrThruputError::TooManyComponents as u32, 9);
        assert_eq!(CougrThruputError::NotInitialized as u32, 10);
        assert_eq!(CougrThruputError::AlreadyInitialized as u32, 11);
        assert_eq!(CougrThruputError::InvalidConfiguration as u32, 12);
    });
}
