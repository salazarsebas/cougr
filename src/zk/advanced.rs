//! Experimental phase-3 ZK patterns.
//!
//! These APIs make the phase-3 roadmap concrete without overstating maturity:
//!
//! - fog-of-war orchestration around Merkle roots
//! - multiplayer state-channel transition contracts
//! - recursive proof-composition descriptors
//!
//! # State channel close flow
//!
//! A channel can no longer be closed in one call on an unproven state. Closing
//! is three pure steps, each taking the current time as an argument (this module
//! never reads the ledger clock):
//!
//! 1. [`start_state_channel_close`] proposes a final state: either the channel's
//!    current state (an empty chain, nothing to prove) or the result of a chain of
//!    [`ProvenTransition`]s from it. Every step is checked with
//!    [`apply_state_channel_transition`] and a proof verification. The proposal is
//!    recorded on the channel (see [`ZkStateChannel::pending_close`]) with a close deadline of
//!    `now + window`.
//! 2. [`challenge_state_channel_close`], while `now <= close_deadline`, replaces the
//!    proposal with a verified chain that starts at the *proposed* root and reaches
//!    a higher round. A challenge never extends the deadline, so repeated
//!    one-step challenges cannot keep a channel open.
//! 3. [`finalize_state_channel_close`], once `now > close_deadline`, marks the
//!    channel closed on the proposed state.
//!
//! The challenge window is inclusive: a challenge is accepted through
//! `close_deadline` and finalization is available from `close_deadline + 1`, so
//! the two never overlap and leave no gap.
//!
//! ## Relation to the open-time `dispute_deadline`
//!
//! `dispute_deadline` (set by [`open_state_channel`]) keeps bounding transitions
//! applied directly with [`apply_state_channel_transition`] and
//! [`StateChannelCircuit::verify_transition`]. The close flow does **not** apply
//! it: a close window that ran past it would make every honest challenge
//! impossible, because a challenger's transitions would be "submitted" after it.
//! Inside the close flow the close deadline governs instead, and every step must
//! also have `submitted_at <= now`, so a party cannot claim a future timestamp.
//!
//! ## What this does and does not guarantee
//!
//! * Evidence is proof-based only. The channel stores just `participants_root`,
//!   so there are no keys here to check signatures against. **The transition
//!   circuit must itself enforce participant consent**; otherwise a party that can
//!   prove unilateral transitions can always produce a longer chain and win every
//!   challenge.
//! * Anyone can call [`start_state_channel_close`], which forces the channel into
//!   its close window. **The integrating contract must restrict who may start a
//!   close** (for example to channel participants).
//! * Timestamps are caller supplied. **The integrating contract is responsible for
//!   passing the ledger time** as `now`; this module trusts it.
//! * Each chain step is a Groth16 pairing check, so a long chain can exceed the
//!   CPU budget of one invocation. Chains longer than [`MAX_CLOSE_CHAIN_LENGTH`]
//!   are rejected with [`ZKError::ChainTooLong`] before any proof is verified.
//!
//! They remain part of `zk::experimental` because the repository is only
//! committing to explicit orchestration and public-input contracts here, not to
//! production-ready confidentiality guarantees.

use alloc::vec::Vec;
use soroban_sdk::{contracttype, BytesN, Env};

use super::error::ZKError;
use super::interfaces::{Groth16ProofVerifier, ProofVerifier};
use super::merkle::tree::MerkleTree;
use super::traits::{
    bytes32_to_scalar, field_i32_to_scalar, field_u32_to_scalar, u32_to_scalar, u64_to_scalar,
    GameCircuit,
};
use super::types::{Groth16Proof, Scalar, VerificationKey};

/// Snapshot of a player's currently visible fog-of-war state.
#[contracttype]
#[derive(Clone, Debug)]
pub struct FogOfWarSnapshot {
    /// Merkle root of the hidden map or board state.
    pub map_root: BytesN<32>,
    /// Merkle root of the tiles the player has already explored.
    pub explored_root: BytesN<32>,
    /// Player origin used by the exploration circuit.
    pub origin_x: i32,
    pub origin_y: i32,
    /// Maximum Euclidean distance the player may reveal from the origin.
    pub visibility_radius: u32,
}

impl FogOfWarSnapshot {
    /// Returns `true` when the target tile is within the visible window.
    pub fn can_reveal(&self, tile_x: i32, tile_y: i32) -> bool {
        let dx = i64::from(tile_x) - i64::from(self.origin_x);
        let dy = i64::from(tile_y) - i64::from(self.origin_y);
        let radius = i64::from(self.visibility_radius);

        dx * dx + dy * dy <= radius * radius
    }
}

/// Root transition for a single fog-of-war exploration update.
#[contracttype]
#[derive(Clone, Debug)]
pub struct FogOfWarTransition {
    pub prior_explored_root: BytesN<32>,
    pub next_explored_root: BytesN<32>,
    pub tile_x: i32,
    pub tile_y: i32,
}

/// Apply a validated exploration update to a fog-of-war snapshot.
pub fn apply_fog_of_war_transition(
    snapshot: &FogOfWarSnapshot,
    transition: &FogOfWarTransition,
) -> Result<FogOfWarSnapshot, ZKError> {
    if snapshot.explored_root != transition.prior_explored_root {
        return Err(ZKError::InvalidStateTransition);
    }

    if !snapshot.can_reveal(transition.tile_x, transition.tile_y) {
        return Err(ZKError::InvalidVisibility);
    }

    let mut updated = snapshot.clone();
    updated.explored_root = transition.next_explored_root.clone();
    Ok(updated)
}

/// Experimental circuit contract for fog-of-war exploration proofs.
///
/// Prefer [`crate::circuits::fog_of_war`] for new integrations - it returns a
/// [`crate::circuits::GameCircuitSpec`] with the same verification path.
pub struct FogOfWarCircuit {
    pub vk: VerificationKey,
    pub max_visibility_radius: u32,
}

impl GameCircuit for FogOfWarCircuit {
    fn verification_key(&self) -> &VerificationKey {
        &self.vk
    }
}

impl FogOfWarCircuit {
    pub fn new(vk: VerificationKey, max_visibility_radius: u32) -> Self {
        Self {
            vk,
            max_visibility_radius,
        }
    }

