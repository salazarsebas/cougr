use soroban_sdk::{contracttype, xdr::ToXdr, Address, Bytes, BytesN, Env, Symbol};

use super::types::GameAction;

/// Supported intent signer kinds for the account kernel.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum IntentSigner {
    Direct = 0,
    Session = 1,
    Passkey = 2,
}

/// Stable identifier for the signer used by an intent.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignerRef {
    pub kind: IntentSigner,
    pub session_key_id: BytesN<32>,
    pub label: Symbol,
}

/// Signature container for intent verification.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum IntentProofKind {
    None = 0,
    Secp256r1 = 1,
    WebAuthn = 2,
}

/// Signature bytes for a signed intent.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IntentProof {
    pub kind: IntentProofKind,
    pub signature: BytesN<64>,
    pub authenticator_data: Bytes,
    pub client_data_json: Bytes,
}

/// Canonical signed intent schema for account authorization.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignedIntent {
    pub account: Address,
    pub signer: SignerRef,
    pub action: GameAction,
    pub nonce: u64,
    pub expires_at: u64,
    pub action_hash: BytesN<32>,
    pub proof: IntentProof,
}

/// Result of a successful authorization.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum AuthMethod {
    Direct = 0,
    Session = 1,
    Passkey = 2,
}

/// Structured authorization result returned by the kernel.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthResult {
    pub method: AuthMethod,
    pub nonce_consumed: u64,
    pub session_key_id: BytesN<32>,
    pub remaining_operations: u32,
}

impl SignerRef {
    pub fn direct(env: &Env) -> Self {
        Self {
            kind: IntentSigner::Direct,
            session_key_id: BytesN::from_array(env, &[0u8; 32]),
            label: Symbol::new(env, ""),
        }
    }

    pub fn session(env: &Env, key_id: &BytesN<32>) -> Self {
        Self {
            kind: IntentSigner::Session,
            session_key_id: key_id.clone(),
            label: Symbol::new(env, ""),
        }
    }

    pub fn passkey(env: &Env, label: Symbol) -> Self {
        Self {
            kind: IntentSigner::Passkey,
            session_key_id: BytesN::from_array(env, &[0u8; 32]),
            label,
        }
    }
}

impl IntentProof {
    pub fn none(env: &Env) -> Self {
        Self {
            kind: IntentProofKind::None,
            signature: BytesN::from_array(env, &[0u8; 64]),
            authenticator_data: Bytes::new(env),
            client_data_json: Bytes::new(env),
        }
    }

    pub fn secp256r1(env: &Env, signature: BytesN<64>) -> Self {
        Self {
            kind: IntentProofKind::Secp256r1,
            signature,
            authenticator_data: Bytes::new(env),
            client_data_json: Bytes::new(env),
        }
    }

    pub fn webauthn(
        signature: BytesN<64>,
        authenticator_data: Bytes,
        client_data_json: Bytes,
    ) -> Self {
        Self {
            kind: IntentProofKind::WebAuthn,
            signature,
            authenticator_data,
            client_data_json,
        }
    }
}

/// Intent constructors and hash recomputation bind the current contract as the
/// target and the current ledger network ID.
impl SignedIntent {
    pub fn direct(
        env: &Env,
        account: Address,
        action: GameAction,
        nonce: u64,
        expires_at: u64,
    ) -> Self {
        let signer = SignerRef::direct(env);
        let action_hash = hash_intent(
            env,
            &account,
            &env.current_contract_address(),
            &signer,
            &action,
            nonce,
            expires_at,
        );
        Self {
            account,
            signer,
            action,
            nonce,
            expires_at,
            action_hash,
            proof: IntentProof::none(env),
        }
    }

    pub fn session(
        env: &Env,
        account: Address,
        key_id: &BytesN<32>,
        action: GameAction,
        nonce: u64,
        expires_at: u64,
    ) -> Self {
        let signer = SignerRef::session(env, key_id);
        let action_hash = hash_intent(
            env,
            &account,
            &env.current_contract_address(),
            &signer,
            &action,
            nonce,
            expires_at,
        );
        Self {
            account,
            signer,
            action,
            nonce,
            expires_at,
            action_hash,
            proof: IntentProof::none(env),
        }
    }

