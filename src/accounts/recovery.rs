use soroban_sdk::{contracttype, Address, Env, Vec};

use super::error::AccountError;
use super::recovery_storage::RecoveryStorage;

/// A guardian that can participate in account recovery.
#[contracttype]
#[derive(Clone, Debug)]
pub struct Guardian {
    /// The guardian's Stellar address.
    pub address: Address,
    /// Ledger timestamp when the guardian was added.
    pub added_at: u64,
}

/// A pending account recovery request.
#[contracttype]
#[derive(Clone, Debug)]
pub struct RecoveryRequest {
    /// The proposed new owner address.
    pub new_owner: Address,
    /// Addresses of guardians that have approved so far. Only approvers that
    /// are still guardians when recovery executes count toward the threshold.
    pub approvals: Vec<Address>,
    /// Ledger timestamp when recovery was initiated.
    pub initiated_at: u64,
    /// Earliest ledger timestamp when recovery can be executed.
    pub timelock_until: u64,
    /// Whether this request has been cancelled.
    pub cancelled: bool,
}

/// Configuration for the recovery mechanism.
#[contracttype]
#[derive(Clone, Debug)]
pub struct RecoveryConfig {
    /// Number of guardians required to approve a recovery.
    pub threshold: u32,
    /// Ledger duration to wait after threshold is met before execution.
    pub timelock_period: u64,
    /// Maximum number of guardians allowed.
    pub max_guardians: u32,
}

/// Trait for account types that support social recovery.
///
/// The account identity is immutable. The current owner can change after
/// recovery, so owner-only integrations must authenticate the current owner
/// returned by [`RecoverableAccount::owner`], not the immutable account
/// identity.
pub trait RecoveryProvider {
    /// Add a guardian to the account.
    fn add_guardian(&mut self, env: &Env, guardian: Address) -> Result<(), AccountError>;

    /// Remove a guardian from the account.
    fn remove_guardian(&mut self, env: &Env, guardian: &Address) -> Result<(), AccountError>;

    /// Initiate account recovery to a new owner.
    fn initiate_recovery(
        &mut self,
        env: &Env,
        new_owner: Address,
    ) -> Result<RecoveryRequest, AccountError>;

    /// Approve an active recovery request as a guardian.
    fn approve_recovery(&mut self, env: &Env, guardian: &Address) -> Result<(), AccountError>;

    /// Cancel the active recovery request.
    fn cancel_recovery(&mut self, env: &Env) -> Result<(), AccountError>;

    /// Execute recovery after timelock has passed and threshold is met.
    /// Returns the new owner address.
    fn execute_recovery(&mut self, env: &Env) -> Result<Address, AccountError>;

    /// Returns the number of guardians.
    fn guardian_count(&self, env: &Env) -> usize;

    /// Returns the recovery configuration.
    fn recovery_config(&self, env: &Env) -> RecoveryConfig;
}

/// Persistent implementation of `RecoveryProvider`.
///
/// Guardians, config, and recovery state are stored in Soroban persistent
/// storage via [`RecoveryStorage`], surviving across contract invocations.
///
/// `address` is the immutable account identity. Recovery rotates the persisted
/// current owner, which [`RecoverableAccount::owner`] reads, while all recovery
/// state remains keyed by `address`. Integrators must authenticate the current
/// owner for owner-only actions such as adding or removing guardians and
/// cancelling recovery. This type does not call `require_auth`.
pub struct RecoverableAccount {
    address: Address,
}

impl RecoverableAccount {
    /// Create a new recoverable account and persist the initial config.
    pub fn new(address: Address, config: RecoveryConfig, env: &Env) -> Result<Self, AccountError> {
        if config.threshold == 0 || config.threshold > config.max_guardians {
            return Err(AccountError::InvalidRecoveryConfig);
        }

        RecoveryStorage::store_config(env, &address, &config);
        RecoveryStorage::store_guardians(env, &address, &Vec::new(env));
        RecoveryStorage::store_owner(env, &address, &address);
        Ok(Self { address })
    }

    /// Load an existing recoverable account (config must already be stored).
    pub fn load(address: Address) -> Self {
        Self { address }
    }

