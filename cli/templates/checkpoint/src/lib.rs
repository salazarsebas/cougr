//! {{crate_name}} - a Cougr game contract generated from the `checkpoint` template.
//!
//! For games that change faster than one transaction per move. The game runs
//! off chain; the contract only records periodic checkpoints (a tick index, an
//! opaque state hash and a score) and gives a challenger a fixed window of
//! ledgers to dispute the latest one before the player can finalise the result.
//!
//! This is a template default, not an arbiter: a dispute freezes the match and
//! nothing here resolves it. Read the README's known limitations before you
//! deploy it.
//!
//! The method names, argument types, return types and rejection codes are the
//! ones the checkpoint web client (`clients/checkpoint-web`) and the Godot
//! addon (`clients/godot`) already call, so both work against it unchanged.
//!
//! {{ContractName}}nstrates:
//!   - `impl_rich_component!` - a component holding an `Address`
//!   - `impl_component!` - fixed-size checkpoint and status state
//!   - `SorobanGame` - standard world load/save
//!   - `impl_soroban_game!` - wires the trait to a `#[contract]` struct
//!   - `env.ledger().sequence()` - a dispute window measured in ledgers

#![no_std]

pub mod components;
pub mod systems;
#[cfg(test)]
mod test;

use components::{MatchPlayer, MatchProgress, GAME_ENTITY, STATUS_DISPUTED, STATUS_FINALISED};
use systems::{validate_commit, validate_dispute, validate_finalize, validate_start, Rejection};

use cougr_core::game::SorobanGame;
use cougr_core::impl_soroban_game;
use cougr_core::simple_world::SimpleWorld;
use soroban_sdk::{contract, contractimpl, contracttype, symbol_short, Address, Env, Symbol};

// ─── API return types ─────────────────────────────────────────────────────────

/// Everything a client needs to render the match.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MatchState {
    pub player: Address,
    pub last_tick: u32,
    pub last_hash: u64,
    pub last_score: u32,
    /// `0` running, `1` finalised, `2` disputed.
    pub status: u32,
}

/// Result of a mutating call: whether it took effect, the resulting state, and
/// a short code (`ok`, or the reason it was rejected).
///
/// A rejected action is an ordinary successful transaction that returns
/// `success: false`, so a client can show the rejection without a trap.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActionResult {
    pub success: bool,
    pub match_state: MatchState,
    pub message: Symbol,
}

// ─── Contract ────────────────────────────────────────────────────────────────

#[contract]
#[derive(Clone)]
pub struct {{ContractName}};

// Generates `load_world` / `save_world` against the "world" instance-storage key.
impl_soroban_game!({{ContractName}}, "world");

#[contractimpl]
impl {{ContractName}} {
    /// Open the match for `player`, who must authorise the call.
    ///
    /// Rejected with `active` while a match is running or disputed; only a
    /// finalised match (or no match at all) frees the slot.
    pub fn start_match(env: Env, player: Address) -> ActionResult {
        player.require_auth();

        let world = {{ContractName}}::load_world(&env);
        let existing = world.get_typed::<MatchProgress>(&env, GAME_ENTITY);
        if let Err(rejection) = validate_start(existing.as_ref()) {
            return Self::rejected(&env, &world, &player, rejection);
        }

        // A fresh world, so nothing from a finalised match carries over.
        let mut world = SimpleWorld::new(&env);
        let entity = world.spawn_entity();
        debug_assert_eq!(entity, GAME_ENTITY);

        world.set_rich(
            &env,
            GAME_ENTITY,
            &MatchPlayer {
                player: player.clone(),
            },
        );
        world.set_typed(
            &env,
            GAME_ENTITY,
            &MatchProgress::opening(env.ledger().sequence()),
        );

        {{ContractName}}::save_world(&env, &world);
        Self::accepted(&env, &world, &player)
    }

    /// Record a checkpoint. Only the match player can commit, and `tick` must
    /// be greater than the last committed tick. Each commit restarts the
    /// dispute window.
    pub fn commit_checkpoint(
        env: Env,
        player: Address,
        tick: u32,
        state_hash: u64,
        score: u32,
    ) -> ActionResult {
        player.require_auth();

        let mut world = {{ContractName}}::load_world(&env);
        let Some((owner, mut progress)) = Self::read_match(&env, &world) else {
            return Self::rejected(&env, &world, &player, Rejection::NotRunning);
        };

        if let Err(rejection) = validate_commit(&progress, player == owner.player, tick) {
            return Self::rejected(&env, &world, &player, rejection);
        }

        progress.last_tick = tick;
        progress.last_hash = state_hash;
        progress.last_score = score;
        progress.commit_ledger = env.ledger().sequence();

        world.set_typed(&env, GAME_ENTITY, &progress);
        {{ContractName}}::save_world(&env, &world);
        Self::accepted(&env, &world, &player)
    }

