//! Integration tests for {{crate_name}}.
//!
//! These run through `cougr_core::test::GameHarness`, the sandbox the canonical
//! examples use: it registers the contract in a fresh `Env` and hands back the
//! contract ID for the generated client.
//!
//! The mutating calls go through the generated contract client with the same
//! argument types the checkpoint web and Godot clients send
//! (`Address`, `u32`, `u64`, `u32`), so a signature drift fails a test.
//!
//! Tests cover:
//!   - `start_match` opening a match and refusing to overwrite a live one
//!   - a valid `commit_checkpoint`
//!   - a `dispute_checkpoint` that wins inside the window
//!   - rejections: `notrun`, `oldtick`, `badtick`, `toolate`, `nohash`,
//!     `window`, `notplay`
//!   - the dispute window boundary, second by second
//!   - `finalize_match` after the window and its refusals

use crate::components::{MatchRecord, DISPUTE_WINDOW_LEDGERS};
use crate::systems::{
    validate_commit, validate_dispute, validate_finalize, CommitError, DisputeError, FinalizeError,
};
use crate::{{ContractName}};
use crate::{{ContractName}}Client;
use cougr_core::test::GameHarness;
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{symbol_short, Address, Env};

// ─── Helpers ──────────────────────────────────────────────────────────────────

/// A harness with one player that has opened a match.
fn started_match() -> (GameHarness, Address) {
    let env = Env::default();
    env.mock_all_auths();
    let harness = GameHarness::new(env, {{ContractName}});
    let player = Address::generate(harness.env());
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let result = client.start_match(&player);
    assert!(result.success, "start_match rejected: {:?}", result.message);
    (harness, player)
}

/// Commit one checkpoint and return the ledger sequence it landed on.
fn commit(harness: &GameHarness, player: &Address, tick: u32, hash: u64, score: u32) -> u32 {
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let result = client.commit_checkpoint(player, &tick, &hash, &score);
    assert!(
        result.success,
        "commit {tick} rejected: {:?}",
        result.message
    );
    harness.env().ledger().sequence()
}

/// Move the test ledger to `committed_at + offset` ledgers.
fn advance_ledger(harness: &GameHarness, committed_at: u32, offset: u32) {
    harness
        .env()
        .ledger()
        .set_sequence_number(committed_at + offset);
}

// ─── start_match ─────────────────────────────────────────────────────────────

#[test]
fn start_match_opens_a_running_match() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());

    let state = client.get_state();
    assert_eq!(state.player, player);
    assert_eq!(state.last_tick, 0);
    assert_eq!(state.last_hash, 0);
    assert_eq!(state.last_score, 0);
    assert_eq!(state.status, crate::components::STATUS_RUNNING);
}

#[test]
fn start_match_cannot_overwrite_a_running_match() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let newcomer = Address::generate(harness.env());

    let result = client.start_match(&newcomer);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("open"));
    // The live match is untouched.
    assert_eq!(result.match_state.player, player);
    assert_eq!(client.get_state().player, player);
}

#[test]
fn start_match_cannot_overwrite_a_disputed_match() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    commit(&harness, &player, 10, 0xaaaa_u64, 5);

    let challenger = Address::generate(harness.env());
    assert!(
        client
            .dispute_checkpoint(&challenger, &10, &0xbbbb_u64)
            .success
    );

    let newcomer = Address::generate(harness.env());
    let result = client.start_match(&newcomer);
    assert!(!result.success);
    assert_eq!(
        result.match_state.status,
        crate::components::STATUS_DISPUTED
    );
}

#[test]
fn start_match_allowed_again_after_finalize() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let committed_at = commit(&harness, &player, 10, 0xaaaa_u64, 5);
    advance_ledger(&harness, committed_at, DISPUTE_WINDOW_LEDGERS);
    assert!(client.finalize_match(&player).success);

    let newcomer = Address::generate(harness.env());
    let result = client.start_match(&newcomer);
    assert!(
        result.success,
        "re-init after finalise rejected: {:?}",
        result.message
    );
    assert_eq!(result.match_state.player, newcomer);
    assert_eq!(result.match_state.status, crate::components::STATUS_RUNNING);
}

// ─── commit_checkpoint ───────────────────────────────────────────────────────

#[test]
fn valid_checkpoint_is_accepted() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());

    let result = client.commit_checkpoint(&player, &100, &0xdeadbeef_u64, &42);

    assert!(result.success, "commit was rejected: {:?}", result.message);
    assert_eq!(result.message, symbol_short!("ok"));
    let state = result.match_state;
    assert_eq!(state.last_tick, 100);
    assert_eq!(state.last_hash, 0xdeadbeef_u64);
    assert_eq!(state.last_score, 42);
    assert_eq!(state.status, crate::components::STATUS_RUNNING);
}

#[test]
fn first_checkpoint_may_use_tick_zero() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());

    let result = client.commit_checkpoint(&player, &0, &0x1234_u64, &1);
    assert!(
        result.success,
        "tick-0 commit rejected: {:?}",
        result.message
    );
}