    /// Verify that a fog-of-war transition is valid for the provided snapshot.
    ///
    /// Public inputs:
    /// `[map_root, prior_explored_root, next_explored_root, origin_x, origin_y, tile_x, tile_y, visibility_radius]`.
    pub fn verify_exploration(
        &self,
        env: &Env,
        proof: &Groth16Proof,
        snapshot: &FogOfWarSnapshot,
        transition: &FogOfWarTransition,
    ) -> Result<bool, ZKError> {
        if snapshot.visibility_radius > self.max_visibility_radius {
            return Err(ZKError::InvalidVisibility);
        }

        let _ = apply_fog_of_war_transition(snapshot, transition)?;

        let public_inputs = Vec::from([
            bytes32_to_scalar(&snapshot.map_root),
            bytes32_to_scalar(&transition.prior_explored_root),
            bytes32_to_scalar(&transition.next_explored_root),
            field_i32_to_scalar(env, snapshot.origin_x),
            field_i32_to_scalar(env, snapshot.origin_y),
            field_i32_to_scalar(env, transition.tile_x),
            field_i32_to_scalar(env, transition.tile_y),
            field_u32_to_scalar(env, snapshot.visibility_radius),
        ]);

        self.verify_with_inputs(env, proof, &public_inputs)
    }
}

/// Longest chain of transitions [`start_state_channel_close`] or
/// [`challenge_state_channel_close`] accepts in one call.
///
/// Every step is a Groth16 pairing check. This is a conservative default, not a
/// measured limit: there is no state channel circuit or fixture proof in this
/// repository, so the CPU cost of a real step could not be benchmarked here. The
/// chain logic is tested at exactly this length and one beyond it, using an
/// injected verifier. Integrators should measure their own circuit's cost per step
/// against the invocation budget and may need a lower cap (split a long chain
/// across challenges, or use recursive proofs).
pub const MAX_CLOSE_CHAIN_LENGTH: usize = 8;

/// A close proposal waiting out its challenge window, as returned by
/// [`ZkStateChannel::pending_close`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingClose {
    /// State root the channel will close on if nobody successfully challenges.
    pub proposed_root: BytesN<32>,
    /// Round of the proposed state.
    pub proposed_round: u64,
    /// Last time (inclusive) a challenge is accepted. Finalization needs
    /// `now > close_deadline`. Fixed when the close starts; challenges never move it.
    pub close_deadline: u64,
}

/// Off-chain state channel tracked by on-chain commitments and dispute metadata.
///
/// **Breaking:** the close fields (`close_started`, `proposed_root`,
/// `proposed_round`, `close_deadline`) were added, which changes this type's stored XDR
/// layout. A channel persisted by an earlier version will not decode. The type is
/// experimental, so no migration is provided.
#[contracttype]
#[derive(Clone, Debug)]
pub struct ZkStateChannel {
    pub channel_id: BytesN<32>,
    pub participants_root: BytesN<32>,
    pub state_root: BytesN<32>,
    pub round: u64,
    /// Latest time a transition may be applied *directly* with
    /// [`apply_state_channel_transition`]. The close flow does not use it; see
    /// the module docs.
    pub dispute_deadline: u64,
    pub closed: bool,
    /// `true` while a close proposal is waiting out its challenge window. The
    /// three fields below are only meaningful then; read them through
    /// [`ZkStateChannel::pending_close`]. (Flat fields, because a
    /// `#[contracttype]` cannot hold an `Option` of another user type.)
    pub close_started: bool,
    /// State root the channel closes on if nobody successfully challenges.
    pub proposed_root: BytesN<32>,
    /// Round of the proposed state.
    pub proposed_round: u64,
    /// Last time (inclusive) a challenge is accepted.
    pub close_deadline: u64,
}

impl ZkStateChannel {
    /// The close proposal awaiting its challenge window, if a close has started.
    pub fn pending_close(&self) -> Option<PendingClose> {
        self.close_started.then(|| PendingClose {
            proposed_root: self.proposed_root.clone(),
            proposed_round: self.proposed_round,
            close_deadline: self.close_deadline,
        })
    }
}

/// Proposed state transition for a multiplayer ZK state channel.
#[contracttype]
#[derive(Clone, Debug)]
pub struct StateChannelTransition {
    pub prior_state_root: BytesN<32>,
    pub next_state_root: BytesN<32>,
    pub round: u64,
    pub submitted_at: u64,
}

/// Open a new experimental ZK state channel.
pub fn open_state_channel(
    channel_id: BytesN<32>,
    participants_root: BytesN<32>,
    initial_state_root: BytesN<32>,
    dispute_deadline: u64,
) -> Result<ZkStateChannel, ZKError> {
    if dispute_deadline == 0 {
        return Err(ZKError::InvalidInput);
    }

    Ok(ZkStateChannel {
        channel_id,
        participants_root,
        proposed_root: initial_state_root.clone(),
        state_root: initial_state_root,
        round: 0,
        dispute_deadline,
        closed: false,
        close_started: false,
        proposed_round: 0,
        close_deadline: 0,
    })
}

/// Apply a verified transition to the state channel.
pub fn apply_state_channel_transition(
    channel: &ZkStateChannel,
    transition: &StateChannelTransition,
) -> Result<ZkStateChannel, ZKError> {
    if channel.closed {
        return Err(ZKError::ChannelClosed);
    }

    if transition.prior_state_root != channel.state_root {
        return Err(ZKError::InvalidStateTransition);
    }

    let expected_round = channel
        .round
        .checked_add(1)
        .ok_or(ZKError::InvalidStateTransition)?;
    if transition.round != expected_round {
        return Err(ZKError::InvalidStateTransition);
    }

    if transition.submitted_at > channel.dispute_deadline {
        return Err(ZKError::DeadlineExpired);
    }

    let mut updated = channel.clone();
    updated.state_root = transition.next_state_root.clone();
    updated.round = transition.round;
    Ok(updated)
}

/// One step of a close or challenge chain: a transition and the proof for it.
#[derive(Clone, Debug)]
pub struct ProvenTransition {
    pub transition: StateChannelTransition,
    pub proof: Groth16Proof,
}

/// Check every step of `chain` from `base` and return the channel after the last.
///
/// `deadline` replaces the open-time `dispute_deadline` for these checks, so
/// [`apply_state_channel_transition`] enforces the close deadline. The cheap
/// checks (length, timestamps) run before any proof is verified.
fn verify_close_chain<V>(
    env: &Env,
    circuit: &StateChannelCircuit,
    verifier: &V,
    base: &ZkStateChannel,
    chain: &[ProvenTransition],
    now: u64,
    deadline: u64,
) -> Result<ZkStateChannel, ZKError>
where
    V: ProofVerifier<VerificationKey = VerificationKey, Proof = Groth16Proof, PublicInput = Scalar>,
{
    if chain.len() > MAX_CLOSE_CHAIN_LENGTH {
        return Err(ZKError::ChainTooLong);
    }
    if chain.iter().any(|step| step.transition.submitted_at > now) {
        return Err(ZKError::TransitionFromFuture);
    }

    let mut working = base.clone();
    working.dispute_deadline = deadline;
    for step in chain {
        // `verify_transition_with` applies the transition rules first (closed
        // check, prior root, exact next round, deadline), then the proof.
        if !circuit.verify_transition_with(
            env,
            verifier,
            &step.proof,
            &working,
            &step.transition,
        )? {
            return Err(ZKError::VerificationFailed);
        }
        working = apply_state_channel_transition(&working, &step.transition)?;
    }
    Ok(working)
}

