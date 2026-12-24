# Account Kernel

## Purpose

The goal is to make authorization explicit, modular, and replay-safe while keeping the `accounts` namespace outside Cougr's frozen `1.0` stable contract.

## Core Model

The account subsystem is now organized around:

- `AccountKernel`
  - the orchestrator that runs signer verification, policy checks, and replay protection
- signer interfaces
  - `AccountSigner`
  - base implementations: direct owner auth, session auth, secp256r1 passkey auth
- policy interfaces
  - generic `Policy<C>`
  - base implementations for intent expiry, session enforcement, active device checks, and guardian checks
- signed intent schema
  - `SignedIntent`, `SignerRef`, `IntentProof`
- structured auth results
  - `AuthResult`, `AuthMethod`

## Signed Intent Schema

`SignedIntent` binds:

- target account
- signer reference
- action payload
- nonce
- expiry
- deterministic `action_hash`
- proof material

`action_hash` is SHA-256 over the following byte sequences concatenated in order.

| Field | Encoding |
| --- | --- |
| Domain tag | The 15 ASCII bytes `cougr.intent.v2`, with no terminator. |
| Network ID | `env.ledger().network_id()` as 32 raw bytes (SHA-256 of the network passphrase). |
| Account | `SignedIntent.account` as `SCVal` XDR (`SCV_ADDRESS`). |
| Contract | `env.current_contract_address()` as `SCVal` XDR (`SCV_ADDRESS`). |
| `nonce` | 8-byte unsigned integer, big-endian. |
| `expires_at` | 8-byte unsigned Unix timestamp in seconds, big-endian. |
| `signer.kind` | 4-byte unsigned integer, big-endian (`0` direct, `1` session, `2` passkey). |
| `signer.session_key_id` | 32 raw bytes. Direct and passkey constructors supply 32 zero bytes. |
| `signer.label` | `SCVal` XDR (`SCV_SYMBOL`). Direct and session constructors supply the empty symbol. |
| `action.system_name` | `SCVal` XDR (`SCV_SYMBOL`). |
| `action.data` | Raw bytes through the end of the input, with no length prefix or padding. |

Use binary XDR, including the `SCVal` discriminant for each address and symbol.
Symbol XDR includes a 4-byte big-endian length, the symbol's ASCII bytes, and
zero padding to a 4-byte boundary. The proof is outside the hash input.
The Beta Rust `SignedIntent` constructors and `recompute_hash` use the active
contract context to resolve the contract address and the ledger network ID.

### Network binding and the `cougr.intent.v2` domain tag

The hash binds the Stellar network ID, so an intent signed on one network cannot
be replayed on another network that derives the same contract address from the
same deployer and salt. Identical intent fields produce different `action_hash`
values on Testnet, Futurenet and Mainnet.

The domain tag changed from `cougr.intent.v1` to `cougr.intent.v2` in a breaking
change. Signatures produced for `v1` intents no longer verify: recompute and
re-sign outstanding intents. The new tag also means no `v1` preimage can be
crafted to collide with a `v2` preimage.

`hash_intent_for_network` hashes an intent against an explicit network ID for
off-chain harnesses and cross-network tests. The kernel recomputes the hash with
`env.ledger().network_id()` and returns `AccountError::InvalidActionHash` (54)
when the stored `action_hash` does not match.

## Replay Protection

Cougr uses two replay domains:

- per-account nonce tracking for direct owner auth and passkey auth
- per-session nonce tracking for session intents

The replay implementation lives in:

- [src/accounts/replay.rs](../src/accounts/replay.rs)
- [src/accounts/storage.rs](../src/accounts/storage.rs)

## Storage lifetime

Replay nonces (`acct_nonce`) and per-account session lists (`sess_keys`) are
persistent contract entries. Cougr extends their TTL on every successful read
or write so an active account does not lose replay or session state to entry
archival.

The policy lives in [src/accounts/ttl.rs](../src/accounts/ttl.rs):

- `ACCOUNT_TTL_THRESHOLD` is 30 days, or 518,400 ledgers at five second ledger
  close times.
- `ACCOUNT_TTL_EXTEND_TO` is 120 days, or 2,073,600 ledgers. It stays below the
  Stellar mainnet maximum entry TTL of 6,312,000 ledgers.