#[test]
fn ticks_must_strictly_increase() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());

    commit(&harness, &player, 100, 0xaaaa_u64, 5);

    let same = client.commit_checkpoint(&player, &100, &0xbbbb_u64, &6);
    assert!(!same.success);
    assert_eq!(same.message, symbol_short!("oldtick"));

    let earlier = client.commit_checkpoint(&player, &50, &0xcccc_u64, &7);
    assert!(!earlier.success);
    assert_eq!(earlier.message, symbol_short!("oldtick"));

    assert!(
        client
            .commit_checkpoint(&player, &101, &0xdddd_u64, &8)
            .success
    );
}

#[test]
fn commit_rejects_any_caller_but_the_match_player() {
    let (harness, player) = started_match();
    let stranger = Address::generate(harness.env());
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());

    let result = client.commit_checkpoint(&stranger, &100, &0xabcd_u64, &5);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("notplay"));

    // The match player is unaffected.
    assert_eq!(client.get_state().player, player);
    assert_eq!(client.get_state().last_tick, 0);
}

#[test]
fn commit_rejected_once_disputed_or_finalised() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    commit(&harness, &player, 10, 0xaaaa_u64, 5);

    let challenger = Address::generate(harness.env());
    assert!(
        client
            .dispute_checkpoint(&challenger, &10, &0xbbbb_u64)
            .success
    );

    let result = client.commit_checkpoint(&player, &20, &0xcccc_u64, &6);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("notrun"));

    // A finalised match rejects commits too.
    let (harness2, player2) = started_match();
    let client2 = {{ContractName}}Client::new(harness2.env(), harness2.contract_id());
    let committed_at2 = commit(&harness2, &player2, 10, 0xaaaa_u64, 5);
    advance_ledger(&harness2, committed_at2, DISPUTE_WINDOW_LEDGERS);
    assert!(client2.finalize_match(&player2).success);
    let result2 = client2.commit_checkpoint(&player2, &20, &0xdddd_u64, &6);
    assert!(!result2.success);
    assert_eq!(result2.message, symbol_short!("notrun"));
}

// ─── dispute_checkpoint ──────────────────────────────────────────────────────

#[test]
fn dispute_within_window_with_different_hash_wins() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());

    commit(&harness, &player, 100, 0xaaaa_u64, 5);

    let challenger = Address::generate(harness.env());
    let result = client.dispute_checkpoint(&challenger, &100, &0xbbbb_u64);

    assert!(result.success, "dispute was rejected: {:?}", result.message);
    assert_eq!(result.message, symbol_short!("disputed"));
    assert_eq!(
        result.match_state.status,
        crate::components::STATUS_DISPUTED
    );
}

#[test]
fn dispute_rejects_the_match_player() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());

    commit(&harness, &player, 100, 0xaaaa_u64, 5);

    let result = client.dispute_checkpoint(&player, &100, &0xbbbb_u64);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("notplay"));
    assert_eq!(result.match_state.status, crate::components::STATUS_RUNNING);
}

#[test]
fn dispute_requires_the_committed_tick() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    commit(&harness, &player, 100, 0xaaaa_u64, 5);

    let challenger = Address::generate(harness.env());
    let result = client.dispute_checkpoint(&challenger, &200, &0xbbbb_u64);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("badtick"));
}

#[test]
fn dispute_requires_a_different_hash() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    commit(&harness, &player, 100, 0xaaaa_u64, 5);

    let challenger = Address::generate(harness.env());
    let result = client.dispute_checkpoint(&challenger, &100, &0xaaaa_u64);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("nohash"));
}

#[test]
fn dispute_before_any_checkpoint_is_rejected() {
    let (harness, _player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());

    let challenger = Address::generate(harness.env());
    let result = client.dispute_checkpoint(&challenger, &0, &0xbbbb_u64);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("badtick"));
}

#[test]
fn dispute_window_boundary_is_the_commit_plus_window() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let committed_at = commit(&harness, &player, 100, 0xaaaa_u64, 5);

    // Last open ledger: committed_at + DISPUTE_WINDOW_LEDGERS - 1.
    advance_ledger(&harness, committed_at, DISPUTE_WINDOW_LEDGERS - 1);
    let challenger = Address::generate(harness.env());
    let result = client.dispute_checkpoint(&challenger, &100, &0xbbbb_u64);
    assert!(
        result.success,
        "boundary dispute rejected: {:?}",
        result.message
    );
}

#[test]
fn dispute_after_window_is_rejected() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let committed_at = commit(&harness, &player, 100, 0xaaaa_u64, 5);

    // First closed ledger: committed_at + DISPUTE_WINDOW_LEDGERS.
    advance_ledger(&harness, committed_at, DISPUTE_WINDOW_LEDGERS);

    let challenger = Address::generate(harness.env());
    let result = client.dispute_checkpoint(&challenger, &100, &0xbbbb_u64);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("toolate"));
    // The late dispute did not change state.
    assert_eq!(result.match_state.status, crate::components::STATUS_RUNNING);
}