/// Propose a final state and open the challenge window, verifying proofs with
/// the default Groth16 verifier. See [`start_state_channel_close_with`].
pub fn start_state_channel_close(
    env: &Env,
    circuit: &StateChannelCircuit,
    channel: &ZkStateChannel,
    chain: &[ProvenTransition],
    now: u64,
    window: u64,
) -> Result<ZkStateChannel, ZKError> {
    start_state_channel_close_with(
        env,
        circuit,
        &Groth16ProofVerifier,
        channel,
        chain,
        now,
        window,
    )
}

/// Propose a final state and open the challenge window.
///
/// The proposal is the channel's current state when `chain` is empty, or the
/// state reached by applying `chain` to it. Each step must pass
/// [`apply_state_channel_transition`] and `verifier`, have `submitted_at <= now`,
/// and fit the close deadline. The returned channel records the proposal in
/// the pending close with `close_deadline = now + window`; it is not closed yet.
///
/// Anyone can call this, so the integrating contract must restrict who may.
///
/// # Errors
/// * `ChannelClosed` - the channel is already closed.
/// * `CloseAlreadyPending` - a close is already waiting; challenge or finalize it.
/// * `InvalidInput` - `window` is zero, or `now + window` overflows.
/// * `ChainTooLong` - more than [`MAX_CLOSE_CHAIN_LENGTH`] steps.
/// * `TransitionFromFuture` - a step has `submitted_at > now`.
/// * `InvalidStateTransition` / `DeadlineExpired` - a step breaks the chain.
/// * `VerificationFailed` - `verifier` rejected a step's proof.
pub fn start_state_channel_close_with<V>(
    env: &Env,
    circuit: &StateChannelCircuit,
    verifier: &V,
    channel: &ZkStateChannel,
    chain: &[ProvenTransition],
    now: u64,
    window: u64,
) -> Result<ZkStateChannel, ZKError>
where
    V: ProofVerifier<VerificationKey = VerificationKey, Proof = Groth16Proof, PublicInput = Scalar>,
{
    if channel.closed {
        return Err(ZKError::ChannelClosed);
    }
    if channel.close_started {
        return Err(ZKError::CloseAlreadyPending);
    }
    if window == 0 {
        return Err(ZKError::InvalidInput);
    }
    let close_deadline = now.checked_add(window).ok_or(ZKError::InvalidInput)?;

    let proposed = verify_close_chain(env, circuit, verifier, channel, chain, now, close_deadline)?;

    let mut updated = channel.clone();
    updated.close_started = true;
    updated.proposed_root = proposed.state_root;
    updated.proposed_round = proposed.round;
    updated.close_deadline = close_deadline;
    Ok(updated)
}

/// Replace a pending close with a later verified state, using the default
/// Groth16 verifier. See [`challenge_state_channel_close_with`].
pub fn challenge_state_channel_close(
    env: &Env,
    circuit: &StateChannelCircuit,
    channel: &ZkStateChannel,
    chain: &[ProvenTransition],
    now: u64,
) -> Result<ZkStateChannel, ZKError> {
    challenge_state_channel_close_with(env, circuit, &Groth16ProofVerifier, channel, chain, now)
}

/// Replace a pending close with a later verified state.
///
/// `chain` must start at the *proposed* root and be non-empty, so it always
/// reaches a higher round than the proposal. It is checked exactly like a close
/// chain. A successful challenge replaces the proposal but **does not extend the
/// close deadline**, which bounds how long repeated challenges can keep a channel
/// open.
///
/// # Errors
/// * `ChannelClosed` / `NoPendingClose` - nothing to challenge.
/// * `DeadlineExpired` - `now` is past the close deadline.
/// * `InvalidStateTransition` - the chain is empty (round not higher), does not
///   start at the proposed root, or has a wrong round.
/// * `ChainTooLong`, `TransitionFromFuture`, `VerificationFailed` - as for
///   [`start_state_channel_close_with`].
pub fn challenge_state_channel_close_with<V>(
    env: &Env,
    circuit: &StateChannelCircuit,
    verifier: &V,
    channel: &ZkStateChannel,
    chain: &[ProvenTransition],
    now: u64,
) -> Result<ZkStateChannel, ZKError>
where
    V: ProofVerifier<VerificationKey = VerificationKey, Proof = Groth16Proof, PublicInput = Scalar>,
{
    if channel.closed {
        return Err(ZKError::ChannelClosed);
    }
    let pending = channel.pending_close().ok_or(ZKError::NoPendingClose)?;
    if now > pending.close_deadline {
        return Err(ZKError::DeadlineExpired);
    }
    if chain.is_empty() {
        // Nothing beyond the proposal: the round would not be higher.
        return Err(ZKError::InvalidStateTransition);
    }

    // The chain continues from the proposal, not from the last applied state.
    let mut base = channel.clone();
    base.state_root = pending.proposed_root.clone();
    base.round = pending.proposed_round;

    let proposed = verify_close_chain(
        env,
        circuit,
        verifier,
        &base,
        chain,
        now,
        pending.close_deadline,
    )?;
    if proposed.round <= pending.proposed_round {
        return Err(ZKError::InvalidStateTransition);
    }

    // The deadline is deliberately left as it was: a challenge never extends it.
    let mut updated = channel.clone();
    updated.proposed_root = proposed.state_root;
    updated.proposed_round = proposed.round;
    Ok(updated)
}

/// Close the channel on the proposed state once the challenge window has passed.
///
/// Allowed only when `now > close_deadline`; at `now == close_deadline` a
/// challenge is still accepted, so finalizing is rejected. The returned channel
/// has `closed = true`, the proposed `state_root` and `round`, and no pending close
/// (`pending_close()` is `None`).
///
/// # Errors
/// * `ChannelClosed` - already closed.
/// * `NoPendingClose` - no close was started.
/// * `ChallengeWindowOpen` - `now <= close_deadline`.
pub fn finalize_state_channel_close(
    channel: &ZkStateChannel,
    now: u64,
) -> Result<ZkStateChannel, ZKError> {
    if channel.closed {
        return Err(ZKError::ChannelClosed);
    }
    let pending = channel.pending_close().ok_or(ZKError::NoPendingClose)?;
    if now <= pending.close_deadline {
        return Err(ZKError::ChallengeWindowOpen);
    }

    let mut closed = channel.clone();
    closed.state_root = pending.proposed_root;
    closed.round = pending.proposed_round;
    closed.close_started = false;
    closed.close_deadline = 0;
    closed.closed = true;
    Ok(closed)
}

