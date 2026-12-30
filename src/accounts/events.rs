//! Lifecycle events for the account kernel.
//!
//! Every account lifecycle action publishes exactly one Soroban contract
//! event under the `("COUGR", "acct", <kind>)` topic family, so wallets,
//! frontends and indexers can observe sessions, passkeys, devices and
//! recovery without polling storage. Routine usage that mutates bookkeeping
//! only, such as consuming an authorized session, incrementing a usage
//! counter or refreshing `last_used`, publishes nothing.
//!
//! # Schema
//!
//! | Kind (third topic) | Emitted by | Data payload |
//! | --- | --- | --- |
//! | `session_created` | `ContractAccount::create_session` | `account`, `key_id`, `expires_at` |
//! | `session_revoked` | `ContractAccount::revoke_session` | `account`, `key_id` |
//! | `session_renewed` | `SessionStorage::renew_session` | `account`, `key_id`, `expires_at` |
//! | `session_cleanup` | `SessionStorage::cleanup_expired` | `account`, `removed` |
//! | `passkey_registered` | `Secp256r1Storage::store` (new label) | `account`, `label` |
//! | `passkey_replaced` | `Secp256r1Storage::store` (existing label) | `account`, `label` |
//! | `passkey_removed` | `Secp256r1Storage::remove` | `account`, `label` |
//! | `device_registered` | `DeviceManager::register_device` | `account`, `key_id`, `device_name` |
//! | `device_revoked` | `DeviceManager::revoke_device` | `account`, `key_id` |
//! | `device_cleanup` | `DeviceManager::cleanup_inactive` | `account`, `revoked` |
//! | `recovery_initiated` | `RecoverableAccount::initiate_recovery` | `account`, `new_owner`, `timelock_until` |
//! | `recovery_approved` | `RecoverableAccount::approve_recovery` | `account`, `guardian` |
//! | `recovery_cancelled` | `RecoverableAccount::cancel_recovery` | `account` |
//! | `recovery_executed` | `RecoverableAccount::execute_recovery` | `account`, `new_owner` |
//!
//! # Guarantees and limits
//!
//! - Exactly one event per lifecycle action, emitted only after the action
//!   succeeds. A failing operation publishes nothing.
//! - Batch cleanups publish one summary event carrying a count, and only when
//!   at least one entry was removed.
//! - Payloads are small and fixed-shape per kind, and carry only values an
//!   observer could already read from contract storage. They never include
//!   secrets, signatures, or session scope details.
//! - Events are notifications, not authorization. Indexers must not treat
//!   them as proof of account state; read storage to confirm.
//! - The `sdk-events` TypeScript decoder treats unknown `COUGR` families,
//!   including `acct`, as `null`, so adding this family does not break
//!   existing consumers. A dedicated decoder will be built against this
//!   schema separately.
//!
//! The schema is stable once reviewed: kinds and payload field names must not
//! change, only additive kinds are allowed.

use soroban_sdk::{contractevent, Address, BytesN, Env, Symbol};

/// A session key was created for an account.
///
/// Topics: `("COUGR", "acct", "session_created")`.
#[contractevent(topics = ["COUGR", "acct"])]
pub struct AccountSessionCreatedEvent {
    #[topic]
    pub kind: Symbol,
    /// The account the session key belongs to.
    pub account: Address,
    /// The created session key id.
    pub key_id: BytesN<32>,
    /// The session expiry timestamp.
    pub expires_at: u64,
}

/// A session key was revoked.
///
/// Topics: `("COUGR", "acct", "session_revoked")`.
#[contractevent(topics = ["COUGR", "acct"])]
pub struct AccountSessionRevokedEvent {
    #[topic]
    pub kind: Symbol,
    /// The account the session key belonged to.
    pub account: Address,
    /// The revoked session key id.
    pub key_id: BytesN<32>,
}

/// A session key's expiry was extended.
///
/// Topics: `("COUGR", "acct", "session_renewed")`.
#[contractevent(topics = ["COUGR", "acct"])]
pub struct AccountSessionRenewedEvent {
    #[topic]
    pub kind: Symbol,
    /// The account the session key belongs to.
    pub account: Address,
    /// The renewed session key id.
    pub key_id: BytesN<32>,
    /// The new expiry timestamp.
    pub expires_at: u64,
}

/// Expired session keys were removed for an account.
///
/// Topics: `("COUGR", "acct", "session_cleanup")`. Published once per cleanup,
/// only when at least one key was removed.
#[contractevent(topics = ["COUGR", "acct"])]
pub struct AccountSessionCleanupEvent {
    #[topic]
    pub kind: Symbol,
    /// The account whose expired keys were removed.
    pub account: Address,
    /// Number of expired session keys removed.
    pub removed: u32,
}