    pub fn passkey(
        env: &Env,
        account: Address,
        label: Symbol,
        action: GameAction,
        nonce: u64,
        expires_at: u64,
        signature: BytesN<64>,
    ) -> Self {
        let signer = SignerRef::passkey(env, label);
        let action_hash = hash_intent(
            env,
            &account,
            &env.current_contract_address(),
            &signer,
            &action,
            nonce,
            expires_at,
        );
        Self {
            account,
            signer,
            action,
            nonce,
            expires_at,
            action_hash,
            proof: IntentProof::secp256r1(env, signature),
        }
    }

    pub fn recompute_hash(&self, env: &Env) -> BytesN<32> {
        hash_intent(
            env,
            &self.account,
            &env.current_contract_address(),
            &self.signer,
            &self.action,
            self.nonce,
            self.expires_at,
        )
    }
}

/// Hash an intent for the network reported by the ledger.
///
/// This is the hashing implementation behind every [`SignedIntent`] constructor
/// and [`SignedIntent::recompute_hash`], so an intent signed for one Stellar
/// network cannot be replayed on another network that happens to derive the same
/// contract address.
///
/// See [`hash_intent_for_network`] for the exact `cougr.intent.v2` preimage.
pub fn hash_intent(
    env: &Env,
    account: &Address,
    contract: &Address,
    signer: &SignerRef,
    action: &GameAction,
    nonce: u64,
    expires_at: u64,
) -> BytesN<32> {
    hash_intent_for_network(
        env,
        &env.ledger().network_id(),
        account,
        contract,
        signer,
        action,
        nonce,
        expires_at,
    )
}

