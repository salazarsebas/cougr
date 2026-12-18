//! Rules for {{crate_name}}.
//!
//! Every rule is a pure function over component values and a ledger sequence.
//! `lib.rs` owns storage and authorisation; this module owns the decisions, so
//! a rule change never risks touching persistence and each rule - including the
//! dispute-window boundary - can be tested without a contract environment.
//!
//! The functions return the first rule an action breaks. The order they check
//! in is part of the contract (a client sees only the first code), and the
//! README documents it.

use crate::components::{MatchProgress, DISPUTE_WINDOW_LEDGERS, STATUS_FINALISED, STATUS_RUNNING};

/// Why an action was rejected. `lib.rs` turns each into the short code a
/// client reads from `ActionResult.message`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    /// `start_match` while a match is still running or disputed (`active`).
    Active,
    /// The match is not running: never started, finalised, or disputed
    /// (`notrun`).
    NotRunning,
    /// The caller is not allowed to take this action on this match
    /// (`notplay`).
    NotPlayer,
    /// The tick is not greater than the last committed tick (`oldtick`).
    OldTick,
    /// The tick a dispute names is not the committed tick (`badtick`).
    BadTick,
    /// The dispute window has closed (`toolate`).
    TooLate,
    /// The claimed hash equals the committed hash (`nohash`).
    SameHash,
    /// The dispute window is still open, so the match cannot be finalised
    /// (`window`).
    WindowOpen,
}

/// The last ledger at which the current checkpoint can still be disputed.
pub fn window_closes_at(progress: &MatchProgress) -> u32 {
    progress
        .commit_ledger
        .saturating_add(DISPUTE_WINDOW_LEDGERS)
}

/// Whether a dispute is still accepted at ledger `now`. Inclusive: the last
/// ledger of the window is still open.
pub fn window_is_open(progress: &MatchProgress, now: u32) -> bool {
    now <= window_closes_at(progress)
}

/// `start_match` may open a match unless one is running or disputed. A
/// finalised match frees the slot.
pub fn validate_start(existing: Option<&MatchProgress>) -> Result<(), Rejection> {
    match existing {
        Some(progress) if progress.status != STATUS_FINALISED => Err(Rejection::Active),
        _ => Ok(()),
    }
}

/// Check order: caller, match status, tick.
pub fn validate_commit(
    progress: &MatchProgress,
    caller_is_player: bool,
    tick: u32,
) -> Result<(), Rejection> {
    if !caller_is_player {
        return Err(Rejection::NotPlayer);
    }
    if progress.status != STATUS_RUNNING {
        return Err(Rejection::NotRunning);
    }
    if tick <= progress.last_tick {
        return Err(Rejection::OldTick);
    }
    Ok(())
}

/// Check order: caller, match status, tick, window, hash.
///
/// A dispute names the committed tick and a hash that differs from the
/// committed one. Before the first commit there is no committed tick (`0` is
/// the "nothing yet" value), so nothing can be disputed.
pub fn validate_dispute(
    progress: &MatchProgress,
    challenger_is_player: bool,
    tick: u32,
    claimed_hash: u64,
    now: u32,
) -> Result<(), Rejection> {
    if challenger_is_player {
        return Err(Rejection::NotPlayer);
    }
    if progress.status != STATUS_RUNNING {
        return Err(Rejection::NotRunning);
    }
    if progress.last_tick == 0 || tick != progress.last_tick {
        return Err(Rejection::BadTick);
    }
    if !window_is_open(progress, now) {
        return Err(Rejection::TooLate);
    }
    if claimed_hash == progress.last_hash {
        return Err(Rejection::SameHash);
    }
    Ok(())
}

/// Check order: caller, match status, window. A disputed match is not running,
/// so it can never be finalised.
pub fn validate_finalize(
    progress: &MatchProgress,
    caller_is_player: bool,
    now: u32,
) -> Result<(), Rejection> {
    if !caller_is_player {
        return Err(Rejection::NotPlayer);
    }
    if progress.status != STATUS_RUNNING {
        return Err(Rejection::NotRunning);
    }
    if window_is_open(progress, now) {
        return Err(Rejection::WindowOpen);
    }
    Ok(())
}
