//! Persistent storage lifetime management for account entries.
//!
//! Soroban caps an entry's lifetime at the network maximum entry TTL, which is
//! 6,312,000 ledgers on Stellar mainnet (about one year at five second ledger
//! close times). Extending an entry is permissionless: any account may pay to
//! keep a persistent entry live. It does not grant authorization and does not
//! change any application-level expiry.
//!
//! The threshold below refreshes an entry only after most of its lifetime has
//! elapsed, so ordinary accesses do not perform a TTL write on every call.

use soroban_sdk::{Env, IntoVal, Val};

/// Ledgers per day at Soroban's five second ledger close time.
const LEDGERS_PER_DAY: u32 = 17_280;

/// Refresh an account entry once fewer than 30 days remain.
///
/// Keeping the threshold well below `ACCOUNT_TTL_EXTEND_TO` avoids a host
/// write on each access while still leaving room for a full extension window.
pub(crate) const ACCOUNT_TTL_THRESHOLD: u32 = 30 * LEDGERS_PER_DAY;

/// Extend an account entry to 120 days of remaining lifetime.
///
/// This stays below the mainnet maximum entry TTL of 6,312,000 ledgers.
pub(crate) const ACCOUNT_TTL_EXTEND_TO: u32 = 120 * LEDGERS_PER_DAY;

/// Refresh the persistent entry at `key` when its remaining TTL is at or below
/// `ACCOUNT_TTL_THRESHOLD`.
///
/// The caller must confirm that the entry exists first: extending an absent
/// key is a host error. `extend_to` is clamped to the network maximum so the
/// helper also works on networks with a lower limit.
pub(crate) fn extend_account_ttl<K>(env: &Env, key: &K)
where
    K: IntoVal<Env, Val>,
{
    let extend_to = ACCOUNT_TTL_EXTEND_TO.min(env.storage().max_ttl());
    let threshold = ACCOUNT_TTL_THRESHOLD.min(extend_to);
    env.storage()
        .persistent()
        .extend_ttl(key, threshold, extend_to);
}
