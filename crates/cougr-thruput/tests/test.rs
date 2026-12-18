mod common;

use cougr_thruput::register_mock_contract;
use thruput_sdk::*;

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

native_test!(
    test_spawn_set_get_remove_despawn,
    spawn_set_get_remove_despawn
);
native_test!(test_two_spawns_in_one_block, two_spawns_in_one_block);
native_test!(test_entity_cap, entity_cap);
native_test!(test_component_cap, component_cap);
native_test!(test_set_on_dead_entity, set_on_dead_entity);
native_test!(test_initialize_guards, initialize_guards);
native_test!(test_error_codes_are_pinned, error_codes_are_pinned);
