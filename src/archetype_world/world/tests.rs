use super::ArchetypeWorld;
use crate::component::Position;
use crate::simple_world::SimpleWorld;
use soroban_sdk::{symbol_short, Bytes, Env};

#[test]
fn test_new_world() {
    let env = Env::default();
    let world = ArchetypeWorld::new(&env);
    assert_eq!(world.next_entity_id, 1);
    assert_eq!(world.version(), 0);
}

#[test]
fn test_spawn_entity() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    let e1 = world.spawn_entity();
    let e2 = world.spawn_entity();
    assert_eq!(e1, 1);
    assert_eq!(e2, 2);
}

#[test]
fn test_add_single_component() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    let e1 = world.spawn_entity();

    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1, 2]),
        &env,
    );

    assert!(world.has_component(e1, &symbol_short!("pos")));
    assert_eq!(
        world.get_component(e1, &symbol_short!("pos")),
        Some(Bytes::from_array(&env, &[1, 2]))
    );
}

#[test]
fn test_add_multiple_components() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    let e1 = world.spawn_entity();

    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    world.add_component(
        e1,
        symbol_short!("vel"),
        Bytes::from_array(&env, &[2]),
        &env,
    );

    assert!(world.has_component(e1, &symbol_short!("pos")));
    assert!(world.has_component(e1, &symbol_short!("vel")));
}

#[test]
fn test_entities_share_archetype() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    let e1 = world.spawn_entity();
    let e2 = world.spawn_entity();

    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    world.add_component(
        e1,
        symbol_short!("vel"),
        Bytes::from_array(&env, &[2]),
        &env,
    );
    world.add_component(
        e2,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[3]),
        &env,
    );
    world.add_component(
        e2,
        symbol_short!("vel"),
        Bytes::from_array(&env, &[4]),
        &env,
    );

    let a1 = world.entity_archetype.get(e1).unwrap();
    let a2 = world.entity_archetype.get(e2).unwrap();
    assert_eq!(a1, a2);
}

#[test]
fn test_query() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);

    let e1 = world.spawn_entity();
    let e2 = world.spawn_entity();
    let e3 = world.spawn_entity();

    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    world.add_component(
        e1,
        symbol_short!("vel"),
        Bytes::from_array(&env, &[2]),
        &env,
    );
    world.add_component(
        e2,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[3]),
        &env,
    );
    world.add_component(
        e3,
        symbol_short!("vel"),
        Bytes::from_array(&env, &[4]),
        &env,
    );

    let with_pos = world.query(&[symbol_short!("pos")], &env);
    assert_eq!(with_pos.len(), 2);

    let with_vel = world.query(&[symbol_short!("vel")], &env);
    assert_eq!(with_vel.len(), 2);

    let with_both = world.query(&[symbol_short!("pos"), symbol_short!("vel")], &env);
    assert_eq!(with_both.len(), 1);
    assert_eq!(with_both.get(0), Some(e1));
}

#[test]
fn test_remove_component() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    let e1 = world.spawn_entity();

    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    world.add_component(
        e1,
        symbol_short!("vel"),
        Bytes::from_array(&env, &[2]),
        &env,
    );

    assert!(world.remove_component(e1, &symbol_short!("vel"), &env));
    assert!(!world.has_component(e1, &symbol_short!("vel")));
    assert!(world.has_component(e1, &symbol_short!("pos")));
    assert_eq!(
        world.get_component(e1, &symbol_short!("pos")),
        Some(Bytes::from_array(&env, &[1]))
    );
}

#[test]
fn test_remove_last_component() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    let e1 = world.spawn_entity();

    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    assert!(world.remove_component(e1, &symbol_short!("pos"), &env));

    assert!(world.entity_archetype.get(e1).is_none());
    assert!(!world.has_component(e1, &symbol_short!("pos")));
}

#[test]
fn test_remove_nonexistent_component() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    let e1 = world.spawn_entity();

    assert!(!world.remove_component(e1, &symbol_short!("pos"), &env));
}

#[test]
fn test_despawn_entity() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    let e1 = world.spawn_entity();

    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    world.add_component(
        e1,
        symbol_short!("vel"),
        Bytes::from_array(&env, &[2]),
        &env,
    );

    world.despawn_entity(e1, &env);
    assert!(!world.has_component(e1, &symbol_short!("pos")));
    assert!(!world.has_component(e1, &symbol_short!("vel")));
    assert!(world.entity_archetype.get(e1).is_none());
}

#[test]
fn test_update_existing_component() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    let e1 = world.spawn_entity();

    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[99]),
        &env,
    );

    assert_eq!(
        world.get_component(e1, &symbol_short!("pos")),
        Some(Bytes::from_array(&env, &[99]))
    );
}

