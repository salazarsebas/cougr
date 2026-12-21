mod common;

use thruput_sdk::TestEnvironment;
use tic_tac_toe::register_mock_contract;

macro_rules! native_test {
    ($case:ident) => {
        #[test]
        fn $case() {
            let env = TestEnvironment::no_cost();
            let contract = register_mock_contract(&env);
            common::$case(common::deploy(&env, *contract.as_hash()));
        }
    };
}

common::game_tests!(native_test);
