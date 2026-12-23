//! Graceful degradation utilities for account operations.
//!
//! These functions handle batching and legacy authorization fallback helpers.

use soroban_sdk::Env;

use super::batch::BatchBuilder;
use super::error::AccountError;
use super::traits::CougrAccount;
use super::types::{AccountCapabilities, GameAction, SessionKey};

/// Deprecated unsafe session shortcut. Always requires direct account authorization.
///
/// Use [`SessionManager::fallback_execute`](crate::session::SessionManager::fallback_execute)
/// to authorize a session intent and fall back only for documented session errors.
#[deprecated(note = "the session argument is ignored; use SessionManager::fallback_execute")]
pub fn authorize_with_fallback<A: CougrAccount>(
    env: &Env,
    account: &A,
    action: &GameAction,
    _session: Option<&SessionKey>,
) -> Result<(), AccountError> {
    account.authorize(env, action)
}

/// Batch-execute actions if the account supports batching,
/// otherwise authorize each action sequentially.
pub fn batch_or_sequential<A: CougrAccount>(
    env: &Env,
    account: &A,
    actions: &[GameAction],
) -> Result<(), AccountError> {
    if actions.is_empty() {
        return Err(AccountError::BatchEmpty);
    }

    if account.capabilities().can_batch {
        let mut batch = BatchBuilder::new();
        for action in actions {
            batch.add(action.clone());
        }
        batch.execute(env, account)?;
    } else {
        for action in actions {
            account.authorize(env, action)?;
        }
    }
    Ok(())
}

/// Check if a capability is available, returning a descriptive error if not.
///
/// `capability` must be one of: `"session_keys"`, `"batch"`, `"social_recovery"`.
pub fn require_capability(
    capabilities: &AccountCapabilities,
    capability: &str,
) -> Result<(), AccountError> {
    let supported = match capability {
        "session_keys" => capabilities.has_session_keys,
        "batch" => capabilities.can_batch,
        "social_recovery" => capabilities.has_social_recovery,
        "passkey_auth" => capabilities.has_passkey_auth,
        _ => true, // Unknown capabilities are assumed available
    };
    if supported {
        Ok(())
    } else {
        Err(AccountError::CapabilityNotSupported)
    }
}

#[cfg(test)]
#[allow(deprecated)]
mod tests {
    use super::*;
    use soroban_sdk::{
        symbol_short, testutils::Address as _, vec, Address, Bytes, BytesN, Env, Symbol,
    };

    struct RejectingAccount {
        address: Address,
    }

    impl CougrAccount for RejectingAccount {
        fn address(&self) -> &Address {
            &self.address
        }

        fn capabilities(&self) -> AccountCapabilities {
            AccountCapabilities {
                can_batch: false,
                has_session_keys: true,
                has_social_recovery: false,
                has_passkey_auth: false,
            }
        }

        fn authorize(&self, _env: &Env, _action: &GameAction) -> Result<(), AccountError> {
            Err(AccountError::Unauthorized)
        }
    }

    fn make_session(env: &Env, expires_at: u64, max_ops: u32) -> SessionKey {
        SessionKey {
            key_id: BytesN::from_array(env, &[1u8; 32]),
            delegate: Address::generate(env),
            scope: crate::accounts::SessionScope {
                allowed_actions: vec![env, symbol_short!("move"), symbol_short!("attack")],
                max_operations: max_ops,
                expires_at,
            },
            created_at: 0,
            operations_used: 0,
            next_nonce: 0,
        }
    }

    fn make_action(env: &Env, name: &str) -> GameAction {
        GameAction {
            system_name: Symbol::new(env, name),
            data: Bytes::new(env),
        }
    }

    #[test]
    fn test_deprecated_fallback_does_not_accept_a_supplied_session() {
        let env = Env::default();
        let account = RejectingAccount {
            address: Address::generate(&env),
        };
        let session = make_session(&env, 5000, 100);
        let action = make_action(&env, "move");

        assert_eq!(
            authorize_with_fallback(&env, &account, &action, Some(&session)),
            Err(AccountError::Unauthorized)
        );
    }

    #[test]
    fn test_authorize_no_session_falls_back() {
        let env = Env::default();
        let account = crate::accounts::testing::MockAccount::new(&env);
        let action = make_action(&env, "move");

        let result = authorize_with_fallback(&env, &account, &action, None);
        assert!(result.is_ok());
    }

    #[test]
    fn test_authorize_no_session_keys_capability_uses_direct_auth() {
        let env = Env::default();
        let caps = AccountCapabilities {
            can_batch: false,
            has_session_keys: false,
            has_social_recovery: false,
            has_passkey_auth: false,
        };
        let account = crate::accounts::testing::MockAccount::with_capabilities(&env, caps);
        let session = make_session(&env, 5000, 100);
        let action = make_action(&env, "move");

        let result = authorize_with_fallback(&env, &account, &action, Some(&session));
        assert!(result.is_ok());
    }

    #[test]
    fn test_batch_or_sequential_empty_fails() {
        let env = Env::default();
        let account = crate::accounts::testing::MockAccount::new(&env);
        let result = batch_or_sequential(&env, &account, &[]);
        assert_eq!(result.unwrap_err(), AccountError::BatchEmpty);
    }

    #[test]
    fn test_batch_or_sequential_with_batch_support() {
        let env = Env::default();
        let account = crate::accounts::testing::MockAccount::new(&env);
        let actions = [make_action(&env, "move"), make_action(&env, "attack")];
        let result = batch_or_sequential(&env, &account, &actions);
        assert!(result.is_ok());
    }

    #[test]
    fn test_batch_or_sequential_without_batch_support() {
        let env = Env::default();
        let caps = AccountCapabilities {
            can_batch: false,
            has_session_keys: false,
            has_social_recovery: false,
            has_passkey_auth: false,
        };
        let account = crate::accounts::testing::MockAccount::with_capabilities(&env, caps);
        let actions = [make_action(&env, "move"), make_action(&env, "attack")];
        let result = batch_or_sequential(&env, &account, &actions);
        assert!(result.is_ok());
    }

    #[test]
    fn test_require_capability_session_keys_present() {
        let caps = AccountCapabilities {
            can_batch: true,
            has_session_keys: true,
            has_social_recovery: true,
            has_passkey_auth: true,
        };
        assert!(require_capability(&caps, "session_keys").is_ok());
    }

    #[test]
    fn test_require_capability_session_keys_missing() {
        let caps = AccountCapabilities {
            can_batch: true,
            has_session_keys: false,
            has_social_recovery: false,
            has_passkey_auth: false,
        };
        assert_eq!(
            require_capability(&caps, "session_keys").unwrap_err(),
            AccountError::CapabilityNotSupported
        );
    }

    #[test]
    fn test_require_capability_batch_missing() {
        let caps = AccountCapabilities {
            can_batch: false,
            has_session_keys: true,
            has_social_recovery: false,
            has_passkey_auth: false,
        };
        assert_eq!(
            require_capability(&caps, "batch").unwrap_err(),
            AccountError::CapabilityNotSupported
        );
    }

    #[test]
    fn test_require_capability_unknown_always_ok() {
        let caps = AccountCapabilities {
            can_batch: false,
            has_session_keys: false,
            has_social_recovery: false,
            has_passkey_auth: false,
        };
        assert!(require_capability(&caps, "unknown").is_ok());
    }
}
