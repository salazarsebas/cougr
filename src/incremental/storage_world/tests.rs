use super::StorageWorld;
use crate::error::CougrError;
use crate::simple_world::SimpleWorld;
use soroban_sdk::{contract, contractimpl, symbol_short, Bytes, Env};

// Dummy contract for persistent storage context
#[contract]
pub struct TestContract;

#[contractimpl]
impl TestContract {}

#[test]
fn test_load_fresh_metadata() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || {
        let world = StorageWorld::load_metadata(&env);
        assert_eq!(world.next_entity_id(), 1);
        assert_eq!(world.version(), 0);
        assert_eq!(world.entity_count(), 0);
    });
}

#[test]
fn test_spawn_entity() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || {
        let mut world = StorageWorld::load_metadata(&env);
        let e1 = world.spawn_entity(&env);
        let e2 = world.spawn_entity(&env);
        assert_eq!(e1, 1);
        assert_eq!(e2, 2);
        assert_eq!(world.entity_count(), 2);
        assert_eq!(world.next_entity_id(), 3);
    });
}

#[test]
fn test_add_and_get_component() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || {
        let mut world = StorageWorld::load_metadata(&env);
        let eid = world.spawn_entity(&env);

        let data = Bytes::from_array(&env, &[1, 2, 3, 4]);
        world.add_component(&env, eid, symbol_short!("pos"), data.clone());

        assert!(world.has_component(eid, &symbol_short!("pos")));
        assert_eq!(world.get_component(eid, &symbol_short!("pos")), Some(data));
        assert!(!world.has_component(eid, &symbol_short!("vel")));
    });
}

#[test]
fn test_remove_component() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || {
        let mut world = StorageWorld::load_metadata(&env);
        let eid = world.spawn_entity(&env);

        let data = Bytes::from_array(&env, &[1]);
        world.add_component(&env, eid, symbol_short!("pos"), data);

        assert!(world.remove_component(eid, &symbol_short!("pos")));
        assert!(!world.has_component(eid, &symbol_short!("pos")));
        assert!(!world.remove_component(eid, &symbol_short!("pos")));
    });
}

#[test]
fn test_despawn_entity() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || {
        let mut world = StorageWorld::load_metadata(&env);
        let eid = world.spawn_entity(&env);

        let data = Bytes::from_array(&env, &[1]);
        world.add_component(&env, eid, symbol_short!("pos"), data.clone());
        world.add_component(&env, eid, symbol_short!("vel"), data);

        world.despawn_entity(eid);
        assert!(!world.has_component(eid, &symbol_short!("pos")));
        assert!(!world.has_component(eid, &symbol_short!("vel")));
        assert_eq!(world.entity_count(), 0);
    });
}

#[test]
fn test_flush_and_reload() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || {
        {
            let mut world = StorageWorld::load_metadata(&env);
            let eid = world.spawn_entity(&env);
            let data = Bytes::from_array(&env, &[42, 43]);
            world.add_component(&env, eid, symbol_short!("pos"), data);
            world.flush(&env);
        }

        {
            let mut world = StorageWorld::load_metadata(&env);
            assert_eq!(world.next_entity_id(), 2);
            assert_eq!(world.entity_count(), 1);

            world.load_entity(&env, 1).unwrap();
            assert!(world.has_component(1, &symbol_short!("pos")));
            let data = world.get_component(1, &symbol_short!("pos")).unwrap();
            assert_eq!(data, Bytes::from_array(&env, &[42, 43]));
        }
    });
}

#[test]
fn test_flush_despawn_removes_storage() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || {
        {
            let mut world = StorageWorld::load_metadata(&env);
            let eid = world.spawn_entity(&env);
            let data = Bytes::from_array(&env, &[1]);
            world.add_component(&env, eid, symbol_short!("pos"), data);
            world.flush(&env);
        }

        {
            let mut world = StorageWorld::load_metadata(&env);
            world.load_entity(&env, 1).unwrap();
            world.despawn_entity(1);
            world.flush(&env);
        }

        {
            let mut world = StorageWorld::load_metadata(&env);
            assert_eq!(world.entity_count(), 0);
            let result = world.load_entity(&env, 1);
            assert_eq!(result, Err(CougrError::EntityNotFound));
        }
    });
}

