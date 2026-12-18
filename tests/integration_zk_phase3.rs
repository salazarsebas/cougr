//! Phase-3 ZK integration tests.
//!
//! These cover orchestration contracts for the advanced experimental surface:
//! fog-of-war transitions, multiplayer state channels, and recursive layouts.

use cougr_core::zk::experimental::{
    apply_fog_of_war_transition, apply_state_channel_transition,
    challenge_state_channel_close_with, compose_statement_roots, finalize_state_channel_close,
    open_state_channel, start_state_channel_close_with, FogOfWarSnapshot, FogOfWarTransition,
    Groth16Proof, ProvenTransition, RecursiveProofLayout, StateChannelCircuit,
    StateChannelTransition, VerificationKey, ZkStateChannel, MAX_CLOSE_CHAIN_LENGTH,
};
use cougr_core::zk::{ProofVerifier, Scalar, ZKError};
use soroban_sdk::{BytesN, Env};

/// Accepts or rejects every proof, so close-flow tests need no real circuit.
struct FixedVerdict(bool);

impl ProofVerifier for FixedVerdict {
    type VerificationKey = VerificationKey;
    type Proof = Groth16Proof;
    type PublicInput = Scalar;

    fn verify(
        &self,
        _env: &Env,
        _vk: &VerificationKey,
        _proof: &Groth16Proof,
        _public_inputs: &[Scalar],
    ) -> Result<bool, ZKError> {
        Ok(self.0)
    }
}

fn circuit(env: &Env) -> StateChannelCircuit {
    // Six public inputs plus the constant term.
    StateChannelCircuit::new(VerificationKey::from_raw_bytes(
        env,
        &[0u8; 64],
        &[0u8; 128],
        &[0u8; 128],
        &[0u8; 128],
        &[[0u8; 64]; 7],
    ))
}

fn step(env: &Env, prior: u8, next: u8, round: u64, submitted_at: u64) -> ProvenTransition {
    ProvenTransition {
        transition: StateChannelTransition {
            prior_state_root: BytesN::from_array(env, &[prior; 32]),
            next_state_root: BytesN::from_array(env, &[next; 32]),
            round,
            submitted_at,
        },
        proof: Groth16Proof::from_raw_bytes(env, &[0u8; 64], &[0u8; 128], &[0u8; 64]),
    }
}

fn open_channel(env: &Env, dispute_deadline: u64) -> ZkStateChannel {
    open_state_channel(
        BytesN::from_array(env, &[1u8; 32]),
        BytesN::from_array(env, &[2u8; 32]),
        BytesN::from_array(env, &[3u8; 32]),
        dispute_deadline,
    )
    .unwrap()
}

#[test]
fn fog_of_war_transition_updates_explored_root() {
    let env = Env::default();
    let snapshot = FogOfWarSnapshot {
        map_root: BytesN::from_array(&env, &[1u8; 32]),
        explored_root: BytesN::from_array(&env, &[2u8; 32]),
        origin_x: 5,
        origin_y: 5,
        visibility_radius: 2,
    };
    let transition = FogOfWarTransition {
        prior_explored_root: snapshot.explored_root.clone(),
        next_explored_root: BytesN::from_array(&env, &[3u8; 32]),
        tile_x: 6,
        tile_y: 6,
    };

    let updated = apply_fog_of_war_transition(&snapshot, &transition).unwrap();
    assert_eq!(updated.explored_root, transition.next_explored_root);
}

#[test]
fn state_channel_transition_updates_state() {
    let env = Env::default();
    let channel = open_channel(&env, 100);
    let transition = StateChannelTransition {
        prior_state_root: channel.state_root.clone(),
        next_state_root: BytesN::from_array(&env, &[4u8; 32]),
        round: 1,
        submitted_at: 42,
    };

    let updated = apply_state_channel_transition(&channel, &transition).unwrap();
    assert_eq!(updated.state_root, transition.next_state_root);
    assert_eq!(updated.round, 1);
}