#[test]
fn test_version_tracking() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    assert_eq!(world.version(), 0);

    let e1 = world.spawn_entity();
    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    let v1 = world.version();
    assert!(v1 > 0);

    world.remove_component(e1, &symbol_short!("pos"), &env);
    assert!(world.version() > v1);
}

#[test]
fn test_to_simple_world() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    let e1 = world.spawn_entity();
    let e2 = world.spawn_entity();

    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    world.add_component(
        e2,
        symbol_short!("vel"),
        Bytes::from_array(&env, &[2]),
        &env,
    );

    let simple = world.to_simple_world(&env);
    assert!(simple.has_component(e1, &symbol_short!("pos")));
    assert!(simple.has_component(e2, &symbol_short!("vel")));
    assert!(!simple.has_component(e1, &symbol_short!("vel")));
}

#[test]
fn test_from_simple_world() {
    let env = Env::default();
    let mut simple = SimpleWorld::new(&env);
    let e1 = simple.spawn_entity();
    let e2 = simple.spawn_entity();

    simple.add_component(e1, symbol_short!("pos"), Bytes::from_array(&env, &[10]));
    simple.add_component(e1, symbol_short!("vel"), Bytes::from_array(&env, &[20]));
    simple.add_component(e2, symbol_short!("pos"), Bytes::from_array(&env, &[30]));

    let arch_world = ArchetypeWorld::from_simple_world(&simple, &env);
    assert!(arch_world.has_component(e1, &symbol_short!("pos")));
    assert!(arch_world.has_component(e1, &symbol_short!("vel")));
    assert!(arch_world.has_component(e2, &symbol_short!("pos")));
    assert!(!arch_world.has_component(e2, &symbol_short!("vel")));

    let with_both = arch_world.query(&[symbol_short!("pos"), symbol_short!("vel")], &env);
    assert_eq!(with_both.len(), 1);
}

#[test]
fn test_simple_world_startup_marker_is_not_converted() {
    let env = Env::default();
    let mut simple = SimpleWorld::new(&env);
    let entity = simple.spawn_entity();
    simple.add_component(entity, symbol_short!("pos"), Bytes::from_array(&env, &[10]));
    simple.set_startup_marker(&env);

    let archetype = ArchetypeWorld::from_simple_world(&simple, &env);
    assert_eq!(archetype.query(&[symbol_short!("pos")], &env).len(), 1);
    assert!(!archetype.has_component(0, &crate::simple_world::startup_marker_symbol(&env)));

    let converted = archetype.to_simple_world(&env);
    assert!(!converted.has_startup_marker(&env));
    assert_eq!(converted.component_count(&symbol_short!("pos")), 1);
}

#[test]
fn test_many_entities_same_archetype() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);

    for _ in 0..20 {
        let eid = world.spawn_entity();
        world.add_component(
            eid,
            symbol_short!("pos"),
            Bytes::from_array(&env, &[1]),
            &env,
        );
        world.add_component(
            eid,
            symbol_short!("vel"),
            Bytes::from_array(&env, &[2]),
            &env,
        );
    }

    let results = world.query(&[symbol_short!("pos"), symbol_short!("vel")], &env);
    assert_eq!(results.len(), 20);
}

#[test]
fn test_set_and_get_typed() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    let e = world.spawn_entity();

    world.set_typed(&env, e, &Position::new(10, 20));

    let retrieved: Option<Position> = world.get_typed(&env, e);
    assert!(retrieved.is_some());
    let r = retrieved.unwrap();
    assert_eq!(r.x, 10);
    assert_eq!(r.y, 20);
}

#[test]
fn test_has_typed() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    let e = world.spawn_entity();

    assert!(!world.has_typed::<Position>(e));
    world.set_typed(&env, e, &Position::new(1, 2));
    assert!(world.has_typed::<Position>(e));
}

#[test]
fn test_remove_typed() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    let e = world.spawn_entity();

    world.set_typed(&env, e, &Position::new(1, 2));
    assert!(world.remove_typed::<Position>(&env, e));
    assert!(!world.has_typed::<Position>(e));
}