#[test]
fn test_incremental_update() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || {
        {
            let mut world = StorageWorld::load_metadata(&env);
            let e1 = world.spawn_entity(&env);
            let e2 = world.spawn_entity(&env);
            world.add_component(
                &env,
                e1,
                symbol_short!("pos"),
                Bytes::from_array(&env, &[10]),
            );
            world.add_component(
                &env,
                e2,
                symbol_short!("pos"),
                Bytes::from_array(&env, &[20]),
            );
            world.flush(&env);
        }

        {
            let mut world = StorageWorld::load_metadata(&env);
            world.load_entity(&env, 1).unwrap();
            world.add_component(
                &env,
                1,
                symbol_short!("pos"),
                Bytes::from_array(&env, &[99]),
            );
            world.flush(&env);
        }

        {
            let mut world = StorageWorld::load_metadata(&env);
            world.load_entity(&env, 1).unwrap();
            world.load_entity(&env, 2).unwrap();

            assert_eq!(
                world.get_component(1, &symbol_short!("pos")),
                Some(Bytes::from_array(&env, &[99]))
            );
            assert_eq!(
                world.get_component(2, &symbol_short!("pos")),
                Some(Bytes::from_array(&env, &[20]))
            );
        }
    });
}

#[test]
fn test_version_tracking() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || {
        let mut world = StorageWorld::load_metadata(&env);
        assert_eq!(world.version(), 0);

        let eid = world.spawn_entity(&env);
        world.add_component(
            &env,
            eid,
            symbol_short!("pos"),
            Bytes::from_array(&env, &[1]),
        );
        let v1 = world.version();
        assert!(v1 > 0);

        world.remove_component(eid, &symbol_short!("pos"));
        assert!(world.version() > v1);
    });
}

#[test]
fn test_to_simple_world() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || {
        let mut world = StorageWorld::load_metadata(&env);
        let e1 = world.spawn_entity(&env);
        let e2 = world.spawn_entity(&env);
        world.add_component(
            &env,
            e1,
            symbol_short!("pos"),
            Bytes::from_array(&env, &[1, 2]),
        );
        world.add_component(
            &env,
            e2,
            symbol_short!("vel"),
            Bytes::from_array(&env, &[3, 4]),
        );

        let simple = world.to_simple_world(&env);
        assert!(simple.has_component(e1, &symbol_short!("pos")));
        assert!(simple.has_component(e2, &symbol_short!("vel")));
        assert!(!simple.has_component(e1, &symbol_short!("vel")));
    });
}

#[test]
fn test_from_simple_world() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || {
        let mut simple = SimpleWorld::new(&env);
        let e1 = simple.spawn_entity();
        let e2 = simple.spawn_entity();
        simple.add_component(e1, symbol_short!("pos"), Bytes::from_array(&env, &[10, 20]));
        simple.add_component(e2, symbol_short!("vel"), Bytes::from_array(&env, &[30, 40]));

        let mut storage = StorageWorld::from_simple_world(&simple, &env);
        assert_eq!(storage.entity_count(), 2);
        assert!(storage.has_component(e1, &symbol_short!("pos")));
        assert!(storage.has_component(e2, &symbol_short!("vel")));

        storage.flush(&env);

        let mut reloaded = StorageWorld::load_metadata(&env);
        reloaded.load_entity(&env, e1).unwrap();
        reloaded.load_entity(&env, e2).unwrap();
        assert_eq!(
            reloaded.get_component(e1, &symbol_short!("pos")),
            Some(Bytes::from_array(&env, &[10, 20]))
        );
        assert_eq!(
            reloaded.get_component(e2, &symbol_short!("vel")),
            Some(Bytes::from_array(&env, &[30, 40]))
        );
    });
}

