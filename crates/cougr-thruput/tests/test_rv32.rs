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

macro_rules! rv32_test {
    ($name:ident, $check:ident) => {
        #[test]
        #[ignore = "requires RV32 build — run via `thruput test`"]
        fn $name() {
            let contract = load_rv32_contract(thruput_artifact("cougr_thruput.rv32a"));
            let env = TestEnvironment::no_cost();
            let hash = env.setup_create_contract(&contract);
            common::$check(&env, &hash);
        }
    };
}

rv32_test!(
    test_spawn_set_get_remove_despawn_rv32,
    spawn_set_get_remove_despawn
);
rv32_test!(test_two_spawns_in_one_block_rv32, two_spawns_in_one_block);
rv32_test!(test_entity_cap_rv32, entity_cap);
rv32_test!(test_component_cap_rv32, component_cap);
rv32_test!(test_set_on_dead_entity_rv32, set_on_dead_entity);
rv32_test!(test_initialize_guards_rv32, initialize_guards);
rv32_test!(test_error_codes_are_pinned_rv32, error_codes_are_pinned);