#[test]
fn test_measure_churn_xdr_size_and_transition_cost() {
    use soroban_sdk::xdr::ToXdr;

    let env = Env::default();
    env.cost_estimate().budget().reset_unlimited();
    let mut world = ArchetypeWorld::new(&env);

    // Keep one live anchor entity in [pos]
    let live = world.spawn_entity();
    world.add_component(
        live,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1, 2, 3, 4]),
        &env,
    );
    let initial_xdr = world.clone().to_xdr(&env).len();

    // Scripted churn: create 20 short-lived entities cycling through distinct
    // component combinations ([pos, c0], [pos, c0, c1], ..., despawn).
    let syms = [
        symbol_short!("c0"),
        symbol_short!("c1"),
        symbol_short!("c2"),
        symbol_short!("c3"),
        symbol_short!("c4"),
        symbol_short!("c5"),
        symbol_short!("c6"),
        symbol_short!("c7"),
        symbol_short!("c8"),
        symbol_short!("c9"),
        symbol_short!("c10"),
        symbol_short!("c11"),
        symbol_short!("c12"),
        symbol_short!("c13"),
        symbol_short!("c14"),
        symbol_short!("c15"),
        symbol_short!("c16"),
        symbol_short!("c17"),
        symbol_short!("c18"),
        symbol_short!("c19"),
    ];
    for sym in syms {
        let e = world.spawn_entity();
        world.add_component(e, sym.clone(), Bytes::from_array(&env, &[7]), &env);
        world.add_component(e, symbol_short!("vel"), Bytes::from_array(&env, &[8]), &env);
        world.despawn_entity(e, &env);
    }
    let post_churn_xdr = world.clone().to_xdr(&env).len();
    let arch_count = world.archetypes.len();
    let index_count = world.archetype_index.len();

    // Measure single transition that empties an archetype (despawn_entity)
    let e_despawn = world.spawn_entity();
    world.add_component(
        e_despawn,
        symbol_short!("tmp1"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    let cpu_before_despawn = env.cost_estimate().budget().cpu_instruction_cost();
    world.despawn_entity(e_despawn, &env);
    let cpu_despawn = env.cost_estimate().budget().cpu_instruction_cost() - cpu_before_despawn;

    // Measure single transition that empties an archetype (add_component move)
    let e_move = world.spawn_entity();
    world.add_component(
        e_move,
        symbol_short!("tmp2"),
        Bytes::from_array(&env, &[2]),
        &env,
    );
    let cpu_before_move = env.cost_estimate().budget().cpu_instruction_cost();
    world.add_component(
        e_move,
        symbol_short!("tmp3"),
        Bytes::from_array(&env, &[3]),
        &env,
    );
    let cpu_move = env.cost_estimate().budget().cpu_instruction_cost() - cpu_before_move;

    // Measure single transition that empties an archetype (remove_component last)
    let e_rem = world.spawn_entity();
    world.add_component(
        e_rem,
        symbol_short!("tmp4"),
        Bytes::from_array(&env, &[4]),
        &env,
    );
    let cpu_before_rem = env.cost_estimate().budget().cpu_instruction_cost();
    world.remove_component(e_rem, &symbol_short!("tmp4"), &env);
    let cpu_rem = env.cost_estimate().budget().cpu_instruction_cost() - cpu_before_rem;

    std::println!(
        "METRICS: initial_xdr={} post_churn_xdr={} archetypes={} index={} cpu_despawn={} cpu_move={} cpu_remove_last={}",
        initial_xdr,
        post_churn_xdr,
        arch_count,
        index_count,
        cpu_despawn,
        cpu_move,
        cpu_rem
    );

    assert_eq!(arch_count, 1);
    assert_eq!(index_count, 1);
    assert_eq!(post_churn_xdr, initial_xdr);
}

#[test]
fn test_despawn_last_entity_prunes_archetype_from_both_maps() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);

    let e1 = world.spawn_entity();
    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    assert_eq!(world.archetypes.len(), 1);
    assert_eq!(world.archetype_index.len(), 1);

    let arch_id = world.entity_archetype.get(e1).unwrap();
    world.despawn_entity(e1, &env);

    assert_eq!(world.archetypes.len(), 0);
    assert_eq!(world.archetype_index.len(), 0);
    assert!(world.archetypes.get(arch_id).is_none());
    assert_eq!(world.query(&[symbol_short!("pos")], &env).len(), 0);
}

#[test]
fn test_remove_last_component_prunes_source_archetype() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);

    let e1 = world.spawn_entity();
    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    let arch_id = world.entity_archetype.get(e1).unwrap();

    assert!(world.remove_component(e1, &symbol_short!("pos"), &env));
    assert_eq!(world.archetypes.len(), 0);
    assert_eq!(world.archetype_index.len(), 0);
    assert!(world.archetypes.get(arch_id).is_none());
    assert!(world.entity_archetype.get(e1).is_none());
}