#[test]
fn test_no_flush_when_clean() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || {
        let mut world = StorageWorld::load_metadata(&env);
        world.flush(&env);
        assert_eq!(world.version(), 0);
    });
}

fn bytes(env: &Env, value: u8) -> Bytes {
    Bytes::from_array(env, &[value])
}

/// Persists entities 1..=4: 1 has pos and vel, 2 and 3 have pos, 4 has vel.
fn seed_four_entities(env: &Env) {
    let mut world = StorageWorld::load_metadata(env);
    for _ in 0..4 {
        world.spawn_entity(env);
    }
    world.add_component(env, 1, symbol_short!("pos"), bytes(env, 10));
    world.add_component(env, 1, symbol_short!("vel"), bytes(env, 11));
    world.add_component(env, 2, symbol_short!("pos"), bytes(env, 20));
    world.add_component(env, 3, symbol_short!("pos"), bytes(env, 30));
    world.add_component(env, 4, symbol_short!("vel"), bytes(env, 40));
    world.flush(env);
}

#[test]
fn test_to_simple_world_answers_index_backed_queries() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || seed_four_entities(&env));
    env.as_contract(&contract_id, || {
        let mut world = StorageWorld::load_metadata(&env);
        world.load_entities(&env, &[1, 2, 4]).unwrap();
        let view = world.to_simple_world(&env);

        let with_pos = view.get_entities_with_component(&symbol_short!("pos"), &env);
        assert_eq!(with_pos.len(), 2);
        assert!(with_pos.contains(1));
        assert!(with_pos.contains(2));
        // Entity 3 has pos in storage but was not loaded.
        assert!(!with_pos.contains(3));

        let with_vel = view.get_table_entities_with_component(&symbol_short!("vel"), &env);
        assert_eq!(with_vel.len(), 2);
        assert_eq!(view.component_count(&symbol_short!("vel")), 2);
        assert_eq!(view.next_entity_id(), 5);
        assert_eq!(view.version(), world.version());
    });
}

#[test]
fn test_apply_simple_world_persists_view_edits() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || seed_four_entities(&env));

    env.as_contract(&contract_id, || {
        let mut world = StorageWorld::load_metadata(&env);
        world.load_entities(&env, &[1, 2, 3]).unwrap();
        let mut view = world.to_simple_world(&env);

        view.add_component(1, symbol_short!("pos"), bytes(&env, 99));
        view.remove_component(1, &symbol_short!("vel"));
        view.despawn_entity(2);
        // Removing the only component drops the entity from the view, which
        // write-back treats as a despawn.
        view.remove_component(3, &symbol_short!("pos"));
        let spawned = view.spawn_entity();
        view.add_component(spawned, symbol_short!("pos"), bytes(&env, 50));

        world.apply_simple_world(&env, &view).unwrap();

        assert_eq!(
            world.get_component(1, &symbol_short!("pos")),
            Some(bytes(&env, 99))
        );
        assert!(!world.has_component(1, &symbol_short!("vel")));
        assert_eq!(world.entity_count(), 3);
        assert_eq!(world.next_entity_id(), 6);
        world.flush(&env);
    });

    env.as_contract(&contract_id, || {
        let mut world = StorageWorld::load_metadata(&env);
        assert_eq!(world.entity_count(), 3);
        assert_eq!(world.next_entity_id(), 6);
        let ids = world.entity_ids().clone();
        assert_eq!(ids.len(), 3);
        assert!(ids.contains(1) && ids.contains(4) && ids.contains(5));

        world.load_entities(&env, &[1, 4, 5]).unwrap();
        assert_eq!(
            world.get_component(1, &symbol_short!("pos")),
            Some(bytes(&env, 99))
        );
        assert!(!world.has_component(1, &symbol_short!("vel")));
        // Entity 4 was not loaded into the view and stays as it was.
        assert_eq!(
            world.get_component(4, &symbol_short!("vel")),
            Some(bytes(&env, 40))
        );
        assert_eq!(
            world.get_component(5, &symbol_short!("pos")),
            Some(bytes(&env, 50))
        );

        assert_eq!(world.load_entity(&env, 2), Err(CougrError::EntityNotFound));
        assert_eq!(world.load_entity(&env, 3), Err(CougrError::EntityNotFound));
    });
}