    /// Dispute the committed checkpoint. `challenger` must authorise the call
    /// and must not be the match player. `tick` names the committed tick and
    /// `claimed_hash` the hash the challenger says the game produced there. A
    /// successful dispute freezes the match.
    pub fn dispute_checkpoint(
        env: Env,
        challenger: Address,
        tick: u32,
        claimed_hash: u64,
    ) -> ActionResult {
        challenger.require_auth();

        let mut world = {{ContractName}}::load_world(&env);
        let Some((owner, mut progress)) = Self::read_match(&env, &world) else {
            return Self::rejected(&env, &world, &challenger, Rejection::NotRunning);
        };

        if let Err(rejection) = validate_dispute(
            &progress,
            challenger == owner.player,
            tick,
            claimed_hash,
            env.ledger().sequence(),
        ) {
            return Self::rejected(&env, &world, &challenger, rejection);
        }

        progress.status = STATUS_DISPUTED;

        world.set_typed(&env, GAME_ENTITY, &progress);
        {{ContractName}}::save_world(&env, &world);
        Self::accepted(&env, &world, &challenger)
    }

    /// Close the match once the dispute window has passed without a dispute.
    /// Only the match player can finalise, and a disputed match never can.
    pub fn finalize_match(env: Env, player: Address) -> ActionResult {
        player.require_auth();

        let mut world = {{ContractName}}::load_world(&env);
        let Some((owner, mut progress)) = Self::read_match(&env, &world) else {
            return Self::rejected(&env, &world, &player, Rejection::NotRunning);
        };

        if let Err(rejection) =
            validate_finalize(&progress, player == owner.player, env.ledger().sequence())
        {
            return Self::rejected(&env, &world, &player, rejection);
        }

        progress.status = STATUS_FINALISED;

        world.set_typed(&env, GAME_ENTITY, &progress);
        {{ContractName}}::save_world(&env, &world);
        Self::accepted(&env, &world, &player)
    }

    /// Current state of the match. Panics if no match has been started.
    pub fn get_state(env: Env) -> MatchState {
        let world = {{ContractName}}::load_world(&env);
        match Self::read_match(&env, &world) {
            Some((owner, progress)) => Self::state_of(owner, progress),
            None => panic!("no match started"),
        }
    }

    // ─── Internal helpers ─────────────────────────────────────────────────────

    fn read_match(env: &Env, world: &SimpleWorld) -> Option<(MatchPlayer, MatchProgress)> {
        let owner = world.get_rich::<MatchPlayer>(env, GAME_ENTITY)?;
        let progress = world.get_typed::<MatchProgress>(env, GAME_ENTITY)?;
        Some((owner, progress))
    }

    fn state_of(owner: MatchPlayer, progress: MatchProgress) -> MatchState {
        MatchState {
            player: owner.player,
            last_tick: progress.last_tick,
            last_hash: progress.last_hash,
            last_score: progress.last_score,
            status: progress.status,
        }
    }

    /// The state a result carries. With no match stored there is no player to
    /// report, so it is an idle placeholder (finalised, all zeros) naming the
    /// caller: the slot is free.
    fn snapshot(env: &Env, world: &SimpleWorld, caller: &Address) -> MatchState {
        match Self::read_match(env, world) {
            Some((owner, progress)) => Self::state_of(owner, progress),
            None => MatchState {
                player: caller.clone(),
                last_tick: 0,
                last_hash: 0,
                last_score: 0,
                status: STATUS_FINALISED,
            },
        }
    }

    fn accepted(env: &Env, world: &SimpleWorld, caller: &Address) -> ActionResult {
        ActionResult {
            success: true,
            match_state: Self::snapshot(env, world, caller),
            message: symbol_short!("ok"),
        }
    }

    fn rejected(
        env: &Env,
        world: &SimpleWorld,
        caller: &Address,
        rejection: Rejection,
    ) -> ActionResult {
        let message = match rejection {
            Rejection::Active => symbol_short!("active"),
            Rejection::NotRunning => symbol_short!("notrun"),
            Rejection::NotPlayer => symbol_short!("notplay"),
            Rejection::OldTick => symbol_short!("oldtick"),
            Rejection::BadTick => symbol_short!("badtick"),
            Rejection::TooLate => symbol_short!("toolate"),
            Rejection::SameHash => symbol_short!("nohash"),
            Rejection::WindowOpen => symbol_short!("window"),
        };
        ActionResult {
            success: false,
            match_state: Self::snapshot(env, world, caller),
            message,
        }
    }
}