#[test]
fn test_move_between_archetypes_prunes_source_only_when_empty() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);

    let e1 = world.spawn_entity();
    let e2 = world.spawn_entity();
    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    world.add_component(
        e2,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[2]),
        &env,
    );
    let pos_arch_id = world.entity_archetype.get(e1).unwrap();
    assert_eq!(world.archetypes.len(), 1);

    // Move e1 from [pos] -> [pos, vel]; e2 still occupies [pos], so [pos] must NOT be pruned.
    world.add_component(
        e1,
        symbol_short!("vel"),
        Bytes::from_array(&env, &[3]),
        &env,
    );
    assert_eq!(world.archetypes.len(), 2);
    assert_eq!(world.archetype_index.len(), 2);
    assert!(world.archetypes.get(pos_arch_id).is_some());

    // Move e2 from [pos] -> [pos, vel]; [pos] is now empty and MUST be pruned.
    world.add_component(
        e2,
        symbol_short!("vel"),
        Bytes::from_array(&env, &[4]),
        &env,
    );
    let pos_vel_arch_id = world.entity_archetype.get(e1).unwrap();
    assert_eq!(world.entity_archetype.get(e2), Some(pos_vel_arch_id));
    assert_eq!(world.archetypes.len(), 1);
    assert_eq!(world.archetype_index.len(), 1);
    assert!(world.archetypes.get(pos_arch_id).is_none());

    // Remove vel from e1: e2 still occupies [pos, vel], so [pos, vel] is NOT pruned.
    assert!(world.remove_component(e1, &symbol_short!("vel"), &env));
    assert_eq!(world.archetypes.len(), 2);
    assert!(world.archetypes.get(pos_vel_arch_id).is_some());

    // Remove vel from e2: [pos, vel] is now empty and MUST be pruned.
    assert!(world.remove_component(e2, &symbol_short!("vel"), &env));
    assert_eq!(world.archetypes.len(), 1);
    assert_eq!(world.archetype_index.len(), 1);
    assert!(world.archetypes.get(pos_vel_arch_id).is_none());
    assert_eq!(world.query(&[symbol_short!("pos")], &env).len(), 2);
    assert_eq!(world.query(&[symbol_short!("vel")], &env).len(), 0);
}

#[test]
fn test_recreate_pruned_archetype_allocates_fresh_id_and_uses_canonical_key() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);

    // Add in reverse-sorted order (vel then pos) to ensure canonical sorted key removal works.
    let e1 = world.spawn_entity();
    world.add_component(
        e1,
        symbol_short!("vel"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[2]),
        &env,
    );
    let first_pair_id = world.entity_archetype.get(e1).unwrap();
    let next_before_prune = world.next_archetype_id;

    // Despawn e1 so [pos, vel] is pruned from both maps.
    world.despawn_entity(e1, &env);
    assert_eq!(world.archetypes.len(), 0);
    assert_eq!(world.archetype_index.len(), 0);
    assert_eq!(world.next_archetype_id, next_before_prune);

    // Recreate [pos, vel] in the opposite order (pos then vel).
    let e2 = world.spawn_entity();
    world.add_component(
        e2,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[10]),
        &env,
    );
    world.add_component(
        e2,
        symbol_short!("vel"),
        Bytes::from_array(&env, &[20]),
        &env,
    );
    let second_pair_id = world.entity_archetype.get(e2).unwrap();

    // Archetype IDs are never reused and recreated archetype is live and queryable.
    assert!(second_pair_id > first_pair_id);
    assert!(world.archetypes.get(second_pair_id).is_some());
    assert!(world.archetypes.get(first_pair_id).is_none());
    assert_eq!(world.archetypes.len(), 1);
    assert_eq!(world.archetype_index.len(), 1);

    let found = world.query(&[symbol_short!("pos"), symbol_short!("vel")], &env);
    assert_eq!(found.len(), 1);
    assert_eq!(found.get(0), Some(e2));
    assert_eq!(
        world.get_component(e2, &symbol_short!("pos")),
        Some(Bytes::from_array(&env, &[10]))
    );
    assert_eq!(
        world.get_component(e2, &symbol_short!("vel")),
        Some(Bytes::from_array(&env, &[20]))
    );
}

#[test]
fn test_in_place_add_component_update_does_not_prune() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);

    let e1 = world.spawn_entity();
    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    let arch_id_before = world.entity_archetype.get(e1).unwrap();
    let next_before = world.next_archetype_id;
    let version_before = world.version();

    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[42]),
        &env,
    );

    assert_eq!(world.entity_archetype.get(e1), Some(arch_id_before));
    assert_eq!(world.next_archetype_id, next_before);
    assert_eq!(world.archetypes.len(), 1);
    assert_eq!(world.archetype_index.len(), 1);
    assert_eq!(world.version(), version_before + 1);
    assert_eq!(
        world.get_component(e1, &symbol_short!("pos")),
        Some(Bytes::from_array(&env, &[42]))
    );
}

