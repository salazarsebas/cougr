//! {{crate_name}}: a Cougr game contract generated from the `{{template_id}}` template.
//!
//! Real-time games cannot put every frame on chain. This contract demonstrates
//! the honest alternative described in `docs/ONCHAIN_OFFCHAIN_BOUNDARY.md`:
//! simulate off chain, commit a state hash and score on chain at periodic
//! checkpoints, and allow a dispute window before a result is finalised. It
//! implements the API that `clients/checkpoint-web` and the Godot
//! `cougr_checkpoint` addon already call.
//!
//! Demonstrates:
//!   - `impl_rich_component!`: a component holding an `Address` field
//!   - `SorobanGame`: standard world load/save
//!   - `impl_soroban_game!`: wires the trait to a `#[contract]` struct
//!   - Rejected actions returning `ActionResult` instead of panicking

#![no_std]

pub mod components;
pub mod systems;
#[cfg(test)]
mod test;

use components::{MatchRecord, MATCH_ENTITY, STATUS_DISPUTED, STATUS_FINALISED, STATUS_RUNNING};
use systems::{
    validate_commit, validate_dispute, validate_finalize, CommitError, DisputeError, FinalizeError,
};

use cougr_core::game::SorobanGame;
use cougr_core::impl_soroban_game;
use cougr_core::simple_world::SimpleWorld;
use soroban_sdk::{contract, contractimpl, contracttype, symbol_short, Address, Env, Symbol};

// ─── API return types ─────────────────────────────────────────────────────────

/// Everything a client needs to track the match.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MatchState {
    pub player: Address,
    pub last_tick: u32,
    /// Opaque u64 state hash; the contract only compares it, never interprets it.
    pub last_hash: u64,
    pub last_score: u32,
    /// One of `STATUS_RUNNING`, `STATUS_FINALISED`, `STATUS_DISPUTED`.
    pub status: u32,
}