/// A passkey was registered under a new label.
///
/// Topics: `("COUGR", "acct", "passkey_registered")`.
#[contractevent(topics = ["COUGR", "acct"])]
pub struct AccountPasskeyRegisteredEvent {
    #[topic]
    pub kind: Symbol,
    /// The account the passkey belongs to.
    pub account: Address,
    /// The label the passkey was registered under.
    pub label: Symbol,
}

/// A passkey replaced an existing label's key.
///
/// Topics: `("COUGR", "acct", "passkey_replaced")`.
#[contractevent(topics = ["COUGR", "acct"])]
pub struct AccountPasskeyReplacedEvent {
    #[topic]
    pub kind: Symbol,
    /// The account the passkey belongs to.
    pub account: Address,
    /// The label whose key was replaced.
    pub label: Symbol,
}

/// A passkey was removed by label.
///
/// Topics: `("COUGR", "acct", "passkey_removed")`.
#[contractevent(topics = ["COUGR", "acct"])]
pub struct AccountPasskeyRemovedEvent {
    #[topic]
    pub kind: Symbol,
    /// The account the passkey belonged to.
    pub account: Address,
    /// The removed label.
    pub label: Symbol,
}

/// A device key was registered.
///
/// Topics: `("COUGR", "acct", "device_registered")`.
#[contractevent(topics = ["COUGR", "acct"])]
pub struct AccountDeviceRegisteredEvent {
    #[topic]
    pub kind: Symbol,
    /// The account the device belongs to.
    pub account: Address,
    /// The registered device key id.
    pub key_id: BytesN<32>,
    /// The registered device name.
    pub device_name: Symbol,
}

/// A device key was revoked.
///
/// Topics: `("COUGR", "acct", "device_revoked")`.
#[contractevent(topics = ["COUGR", "acct"])]
pub struct AccountDeviceRevokedEvent {
    #[topic]
    pub kind: Symbol,
    /// The account the device belonged to.
    pub account: Address,
    /// The revoked device key id.
    pub key_id: BytesN<32>,
}

/// Inactive devices were auto-revoked.
///
/// Topics: `("COUGR", "acct", "device_cleanup")`. Published once per cleanup,
/// only when at least one device was revoked.
#[contractevent(topics = ["COUGR", "acct"])]
pub struct AccountDeviceCleanupEvent {
    #[topic]
    pub kind: Symbol,
    /// The account whose devices were revoked.
    pub account: Address,
    /// Number of devices revoked.
    pub revoked: u32,
}

/// Account recovery was initiated toward a new owner.
///
/// Topics: `("COUGR", "acct", "recovery_initiated")`.
#[contractevent(topics = ["COUGR", "acct"])]
pub struct AccountRecoveryInitiatedEvent {
    #[topic]
    pub kind: Symbol,
    /// The account being recovered.
    pub account: Address,
    /// The proposed new owner.
    pub new_owner: Address,
    /// Earliest timestamp recovery may execute.
    pub timelock_until: u64,
}

/// A guardian approved the active recovery request.
///
/// Topics: `("COUGR", "acct", "recovery_approved")`. Not published for an
/// idempotent re-approval that records nothing.
#[contractevent(topics = ["COUGR", "acct"])]
pub struct AccountRecoveryApprovedEvent {
    #[topic]
    pub kind: Symbol,
    /// The account being recovered.
    pub account: Address,
    /// The guardian that approved.
    pub guardian: Address,
}

/// The active recovery request was cancelled.
///
/// Topics: `("COUGR", "acct", "recovery_cancelled")`.
#[contractevent(topics = ["COUGR", "acct"])]
pub struct AccountRecoveryCancelledEvent {
    #[topic]
    pub kind: Symbol,
    /// The account whose recovery was cancelled.
    pub account: Address,
}

/// Recovery executed and the owner rotated.
///
/// Topics: `("COUGR", "acct", "recovery_executed")`.
#[contractevent(topics = ["COUGR", "acct"])]
pub struct AccountRecoveryExecutedEvent {
    #[topic]
    pub kind: Symbol,
    /// The account whose owner rotated.
    pub account: Address,
    /// The new owner.
    pub new_owner: Address,
}

/// Publish [`AccountSessionCreatedEvent`].
pub fn emit_session_created(env: &Env, account: &Address, key_id: &BytesN<32>, expires_at: u64) {
    AccountSessionCreatedEvent {
        kind: Symbol::new(env, "session_created"),
        account: account.clone(),
        key_id: key_id.clone(),
        expires_at,
    }
    .publish(env);
}

