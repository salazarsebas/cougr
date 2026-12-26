//! ECS components for {{crate_name}}.
//!
//! `MatchRecord` holds an `Address` and is declared with
//! `impl_rich_component!`, which gives it an XDR codec that survives round
//! trips through Soroban instance storage.

use cougr_core::impl_rich_component;
use soroban_sdk::{contracttype, Address};

/// The single entity all match state hangs off.
///
/// One match per contract instance; a fixed entity ID is simpler than a
/// dynamic population.
pub const MATCH_ENTITY: u32 = 1;

/// How many ledgers a checkpoint stays open for dispute after it is committed.
///
/// ~1 000 ledgers ≈ 83 minutes at the Stellar average of ~5 s/ledger, measured
/// in ledger sequence numbers from the commit. Adjust for your game's pace
/// before deploying.
pub const DISPUTE_WINDOW_LEDGERS: u32 = 1_000;

// ─── Match status ─────────────────────────────────────────────────────────────

/// A match is accepting checkpoints and disputes.
pub const STATUS_RUNNING: u32 = 0;
/// The dispute window closed and the player finalised the match.
pub const STATUS_FINALISED: u32 = 1;
/// A challenger disputed the last checkpoint inside the window.
pub const STATUS_DISPUTED: u32 = 2;

// ─── Components ───────────────────────────────────────────────────────────────

/// Everything the contract knows about the single match.
#[contracttype]
#[derive(Clone, Debug)]
pub struct MatchRecord {
    /// The only address allowed to commit checkpoints and finalise.
    pub player: Address,
    /// Whether any checkpoint has been committed yet. Before the first commit
    /// `last_tick` is a placeholder, not a committed tick.
    pub has_checkpoint: bool,
    /// Tick index of the last committed checkpoint.
    pub last_tick: u32,
    /// Opaque u64 hash of the off-chain state at `last_tick`, committed by the
    /// player. The contract only compares it against a challenger's claim; the
    /// hash scheme is the client's choice.
    pub last_hash: u64,
    /// Score committed at `last_tick`.
    pub last_score: u32,
    /// Ledger sequence number at which the last checkpoint was committed. The
    /// dispute window is measured from here.
    pub committed_at_ledger: u32,
    /// One of `STATUS_RUNNING`, `STATUS_FINALISED`, `STATUS_DISPUTED`.
    pub status: u32,
}

impl_rich_component!(MatchRecord, "mrec");