/// Result of a `start_match`, `commit_checkpoint`, `dispute_checkpoint`, or
/// `finalize_match` call: whether it succeeded, the resulting state, and a
/// short reason code on rejection.
///
/// Rejections come back as `success: false` with a `message` code rather than
/// a trap, so a client can show the rejection without losing the match state.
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
    /// Open a new match. The caller becomes the only address allowed to commit
    /// checkpoints and finalise.
    ///
    /// Requires `player`'s authorization. Refuses to overwrite a match that is
    /// still `STATUS_RUNNING` or `STATUS_DISPUTED`; call again only after the
    /// match has been `STATUS_FINALISED` (or when no match exists yet).
    pub fn start_match(env: Env, player: Address) -> ActionResult {
        player.require_auth();

        let world = {{ContractName}}::load_world(&env);
        if let Some(record) = world.get_rich::<MatchRecord>(&env, MATCH_ENTITY) {
            if record.status != STATUS_FINALISED {
                return Self::rejected(&env, &world, symbol_short!("open"));
            }
        }

        let mut world = SimpleWorld::new(&env);
        let entity = world.spawn_entity();
        debug_assert_eq!(entity, MATCH_ENTITY);

        let record = MatchRecord {
            player: player.clone(),
            has_checkpoint: false,
            last_tick: 0,
            last_hash: 0,
            last_score: 0,
            committed_at_ledger: env.ledger().sequence(),
            status: STATUS_RUNNING,
        };
        world.set_rich(&env, MATCH_ENTITY, &record);

        {{ContractName}}::save_world(&env, &world);
        ActionResult {
            success: true,
            match_state: Self::read_state(&env, &world),
            message: symbol_short!("ok"),
        }
    }

    /// Commit a checkpoint: record the tick index, state hash, and score for a
    /// batch of off-chain simulation ticks.
    ///
    /// Requires `player`'s authorization; `player` must be the match player.
    /// The tick must be strictly greater than the last committed tick and the
    /// match must be running.
    pub fn commit_checkpoint(
        env: Env,
        player: Address,
        tick: u32,
        state_hash: u64,
        score: u32,
    ) -> ActionResult {
        player.require_auth();

        let mut world = {{ContractName}}::load_world(&env);
        let record = Self::record(&env, &world);

        if player != record.player {
            return Self::rejected(&env, &world, symbol_short!("notplay"));
        }

        if let Err(err) = validate_commit(&record, tick) {
            let msg = match err {
                CommitError::MatchNotRunning => symbol_short!("notrun"),
                CommitError::TickNotMonotone => symbol_short!("oldtick"),
            };
            return Self::rejected(&env, &world, msg);
        }

        let new_record = MatchRecord {
            has_checkpoint: true,
            last_tick: tick,
            last_hash: state_hash,
            last_score: score,
            committed_at_ledger: env.ledger().sequence(),
            ..record
        };
        world.set_rich(&env, MATCH_ENTITY, &new_record);
        {{ContractName}}::save_world(&env, &world);

        ActionResult {
            success: true,
            match_state: Self::read_state(&env, &world),
            message: symbol_short!("ok"),
        }
    }

    /// Dispute the last committed checkpoint.
    ///
    /// Requires `challenger`'s authorization. The challenger must not be the
    /// match player, must name the committed tick, must supply a hash that
    /// differs from the committed one, and must arrive before the dispute
    /// window (`DISPUTE_WINDOW_LEDGERS` ledgers from the commit) closes. A
    /// successful dispute marks the match `STATUS_DISPUTED`, which cannot be
    /// finalised.
    pub fn dispute_checkpoint(
        env: Env,
        challenger: Address,
        tick: u32,
        claimed_hash: u64,
    ) -> ActionResult {
        challenger.require_auth();

        let mut world = {{ContractName}}::load_world(&env);
        let record = Self::record(&env, &world);

        if let Err(err) = validate_dispute(
            &record,
            &challenger,
            tick,
            env.ledger().sequence(),
            claimed_hash,
        ) {
            let msg = match err {
                DisputeError::MatchNotRunning => symbol_short!("notrun"),
                DisputeError::OwnMatch => symbol_short!("notplay"),
                DisputeError::TickMismatch => symbol_short!("badtick"),
                DisputeError::WindowClosed => symbol_short!("toolate"),
                DisputeError::HashMatches => symbol_short!("nohash"),
            };
            return Self::rejected(&env, &world, msg);
        }

        let disputed_record = MatchRecord {
            status: STATUS_DISPUTED,
            ..record
        };
        world.set_rich(&env, MATCH_ENTITY, &disputed_record);
        {{ContractName}}::save_world(&env, &world);

        ActionResult {
            success: true,
            match_state: Self::read_state(&env, &world),
            message: symbol_short!("disputed"),
        }
    }

    /// Finalise the match once the dispute window has closed.
    ///
    /// Requires `player`'s authorization; `player` must be the match player.
    /// Locks the last committed score; no further checkpoints or disputes are
    /// accepted. A disputed match cannot be finalised.
    pub fn finalize_match(env: Env, player: Address) -> ActionResult {
        player.require_auth();

        let mut world = {{ContractName}}::load_world(&env);
        let record = Self::record(&env, &world);

        if player != record.player {
            return Self::rejected(&env, &world, symbol_short!("notplay"));
        }

        if let Err(err) = validate_finalize(&record, env.ledger().sequence()) {
            let msg = match err {
                FinalizeError::MatchNotRunning => symbol_short!("notrun"),
                FinalizeError::WindowStillOpen => symbol_short!("window"),
            };
            return Self::rejected(&env, &world, msg);
        }

        let final_record = MatchRecord {
            status: STATUS_FINALISED,
            ..record
        };
        world.set_rich(&env, MATCH_ENTITY, &final_record);
        {{ContractName}}::save_world(&env, &world);

        ActionResult {
            success: true,
            match_state: Self::read_state(&env, &world),
            message: symbol_short!("ok"),
        }
    }

    /// Current match state. Panics if `start_match` has never been called.
    pub fn get_state(env: Env) -> MatchState {
        let world = {{ContractName}}::load_world(&env);
        Self::read_state(&env, &world)
    }

    // ─── Internal helpers ─────────────────────────────────────────────────────

    fn record(env: &Env, world: &SimpleWorld) -> MatchRecord {
        world
            .get_rich::<MatchRecord>(env, MATCH_ENTITY)
            .unwrap_or_else(|| panic!("match not initialised"))
    }

    fn read_state(env: &Env, world: &SimpleWorld) -> MatchState {
        let record = Self::record(env, world);
        MatchState {
            player: record.player,
            last_tick: record.last_tick,
            last_hash: record.last_hash,
            last_score: record.last_score,
            status: record.status,
        }
    }

    fn rejected(env: &Env, world: &SimpleWorld, message: Symbol) -> ActionResult {
        ActionResult {
            success: false,
            match_state: Self::read_state(env, world),
            message,
        }
    }
}