#[test]
fn test_apply_simple_world_keeps_untouched_zero_component_entity() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || {
        let mut world = StorageWorld::load_metadata(&env);
        let empty = world.spawn_entity(&env);
        world.flush(&env);

        world.load_entity(&env, empty).unwrap();
        let view = world.to_simple_world(&env);
        world.apply_simple_world(&env, &view).unwrap();

        assert_eq!(world.entity_count(), 1);
        assert!(world.entity_ids().contains(empty));
    });
}

#[test]
fn test_apply_simple_world_skips_unspawned_component_free_ids() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || {
        let mut world = StorageWorld::load_metadata(&env);
        let mut view = world.to_simple_world(&env);
        let skipped = view.spawn_entity();
        let kept = view.spawn_entity();
        view.add_component(kept, symbol_short!("pos"), bytes(&env, 1));

        world.apply_simple_world(&env, &view).unwrap();

        assert_eq!(world.next_entity_id(), 3);
        assert_eq!(world.entity_count(), 1);
        assert!(!world.entity_ids().contains(skipped));
        assert!(world.has_component(kept, &symbol_short!("pos")));
    });
}

#[test]
fn test_apply_simple_world_rejects_stale_view() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || seed_four_entities(&env));
    env.as_contract(&contract_id, || {
        let mut world = StorageWorld::load_metadata(&env);
        world.load_entities(&env, &[1, 2]).unwrap();

        // No view built yet.
        let unbuilt = SimpleWorld::new(&env);
        assert_eq!(
            world.apply_simple_world(&env, &unbuilt),
            Err(CougrError::StaleWorldView)
        );

        // The world changed after the view was built.
        let mut view = world.to_simple_world(&env);
        view.despawn_entity(1);
        world.add_component(&env, 2, symbol_short!("vel"), bytes(&env, 1));
        assert_eq!(
            world.apply_simple_world(&env, &view),
            Err(CougrError::StaleWorldView)
        );
        assert_eq!(world.entity_count(), 4);

        // A view can be written back only once.
        let fresh = world.to_simple_world(&env);
        world.apply_simple_world(&env, &fresh).unwrap();
        assert_eq!(
            world.apply_simple_world(&env, &fresh),
            Err(CougrError::StaleWorldView)
        );
    });
}

#[test]
fn test_apply_simple_world_rejects_foreign_view() {
    let env = Env::default();
    let contract_id = env.register(TestContract, ());

    env.as_contract(&contract_id, || seed_four_entities(&env));
    env.as_contract(&contract_id, || {
        let mut world = StorageWorld::load_metadata(&env);
        world.load_entities(&env, &[1, 2]).unwrap();
        let _view = world.to_simple_world(&env);

        // A fresh world sits below the baseline next_entity_id; accepting it
        // would despawn every loaded entity.
        let fresh = SimpleWorld::new(&env);
        assert_eq!(
            world.apply_simple_world(&env, &fresh),
            Err(CougrError::StaleWorldView)
        );

        // A world that reaches the baseline but holds entity 3, which exists
        // in storage and was not loaded.
        let mut unrelated = SimpleWorld::new(&env);
        for _ in 0..5 {
            unrelated.spawn_entity();
        }
        unrelated.add_component(1, symbol_short!("pos"), bytes(&env, 1));
        unrelated.add_component(2, symbol_short!("pos"), bytes(&env, 1));
        unrelated.add_component(3, symbol_short!("pos"), bytes(&env, 1));
        assert_eq!(
            world.apply_simple_world(&env, &unrelated),
            Err(CougrError::StaleWorldView)
        );

        assert_eq!(world.entity_count(), 4);
        assert_eq!(
            world.get_component(1, &symbol_short!("pos")),
            Some(bytes(&env, 10))
        );
    });
}