/// Experimental circuit contract for channel transition proofs.
pub struct StateChannelCircuit {
    pub vk: VerificationKey,
}

impl GameCircuit for StateChannelCircuit {
    fn verification_key(&self) -> &VerificationKey {
        &self.vk
    }
}

impl StateChannelCircuit {
    pub fn new(vk: VerificationKey) -> Self {
        Self { vk }
    }

    /// Verify a state transition for a channel with the default Groth16 verifier.
    ///
    /// Public inputs:
    /// `[channel_id, participants_root, prior_state_root, next_state_root, round, submitted_at]`.
    pub fn verify_transition(
        &self,
        env: &Env,
        proof: &Groth16Proof,
        channel: &ZkStateChannel,
        transition: &StateChannelTransition,
    ) -> Result<bool, ZKError> {
        self.verify_transition_with(env, &Groth16ProofVerifier, proof, channel, transition)
    }

    /// Verify a state transition for a channel with a caller-chosen verifier, so
    /// tests can inject an accepting or rejecting one.
    ///
    /// The transition rules (`apply_state_channel_transition`) are checked first;
    /// the proof is only verified for a transition that passes them.
    pub fn verify_transition_with<V>(
        &self,
        env: &Env,
        verifier: &V,
        proof: &Groth16Proof,
        channel: &ZkStateChannel,
        transition: &StateChannelTransition,
    ) -> Result<bool, ZKError>
    where
        V: ProofVerifier<
            VerificationKey = VerificationKey,
            Proof = Groth16Proof,
            PublicInput = Scalar,
        >,
    {
        if channel.closed {
            return Err(ZKError::ChannelClosed);
        }

        let _ = apply_state_channel_transition(channel, transition)?;
        let public_inputs = Vec::from([
            bytes32_to_scalar(&channel.channel_id),
            bytes32_to_scalar(&channel.participants_root),
            bytes32_to_scalar(&transition.prior_state_root),
            bytes32_to_scalar(&transition.next_state_root),
            u64_to_scalar(env, transition.round),
            u64_to_scalar(env, transition.submitted_at),
        ]);

        verifier.verify(env, self.verification_key(), proof, &public_inputs)
    }
}

/// Experimental descriptor for a recursive proof batch.
#[contracttype]
#[derive(Clone, Debug)]
pub struct RecursiveProofLayout {
    pub initial_state_root: BytesN<32>,
    pub final_state_root: BytesN<32>,
    pub accumulator_root: BytesN<32>,
    pub proof_count: u32,
}

impl RecursiveProofLayout {
    /// Build a layout by folding per-step statement roots into a Merkle accumulator.
    pub fn from_step_roots(
        env: &Env,
        initial_state_root: BytesN<32>,
        final_state_root: BytesN<32>,
        step_roots: &[BytesN<32>],
    ) -> Result<Self, ZKError> {
        let accumulator_root = compose_statement_roots(env, step_roots)?;
        Ok(Self {
            initial_state_root,
            final_state_root,
            accumulator_root,
            proof_count: step_roots.len() as u32,
        })
    }
}

/// Fold per-step statement roots into a deterministic Merkle accumulator root.
pub fn compose_statement_roots(
    env: &Env,
    step_roots: &[BytesN<32>],
) -> Result<BytesN<32>, ZKError> {
    if step_roots.is_empty() {
        return Err(ZKError::InvalidProofComposition);
    }

    let mut leaves = Vec::with_capacity(step_roots.len());
    for root in step_roots {
        leaves.push(root.to_array());
    }

    let tree = MerkleTree::from_leaves(env, &leaves)?;
    Ok(tree.root_bytes(env))
}

/// Experimental circuit contract for recursive proof aggregation.
pub struct RecursiveProofCircuit {
    pub vk: VerificationKey,
    pub max_proof_count: u32,
}

impl GameCircuit for RecursiveProofCircuit {
    fn verification_key(&self) -> &VerificationKey {
        &self.vk
    }
}

impl RecursiveProofCircuit {
    pub fn new(vk: VerificationKey, max_proof_count: u32) -> Self {
        Self {
            vk,
            max_proof_count,
        }
    }

