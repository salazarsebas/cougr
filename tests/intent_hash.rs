#![cfg(feature = "testutils")]

use cougr_core::accounts::{GameAction, SignedIntent};
use soroban_sdk::{
    contract, contractimpl, symbol_short, testutils::Address as _, Address, Bytes, BytesN, Env,
    Symbol,
};

#[contract]
struct IntentHashContract;

#[contractimpl]
impl IntentHashContract {}

#[test]
fn intent_hash_binds_account_and_contract() {
    let env = Env::default();
    let first_contract = env.register(IntentHashContract, ());
    let second_contract = env.register(IntentHashContract, ());
    let account = Address::generate(&env);
    let mut intent = env.as_contract(&first_contract, || {
        SignedIntent::direct(
            &env,
            account,
            GameAction {
                system_name: symbol_short!("move"),
                data: Bytes::new(&env),
            },
            0,
            100,
        )
    });

    let first_hash = env.as_contract(&first_contract, || intent.recompute_hash(&env));
    let second_hash = env.as_contract(&second_contract, || intent.recompute_hash(&env));
    assert_eq!(first_hash, intent.action_hash);
    assert_ne!(first_hash, second_hash);

    intent.account = Address::generate(&env);
    let other_account_hash = env.as_contract(&first_contract, || intent.recompute_hash(&env));
    assert_ne!(first_hash, other_account_hash);
}

#[test]
fn long_symbol_hash_matches_the_documented_layout_across_envs() {
    let hash = |env: &Env| {
        let account = Address::from_str(
            env,
            "GAIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCF6M",
        );
        let contract = Address::from_str(
            env,
            "CARCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEVQO",
        );
        env.register_at(&contract, IntentHashContract, ());

        env.as_contract(&contract, || {
            let intent = SignedIntent::passkey(
                env,
                account,
                Symbol::new(env, "tournament_passkey"),
                GameAction {
                    system_name: Symbol::new(env, "resolve_battle_round"),
                    data: Bytes::from_slice(env, &[0x00, 0x01, 0xff]),
                },
                42,
                1_735_693_200,
                BytesN::from_array(env, &[0; 64]),
            );
            assert_eq!(intent.action_hash, intent.recompute_hash(env));
            intent.action_hash.to_array()
        })
    };

    let first_env = Env::default();
    let second_env = Env::default();
    // Shift the host object handles while keeping both intent symbols identical.
    let _ = Symbol::new(&second_env, "unrelated_symbol");

    // SHA-256 of the documented byte layout, assembled independently of Soroban.
    let expected = [
        0x12, 0xee, 0x1d, 0x12, 0x17, 0xde, 0xbf, 0x43, 0xc8, 0xf6, 0xc6, 0x0f, 0x87, 0xcd, 0xc3,
        0x97, 0x1f, 0x65, 0xf7, 0x74, 0xb1, 0x35, 0x32, 0xf2, 0x6b, 0xdd, 0xa2, 0x75, 0x9c, 0x1c,
        0x75, 0xa8,
    ];
    assert_eq!(hash(&first_env), expected);
    assert_eq!(hash(&second_env), expected);
}