An access extends the entry only when its remaining TTL is at or below the
threshold, so ordinary reads and writes do not perform a TTL write on every
call. The helper clamps the extension to the network maximum on chains with a
lower limit.

The read path extends an existing entry and leaves an absent key alone. The
nonce default path, where `next_account_nonce` returns `0` because no entry
exists, performs no extension. Removing an account's last session removes the
session-list key and does not extend it afterward.

TTL is not an authorization or session-expiry mechanism. TTL extension is
permissionless: anyone may pay to keep an entry live, which changes who pays
the extension cost, not who is authorized to act. Session expiry remains
governed by `SessionScope.expires_at`, and replay protection remains governed
by the stored nonce.

## Session Model

Session state now includes:

- unique `key_id`
- the delegate address approved by the account owner
- scoped allowed actions
- operation budget
- expiration timestamp
- `next_nonce`

Session enforcement requires all of:

- the stored delegate authorizes the exact session intent
- session exists
- action is in scope
- session is not expired
- operation budget remains
- intent nonce matches `next_nonce`

On success the session consumes one operation and advances `next_nonce`.
The delegate uses Soroban `require_auth_for_args` over the account, session key
id, nonce, and `action_hash`; a relayer may submit the transaction, but only
the approved delegate can authorize it. A session must be created with a
delegate address through `SessionBuilder::delegate` or the explicit delegate
argument to `SessionManager::approve`.

## Signers

Current base signer implementations:

- direct owner signer
  - uses `require_auth`
- session signer
  - loads the stored session and requires the delegate's authorization over
    the account, key id, nonce, and action hash before policy checks or
    consumption
- secp256r1 passkey signer
  - verifies signatures against registered passkeys

### Passkey proof formats

`IntentProof` carries `kind`, `signature: BytesN<64>`, `authenticator_data: Bytes`,
and `client_data_json: Bytes`. The signature is always raw P-256 `r || s`:
bytes `0..32` are big-endian `r`, bytes `32..64` are big-endian `s`, and Soroban
requires the low-S form. Non-WebAuthn proofs leave both byte fields empty.

`IntentProofKind::Secp256r1` retains the legacy raw intent-hash proof. Its
message is the 32-byte `action_hash`. `verify_secp256r1` hashes that message once
with SHA-256 and verifies the signature over the digest.

`IntentProofKind::WebAuthn` carries the fields a browser or phone authenticator
returns. Verification runs these checks in order:

1. `authenticator_data.len() <= 1024` and `client_data_json.len() <= 2048`;
   otherwise `AccountError::WebAuthnInputTooLarge` (49).
2. `authenticator_data.len() >= 37`; otherwise
   `AccountError::InvalidWebAuthnData` (50). The layout is
   `rpIdHash (32) | flags (1) | signCount (4, big-endian) | ...`.
3. Bit 0 of byte 32 (the flags byte) is the user-presence flag and must be 1;
   otherwise `AccountError::UserPresenceRequired` (53).
4. `client_data_json` must be valid UTF-8 and a JSON object. A small parser reads
   only the top-level string members `type` and `challenge`; nested values are
   skipped. A missing, non-string, escaped, or duplicate `type`/`challenge`
   returns `AccountError::InvalidWebAuthnData` (50).
5. `type` must equal `webauthn.get`; otherwise
   `AccountError::WebAuthnTypeMismatch` (52).
6. `challenge` must equal the unpadded base64url encoding of the 32-byte
   `action_hash` (43 characters, alphabet `A-Z a-z 0-9 - _`); otherwise
   `AccountError::WebAuthnChallengeMismatch` (51).
7. The signed message is the exact byte concatenation
   `authenticator_data || SHA-256(client_data_json)` (at least 69 bytes).
   `verify_secp256r1` hashes that message once with SHA-256 and verifies the
   P-256 signature over the digest. A failed signature returns
   `AccountError::InvalidSignature` (22) in test builds; on chain the host traps
   and the transaction fails.

Origin allowlists, `rpIdHash` comparison, and registration attestation
verification are not part of this on-chain check. The client-side mapper in
`packages/sdk-passkey` builds the same message and raw signature, and
tests/passkey_vectors.rs verifies a committed real assertion end to end through
`AccountKernel::authorize`.

## Policies

The policy layer is intentionally reusable across account features.