    /// Verify an aggregated recursive-proof layout.
    ///
    /// Public inputs:
    /// `[initial_state_root, final_state_root, accumulator_root, proof_count]`.
    pub fn verify_composition(
        &self,
        env: &Env,
        proof: &Groth16Proof,
        layout: &RecursiveProofLayout,
    ) -> Result<bool, ZKError> {
        if layout.proof_count == 0 || layout.proof_count > self.max_proof_count {
            return Err(ZKError::InvalidProofComposition);
        }

        let public_inputs: [Scalar; 4] = [
            bytes32_to_scalar(&layout.initial_state_root),
            bytes32_to_scalar(&layout.final_state_root),
            bytes32_to_scalar(&layout.accumulator_root),
            u32_to_scalar(env, layout.proof_count),
        ];

        self.verify_with_inputs(env, proof, &public_inputs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zk::types::{G1Point, G2Point};

    fn make_vk(env: &Env, ic_count: u32) -> VerificationKey {
        let g1 = G1Point {
            bytes: BytesN::from_array(env, &[0u8; 64]),
        };
        let g2 = G2Point {
            bytes: BytesN::from_array(env, &[0u8; 128]),
        };
        let mut ic = soroban_sdk::Vec::new(env);
        for _ in 0..ic_count {
            ic.push_back(g1.clone());
        }

        VerificationKey {
            alpha: g1.clone(),
            beta: g2.clone(),
            gamma: g2.clone(),
            delta: g2,
            ic,
        }
    }

    fn make_proof(env: &Env) -> Groth16Proof {
        let g1 = G1Point {
            bytes: BytesN::from_array(env, &[0u8; 64]),
        };
        let g2 = G2Point {
            bytes: BytesN::from_array(env, &[0u8; 128]),
        };

        Groth16Proof {
            a: g1.clone(),
            b: g2,
            c: g1,
        }
    }

    #[test]
    fn test_apply_fog_of_war_transition_rejects_hidden_tile() {
        let env = Env::default();
        let snapshot = FogOfWarSnapshot {
            map_root: BytesN::from_array(&env, &[1u8; 32]),
            explored_root: BytesN::from_array(&env, &[2u8; 32]),
            origin_x: 0,
            origin_y: 0,
            visibility_radius: 2,
        };
        let transition = FogOfWarTransition {
            prior_explored_root: snapshot.explored_root.clone(),
            next_explored_root: BytesN::from_array(&env, &[3u8; 32]),
            tile_x: 3,
            tile_y: 0,
        };

        let result = apply_fog_of_war_transition(&snapshot, &transition);
        assert!(matches!(result, Err(ZKError::InvalidVisibility)));
    }

    #[test]
    fn test_fog_of_war_circuit_rejects_snapshot_above_max_radius() {
        let env = Env::default();
        let circuit = FogOfWarCircuit::new(make_vk(&env, 9), 3);
        let snapshot = FogOfWarSnapshot {
            map_root: BytesN::from_array(&env, &[1u8; 32]),
            explored_root: BytesN::from_array(&env, &[2u8; 32]),
            origin_x: 0,
            origin_y: 0,
            visibility_radius: 4,
        };
        let transition = FogOfWarTransition {
            prior_explored_root: snapshot.explored_root.clone(),
            next_explored_root: BytesN::from_array(&env, &[3u8; 32]),
            tile_x: 1,
            tile_y: 1,
        };

        let result = circuit.verify_exploration(&env, &make_proof(&env), &snapshot, &transition);
        assert_eq!(result, Err(ZKError::InvalidVisibility));
    }

    #[test]
    fn test_open_state_channel_requires_deadline() {
        let env = Env::default();
        let result = open_state_channel(
            BytesN::from_array(&env, &[1u8; 32]),
            BytesN::from_array(&env, &[2u8; 32]),
            BytesN::from_array(&env, &[3u8; 32]),
            0,
        );

        assert!(matches!(result, Err(ZKError::InvalidInput)));
    }

    #[test]
    fn test_apply_state_channel_transition_rejects_wrong_round() {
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
            round: 2,
            submitted_at: 5,
        };

        let result = apply_state_channel_transition(&channel, &transition);
        assert!(matches!(result, Err(ZKError::InvalidStateTransition)));
    }

    #[test]
    fn test_state_channel_circuit_rejects_closed_channel() {
        let env = Env::default();
        let channel = ZkStateChannel {
            channel_id: BytesN::from_array(&env, &[1u8; 32]),
            participants_root: BytesN::from_array(&env, &[2u8; 32]),
            state_root: BytesN::from_array(&env, &[3u8; 32]),
            round: 1,
            dispute_deadline: 5,
            closed: true,
            close_started: false,
            proposed_root: BytesN::from_array(&env, &[3u8; 32]),
            proposed_round: 1,
            close_deadline: 0,
        };
        let transition = StateChannelTransition {
            prior_state_root: channel.state_root.clone(),
            next_state_root: BytesN::from_array(&env, &[4u8; 32]),
            round: 2,
            submitted_at: 5,
        };
        let circuit = StateChannelCircuit::new(make_vk(&env, 7));

        let result = circuit.verify_transition(&env, &make_proof(&env), &channel, &transition);
        assert_eq!(result, Err(ZKError::ChannelClosed));
    }

    #[test]
    fn test_compose_statement_roots_is_deterministic() {
        let env = Env::default();
        let steps = [
            BytesN::from_array(&env, &[1u8; 32]),
            BytesN::from_array(&env, &[2u8; 32]),
            BytesN::from_array(&env, &[3u8; 32]),
        ];

        let root_a = compose_statement_roots(&env, &steps).unwrap();
        let root_b = compose_statement_roots(&env, &steps).unwrap();
        assert_eq!(root_a, root_b);
    }

    #[test]
    fn test_recursive_proof_layout_requires_non_empty_steps() {
        let env = Env::default();
        let result = RecursiveProofLayout::from_step_roots(
            &env,
            BytesN::from_array(&env, &[1u8; 32]),
            BytesN::from_array(&env, &[2u8; 32]),
            &[],
        );

        assert!(matches!(result, Err(ZKError::InvalidProofComposition)));
    }

    #[test]
    fn test_recursive_proof_circuit_rejects_out_of_bounds_proof_count() {
        let env = Env::default();
        let circuit = RecursiveProofCircuit::new(make_vk(&env, 5), 2);
        let layout = RecursiveProofLayout {
            initial_state_root: BytesN::from_array(&env, &[1u8; 32]),
            final_state_root: BytesN::from_array(&env, &[2u8; 32]),
            accumulator_root: BytesN::from_array(&env, &[3u8; 32]),
            proof_count: 3,
        };

        let result = circuit.verify_composition(&env, &make_proof(&env), &layout);
        assert_eq!(result, Err(ZKError::InvalidProofComposition));
    }

    // ── State channel close flow ─────────────────────────────────────────────

    use core::cell::{Cell, RefCell};

    /// A verifier that never touches the pairing code. It accepts every proof
    /// before call number `reject_from` and rejects the rest, and records how it
    /// was called.
    struct Scripted {
        reject_from: usize,
        calls: Cell<usize>,
        input_lens: RefCell<Vec<usize>>,
    }

    impl Scripted {
        fn accepting() -> Self {
            Self::rejecting_from(usize::MAX)
        }

        fn rejecting() -> Self {
            Self::rejecting_from(0)
        }

        fn rejecting_from(reject_from: usize) -> Self {
            Self {
                reject_from,
                calls: Cell::new(0),
                input_lens: RefCell::new(Vec::new()),
            }
        }

        fn calls(&self) -> usize {
            self.calls.get()
        }
    }

    impl ProofVerifier for Scripted {
        type VerificationKey = VerificationKey;
        type Proof = Groth16Proof;
        type PublicInput = Scalar;

        fn verify(
            &self,
            _env: &Env,
            _vk: &VerificationKey,
            _proof: &Groth16Proof,
            public_inputs: &[Scalar],
        ) -> Result<bool, ZKError> {
            let call = self.calls.get();
            self.calls.set(call + 1);
            self.input_lens.borrow_mut().push(public_inputs.len());
            Ok(call < self.reject_from)
        }
    }

    const OPEN_DEADLINE: u64 = 100;
    const NOW: u64 = 50;
    const WINDOW: u64 = 100;
    /// `NOW + WINDOW`: the last ledger time a challenge is accepted.
    const CLOSE_DEADLINE: u64 = 150;

    fn root(env: &Env, byte: u8) -> BytesN<32> {
        BytesN::from_array(env, &[byte; 32])
    }

    /// An open channel whose state root is `[3; 32]` at round 0.
    fn open_channel(env: &Env, dispute_deadline: u64) -> ZkStateChannel {
        open_state_channel(root(env, 1), root(env, 2), root(env, 3), dispute_deadline).unwrap()
    }

    fn circuit(env: &Env) -> StateChannelCircuit {
        StateChannelCircuit::new(make_vk(env, 7))
    }

    fn proven(env: &Env, prior: u8, next: u8, round: u64, submitted_at: u64) -> ProvenTransition {
        ProvenTransition {
            transition: StateChannelTransition {
                prior_state_root: root(env, prior),
                next_state_root: root(env, next),
                round,
                submitted_at,
            },
            proof: make_proof(env),
        }
    }

    /// A valid chain: roots `first_prior`, `first_prior + 1`, ... and rounds
    /// `first_round`, `first_round + 1`, ..., one step per entry of `submitted_at`.
    fn chain(
        env: &Env,
        first_prior: u8,
        first_round: u64,
        submitted_at: &[u64],
    ) -> Vec<ProvenTransition> {
        submitted_at
            .iter()
            .enumerate()
            .map(|(i, at)| {
                proven(
                    env,
                    first_prior + i as u8,
                    first_prior + i as u8 + 1,
                    first_round + i as u64,
                    *at,
                )
            })
            .collect()
    }

    /// Start a close on `[3; 32]` with a one-step chain to `[4; 32]` at round 1.
    fn closing(env: &Env, verifier: &Scripted) -> ZkStateChannel {
        start_state_channel_close_with(
            env,
            &circuit(env),
            verifier,
            &open_channel(env, OPEN_DEADLINE),
            &chain(env, 3, 1, &[40]),
            NOW,
            WINDOW,
        )
        .unwrap()
    }

    fn pending(channel: &ZkStateChannel) -> PendingClose {
        channel.pending_close().expect("a close is pending")
    }

    #[test]
    fn test_start_close_with_empty_chain_proposes_current_state_without_proofs() {
        let env = Env::default();
        let verifier = Scripted::accepting();
        let channel = open_channel(&env, OPEN_DEADLINE);

        let updated = start_state_channel_close_with(
            &env,
            &circuit(&env),
            &verifier,
            &channel,
            &[],
            NOW,
            WINDOW,
        )
        .unwrap();

        assert_eq!(verifier.calls(), 0);
        assert!(!updated.closed);
        assert_eq!(
            pending(&updated),
            PendingClose {
                proposed_root: root(&env, 3),
                proposed_round: 0,
                close_deadline: CLOSE_DEADLINE,
            }
        );
    }

    #[test]
    fn test_start_close_proposes_the_state_reached_by_the_chain() {
        let env = Env::default();
        let verifier = Scripted::accepting();
        let channel = open_channel(&env, OPEN_DEADLINE);

        let updated = start_state_channel_close_with(
            &env,
            &circuit(&env),
            &verifier,
            &channel,
            &chain(&env, 3, 1, &[40, 45]),
            NOW,
            WINDOW,
        )
        .unwrap();

        assert_eq!(verifier.calls(), 2);
        assert_eq!(pending(&updated).proposed_root, root(&env, 5));
        assert_eq!(pending(&updated).proposed_round, 2);
        assert_eq!(pending(&updated).close_deadline, CLOSE_DEADLINE);
        // The channel's own state is untouched until the close is finalized.
        assert_eq!(updated.state_root, root(&env, 3));
        assert_eq!(updated.round, 0);
        assert!(!updated.closed);
    }

    #[test]
    fn test_verifier_receives_the_six_public_inputs_of_each_step() {
        let env = Env::default();
        let verifier = Scripted::accepting();

        let _ = closing(&env, &verifier);

        assert_eq!(*verifier.input_lens.borrow(), Vec::from([6usize]));
    }

    #[test]
    fn test_start_close_rejects_a_chain_the_verifier_rejects() {
        let env = Env::default();
        let channel = open_channel(&env, OPEN_DEADLINE);

        let all = Scripted::rejecting();
        let result = start_state_channel_close_with(
            &env,
            &circuit(&env),
            &all,
            &channel,
            &chain(&env, 3, 1, &[40]),
            NOW,
            WINDOW,
        );
        assert_eq!(result.unwrap_err(), ZKError::VerificationFailed);

        // A rejection on the second step still rejects the whole chain.
        let second = Scripted::rejecting_from(1);
        let result = start_state_channel_close_with(
            &env,
            &circuit(&env),
            &second,
            &channel,
            &chain(&env, 3, 1, &[40, 45]),
            NOW,
            WINDOW,
        );
        assert_eq!(result.unwrap_err(), ZKError::VerificationFailed);
        assert_eq!(second.calls(), 2);
        assert!(channel.pending_close().is_none());
    }

    #[test]
    fn test_start_close_rejects_a_broken_chain() {
        let env = Env::default();
        let verifier = Scripted::accepting();
        let channel = open_channel(&env, OPEN_DEADLINE);
        let start = |steps: &[ProvenTransition]| {
            start_state_channel_close_with(
                &env,
                &circuit(&env),
                &verifier,
                &channel,
                steps,
                NOW,
                WINDOW,
            )
            .unwrap_err()
        };

        // First step does not start at the channel's current root.
        assert_eq!(
            start(&[proven(&env, 9, 10, 1, 40)]),
            ZKError::InvalidStateTransition
        );
        // Second step does not continue from the first step's root.
        assert_eq!(
            start(&[proven(&env, 3, 4, 1, 40), proven(&env, 9, 10, 2, 41)]),
            ZKError::InvalidStateTransition
        );
        // Rounds must advance by exactly one.
        assert_eq!(
            start(&[proven(&env, 3, 4, 1, 40), proven(&env, 4, 5, 3, 41)]),
            ZKError::InvalidStateTransition
        );
    }

    #[test]
    fn test_start_close_rejects_a_transition_submitted_in_the_future() {
        let env = Env::default();
        let verifier = Scripted::accepting();

        let result = start_state_channel_close_with(
            &env,
            &circuit(&env),
            &verifier,
            &open_channel(&env, OPEN_DEADLINE),
            &chain(&env, 3, 1, &[40, NOW + 1]),
            NOW,
            WINDOW,
        );

        assert_eq!(result.unwrap_err(), ZKError::TransitionFromFuture);
        // Cheap checks run before any proof is verified.
        assert_eq!(verifier.calls(), 0);
    }

    #[test]
    fn test_start_close_accepts_a_transition_submitted_exactly_now() {
        let env = Env::default();
        let verifier = Scripted::accepting();

        let result = start_state_channel_close_with(
            &env,
            &circuit(&env),
            &verifier,
            &open_channel(&env, OPEN_DEADLINE),
            &chain(&env, 3, 1, &[NOW]),
            NOW,
            WINDOW,
        );

        assert!(result.is_ok());
    }

    #[test]
    fn test_start_close_enforces_the_maximum_chain_length() {
        let env = Env::default();
        let channel = open_channel(&env, OPEN_DEADLINE);
        let steps = |n: usize| chain(&env, 3, 1, &alloc::vec![40u64; n]);

        let at_limit = Scripted::accepting();
        let accepted = start_state_channel_close_with(
            &env,
            &circuit(&env),
            &at_limit,
            &channel,
            &steps(MAX_CLOSE_CHAIN_LENGTH),
            NOW,
            WINDOW,
        )
        .unwrap();
        assert_eq!(at_limit.calls(), MAX_CLOSE_CHAIN_LENGTH);
        assert_eq!(
            pending(&accepted).proposed_round,
            MAX_CLOSE_CHAIN_LENGTH as u64
        );

        let over = Scripted::accepting();
        let result = start_state_channel_close_with(
            &env,
            &circuit(&env),
            &over,
            &channel,
            &steps(MAX_CLOSE_CHAIN_LENGTH + 1),
            NOW,
            WINDOW,
        );
        assert_eq!(result.unwrap_err(), ZKError::ChainTooLong);
        assert_eq!(
            over.calls(),
            0,
            "no proof is verified for an oversized chain"
        );
    }

    #[test]
    fn test_start_close_rejects_bad_window_closed_and_already_pending() {
        let env = Env::default();
        let verifier = Scripted::accepting();
        let channel = open_channel(&env, OPEN_DEADLINE);
        let start = |channel: &ZkStateChannel, now: u64, window: u64| {
            start_state_channel_close_with(
                &env,
                &circuit(&env),
                &verifier,
                channel,
                &[],
                now,
                window,
            )
        };

        assert_eq!(start(&channel, NOW, 0).unwrap_err(), ZKError::InvalidInput);
        assert_eq!(
            start(&channel, u64::MAX, 1).unwrap_err(),
            ZKError::InvalidInput
        );

        let mut closed = channel.clone();
        closed.closed = true;
        assert_eq!(
            start(&closed, NOW, WINDOW).unwrap_err(),
            ZKError::ChannelClosed
        );

        let already = start(&channel, NOW, WINDOW).unwrap();
        assert_eq!(
            start(&already, NOW, WINDOW).unwrap_err(),
            ZKError::CloseAlreadyPending
        );
    }

    #[test]
    fn test_finalize_before_the_deadline_fails() {
        let env = Env::default();
        let channel = closing(&env, &Scripted::accepting());

        for now in [NOW, 100, CLOSE_DEADLINE - 1, CLOSE_DEADLINE] {
            assert_eq!(
                finalize_state_channel_close(&channel, now).unwrap_err(),
                ZKError::ChallengeWindowOpen,
                "finalize at {now} must wait for the window"
            );
        }
    }

    #[test]
    fn test_finalize_after_the_deadline_closes_on_the_proposed_state() {
        let env = Env::default();
        let channel = closing(&env, &Scripted::accepting());

        let closed = finalize_state_channel_close(&channel, CLOSE_DEADLINE + 1).unwrap();

        assert!(closed.closed);
        assert_eq!(closed.state_root, root(&env, 4));
        assert_eq!(closed.round, 1);
        assert!(closed.pending_close().is_none());
    }

    #[test]
    fn test_finalize_needs_a_pending_close_and_an_open_channel() {
        let env = Env::default();
        let channel = open_channel(&env, OPEN_DEADLINE);
        assert_eq!(
            finalize_state_channel_close(&channel, 1_000).unwrap_err(),
            ZKError::NoPendingClose
        );

        let closed =
            finalize_state_channel_close(&closing(&env, &Scripted::accepting()), 1_000).unwrap();
        assert_eq!(
            finalize_state_channel_close(&closed, 2_000).unwrap_err(),
            ZKError::ChannelClosed
        );
    }

    #[test]
    fn test_a_valid_higher_round_challenge_wins() {
        let env = Env::default();
        let verifier = Scripted::accepting();
        let proposed = closing(&env, &verifier); // [4;32] at round 1

        let challenged = challenge_state_channel_close_with(
            &env,
            &circuit(&env),
            &verifier,
            &proposed,
            &chain(&env, 4, 2, &[60, 70]),
            80,
        )
        .unwrap();

        assert_eq!(pending(&challenged).proposed_root, root(&env, 6));
        assert_eq!(pending(&challenged).proposed_round, 3);
        // The deadline is fixed when the close starts; a challenge never extends it.
        assert_eq!(pending(&challenged).close_deadline, CLOSE_DEADLINE);

        assert!(finalize_state_channel_close(&challenged, CLOSE_DEADLINE).is_err());
        let closed = finalize_state_channel_close(&challenged, CLOSE_DEADLINE + 1).unwrap();
        assert_eq!(closed.state_root, root(&env, 6));
        assert_eq!(closed.round, 3);
    }

    #[test]
    fn test_challenges_can_repeat_but_never_move_the_deadline() {
        let env = Env::default();
        let verifier = Scripted::accepting();
        let mut channel = closing(&env, &verifier);

        // One more step each time, the last one on the very last ledger of the window.
        for (round, now) in [(2u64, 60u64), (3, 100), (4, CLOSE_DEADLINE)] {
            channel = challenge_state_channel_close_with(
                &env,
                &circuit(&env),
                &verifier,
                &channel,
                &chain(&env, 2 + round as u8, round, &[now]),
                now,
            )
            .unwrap();
            assert_eq!(pending(&channel).close_deadline, CLOSE_DEADLINE);
        }

        let closed = finalize_state_channel_close(&channel, CLOSE_DEADLINE + 1).unwrap();
        assert_eq!(closed.round, 4);
    }

    #[test]
    fn test_a_challenge_with_a_broken_chain_fails() {
        let env = Env::default();
        let verifier = Scripted::accepting();
        let proposed = closing(&env, &verifier); // proposal: [4;32] at round 1
        let challenge = |steps: &[ProvenTransition]| {
            challenge_state_channel_close_with(
                &env,
                &circuit(&env),
                &verifier,
                &proposed,
                steps,
                80,
            )
            .unwrap_err()
        };

        // Starts from the channel's old root instead of the proposed one.
        assert_eq!(
            challenge(&[proven(&env, 3, 9, 1, 60)]),
            ZKError::InvalidStateTransition
        );
        // Starts at the proposed root but skips a round.
        assert_eq!(
            challenge(&[proven(&env, 4, 5, 3, 60)]),
            ZKError::InvalidStateTransition
        );
        // Breaks in the middle.
        assert_eq!(
            challenge(&[proven(&env, 4, 5, 2, 60), proven(&env, 9, 10, 3, 61)]),
            ZKError::InvalidStateTransition
        );
    }

    #[test]
    fn test_a_challenge_with_a_lower_or_equal_round_fails() {
        let env = Env::default();
        let verifier = Scripted::accepting();
        let proposed = closing(&env, &verifier); // round 1
        let challenge = |steps: &[ProvenTransition]| {
            challenge_state_channel_close_with(
                &env,
                &circuit(&env),
                &verifier,
                &proposed,
                steps,
                80,
            )
            .unwrap_err()
        };

        // Nothing beyond the proposal: the round would be equal.
        assert_eq!(challenge(&[]), ZKError::InvalidStateTransition);
        // A step that re-uses the proposal's own round.
        assert_eq!(
            challenge(&[proven(&env, 4, 5, 1, 60)]),
            ZKError::InvalidStateTransition
        );
        // A step with a lower round.
        assert_eq!(
            challenge(&[proven(&env, 4, 5, 0, 60)]),
            ZKError::InvalidStateTransition
        );
    }

    #[test]
    fn test_a_challenge_after_the_deadline_fails() {
        let env = Env::default();
        let verifier = Scripted::accepting();
        let proposed = closing(&env, &verifier);
        let steps = chain(&env, 4, 2, &[60]);

        let late = challenge_state_channel_close_with(
            &env,
            &circuit(&env),
            &verifier,
            &proposed,
            &steps,
            CLOSE_DEADLINE + 1,
        );
        assert_eq!(late.unwrap_err(), ZKError::DeadlineExpired);

        let on_time = challenge_state_channel_close_with(
            &env,
            &circuit(&env),
            &verifier,
            &proposed,
            &steps,
            CLOSE_DEADLINE,
        );
        assert!(
            on_time.is_ok(),
            "the last ledger of the window still counts"
        );
    }

    #[test]
    fn test_a_challenge_the_verifier_rejects_leaves_the_proposal_alone() {
        let env = Env::default();
        let proposed = closing(&env, &Scripted::accepting());
        let rejecting = Scripted::rejecting();

        let result = challenge_state_channel_close_with(
            &env,
            &circuit(&env),
            &rejecting,
            &proposed,
            &chain(&env, 4, 2, &[60]),
            80,
        );

        assert_eq!(result.unwrap_err(), ZKError::VerificationFailed);
        assert_eq!(pending(&proposed).proposed_round, 1);
    }

    #[test]
    fn test_a_challenge_transition_submitted_in_the_future_fails() {
        let env = Env::default();
        let verifier = Scripted::accepting();
        let proposed = closing(&env, &verifier);
        let calls_before = verifier.calls();

        let result = challenge_state_channel_close_with(
            &env,
            &circuit(&env),
            &verifier,
            &proposed,
            &chain(&env, 4, 2, &[81]),
            80,
        );

        assert_eq!(result.unwrap_err(), ZKError::TransitionFromFuture);
        assert_eq!(verifier.calls(), calls_before);
    }

    #[test]
    fn test_challenge_needs_a_pending_close_and_an_open_channel() {
        let env = Env::default();
        let verifier = Scripted::accepting();
        let steps = chain(&env, 3, 1, &[40]);

        let none = challenge_state_channel_close_with(
            &env,
            &circuit(&env),
            &verifier,
            &open_channel(&env, OPEN_DEADLINE),
            &steps,
            NOW,
        );
        assert_eq!(none.unwrap_err(), ZKError::NoPendingClose);

        let closed = finalize_state_channel_close(&closing(&env, &verifier), 1_000).unwrap();
        let after = challenge_state_channel_close_with(
            &env,
            &circuit(&env),
            &verifier,
            &closed,
            &chain(&env, 4, 2, &[60]),
            1_001,
        );
        assert_eq!(after.unwrap_err(), ZKError::ChannelClosed);
    }

    #[test]
    fn test_the_close_window_can_outlast_the_open_time_deadline() {
        // The channel's open-time deadline is 100, but the close starts at 150
        // with a 100-ledger window. Transitions submitted after 100 are rejected
        // when applied directly, yet must still be provable inside the close
        // flow; otherwise no honest challenge could ever be made.
        let env = Env::default();
        let verifier = Scripted::accepting();
        let channel = open_channel(&env, OPEN_DEADLINE);
        let late_step = proven(&env, 3, 4, 1, 150);
        assert_eq!(
            apply_state_channel_transition(&channel, &late_step.transition).unwrap_err(),
            ZKError::DeadlineExpired
        );

        let started = start_state_channel_close_with(
            &env,
            &circuit(&env),
            &verifier,
            &channel,
            &[late_step],
            150,
            100,
        )
        .unwrap();
        assert_eq!(pending(&started).close_deadline, 250);

        let challenged = challenge_state_channel_close_with(
            &env,
            &circuit(&env),
            &verifier,
            &started,
            &chain(&env, 4, 2, &[220]),
            220,
        )
        .unwrap();
        assert_eq!(pending(&challenged).proposed_round, 2);

        // The deadline still bounds challenges.
        let too_late = challenge_state_channel_close_with(
            &env,
            &circuit(&env),
            &verifier,
            &challenged,
            &chain(&env, 5, 3, &[251]),
            251,
        );
        assert_eq!(too_late.unwrap_err(), ZKError::DeadlineExpired);
        assert!(finalize_state_channel_close(&challenged, 251).is_ok());
    }

    #[test]
    fn test_default_entry_points_use_the_real_groth16_verifier() {
        // The non-`_with` entry points must go through `verify_groth16`. A
        // verification key with too few input slots for the six public inputs is
        // rejected by that code, which an injected verifier would never notice.
        let env = Env::default();
        let channel = open_channel(&env, OPEN_DEADLINE);
        let wrong_arity = StateChannelCircuit::new(make_vk(&env, 3));

        let result = start_state_channel_close(
            &env,
            &wrong_arity,
            &channel,
            &chain(&env, 3, 1, &[40]),
            NOW,
            WINDOW,
        );

        assert_eq!(result.unwrap_err(), ZKError::InvalidVerificationKey);
    }

    #[test]
    fn test_verify_transition_with_uses_the_injected_verifier() {
        let env = Env::default();
        let channel = open_channel(&env, OPEN_DEADLINE);
        let step = proven(&env, 3, 4, 1, 40);
        let circuit = circuit(&env);

        let accepted = circuit.verify_transition_with(
            &env,
            &Scripted::accepting(),
            &step.proof,
            &channel,
            &step.transition,
        );
        let rejected = circuit.verify_transition_with(
            &env,
            &Scripted::rejecting(),
            &step.proof,
            &channel,
            &step.transition,
        );

        assert_eq!(accepted, Ok(true));
        assert_eq!(rejected, Ok(false));
    }
}
