//! Integration tests for {{crate_name}}.
//!
//! These run through `cougr_core::test::GameHarness`, the sandbox the canonical
//! examples use: it registers the contract in a fresh `Env` and mints player
//! addresses. Every call goes through the generated contract client with the
//! same argument types the web and Godot clients send (`Address`, `u32`, `u64`,
//! `u32`), so a signature drift in the contract fails a test here.

use crate::components::{
    MatchProgress, DISPUTE_WINDOW_LEDGERS, STATUS_DISPUTED, STATUS_FINALISED, STATUS_RUNNING,
};
use crate::systems::{
    validate_commit, validate_dispute, validate_finalize, validate_start, window_closes_at,
    window_is_open, Rejection,
};
use crate::{{ContractName}};
use crate::{{ContractName}}Client;
use cougr_core::test::{GameHarness, PlayerSlot};
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{symbol_short, Address, Env};

const TICK: u32 = 1024;
const STATE_HASH: u64 = 0x0123_4567_89ab_cdef;
const SCORE: u32 = 4200;
/// Above `2^53`, so a client that parses it as a float loses bits.
const CLAIMED_HASH: u64 = 0xfedc_ba98_7654_3210;
/// The ledger the tests start on, so ledger arithmetic never starts at zero.
const START_LEDGER: u32 = 100;

fn client(harness: &GameHarness) -> {{ContractName}}Client<'_> {
    {{ContractName}}Client::new(harness.env(), harness.contract_id())
}

fn set_ledger(harness: &GameHarness, sequence: u32) {
    harness
        .env()
        .ledger()
        .with_mut(|info| info.sequence_number = sequence);
}

fn ledger(harness: &GameHarness) -> u32 {
    harness.env().ledger().sequence()
}

/// A harness with a player (slot 0) and a challenger (slot 1), every auth
/// mocked, and no match started.
fn idle() -> (GameHarness, Address, Address) {
    let env = Env::default();
    let mut harness = GameHarness::new(env, {{ContractName}});
    harness.mock_players(2);
    harness.mock_all_auths();
    set_ledger(&harness, START_LEDGER);

    let player = harness.player(PlayerSlot(0)).clone();
    let challenger = harness.player(PlayerSlot(1)).clone();
    (harness, player, challenger)
}

/// A running match with nothing committed yet.
fn opened() -> (GameHarness, Address, Address) {
    let (harness, player, challenger) = idle();
    assert!(client(&harness).start_match(&player).success);
    (harness, player, challenger)
}

/// A running match with one checkpoint committed at `START_LEDGER`.
fn committed() -> (GameHarness, Address, Address) {
    let (harness, player, challenger) = opened();
    let result = client(&harness).commit_checkpoint(&player, &TICK, &STATE_HASH, &SCORE);
    assert!(result.success);
    (harness, player, challenger)
}

/// `require_auth` was called for `who` in the last invocation.
fn assert_authorised_by(harness: &GameHarness, who: &Address) {
    assert!(
        harness
            .env()
            .auths()
            .iter()
            .any(|(address, _)| address == who),
        "the last call did not require auth from the expected address"
    );
}

// ─── start_match ─────────────────────────────────────────────────────────────

#[test]
fn start_match_opens_a_running_match_with_nothing_committed() {
    let (harness, player, _) = idle();
    let client = client(&harness);

    let result = client.start_match(&player);
    assert!(result.success);
    assert_eq!(result.message, symbol_short!("ok"));
    assert_authorised_by(&harness, &player);

    let state = client.get_state();
    assert_eq!(state, result.match_state);
    assert_eq!(state.player, player);
    assert_eq!(state.last_tick, 0);
    assert_eq!(state.last_hash, 0);
    assert_eq!(state.last_score, 0);
    assert_eq!(state.status, STATUS_RUNNING);
}

#[test]
fn start_match_cannot_overwrite_a_running_match() {
    let (harness, player, challenger) = committed();
    let client = client(&harness);

    // Neither the owner nor a stranger can reopen the slot.
    for caller in [&player, &challenger] {
        let result = client.start_match(caller);
        assert!(!result.success);
        assert_eq!(result.message, symbol_short!("active"));
        assert_eq!(result.match_state.player, player);
        assert_eq!(result.match_state.last_tick, TICK);
    }

    let state = client.get_state();
    assert_eq!(state.player, player);
    assert_eq!(state.last_tick, TICK);
    assert_eq!(state.last_hash, STATE_HASH);
    assert_eq!(state.status, STATUS_RUNNING);
}

