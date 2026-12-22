use soroban_sdk::{Address, Env, Symbol};

use super::error::AccountError;
use super::ttl::extend_account_ttl;

const ACCOUNT_NONCE_PREFIX: &str = "acct_nonce";

/// Persistent nonce tracking for replay protection.
pub struct ReplayProtection;

impl ReplayProtection {
    pub fn next_account_nonce(env: &Env, account: &Address) -> u64 {
        let key = Self::storage_key(env, account);
        match env.storage().persistent().get::<_, u64>(&key) {
            Some(nonce) => {
                extend_account_ttl(env, &key);
                nonce
            }
            None => 0,
        }
    }

    pub fn verify_and_consume_account_nonce(
        env: &Env,
        account: &Address,
        nonce: u64,
    ) -> Result<u64, AccountError> {
        let expected = Self::next_account_nonce(env, account);
        if nonce != expected {
            return Err(AccountError::NonceMismatch);
        }
        let key = Self::storage_key(env, account);
        env.storage().persistent().set(&key, &(expected + 1));
        extend_account_ttl(env, &key);
        Ok(expected)
    }

    fn storage_key(env: &Env, account: &Address) -> (Symbol, Address) {
        (Symbol::new(env, ACCOUNT_NONCE_PREFIX), account.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::{
        contract, contractimpl,
        testutils::{storage::Persistent, Address as _, Ledger as _},
        Env,
    };

    use crate::accounts::ttl::{ACCOUNT_TTL_EXTEND_TO, ACCOUNT_TTL_THRESHOLD};

    #[contract]
    pub struct TestContract;

    #[contractimpl]
    impl TestContract {}

    fn expected_ttl(env: &Env) -> u32 {
        ACCOUNT_TTL_EXTEND_TO.min(env.storage().max_ttl())
    }

    fn test_env() -> Env {
        let env = Env::default();
        env.ledger().set_min_persistent_entry_ttl(16);
        env.ledger().set_max_entry_ttl(ACCOUNT_TTL_EXTEND_TO);
        env
    }

    #[test]
    fn next_account_nonce_extends_ttl_on_read() {
        let env = test_env();
        let contract_id = env.register(TestContract, ());
        let account = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let key = ReplayProtection::storage_key(&env, &account);
            env.storage().persistent().set(&key, &7u64);
            assert!(env.storage().persistent().get_ttl(&key) <= ACCOUNT_TTL_THRESHOLD);

            assert_eq!(ReplayProtection::next_account_nonce(&env, &account), 7);
            assert_eq!(env.storage().persistent().get_ttl(&key), expected_ttl(&env));
        });
    }

    #[test]
    fn verify_and_consume_extends_ttl_on_write() {
        let env = test_env();
        let contract_id = env.register(TestContract, ());
        let account = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let key = ReplayProtection::storage_key(&env, &account);
            assert_eq!(ReplayProtection::next_account_nonce(&env, &account), 0);
            assert!(!env.storage().persistent().has(&key));

            ReplayProtection::verify_and_consume_account_nonce(&env, &account, 0).unwrap();

            assert!(env.storage().persistent().has(&key));
            assert_eq!(env.storage().persistent().get_ttl(&key), expected_ttl(&env));
        });
    }

    #[test]
    fn next_account_nonce_defaults_without_extending_absent_key() {
        let env = test_env();
        let contract_id = env.register(TestContract, ());
        let account = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let key = ReplayProtection::storage_key(&env, &account);

            // Extending an absent key would fail in the host.
            assert_eq!(ReplayProtection::next_account_nonce(&env, &account), 0);
            assert!(!env.storage().persistent().has(&key));
        });
    }

    #[test]
    fn nonce_access_extends_lifetime_beyond_original_ttl() {
        let env = test_env();
        let contract_id = env.register(TestContract, ());
        let account = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let key = ReplayProtection::storage_key(&env, &account);
            env.storage().persistent().set(&key, &1u64);
            let original_ttl = env.storage().persistent().get_ttl(&key);

            assert_eq!(ReplayProtection::next_account_nonce(&env, &account), 1);
            env.ledger()
                .set_sequence_number(env.ledger().sequence() + original_ttl + 1);

            assert_eq!(ReplayProtection::next_account_nonce(&env, &account), 1);
            assert!(env.storage().persistent().has(&key));
        });
    }

    #[test]
    fn nonce_read_refreshes_ttl_below_threshold() {
        let env = test_env();
        let contract_id = env.register(TestContract, ());
        let account = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let key = ReplayProtection::storage_key(&env, &account);
            env.storage().persistent().set(&key, &1u64);
            assert_eq!(ReplayProtection::next_account_nonce(&env, &account), 1);

            let advance = expected_ttl(&env) - ACCOUNT_TTL_THRESHOLD + 1;
            env.ledger()
                .set_sequence_number(env.ledger().sequence() + advance);
            assert_eq!(
                env.storage().persistent().get_ttl(&key),
                ACCOUNT_TTL_THRESHOLD - 1
            );

            assert_eq!(ReplayProtection::next_account_nonce(&env, &account), 1);
            assert_eq!(env.storage().persistent().get_ttl(&key), expected_ttl(&env));
        });
    }
}