#[test]
fn test_version_bumps_once_per_pruning_transition() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);

    let e1 = world.spawn_entity();
    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    assert_eq!(world.version(), 1);

    // Move [pos] -> [pos, vel] prunes [pos], bumps version once.
    world.add_component(
        e1,
        symbol_short!("vel"),
        Bytes::from_array(&env, &[2]),
        &env,
    );
    assert_eq!(world.version(), 2);

    // Remove vel -> [pos] prunes [pos, vel], bumps version once.
    assert!(world.remove_component(e1, &symbol_short!("vel"), &env));
    assert_eq!(world.version(), 3);

    // Despawn prunes [pos], bumps version once.
    world.despawn_entity(e1, &env);
    assert_eq!(world.version(), 4);
}

#[test]
fn test_to_and_from_simple_world_roundtrip_after_pruning() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);

    let e1 = world.spawn_entity();
    let e2 = world.spawn_entity();
    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
    world.add_component(
        e1,
        symbol_short!("vel"),
        Bytes::from_array(&env, &[2]),
        &env,
    );
    world.add_component(e2, symbol_short!("hp"), Bytes::from_array(&env, &[9]), &env);
    world.despawn_entity(e2, &env);

    let simple = world.to_simple_world(&env);
    let restored = ArchetypeWorld::from_simple_world(&simple, &env);

    assert_eq!(restored.version(), world.version());
    assert_eq!(restored.next_entity_id(), world.next_entity_id());
    assert_eq!(restored.archetypes.len(), 1);
    assert_eq!(restored.archetype_index.len(), 1);
    assert_eq!(
        restored.get_component(e1, &symbol_short!("pos")),
        Some(Bytes::from_array(&env, &[1]))
    );
    assert_eq!(
        restored.get_component(e1, &symbol_short!("vel")),
        Some(Bytes::from_array(&env, &[2]))
    );
    assert!(!restored.has_component(e2, &symbol_short!("hp")));
}

#[test]
fn test_legacy_world_with_empty_archetypes_loads_queries_and_compacts() {
    use super::super::archetype::Archetype;
    use soroban_sdk::xdr::{FromXdr, ToXdr};

    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);

    // Simulate a legacy saved world that has a live archetype and an empty archetype.
    let e1 = world.spawn_entity();
    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[5]),
        &env,
    );

    let legacy_empty_id = world.next_archetype_id;
    world.next_archetype_id += 1;
    let empty_types = soroban_sdk::vec![&env, symbol_short!("old")];
    let empty_arch = Archetype::new(&env, legacy_empty_id, empty_types.clone());
    world.archetypes.set(legacy_empty_id, empty_arch);
    world.archetype_index.set(empty_types, legacy_empty_id);

    // Round-trip through XDR as contract storage does.
    let encoded = world.to_xdr(&env);
    let mut loaded = ArchetypeWorld::from_xdr(&env, &encoded).unwrap();

    // Queries ignore the empty archetype and still return live entities.
    assert_eq!(loaded.archetypes.len(), 2);
    assert_eq!(loaded.query(&[symbol_short!("pos")], &env).len(), 1);
    assert_eq!(loaded.query(&[symbol_short!("old")], &env).len(), 0);

    // compact() removes the legacy empty archetype without altering live state or next_archetype_id.
    let version_before = loaded.version();
    let next_id_before = loaded.next_archetype_id;
    let removed = loaded.compact();

    assert_eq!(removed, 1);
    assert_eq!(loaded.archetypes.len(), 1);
    assert_eq!(loaded.archetype_index.len(), 1);
    assert!(loaded.archetypes.get(legacy_empty_id).is_none());
    assert_eq!(loaded.version(), version_before);
    assert_eq!(loaded.next_archetype_id, next_id_before);
    assert_eq!(loaded.query(&[symbol_short!("pos")], &env).get(0), Some(e1));
    assert_eq!(loaded.compact(), 0);
}

#[test]
#[should_panic(expected = "archetype id overflow")]
fn test_next_archetype_id_overflow_panics_with_clear_error() {
    let env = Env::default();
    let mut world = ArchetypeWorld::new(&env);
    world.next_archetype_id = u32::MAX;

    let e1 = world.spawn_entity();
    world.add_component(
        e1,
        symbol_short!("pos"),
        Bytes::from_array(&env, &[1]),
        &env,
    );
}