/// Publish [`AccountSessionRevokedEvent`].
pub fn emit_session_revoked(env: &Env, account: &Address, key_id: &BytesN<32>) {
    AccountSessionRevokedEvent {
        kind: Symbol::new(env, "session_revoked"),
        account: account.clone(),
        key_id: key_id.clone(),
    }
    .publish(env);
}

/// Publish [`AccountSessionRenewedEvent`].
pub fn emit_session_renewed(env: &Env, account: &Address, key_id: &BytesN<32>, expires_at: u64) {
    AccountSessionRenewedEvent {
        kind: Symbol::new(env, "session_renewed"),
        account: account.clone(),
        key_id: key_id.clone(),
        expires_at,
    }
    .publish(env);
}

/// Publish [`AccountSessionCleanupEvent`].
pub fn emit_session_cleanup(env: &Env, account: &Address, removed: u32) {
    AccountSessionCleanupEvent {
        kind: Symbol::new(env, "session_cleanup"),
        account: account.clone(),
        removed,
    }
    .publish(env);
}

/// Publish [`AccountPasskeyRegisteredEvent`].
pub fn emit_passkey_registered(env: &Env, account: &Address, label: &Symbol) {
    AccountPasskeyRegisteredEvent {
        kind: Symbol::new(env, "passkey_registered"),
        account: account.clone(),
        label: label.clone(),
    }
    .publish(env);
}

/// Publish [`AccountPasskeyReplacedEvent`].
pub fn emit_passkey_replaced(env: &Env, account: &Address, label: &Symbol) {
    AccountPasskeyReplacedEvent {
        kind: Symbol::new(env, "passkey_replaced"),
        account: account.clone(),
        label: label.clone(),
    }
    .publish(env);
}

/// Publish [`AccountPasskeyRemovedEvent`].
pub fn emit_passkey_removed(env: &Env, account: &Address, label: &Symbol) {
    AccountPasskeyRemovedEvent {
        kind: Symbol::new(env, "passkey_removed"),
        account: account.clone(),
        label: label.clone(),
    }
    .publish(env);
}

/// Publish [`AccountDeviceRegisteredEvent`].
pub fn emit_device_registered(
    env: &Env,
    account: &Address,
    key_id: &BytesN<32>,
    device_name: &Symbol,
) {
    AccountDeviceRegisteredEvent {
        kind: Symbol::new(env, "device_registered"),
        account: account.clone(),
        key_id: key_id.clone(),
        device_name: device_name.clone(),
    }
    .publish(env);
}

/// Publish [`AccountDeviceRevokedEvent`].
pub fn emit_device_revoked(env: &Env, account: &Address, key_id: &BytesN<32>) {
    AccountDeviceRevokedEvent {
        kind: Symbol::new(env, "device_revoked"),
        account: account.clone(),
        key_id: key_id.clone(),
    }
    .publish(env);
}

/// Publish [`AccountDeviceCleanupEvent`].
pub fn emit_device_cleanup(env: &Env, account: &Address, revoked: u32) {
    AccountDeviceCleanupEvent {
        kind: Symbol::new(env, "device_cleanup"),
        account: account.clone(),
        revoked,
    }
    .publish(env);
}

/// Publish [`AccountRecoveryInitiatedEvent`].
pub fn emit_recovery_initiated(
    env: &Env,
    account: &Address,
    new_owner: &Address,
    timelock_until: u64,
) {
    AccountRecoveryInitiatedEvent {
        kind: Symbol::new(env, "recovery_initiated"),
        account: account.clone(),
        new_owner: new_owner.clone(),
        timelock_until,
    }
    .publish(env);
}

/// Publish [`AccountRecoveryApprovedEvent`].
pub fn emit_recovery_approved(env: &Env, account: &Address, guardian: &Address) {
    AccountRecoveryApprovedEvent {
        kind: Symbol::new(env, "recovery_approved"),
        account: account.clone(),
        guardian: guardian.clone(),
    }
    .publish(env);
}

/// Publish [`AccountRecoveryCancelledEvent`].
pub fn emit_recovery_cancelled(env: &Env, account: &Address) {
    AccountRecoveryCancelledEvent {
        kind: Symbol::new(env, "recovery_cancelled"),
        account: account.clone(),
    }
    .publish(env);
}

/// Publish [`AccountRecoveryExecutedEvent`].
pub fn emit_recovery_executed(env: &Env, account: &Address, new_owner: &Address) {
    AccountRecoveryExecutedEvent {
        kind: Symbol::new(env, "recovery_executed"),
        account: account.clone(),
        new_owner: new_owner.clone(),
    }
    .publish(env);
}