Current base policies:

- `IntentExpiryPolicy`
- `SessionPolicy`
- `ActiveDevicePolicy`
- `GuardianPolicy`

This is how device and recovery support now live under the same policy model instead of ad hoc checks.

## Recovery Approvals

A guardian's approval counts toward the recovery threshold only while that address is still a guardian. `RecoverableAccount::execute_recovery` checks every recorded approval against the guardian list at execution time, so removing a guardian during the timelock, for example a compromised one, also withdraws their approval.

The approval itself stays on the `RecoveryRequest`. If the same address is added back as a guardian before execution, its earlier approval counts again.

## Auth Results

`AuthResult` returns structured information instead of only `Result<(), AccountError>`.

Current fields:

- method used
- nonce consumed
- session key id, when applicable
- remaining operations, when applicable

## Account Lifecycle Events

Every account lifecycle action publishes exactly one Soroban contract event
under the `("COUGR", "acct", <kind>)` topic family, so wallets, frontends and
indexers can observe account state changes without polling storage. The event
structs live in `cougr_core::accounts::events` and use `#[contractevent]`,
matching `src/ecs_events.rs`.

| Kind (third topic) | Emitted by | Data payload |
| --- | --- | --- |
| `session_created` | `ContractAccount::create_session` | `account`, `key_id`, `expires_at` |
| `session_revoked` | `ContractAccount::revoke_session` | `account`, `key_id` |
| `session_renewed` | `SessionStorage::renew_session` | `account`, `key_id`, `expires_at` |
| `session_cleanup` | `SessionStorage::cleanup_expired` | `account`, `removed` |
| `passkey_registered` | `Secp256r1Storage::store` (new label) | `account`, `label` |
| `passkey_replaced` | `Secp256r1Storage::store` (existing label) | `account`, `label` |
| `passkey_removed` | `Secp256r1Storage::remove` | `account`, `label` |
| `device_registered` | `DeviceManager::register_device` | `account`, `key_id`, `device_name` |
| `device_revoked` | `DeviceManager::revoke_device` | `account`, `key_id` |
| `device_cleanup` | `DeviceManager::cleanup_inactive` | `account`, `revoked` |
| `recovery_initiated` | `RecoverableAccount::initiate_recovery` | `account`, `new_owner`, `timelock_until` |
| `recovery_approved` | `RecoverableAccount::approve_recovery` | `account`, `guardian` |
| `recovery_cancelled` | `RecoverableAccount::cancel_recovery` | `account` |
| `recovery_executed` | `RecoverableAccount::execute_recovery` | `account`, `new_owner` |

Rules the emitters follow:

- Exactly one event per lifecycle action, published only after the action
  succeeds. An operation that fails publishes nothing.
- `SessionStorage::store` is an upsert, so it publishes nothing; session
  creation is published by `ContractAccount::create_session`, which runs after
  the collision check. Overwriting a passkey label publishes
  `passkey_replaced`, not `passkey_registered`.
- Batch cleanups (`cleanup_expired`, `cleanup_inactive`) publish one summary
  event carrying the removed count, and only when at least one entry was
  removed.
- Routine usage writes publish nothing: `consume_authorized_session`,
  `increment_usage`, `update_last_used`, and the idempotent
  `approve_recovery` re-approval path that records nothing.
- Payloads are small and fixed-shape per kind, and carry only values an
  observer could already read from contract storage. They never include
  secrets, signatures, or session scope details such as allowed actions or
  operation budgets.
- Events are notifications, not authorization. Indexers must read contract
  storage to confirm account state; an event alone is not proof of state.

Consumers subscribe with the `COUGR` + `acct` topic prefix, or filter on the
third topic for one kind. The TypeScript decoder in
`packages/sdk-events/src/events.ts` returns `null` for unknown `COUGR`
families, so it continues to ignore `acct` events until a dedicated decoder is
built against this schema. The kinds and payload field names above are stable:
only additive kinds are allowed after review.

## Integration Note

The account kernel is now consumed through the curated `accounts` / `auth`
surface directly.

The previous `GameWorld` wrapper was removed so `1.0.0` does not freeze an
extra orchestration layer. Authorization should be composed explicitly at the
application layer around `GameApp`, `SimpleWorld`, and the account primitives.
