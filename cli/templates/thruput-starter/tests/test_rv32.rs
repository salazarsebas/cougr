mod common;

use std::path::PathBuf;
use thruput_sdk::*;

fn thruput_artifact(file_name: &str) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target"))
        .join("thruput")
        .join(file_name)
}

/// Runs a shared check from `tests/common` against the compiled RV32 guest.
macro_rules! rv32_test {
    ($name:ident, $check:ident) => {
        #[test]
        #[ignore = "requires RV32 build - run via `thruput test`"]
        fn $name() {
            let contract = load_rv32_contract(thruput_artifact("{{module_name}}.rv32a"));
            let env = TestEnvironment::no_cost();
            let hash = env.setup_create_contract(&contract);
            common::$check(&env, &hash);
        }
    };
}

rv32_test!(test_spawn_rv32, spawns_entities);
rv32_test!(test_move_rv32, moves_entities);
rv32_test!(test_invalid_moves_rv32, refuses_invalid_moves);
rv32_test!(test_non_owner_rv32, refuses_non_owner);
rv32_test!(test_move_budget_rv32, spends_the_move_budget);
rv32_test!(test_one_spawn_per_block_rv32, allows_one_spawn_per_block);
rv32_test!(
    test_one_move_per_entity_per_block_rv32,
    allows_one_move_per_entity_per_block
);
rv32_test!(
    test_calls_in_one_transaction_rv32,
    runs_calls_in_one_transaction_in_order
);
rv32_test!(test_entity_limit_rv32, enforces_the_entity_limit);
rv32_test!(test_events_rv32, emits_position_events);