    /// Returns the immutable account identity.
    pub fn address(&self) -> &Address {
        &self.address
    }

    /// Returns the current persisted owner.
    ///
    /// Accounts created before the `rcv_owner` key existed fall back to the
    /// immutable account identity for backward compatibility.
    pub fn owner(&self, env: &Env) -> Address {
        RecoveryStorage::load_owner(env, &self.address).unwrap_or_else(|| self.address.clone())
    }

    /// Returns the active recovery request, if any.
    pub fn active_request(&self, env: &Env) -> Option<RecoveryRequest> {
        RecoveryStorage::load_request(env, &self.address)
    }
}

impl RecoveryProvider for RecoverableAccount {
    fn add_guardian(&mut self, env: &Env, guardian: Address) -> Result<(), AccountError> {
        let config =
            RecoveryStorage::load_config(env, &self.address).ok_or(AccountError::StorageError)?;
        let guardians = RecoveryStorage::load_guardians(env, &self.address);

        // Check max guardians
        if guardians.len() >= config.max_guardians {
            return Err(AccountError::MaxGuardiansReached);
        }

        // Check for duplicates
        for i in 0..guardians.len() {
            if let Some(g) = guardians.get(i) {
                if g.address == guardian {
                    return Err(AccountError::GuardianAlreadyExists);
                }
            }
        }

        let mut new_guardians = guardians;
        new_guardians.push_back(Guardian {
            address: guardian,
            added_at: env.ledger().timestamp(),
        });
        RecoveryStorage::store_guardians(env, &self.address, &new_guardians);
        Ok(())
    }

    fn remove_guardian(&mut self, env: &Env, guardian: &Address) -> Result<(), AccountError> {
        let guardians = RecoveryStorage::load_guardians(env, &self.address);
        let mut new_guardians: Vec<Guardian> = Vec::new(env);
        let mut found = false;

        for i in 0..guardians.len() {
            if let Some(g) = guardians.get(i) {
                if &g.address == guardian {
                    found = true;
                } else {
                    new_guardians.push_back(g);
                }
            }
        }

        if !found {
            return Err(AccountError::InvalidScope);
        }

        let config =
            RecoveryStorage::load_config(env, &self.address).ok_or(AccountError::StorageError)?;
        if new_guardians.len() < config.threshold {
            return Err(AccountError::GuardianThresholdWouldBeViolated);
        }

        RecoveryStorage::store_guardians(env, &self.address, &new_guardians);
        Ok(())
    }

    fn initiate_recovery(
        &mut self,
        env: &Env,
        new_owner: Address,
    ) -> Result<RecoveryRequest, AccountError> {
        if new_owner == self.owner(env) {
            return Err(AccountError::InvalidScope);
        }

        if RecoveryStorage::load_request(env, &self.address).is_some() {
            return Err(AccountError::RecoveryAlreadyActive);
        }

        let config =
            RecoveryStorage::load_config(env, &self.address).ok_or(AccountError::StorageError)?;

        let now = env.ledger().timestamp();
        let request = RecoveryRequest {
            new_owner,
            approvals: Vec::new(env),
            initiated_at: now,
            timelock_until: now + config.timelock_period,
            cancelled: false,
        };
        RecoveryStorage::store_request(env, &self.address, &request);
        super::events::emit_recovery_initiated(
            env,
            &self.address,
            &request.new_owner,
            request.timelock_until,
        );
        Ok(request)
    }

    fn approve_recovery(&mut self, env: &Env, guardian: &Address) -> Result<(), AccountError> {
        let mut request = RecoveryStorage::load_request(env, &self.address)
            .ok_or(AccountError::RecoveryNotInitiated)?;

        if request.cancelled {
            return Err(AccountError::RecoveryNotInitiated);
        }

        // Verify guardian is valid
        let guardians = RecoveryStorage::load_guardians(env, &self.address);
        let mut is_guardian = false;
        for i in 0..guardians.len() {
            if let Some(g) = guardians.get(i) {
                if &g.address == guardian {
                    is_guardian = true;
                    break;
                }
            }
        }
        if !is_guardian {
            return Err(AccountError::Unauthorized);
        }

        // Check not already approved
        for i in 0..request.approvals.len() {
            if let Some(addr) = request.approvals.get(i) {
                if &addr == guardian {
                    return Ok(()); // already approved, idempotent
                }
            }
        }

        request.approvals.push_back(guardian.clone());
        RecoveryStorage::store_request(env, &self.address, &request);
        super::events::emit_recovery_approved(env, &self.address, guardian);
        Ok(())
    }