// ─── finalize_match ───────────────────────────────────────────────────────────

#[test]
fn finalize_inside_window_is_rejected() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    commit(&harness, &player, 100, 0xaaaa_u64, 99);

    let result = client.finalize_match(&player);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("window"));
    assert_eq!(result.match_state.status, crate::components::STATUS_RUNNING);
}

#[test]
fn match_finalises_on_the_first_closed_ledger() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let committed_at = commit(&harness, &player, 100, 0xaaaa_u64, 99);

    advance_ledger(&harness, committed_at, DISPUTE_WINDOW_LEDGERS);

    let result = client.finalize_match(&player);
    assert!(
        result.success,
        "finalise was rejected: {:?}",
        result.message
    );
    assert_eq!(
        result.match_state.status,
        crate::components::STATUS_FINALISED
    );
    assert_eq!(result.match_state.last_score, 99);
}

#[test]
fn finalize_rejects_any_caller_but_the_match_player() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let committed_at = commit(&harness, &player, 100, 0xaaaa_u64, 99);
    advance_ledger(&harness, committed_at, DISPUTE_WINDOW_LEDGERS);

    let stranger = Address::generate(harness.env());
    let result = client.finalize_match(&stranger);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("notplay"));
    assert_eq!(result.match_state.status, crate::components::STATUS_RUNNING);
}

#[test]
fn a_disputed_match_cannot_be_finalised() {
    let (harness, player) = started_match();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let committed_at = commit(&harness, &player, 100, 0xaaaa_u64, 99);

    let challenger = Address::generate(harness.env());
    assert!(
        client
            .dispute_checkpoint(&challenger, &100, &0xbbbb_u64)
            .success
    );

    // Even after the window the disputed match stays disputed.
    advance_ledger(&harness, committed_at, DISPUTE_WINDOW_LEDGERS);
    let result = client.finalize_match(&player);
    assert!(!result.success);
    assert_eq!(result.message, symbol_short!("notrun"));
    assert_eq!(
        result.match_state.status,
        crate::components::STATUS_DISPUTED
    );
}

// ─── Pure systems unit tests ─────────────────────────────────────────────────

fn running_record(player: &Address) -> MatchRecord {
    MatchRecord {
        player: player.clone(),
        has_checkpoint: true,
        last_hash: 0xaaaa,
        last_score: 5,
        last_tick: 100,
        committed_at_ledger: 50,
        status: crate::components::STATUS_RUNNING,
    }
}

#[test]
fn systems_validate_commit_rejects_non_increasing_tick() {
    let env = Env::default();
    let player = Address::generate(&env);
    let record = running_record(&player);
    assert_eq!(
        validate_commit(&record, 100),
        Err(CommitError::TickNotMonotone)
    );
    assert_eq!(
        validate_commit(&record, 50),
        Err(CommitError::TickNotMonotone)
    );
    assert!(validate_commit(&record, 101).is_ok());
}

#[test]
fn systems_validate_dispute_rules() {
    let env = Env::default();
    let player = Address::generate(&env);
    let challenger = Address::generate(&env);
    let record = running_record(&player);

    assert_eq!(
        validate_dispute(&record, &player, 100, 51, 0xbbbb),
        Err(DisputeError::OwnMatch)
    );
    assert_eq!(
        validate_dispute(&record, &challenger, 99, 51, 0xbbbb),
        Err(DisputeError::TickMismatch)
    );
    assert_eq!(
        validate_dispute(
            &record,
            &challenger,
            100,
            50 + DISPUTE_WINDOW_LEDGERS,
            0xbbbb
        ),
        Err(DisputeError::WindowClosed)
    );
    assert_eq!(
        validate_dispute(&record, &challenger, 100, 51, 0xaaaa),
        Err(DisputeError::HashMatches)
    );
    assert!(validate_dispute(&record, &challenger, 100, 51, 0xbbbb).is_ok());
}

#[test]
fn systems_validate_finalize_requires_a_closed_window() {
    let env = Env::default();
    let player = Address::generate(&env);
    let record = running_record(&player);
    assert_eq!(
        validate_finalize(&record, 51),
        Err(FinalizeError::WindowStillOpen)
    );
    assert!(validate_finalize(&record, 50 + DISPUTE_WINDOW_LEDGERS).is_ok());
}

#[test]
fn systems_reject_a_dispute_before_the_first_commit() {
    let env = Env::default();
    let player = Address::generate(&env);
    let challenger = Address::generate(&env);
    let record = MatchRecord {
        has_checkpoint: false,
        ..running_record(&player)
    };
    assert_eq!(
        validate_dispute(&record, &challenger, 0, 51, 0xbbbb),
        Err(DisputeError::TickMismatch)
    );
}