/// Hash an intent against an explicit network id.
///
/// Use this from off-chain harnesses and tests that need to construct an intent
/// for a network other than the one the current ledger reports.
///
/// # `cougr.intent.v2` preimage
///
/// The digest is SHA-256 over the following byte sequences, concatenated in
/// order with no separators, length prefixes, or padding beyond the encodings
/// listed here:
///
/// | Field | Encoding |
/// | --- | --- |
/// | Domain separator | The 15 ASCII bytes `cougr.intent.v2`. |
/// | Network id | `network_id` as 32 raw bytes (SHA-256 of the network passphrase). |
/// | Account | `account` as `SCVal` XDR (`SCV_ADDRESS`). |
/// | Contract | `contract` as `SCVal` XDR (`SCV_ADDRESS`). |
/// | `nonce` | 8-byte big-endian unsigned integer. |
/// | `expires_at` | 8-byte big-endian unsigned Unix timestamp in seconds. |
/// | `signer.kind` | 4-byte big-endian unsigned integer (`0` direct, `1` session, `2` passkey). |
/// | `signer.session_key_id` | 32 raw bytes; direct and passkey signers supply 32 zero bytes. |
/// | `signer.label` | `label` as `SCVal` XDR (`SCV_SYMBOL`). |
/// | `action.system_name` | `system_name` as `SCVal` XDR (`SCV_SYMBOL`). |
/// | `action.data` | Raw bytes through the end of the preimage, with no length prefix. |
///
/// The encoding stays unambiguous because every field before `action.data` has a
/// fixed length or a self-delimiting XDR encoding, and the network id is a fixed
/// 32-byte array directly after the fixed-length domain tag.
///
/// The domain separator changed from `cougr.intent.v1` to `cougr.intent.v2` in a
/// breaking change: `v1` signatures do not verify against `v2` intents, so
/// outstanding intents must be recomputed and re-signed. Bumping the tag also
/// means no attacker can craft `v1` preimage bytes that collide with a `v2`
/// preimage.
#[allow(clippy::too_many_arguments)]
pub fn hash_intent_for_network(
    env: &Env,
    network_id: &BytesN<32>,
    account: &Address,
    contract: &Address,
    signer: &SignerRef,
    action: &GameAction,
    nonce: u64,
    expires_at: u64,
) -> BytesN<32> {
    let mut bytes = Bytes::from_slice(env, b"cougr.intent.v2");
    bytes.append(&network_id.to_bytes());
    bytes.append(&account.to_xdr(env));
    bytes.append(&contract.to_xdr(env));
    bytes.append(&Bytes::from_slice(env, &nonce.to_be_bytes()));
    bytes.append(&Bytes::from_slice(env, &expires_at.to_be_bytes()));
    bytes.append(&Bytes::from_slice(
        env,
        &(signer.kind.clone() as u32).to_be_bytes(),
    ));
    bytes.append(&signer.session_key_id.to_bytes());
    bytes.append(&(&signer.label).to_xdr(env));
    bytes.append(&(&action.system_name).to_xdr(env));
    bytes.append(&action.data);
    env.crypto().sha256(&bytes).to_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::{
        contract, contractimpl, symbol_short,
        testutils::{Address as _, Ledger as _},
        Address, Bytes, BytesN, Env, Symbol,
    };

    #[contract]
    struct IntentTestContract;

    #[contractimpl]
    impl IntentTestContract {}

    fn network(env: &Env, seed: u8) -> BytesN<32> {
        BytesN::from_array(env, &[seed; 32])
    }

    fn action(env: &Env) -> GameAction {
        GameAction {
            system_name: symbol_short!("move"),
            data: Bytes::from_slice(env, &[0x01, 0x02]),
        }
    }

    fn set_network(env: &Env, network_id: &BytesN<32>) {
        let bytes = network_id.to_array();
        env.ledger().with_mut(|ledger| ledger.network_id = bytes);
    }

    #[test]
    fn identical_intent_fields_on_two_networks_hash_differently() {
        let env = Env::default();
        let account = Address::generate(&env);
        let contract = Address::generate(&env);
        let signer = SignerRef::session(&env, &network(&env, 7));
        let action = action(&env);

        let first = hash_intent_for_network(
            &env,
            &network(&env, 1),
            &account,
            &contract,
            &signer,
            &action,
            5,
            1_735_693_200,
        );
        let second = hash_intent_for_network(
            &env,
            &network(&env, 2),
            &account,
            &contract,
            &signer,
            &action,
            5,
            1_735_693_200,
        );

        assert_ne!(first, second);
    }

    #[test]
    fn hash_intent_binds_the_ledger_network_id() {
        let env = Env::default();
        let account = Address::generate(&env);
        let contract = Address::generate(&env);
        let signer = SignerRef::direct(&env);
        let action = action(&env);
        let first_network = network(&env, 3);
        let second_network = network(&env, 4);

        set_network(&env, &first_network);
        let first = hash_intent(&env, &account, &contract, &signer, &action, 0, 100);
        assert_eq!(
            first,
            hash_intent_for_network(
                &env,
                &first_network,
                &account,
                &contract,
                &signer,
                &action,
                0,
                100
            )
        );

        set_network(&env, &second_network);
        let second = hash_intent(&env, &account, &contract, &signer, &action, 0, 100);
        assert_eq!(
            second,
            hash_intent_for_network(
                &env,
                &second_network,
                &account,
                &contract,
                &signer,
                &action,
                0,
                100
            )
        );
        assert_ne!(first, second);
    }

    #[test]
    fn recompute_hash_matches_all_three_constructors() {
        let env = Env::default();
        let contract_id = env.register(IntentTestContract, ());
        let account = Address::generate(&env);

        env.as_contract(&contract_id, || {
            let action = action(&env);
            let key_id = network(&env, 9);

            let direct = SignedIntent::direct(&env, account.clone(), action.clone(), 0, 100);
            let session =
                SignedIntent::session(&env, account.clone(), &key_id, action.clone(), 1, 100);
            let passkey = SignedIntent::passkey(
                &env,
                account.clone(),
                Symbol::new(&env, "passkey1"),
                action,
                2,
                100,
                BytesN::from_array(&env, &[0u8; 64]),
            );

            assert_eq!(direct.recompute_hash(&env), direct.action_hash);
            assert_eq!(session.recompute_hash(&env), session.action_hash);
            assert_eq!(passkey.recompute_hash(&env), passkey.action_hash);

            assert_ne!(direct.action_hash, session.action_hash);
            assert_ne!(session.action_hash, passkey.action_hash);
        });
    }

    #[test]
    fn recompute_hash_changes_when_the_network_changes() {
        let env = Env::default();
        let contract_id = env.register(IntentTestContract, ());
        let account = Address::generate(&env);
        let first_network = network(&env, 5);
        let second_network = network(&env, 6);

        env.as_contract(&contract_id, || {
            set_network(&env, &first_network);
            let intent = SignedIntent::direct(&env, account.clone(), action(&env), 0, 100);
            assert_eq!(intent.recompute_hash(&env), intent.action_hash);

            set_network(&env, &second_network);
            assert_ne!(intent.recompute_hash(&env), intent.action_hash);
        });
    }
}