#[test]
fn start_match_cannot_overwrite_a_disputed_match() {
    let (harness, player, challenger) = committed();
    let client = client(&harness);
    assert!(
        client
            .dispute_checkpoint(&challenger, &TICK, &CLAIMED_HASH)
            .success
    );

    // Even long after the window, a dispute keeps the slot held.
    set_ledger(&harness, ledger(&harness) + 10 * DISPUTE_WINDOW_LEDGERS);
    let result = client.start_match(&challenger);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("active"));

    let state = client.get_state();
    assert_eq!(state.player, player);
    assert_eq!(state.status, STATUS_DISPUTED);
}

#[test]
fn start_match_reopens_the_slot_after_finalisation() {
    let (harness, player, challenger) = committed();
    let client = client(&harness);

    set_ledger(&harness, ledger(&harness) + DISPUTE_WINDOW_LEDGERS + 1);
    assert!(client.finalize_match(&player).success);
    assert_eq!(client.get_state().status, STATUS_FINALISED);

    let result = client.start_match(&challenger);
    assert!(result.success);

    let state = client.get_state();
    assert_eq!(state.player, challenger);
    assert_eq!(state.last_tick, 0);
    assert_eq!(state.last_hash, 0);
    assert_eq!(state.last_score, 0);
    assert_eq!(state.status, STATUS_RUNNING);
}

#[test]
fn start_match_requires_the_players_auth() {
    // No `mock_all_auths`: the call must fail rather than open a match for an
    // address that did not sign.
    let env = Env::default();
    let mut harness = GameHarness::new(env, {{ContractName}});
    harness.mock_players(1);
    let player = harness.player(PlayerSlot(0)).clone();

    assert!(client(&harness).try_start_match(&player).is_err());
}

// ─── commit_checkpoint ───────────────────────────────────────────────────────

#[test]
fn commit_records_the_checkpoint() {
    let (harness, player, _) = opened();
    let client = client(&harness);

    let result = client.commit_checkpoint(&player, &TICK, &STATE_HASH, &SCORE);
    assert!(result.success);
    assert_eq!(result.message, symbol_short!("ok"));
    assert_authorised_by(&harness, &player);

    let state = client.get_state();
    assert_eq!(state, result.match_state);
    assert_eq!(state.last_tick, TICK);
    assert_eq!(state.last_hash, STATE_HASH);
    assert_eq!(state.last_score, SCORE);
    assert_eq!(state.status, STATUS_RUNNING);
}

#[test]
fn commit_keeps_the_full_u64_hash() {
    let (harness, player, _) = opened();
    let client = client(&harness);

    client.commit_checkpoint(&player, &TICK, &CLAIMED_HASH, &SCORE);
    assert_eq!(client.get_state().last_hash, CLAIMED_HASH);

    client.commit_checkpoint(&player, &(TICK + 1), &u64::MAX, &SCORE);
    assert_eq!(client.get_state().last_hash, u64::MAX);
}

#[test]
fn ticks_must_strictly_increase() {
    let (harness, player, _) = committed();
    let client = client(&harness);

    // The same tick and an earlier tick are both rejected, and neither changes
    // the committed checkpoint.
    for tick in [TICK, TICK - 1, 0] {
        let result = client.commit_checkpoint(&player, &tick, &CLAIMED_HASH, &(SCORE + 1));
        assert!(!result.success, "tick {tick} was accepted");
        assert_eq!(result.message, symbol_short!("oldtick"));
        assert_eq!(result.match_state.last_hash, STATE_HASH);
    }

    let accepted = client.commit_checkpoint(&player, &(TICK + 1), &CLAIMED_HASH, &(SCORE + 1));
    assert!(accepted.success);
    assert_eq!(client.get_state().last_tick, TICK + 1);
}

#[test]
fn the_first_commit_must_be_after_tick_zero() {
    let (harness, player, _) = opened();
    let result = client(&harness).commit_checkpoint(&player, &0, &STATE_HASH, &SCORE);

    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("oldtick"));
}