    fn cancel_recovery(&mut self, env: &Env) -> Result<(), AccountError> {
        let request = RecoveryStorage::load_request(env, &self.address)
            .ok_or(AccountError::RecoveryNotInitiated)?;

        if request.cancelled {
            return Err(AccountError::RecoveryNotInitiated);
        }

        RecoveryStorage::remove_request(env, &self.address);
        super::events::emit_recovery_cancelled(env, &self.address);
        Ok(())
    }

    fn execute_recovery(&mut self, env: &Env) -> Result<Address, AccountError> {
        let request = RecoveryStorage::load_request(env, &self.address)
            .ok_or(AccountError::RecoveryNotInitiated)?;

        if request.cancelled {
            return Err(AccountError::RecoveryNotInitiated);
        }

        // Check threshold
        let config =
            RecoveryStorage::load_config(env, &self.address).ok_or(AccountError::StorageError)?;
        let guardians = RecoveryStorage::load_guardians(env, &self.address);
        if count_current_guardian_approvals(&request.approvals, &guardians) < config.threshold {
            return Err(AccountError::ThresholdNotMet);
        }

        // Check timelock
        let now = env.ledger().timestamp();
        if now < request.timelock_until {
            return Err(AccountError::TimelockNotExpired);
        }

        let new_owner = request.new_owner.clone();
        RecoveryStorage::remove_request(env, &self.address);
        RecoveryStorage::store_owner(env, &self.address, &new_owner);
        super::events::emit_recovery_executed(env, &self.address, &new_owner);
        Ok(new_owner)
    }

    fn guardian_count(&self, env: &Env) -> usize {
        RecoveryStorage::load_guardians(env, &self.address).len() as usize
    }

    fn recovery_config(&self, env: &Env) -> RecoveryConfig {
        RecoveryStorage::load_config(env, &self.address).unwrap_or(RecoveryConfig {
            threshold: 0,
            timelock_period: 0,
            max_guardians: 0,
        })
    }
}

