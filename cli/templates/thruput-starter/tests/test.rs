mod common;

use {{module_name}}::register_mock_contract;
use thruput_sdk::*;

/// Runs a shared check from `tests/common` with the native executor.
macro_rules! native_test {
    ($name:ident, $check:ident) => {
        #[test]
        fn $name() {
            let env = TestEnvironment::no_cost();
            let contract = register_mock_contract(&env);
            common::$check(&env, contract.as_hash());
        }
    };
}

native_test!(test_spawn, spawns_entities);
native_test!(test_move, moves_entities);
native_test!(test_invalid_moves, refuses_invalid_moves);
native_test!(test_non_owner, refuses_non_owner);
native_test!(test_move_budget, spends_the_move_budget);
native_test!(test_one_spawn_per_block, allows_one_spawn_per_block);
native_test!(
    test_one_move_per_entity_per_block,
    allows_one_move_per_entity_per_block
);
native_test!(
    test_calls_in_one_transaction,
    runs_calls_in_one_transaction_in_order
);
native_test!(test_entity_limit, enforces_the_entity_limit);
native_test!(test_events, emits_position_events);