#[test]
fn only_the_match_player_can_commit() {
    let (harness, player, challenger) = opened();
    let client = client(&harness);

    let result = client.commit_checkpoint(&challenger, &TICK, &STATE_HASH, &SCORE);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("notplay"));
    // The rejection still carries the real match, not the caller.
    assert_eq!(result.match_state.player, player);
    assert_eq!(client.get_state().last_tick, 0);

    let stranger = Address::generate(harness.env());
    let result = client.commit_checkpoint(&stranger, &TICK, &STATE_HASH, &SCORE);
    assert_eq!(result.message, symbol_short!("notplay"));
}

#[test]
fn commit_requires_the_players_auth() {
    let (harness, player, _) = opened();
    client(&harness).commit_checkpoint(&player, &TICK, &STATE_HASH, &SCORE);

    assert_authorised_by(&harness, &player);
}

#[test]
fn commit_is_rejected_once_the_match_is_not_running() {
    let (harness, player, challenger) = committed();
    let client = client(&harness);
    client.dispute_checkpoint(&challenger, &TICK, &CLAIMED_HASH);

    let result = client.commit_checkpoint(&player, &(TICK + 1), &STATE_HASH, &SCORE);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("notrun"));
    assert_eq!(result.match_state.last_tick, TICK);
}

#[test]
fn each_commit_restarts_the_dispute_window() {
    let (harness, player, challenger) = committed();
    let client = client(&harness);

    // Commit again near the end of the first window.
    let first_commit = ledger(&harness);
    set_ledger(&harness, first_commit + DISPUTE_WINDOW_LEDGERS);
    client.commit_checkpoint(&player, &(TICK + 1), &STATE_HASH, &SCORE);

    // One ledger past the first window the match is still not finalisable.
    set_ledger(&harness, first_commit + DISPUTE_WINDOW_LEDGERS + 1);
    let early = client.finalize_match(&player);
    assert!(!early.success);
    assert_eq!(early.message, symbol_short!("window"));

    // ...and the latest checkpoint is still disputable.
    let disputed = client.dispute_checkpoint(&challenger, &(TICK + 1), &CLAIMED_HASH);
    assert!(disputed.success);
}

// ─── dispute_checkpoint ──────────────────────────────────────────────────────

#[test]
fn a_dispute_freezes_the_match_and_keeps_the_checkpoint() {
    let (harness, _, challenger) = committed();
    let client = client(&harness);

    let result = client.dispute_checkpoint(&challenger, &TICK, &CLAIMED_HASH);
    assert!(result.success);
    assert_eq!(result.message, symbol_short!("ok"));
    assert_authorised_by(&harness, &challenger);
    assert_eq!(result.match_state.status, STATUS_DISPUTED);

    let state = client.get_state();
    assert_eq!(state.status, STATUS_DISPUTED);
    assert_eq!(state.last_tick, TICK);
    assert_eq!(state.last_hash, STATE_HASH);
    assert_eq!(state.last_score, SCORE);
}

#[test]
fn the_match_player_cannot_dispute_their_own_checkpoint() {
    let (harness, player, _) = committed();
    let client = client(&harness);

    let result = client.dispute_checkpoint(&player, &TICK, &CLAIMED_HASH);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("notplay"));
    assert_eq!(client.get_state().status, STATUS_RUNNING);
}

#[test]
fn a_dispute_must_name_the_committed_tick() {
    let (harness, _, challenger) = committed();
    let client = client(&harness);

    for tick in [TICK - 1, TICK + 1, 0] {
        let result = client.dispute_checkpoint(&challenger, &tick, &CLAIMED_HASH);
        assert!(!result.success, "tick {tick} was accepted");
        assert_eq!(result.message, symbol_short!("badtick"));
    }
    assert_eq!(client.get_state().status, STATUS_RUNNING);
}

#[test]
fn a_dispute_must_claim_a_different_hash() {
    let (harness, _, challenger) = committed();
    let client = client(&harness);

    let result = client.dispute_checkpoint(&challenger, &TICK, &STATE_HASH);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("nohash"));
    assert_eq!(client.get_state().status, STATUS_RUNNING);
}

#[test]
fn nothing_can_be_disputed_before_the_first_commit() {
    let (harness, _, challenger) = opened();

    let result = client(&harness).dispute_checkpoint(&challenger, &0, &CLAIMED_HASH);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("badtick"));
}

#[test]
fn a_disputed_match_cannot_be_disputed_again() {
    let (harness, _, challenger) = committed();
    let client = client(&harness);
    client.dispute_checkpoint(&challenger, &TICK, &CLAIMED_HASH);

    let result = client.dispute_checkpoint(&challenger, &TICK, &(CLAIMED_HASH - 1));
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("notrun"));
}

