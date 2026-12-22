mod common;

use std::path::PathBuf;
use thruput_sdk::{TestEnvironment, load_rv32_contract};

fn artifact() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target"))
        .join("thruput/tic_tac_toe.rv32a")
}

macro_rules! rv32_test {
    ($case:ident) => {
        #[test]
        #[ignore = "requires the RV32 guest built by `thruput test`"]
        fn $case() {
            let env = TestEnvironment::no_cost();
            let hash = env.setup_create_contract(&load_rv32_contract(artifact()));
            common::$case(common::deploy(&env, hash));
        }
    };
}

common::game_tests!(rv32_test);
