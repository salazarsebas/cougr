//! ECS components for {{crate_name}}.
//!
//! The match is one entity with two components. `MatchPlayer` holds the only
//! `Address` the contract ever trusts to commit or finalise, so it needs the
//! XDR codec `impl_rich_component!` provides. `MatchProgress` is the last
//! committed checkpoint plus the match status; every field is a fixed-size
//! scalar, so the cheaper `impl_component!` is enough.

use cougr_core::{impl_component, impl_rich_component};
use soroban_sdk::{contracttype, Address};

/// The single entity every match's state hangs off.
///
/// This contract hosts exactly one match at a time, so a fixed entity ID is
/// simpler than a dynamic entity population.
pub const GAME_ENTITY: u32 = 1;

/// How long a committed checkpoint can be disputed, measured in ledger
/// sequence numbers from the ledger of the last commit (or of `start_match`,
/// before the first commit).
///
/// The window is *inclusive*: with a commit at ledger `L`, a dispute is
/// accepted through ledger `L + DISPUTE_WINDOW_LEDGERS`, and `finalize_match`
/// becomes available from ledger `L + DISPUTE_WINDOW_LEDGERS + 1`. The two
/// ranges never overlap and leave no gap. At roughly five seconds per ledger,
/// the default of 1000 is about 83 minutes. Tune it to how long a challenger
/// needs to replay the off-chain play and notice a bad hash.
pub const DISPUTE_WINDOW_LEDGERS: u32 = 1000;

// ─── Match status ─────────────────────────────────────────────────────────────

/// Accepting checkpoints; can still be disputed or finalised.
pub const STATUS_RUNNING: u32 = 0;
/// The window passed without a dispute and the player finalised the result.
pub const STATUS_FINALISED: u32 = 1;
/// A challenger disputed the committed checkpoint. Terminal: nothing in this
/// template resolves a dispute.
pub const STATUS_DISPUTED: u32 = 2;

// ─── Components ───────────────────────────────────────────────────────────────

/// The player who owns the match.
#[contracttype]
#[derive(Clone, Debug)]
pub struct MatchPlayer {
    pub player: Address,
}

impl_rich_component!(MatchPlayer, "mplayer");

/// The last committed checkpoint and where the match stands.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MatchProgress {
    /// Tick index of the last committed checkpoint. `0` means nothing has been
    /// committed yet, because a commit must carry a tick greater than the last.
    pub last_tick: u32,
    /// Opaque hash of the off-chain state at `last_tick`. The contract only
    /// compares it with a challenger's claimed hash.
    pub last_hash: u64,
    /// Score reported with the last checkpoint.
    pub last_score: u32,
    /// Ledger sequence at which the dispute window opened.
    pub commit_ledger: u32,
    /// One of `STATUS_RUNNING`, `STATUS_FINALISED`, `STATUS_DISPUTED`.
    pub status: u32,
}

impl_component!(MatchProgress, "progress", Table, {
    last_tick: u32,
    last_hash: u64,
    last_score: u32,
    commit_ledger: u32,
    status: u32
});

impl MatchProgress {
    /// A freshly opened match: nothing committed, window anchored at `ledger`.
    pub fn opening(ledger: u32) -> Self {
        Self {
            last_tick: 0,
            last_hash: 0,
            last_score: 0,
            commit_ledger: ledger,
            status: STATUS_RUNNING,
        }
    }
}