#[test]
fn state_channel_close_waits_out_the_challenge_window() {
    let env = Env::default();
    let accept = FixedVerdict(true);
    let channel = open_channel(&env, 100);

    // Propose round 1 at time 50 with a 100-ledger window: deadline 150.
    let proposed = start_state_channel_close_with(
        &env,
        &circuit(&env),
        &accept,
        &channel,
        &[step(&env, 3, 4, 1, 40)],
        50,
        100,
    )
    .unwrap();
    let pending = proposed.pending_close().unwrap();
    assert_eq!(pending.proposed_round, 1);
    assert_eq!(pending.close_deadline, 150);
    assert!(!proposed.closed);

    // The window is still open on its last ledger, so the close cannot finalize.
    assert_eq!(
        finalize_state_channel_close(&proposed, 150).unwrap_err(),
        ZKError::ChallengeWindowOpen
    );

    // A counterparty answers with a later verified state and wins.
    let challenged = challenge_state_channel_close_with(
        &env,
        &circuit(&env),
        &accept,
        &proposed,
        &[step(&env, 4, 5, 2, 120)],
        120,
    )
    .unwrap();
    assert_eq!(challenged.pending_close().unwrap().proposed_round, 2);
    assert_eq!(challenged.pending_close().unwrap().close_deadline, 150);

    let closed = finalize_state_channel_close(&challenged, 151).unwrap();
    assert!(closed.closed);
    assert_eq!(closed.round, 2);
    assert_eq!(closed.state_root, BytesN::from_array(&env, &[5u8; 32]));
}

#[test]
fn state_channel_cannot_close_on_an_unproven_state() {
    let env = Env::default();
    let reject = FixedVerdict(false);

    let result = start_state_channel_close_with(
        &env,
        &circuit(&env),
        &reject,
        &open_channel(&env, 100),
        &[step(&env, 3, 4, 1, 40)],
        50,
        100,
    );
    assert_eq!(result.unwrap_err(), ZKError::VerificationFailed);

    let too_long: Vec<ProvenTransition> = (0..=MAX_CLOSE_CHAIN_LENGTH as u8)
        .map(|i| step(&env, 3 + i, 4 + i, u64::from(i) + 1, 40))
        .collect();
    let result = start_state_channel_close_with(
        &env,
        &circuit(&env),
        &FixedVerdict(true),
        &open_channel(&env, 100),
        &too_long,
        50,
        100,
    );
    assert_eq!(result.unwrap_err(), ZKError::ChainTooLong);
}

#[test]
fn state_channel_close_rejects_transitions_from_the_future() {
    let env = Env::default();

    let result = start_state_channel_close_with(
        &env,
        &circuit(&env),
        &FixedVerdict(true),
        &open_channel(&env, 100),
        &[step(&env, 3, 4, 1, 51)],
        50,
        100,
    );

    assert_eq!(result.unwrap_err(), ZKError::TransitionFromFuture);
}

#[test]
fn state_channel_transition_rejects_late_submission() {
    let env = Env::default();
    let channel = open_state_channel(
        BytesN::from_array(&env, &[1u8; 32]),
        BytesN::from_array(&env, &[2u8; 32]),
        BytesN::from_array(&env, &[3u8; 32]),
        10,
    )
    .unwrap();
    let transition = StateChannelTransition {
        prior_state_root: channel.state_root.clone(),
        next_state_root: BytesN::from_array(&env, &[4u8; 32]),
        round: 1,
        submitted_at: 11,
    };

    let result = apply_state_channel_transition(&channel, &transition);
    assert!(matches!(result, Err(ZKError::DeadlineExpired)));
}

#[test]
fn recursive_layout_matches_composed_statement_root() {
    let env = Env::default();
    let step_roots = [
        BytesN::from_array(&env, &[7u8; 32]),
        BytesN::from_array(&env, &[8u8; 32]),
    ];

    let accumulator = compose_statement_roots(&env, &step_roots).unwrap();
    let layout = RecursiveProofLayout::from_step_roots(
        &env,
        BytesN::from_array(&env, &[1u8; 32]),
        BytesN::from_array(&env, &[2u8; 32]),
        &step_roots,
    )
    .unwrap();

    assert_eq!(layout.accumulator_root, accumulator);
    assert_eq!(layout.proof_count, 2);
}