/// Counts the approvals whose approver is still a guardian.
///
/// `remove_guardian` leaves the active request untouched, so an approval from
/// a guardian removed afterwards (for example, a compromised one) must stop
/// counting toward the threshold. `approve_recovery` never records the same
/// approver twice, so each approver is counted at most once.
fn count_current_guardian_approvals(approvals: &Vec<Address>, guardians: &Vec<Guardian>) -> u32 {
    let mut count = 0;
    for i in 0..approvals.len() {
        if let Some(approver) = approvals.get(i) {
            for j in 0..guardians.len() {
                if let Some(g) = guardians.get(j) {
                    if g.address == approver {
                        count += 1;
                        break;
                    }
                }
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::{contract, contractimpl, testutils::Address as _, Env, Symbol};

    #[contract]
    pub struct TestContract;

    #[contractimpl]
    impl TestContract {}

    fn default_config() -> RecoveryConfig {
        RecoveryConfig {
            threshold: 2,
            timelock_period: 100,
            max_guardians: 5,
        }
    }

    #[test]
    fn test_add_guardian() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let guardian = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::new(addr, default_config(), &env).unwrap();
            account.add_guardian(&env, guardian).unwrap();
            assert_eq!(account.guardian_count(&env), 1);
        });
    }

    #[test]
    fn test_add_duplicate_guardian() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let guardian = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::new(addr, default_config(), &env).unwrap();
            account.add_guardian(&env, guardian.clone()).unwrap();
            let result = account.add_guardian(&env, guardian);
            assert_eq!(result, Err(AccountError::GuardianAlreadyExists));
        });
    }

    #[test]
    fn test_max_guardians() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let config = RecoveryConfig {
            threshold: 1,
            timelock_period: 0,
            max_guardians: 2,
        };

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::new(addr, config, &env).unwrap();
            account.add_guardian(&env, Address::generate(&env)).unwrap();
            account.add_guardian(&env, Address::generate(&env)).unwrap();
            let result = account.add_guardian(&env, Address::generate(&env));
            assert_eq!(result, Err(AccountError::MaxGuardiansReached));
        });
    }

    #[test]
    fn test_remove_guardian() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let guardian = Address::generate(&env);
        let remaining_guardian = Address::generate(&env);
        let config = RecoveryConfig {
            threshold: 1,
            timelock_period: 100,
            max_guardians: 5,
        };

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::new(addr, config, &env).unwrap();
            account.add_guardian(&env, guardian.clone()).unwrap();
            account.add_guardian(&env, remaining_guardian).unwrap();
            account.remove_guardian(&env, &guardian).unwrap();
            assert_eq!(account.guardian_count(&env), 1);
        });
    }

    #[test]
    fn test_initiate_recovery() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let new_owner = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::new(addr, default_config(), &env).unwrap();
            let request = account.initiate_recovery(&env, new_owner).unwrap();
            assert!(!request.cancelled);
            assert_eq!(request.approvals.len(), 0);
        });
    }

    #[test]
    fn test_initial_owner_is_creation_address() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let account = RecoverableAccount::new(addr.clone(), default_config(), &env).unwrap();
            assert_eq!(account.owner(&env), addr);
        });
    }

    #[test]
    fn test_owner_falls_back_to_account_identity() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let account = RecoverableAccount::load(addr.clone());
            assert_eq!(account.owner(&env), addr);
        });
    }

    #[test]
    fn test_recovery_preserves_identity_and_supports_second_rotation() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let account_id = Address::generate(&env);
        let first_owner = Address::generate(&env);
        let second_owner = Address::generate(&env);
        let guardian = Address::generate(&env);
        let config = RecoveryConfig {
            threshold: 1,
            timelock_period: 0,
            max_guardians: 3,
        };

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::new(account_id.clone(), config, &env).unwrap();
            account.add_guardian(&env, guardian.clone()).unwrap();
            account
                .initiate_recovery(&env, first_owner.clone())
                .unwrap();
            account.approve_recovery(&env, &guardian).unwrap();
            assert_eq!(account.execute_recovery(&env).unwrap(), first_owner);

            let mut account = RecoverableAccount::load(account_id.clone());
            assert_eq!(account.address(), &account_id);
            assert_eq!(account.owner(&env), first_owner);
            assert_eq!(account.guardian_count(&env), 1);
            assert_eq!(account.recovery_config(&env).threshold, 1);
            assert!(matches!(
                account.initiate_recovery(&env, first_owner),
                Err(AccountError::InvalidScope)
            ));

            account
                .initiate_recovery(&env, second_owner.clone())
                .unwrap();
            account.approve_recovery(&env, &guardian).unwrap();
            assert_eq!(account.execute_recovery(&env).unwrap(), second_owner);

            let account = RecoverableAccount::load(account_id);
            assert_eq!(account.owner(&env), second_owner);
            assert_eq!(account.guardian_count(&env), 1);
            assert_eq!(account.recovery_config(&env).threshold, 1);
        });
    }

    #[test]
    fn test_initiate_recovery_rejects_current_owner() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account =
                RecoverableAccount::new(addr.clone(), default_config(), &env).unwrap();
            let result = account.initiate_recovery(&env, addr);
            assert!(matches!(result, Err(AccountError::InvalidScope)));
        });
    }

    #[test]
    fn test_double_initiate_fails() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::new(addr, default_config(), &env).unwrap();
            account
                .initiate_recovery(&env, Address::generate(&env))
                .unwrap();
            let result = account.initiate_recovery(&env, Address::generate(&env));
            assert!(matches!(result, Err(AccountError::RecoveryAlreadyActive)));
        });
    }

    #[test]
    fn test_approve_recovery() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let guardian1 = Address::generate(&env);
        let guardian2 = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::new(addr, default_config(), &env).unwrap();
            account.add_guardian(&env, guardian1.clone()).unwrap();
            account.add_guardian(&env, guardian2.clone()).unwrap();
            account
                .initiate_recovery(&env, Address::generate(&env))
                .unwrap();

            account.approve_recovery(&env, &guardian1).unwrap();
            account.approve_recovery(&env, &guardian2).unwrap();

            let request = account.active_request(&env).unwrap();
            assert_eq!(request.approvals.len(), 2);
        });
    }

    #[test]
    fn test_approve_non_guardian_fails() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let non_guardian = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::new(addr, default_config(), &env).unwrap();
            account
                .initiate_recovery(&env, Address::generate(&env))
                .unwrap();

            let result = account.approve_recovery(&env, &non_guardian);
            assert_eq!(result, Err(AccountError::Unauthorized));
        });
    }

    #[test]
    fn test_cancel_recovery() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::new(addr, default_config(), &env).unwrap();
            account
                .initiate_recovery(&env, Address::generate(&env))
                .unwrap();
            account.cancel_recovery(&env).unwrap();
            assert!(account.active_request(&env).is_none());
        });
    }

    #[test]
    fn test_execute_recovery_threshold_not_met() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let guardian1 = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::new(addr, default_config(), &env).unwrap();
            account.add_guardian(&env, guardian1.clone()).unwrap();
            account
                .initiate_recovery(&env, Address::generate(&env))
                .unwrap();
            account.approve_recovery(&env, &guardian1).unwrap();

            // Only 1 approval, threshold is 2
            let result = account.execute_recovery(&env);
            assert_eq!(result, Err(AccountError::ThresholdNotMet));
        });
    }

    #[test]
    fn test_execute_recovery_timelock() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let guardian1 = Address::generate(&env);
        let guardian2 = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::new(addr, default_config(), &env).unwrap();
            account.add_guardian(&env, guardian1.clone()).unwrap();
            account.add_guardian(&env, guardian2.clone()).unwrap();
            account
                .initiate_recovery(&env, Address::generate(&env))
                .unwrap();
            account.approve_recovery(&env, &guardian1).unwrap();
            account.approve_recovery(&env, &guardian2).unwrap();

            // Timelock not expired (timestamp 0, timelock_until = 100)
            let result = account.execute_recovery(&env);
            assert_eq!(result, Err(AccountError::TimelockNotExpired));
        });
    }

    #[test]
    fn test_recovery_config() {
        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let config = default_config();

        env.as_contract(&contract_id, || {
            let account = RecoverableAccount::new(addr, config, &env).unwrap();
            assert_eq!(account.recovery_config(&env).threshold, 2);
            assert_eq!(account.recovery_config(&env).timelock_period, 100);
            assert_eq!(account.recovery_config(&env).max_guardians, 5);
        });
    }

    // ── Lifecycle events (#586) ────────────────────────────────────────────

    #[test]
    fn test_initiate_recovery_emits_initiated_event() {
        use crate::accounts::events::AccountRecoveryInitiatedEvent;
        use soroban_sdk::{testutils::Events as _, Event as _};

        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let new_owner = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account =
                RecoverableAccount::new(addr.clone(), default_config(), &env).unwrap();
            account.initiate_recovery(&env, new_owner.clone()).unwrap();
        });

        let expected = [AccountRecoveryInitiatedEvent {
            kind: Symbol::new(&env, "recovery_initiated"),
            account: addr.clone(),
            new_owner,
            timelock_until: 100,
        }
        .to_xdr(&env, &contract_id)];
        assert_eq!(env.events().all(), expected);
    }

    #[test]
    fn test_failed_initiate_recovery_emits_nothing() {
        use soroban_sdk::testutils::Events as _;

        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account =
                RecoverableAccount::new(addr.clone(), default_config(), &env).unwrap();
            assert!(matches!(
                account.initiate_recovery(&env, addr.clone()),
                Err(AccountError::InvalidScope)
            ));
        });

        assert!(env.events().all().events().is_empty());
    }

    #[test]
    fn test_approve_recovery_emits_approved_event() {
        use crate::accounts::events::AccountRecoveryApprovedEvent;
        use soroban_sdk::{testutils::Events as _, Event as _};

        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let guardian = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account =
                RecoverableAccount::new(addr.clone(), default_config(), &env).unwrap();
            account.add_guardian(&env, guardian.clone()).unwrap();
            account
                .initiate_recovery(&env, Address::generate(&env))
                .unwrap();
        });

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::load(addr.clone());
            account.approve_recovery(&env, &guardian).unwrap();
        });

        let expected = [AccountRecoveryApprovedEvent {
            kind: Symbol::new(&env, "recovery_approved"),
            account: addr.clone(),
            guardian,
        }
        .to_xdr(&env, &contract_id)];
        assert_eq!(env.events().all(), expected);
    }

    #[test]
    fn test_idempotent_reapproval_emits_nothing() {
        use soroban_sdk::testutils::Events as _;

        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let guardian = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account =
                RecoverableAccount::new(addr.clone(), default_config(), &env).unwrap();
            account.add_guardian(&env, guardian.clone()).unwrap();
            account
                .initiate_recovery(&env, Address::generate(&env))
                .unwrap();
            account.approve_recovery(&env, &guardian).unwrap();
        });

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::load(addr.clone());
            account.approve_recovery(&env, &guardian).unwrap();
        });

        assert!(env.events().all().events().is_empty());
    }

    #[test]
    fn test_cancel_recovery_emits_cancelled_event() {
        use crate::accounts::events::AccountRecoveryCancelledEvent;
        use soroban_sdk::{testutils::Events as _, Event as _};

        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account =
                RecoverableAccount::new(addr.clone(), default_config(), &env).unwrap();
            account
                .initiate_recovery(&env, Address::generate(&env))
                .unwrap();
        });

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::load(addr.clone());
            account.cancel_recovery(&env).unwrap();
        });

        let expected = [AccountRecoveryCancelledEvent {
            kind: Symbol::new(&env, "recovery_cancelled"),
            account: addr.clone(),
        }
        .to_xdr(&env, &contract_id)];
        assert_eq!(env.events().all(), expected);
    }

    #[test]
    fn test_execute_recovery_emits_executed_event() {
        use crate::accounts::events::AccountRecoveryExecutedEvent;
        use soroban_sdk::{testutils::Events as _, Event as _};

        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let guardian = Address::generate(&env);
        let new_owner = Address::generate(&env);
        let config = RecoveryConfig {
            threshold: 1,
            timelock_period: 0,
            max_guardians: 3,
        };

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::new(addr.clone(), config, &env).unwrap();
            account.add_guardian(&env, guardian.clone()).unwrap();
            account.initiate_recovery(&env, new_owner.clone()).unwrap();
            account.approve_recovery(&env, &guardian).unwrap();
        });

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::load(addr.clone());
            assert_eq!(account.execute_recovery(&env).unwrap(), new_owner);
        });

        let expected = [AccountRecoveryExecutedEvent {
            kind: Symbol::new(&env, "recovery_executed"),
            account: addr.clone(),
            new_owner,
        }
        .to_xdr(&env, &contract_id)];
        assert_eq!(env.events().all(), expected);
    }

    #[test]
    fn test_failed_execute_recovery_emits_nothing() {
        use soroban_sdk::testutils::Events as _;

        let env = Env::default();
        let contract_id = env.register(TestContract, ());
        let addr = Address::generate(&env);
        let guardian = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let mut account =
                RecoverableAccount::new(addr.clone(), default_config(), &env).unwrap();
            account.add_guardian(&env, guardian.clone()).unwrap();
            account
                .initiate_recovery(&env, Address::generate(&env))
                .unwrap();
            account.approve_recovery(&env, &guardian).unwrap();
        });

        env.as_contract(&contract_id, || {
            let mut account = RecoverableAccount::load(addr.clone());
            // Threshold is 2 but only 1 approval exists.
            assert_eq!(
                account.execute_recovery(&env),
                Err(AccountError::ThresholdNotMet)
            );
        });

        assert!(env.events().all().events().is_empty());
    }
}