#[test]
fn dispute_is_accepted_on_the_last_ledger_of_the_window() {
    let (harness, _, challenger) = committed();
    let client = client(&harness);
    let commit_ledger = ledger(&harness);

    set_ledger(&harness, commit_ledger + DISPUTE_WINDOW_LEDGERS);
    let result = client.dispute_checkpoint(&challenger, &TICK, &CLAIMED_HASH);

    assert!(
        result.success,
        "the boundary ledger must still be disputable"
    );
    assert_eq!(client.get_state().status, STATUS_DISPUTED);
}

#[test]
fn dispute_is_rejected_one_ledger_after_the_window() {
    let (harness, _, challenger) = committed();
    let client = client(&harness);
    let commit_ledger = ledger(&harness);

    set_ledger(&harness, commit_ledger + DISPUTE_WINDOW_LEDGERS + 1);
    let result = client.dispute_checkpoint(&challenger, &TICK, &CLAIMED_HASH);

    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("toolate"));
    assert_eq!(client.get_state().status, STATUS_RUNNING);
}

// ─── finalize_match ──────────────────────────────────────────────────────────

#[test]
fn finalize_is_rejected_on_the_last_ledger_of_the_window() {
    let (harness, player, _) = committed();
    let client = client(&harness);
    let commit_ledger = ledger(&harness);

    set_ledger(&harness, commit_ledger + DISPUTE_WINDOW_LEDGERS);
    let result = client.finalize_match(&player);

    assert!(!result.success, "the boundary ledger is still disputable");
    assert_eq!(result.message, symbol_short!("window"));
    assert_eq!(client.get_state().status, STATUS_RUNNING);
}

#[test]
fn finalize_succeeds_one_ledger_after_the_window() {
    let (harness, player, _) = committed();
    let client = client(&harness);
    let commit_ledger = ledger(&harness);

    set_ledger(&harness, commit_ledger + DISPUTE_WINDOW_LEDGERS + 1);
    let result = client.finalize_match(&player);

    assert!(result.success);
    assert_eq!(result.message, symbol_short!("ok"));
    assert_authorised_by(&harness, &player);
    assert_eq!(result.match_state.status, STATUS_FINALISED);

    let state = client.get_state();
    assert_eq!(state.status, STATUS_FINALISED);
    assert_eq!(state.last_tick, TICK);
    assert_eq!(state.last_score, SCORE);
}

#[test]
fn a_match_with_no_commit_finalises_after_the_window_from_its_start() {
    let (harness, player, _) = opened();
    let client = client(&harness);
    let start_ledger = ledger(&harness);

    set_ledger(&harness, start_ledger + DISPUTE_WINDOW_LEDGERS);
    assert_eq!(
        client.finalize_match(&player).message,
        symbol_short!("window")
    );

    set_ledger(&harness, start_ledger + DISPUTE_WINDOW_LEDGERS + 1);
    assert!(client.finalize_match(&player).success);
}

#[test]
fn only_the_match_player_can_finalise() {
    let (harness, player, challenger) = committed();
    let client = client(&harness);
    set_ledger(&harness, ledger(&harness) + DISPUTE_WINDOW_LEDGERS + 1);

    let stranger = Address::generate(harness.env());
    for caller in [&challenger, &stranger] {
        let result = client.finalize_match(caller);
        assert!(!result.success);
        assert_eq!(result.message, symbol_short!("notplay"));
        assert_eq!(result.match_state.player, player);
    }
    assert_eq!(client.get_state().status, STATUS_RUNNING);
}

#[test]
fn a_disputed_match_can_never_be_finalised() {
    let (harness, player, challenger) = committed();
    let client = client(&harness);
    client.dispute_checkpoint(&challenger, &TICK, &CLAIMED_HASH);

    set_ledger(&harness, ledger(&harness) + 10 * DISPUTE_WINDOW_LEDGERS);
    let result = client.finalize_match(&player);

    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("notrun"));
    assert_eq!(client.get_state().status, STATUS_DISPUTED);
}

#[test]
fn a_finalised_match_cannot_be_finalised_or_committed_again() {
    let (harness, player, _) = committed();
    let client = client(&harness);
    set_ledger(&harness, ledger(&harness) + DISPUTE_WINDOW_LEDGERS + 1);
    client.finalize_match(&player);

    assert_eq!(
        client.finalize_match(&player).message,
        symbol_short!("notrun")
    );
    assert_eq!(
        client
            .commit_checkpoint(&player, &(TICK + 1), &STATE_HASH, &SCORE)
            .message,
        symbol_short!("notrun")
    );
}

// ─── no match ────────────────────────────────────────────────────────────────

#[test]
fn get_state_fails_before_a_match_is_started() {
    let (harness, _, _) = idle();

    assert!(client(&harness).try_get_state().is_err());
}

#[test]
fn actions_before_a_match_are_rejected_as_not_running() {
    let (harness, player, challenger) = idle();
    let client = client(&harness);

    let commit = client.commit_checkpoint(&player, &TICK, &STATE_HASH, &SCORE);
    assert!(!commit.success);
    assert_eq!(commit.message, symbol_short!("notrun"));
    // With no match there is no player to report: the result is an idle
    // placeholder naming the caller.
    assert_eq!(commit.match_state.player, player);
    assert_eq!(commit.match_state.status, STATUS_FINALISED);

    let dispute = client.dispute_checkpoint(&challenger, &TICK, &CLAIMED_HASH);
    assert_eq!(dispute.message, symbol_short!("notrun"));

    let finalise = client.finalize_match(&player);
    assert_eq!(finalise.message, symbol_short!("notrun"));
}

// ─── Pure rules ──────────────────────────────────────────────────────────────

fn progress(last_tick: u32, commit_ledger: u32, status: u32) -> MatchProgress {
    MatchProgress {
        last_tick,
        last_hash: STATE_HASH,
        last_score: SCORE,
        commit_ledger,
        status,
    }
}

#[test]
fn the_window_default_is_one_thousand_ledgers() {
    assert_eq!(DISPUTE_WINDOW_LEDGERS, 1000);
}

#[test]
fn the_window_is_inclusive_of_its_last_ledger() {
    let p = progress(TICK, 50, STATUS_RUNNING);

    assert_eq!(window_closes_at(&p), 50 + DISPUTE_WINDOW_LEDGERS);
    assert!(window_is_open(&p, 50));
    assert!(window_is_open(&p, 50 + DISPUTE_WINDOW_LEDGERS));
    assert!(!window_is_open(&p, 50 + DISPUTE_WINDOW_LEDGERS + 1));
}

#[test]
fn the_window_end_saturates_instead_of_overflowing() {
    let p = progress(TICK, u32::MAX - 1, STATUS_RUNNING);

    assert_eq!(window_closes_at(&p), u32::MAX);
    assert!(window_is_open(&p, u32::MAX));
}

#[test]
fn rules_report_the_first_broken_rule() {
    let running = progress(TICK, 0, STATUS_RUNNING);
    let disputed = progress(TICK, 0, STATUS_DISPUTED);
    let after = DISPUTE_WINDOW_LEDGERS + 1;

    assert_eq!(validate_start(None), Ok(()));
    assert_eq!(validate_start(Some(&running)), Err(Rejection::Active));
    assert_eq!(validate_start(Some(&disputed)), Err(Rejection::Active));
    assert_eq!(
        validate_start(Some(&progress(TICK, 0, STATUS_FINALISED))),
        Ok(())
    );

    // The caller is checked before the status.
    assert_eq!(
        validate_commit(&disputed, false, TICK + 1),
        Err(Rejection::NotPlayer)
    );
    assert_eq!(
        validate_commit(&disputed, true, TICK + 1),
        Err(Rejection::NotRunning)
    );
    assert_eq!(
        validate_commit(&running, true, TICK),
        Err(Rejection::OldTick)
    );

    // A late dispute with the wrong tick reports the tick, not the window.
    assert_eq!(
        validate_dispute(&running, false, TICK + 1, CLAIMED_HASH, after),
        Err(Rejection::BadTick)
    );
    // A late dispute with the same hash reports the window.
    assert_eq!(
        validate_dispute(&running, false, TICK, STATE_HASH, after),
        Err(Rejection::TooLate)
    );
    assert_eq!(
        validate_dispute(&running, false, TICK, STATE_HASH, 0),
        Err(Rejection::SameHash)
    );

    assert_eq!(
        validate_finalize(&running, true, DISPUTE_WINDOW_LEDGERS),
        Err(Rejection::WindowOpen)
    );
    assert_eq!(validate_finalize(&running, true, after), Ok(()));
}
