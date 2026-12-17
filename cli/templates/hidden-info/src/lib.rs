//! {{crate_name}} - a Cougr game contract generated from the `{{template_id}}` template.
//!
//! Players take a seat at a table, then prove - without revealing a single card
//! - that the hand they hold was really dealt from the committed deck. The
//! contract never learns the hand: it checks a Groth16 proof against the public
//! commitments and counts the deals that verified.
//!
//! Demonstrates:
//!   - `circuits::hidden_cards` - pre-built hidden-card circuit spec
//!   - `zk::Groth16Proof` - proof submitted as a contract argument
//!   - `SorobanGame` - standard world load/save
//!   - `impl_soroban_game!` - wires the trait to a `#[contract]` struct

#![no_std]

pub mod components;
pub mod systems;
#[cfg(test)]
mod test;

use components::{
    dealer_key, deck_root_key, hand_key, seat_entity, seat_key, table_key, DealsVerified,
    TableConfig,
};
use systems::{validate_config, verify_deal, TableError};

use cougr_core::game::SorobanGame;
use cougr_core::impl_soroban_game;
use cougr_core::zk::Groth16Proof;
use soroban_sdk::{contract, contractimpl, Address, BytesN, Env};

#[contract]
#[derive(Clone)]
pub struct {{ContractName}};

// Generates `load_world` / `save_world` against the "world" instance-storage key.
impl_soroban_game!({{ContractName}}, "world");

#[contractimpl]
impl {{ContractName}} {
    /// Open a table once, with an authenticated dealer and fixed deck commitment.
    ///
    /// The configuration is frozen here: every later proof is checked against
    /// the circuit layout these two numbers select. A new round needs a new
    /// table: the circuit has no round input to distinguish repeated deals.
    pub fn init_table(
        env: Env,
        dealer: Address,
        deck_root: BytesN<32>,
        deck_size: u32,
        hand_size: u32,
    ) -> Result<TableConfig, TableError> {
        dealer.require_auth();
        if env.storage().instance().has(&table_key()) {
            return Err(TableError::AlreadyInitialised);
        }
        let config = TableConfig {
            deck_size,
            hand_size,
        };

        validate_config(&config)?;

        env.storage().instance().set(&dealer_key(), &dealer);
        env.storage().instance().set(&deck_root_key(), &deck_root);
        env.storage().instance().set(&table_key(), &config);
        Ok(config)
    }

    /// Take a seat at the table, returning the zero-based seat number.
    ///
    /// The seat number is what the circuit binds a hand to, so a player proves
    /// against the seat they joined with. Joining twice returns the same seat.
    pub fn join_table(env: Env, player: Address) -> u32 {
        player.require_auth();
        Self::require_table(&env);

        if let Some(seat) = Self::seat_of(env.clone(), player.clone()) {
            return seat;
        }

        let mut world = {{ContractName}}::load_world(&env);
        let entity = world.spawn_entity();
        world.set_typed(&env, entity, &DealsVerified { count: 0 });
        {{ContractName}}::save_world(&env, &world);

        let seat = entity - 1;
        env.storage()
            .instance()
            .set(&seat_key(&env, &player), &seat);
        seat
    }

    /// The seat `player` joined with, or `None` if they never sat down.
    pub fn seat_of(env: Env, player: Address) -> Option<u32> {
        env.storage().instance().get(&seat_key(&env, &player))
    }

    /// The frozen table configuration, or `None` before `init_table`.
    pub fn table(env: Env) -> Option<TableConfig> {
        env.storage().instance().get(&table_key())
    }

    /// Verify that `player`'s hand was dealt from the committed deck.
    ///
    /// Returns `false` for an invalid proof or an already verified seat.
    pub fn verify_deal(
        env: Env,
        player: Address,
        hand_commitment: BytesN<32>,
        proof: Groth16Proof,
    ) -> bool {
        player.require_auth();
        let config = Self::require_table(&env);
        let seat = Self::seat_of(env.clone(), player)
            .unwrap_or_else(|| panic!("player has not joined the table"));

        // Proof bytes can be re-randomized, and a different hand is still a
        // second deal. Guard the seat, not the proof or commitment's value.
        if env.storage().instance().has(&hand_key(seat)) {
            return false;
        }
        let deck_root = env.storage().instance().get(&deck_root_key()).unwrap();

        let verified = verify_deal(&env, &config, seat, &deck_root, &hand_commitment, &proof);
        if verified {
            env.storage()
                .instance()
                .set(&hand_key(seat), &hand_commitment);
            Self::record_deal(&env, seat);
        }
        verified
    }

    /// Whether `player` has proven their one deal: 0 or 1.
    pub fn deals_verified(env: Env, player: Address) -> u32 {
        let Some(seat) = Self::seat_of(env.clone(), player) else {
            return 0;
        };
        let world = {{ContractName}}::load_world(&env);
        world
            .get_typed::<DealsVerified>(&env, seat_entity(seat))
            .map(|deals| deals.count)
            .unwrap_or(0)
    }

    // ─── Internal helpers ─────────────────────────────────────────────────────

    fn require_table(env: &Env) -> TableConfig {
        env.storage()
            .instance()
            .get(&table_key())
            .unwrap_or_else(|| panic!("table not initialised"))
    }

    fn record_deal(env: &Env, seat: u32) {
        let mut world = {{ContractName}}::load_world(env);
        let entity = seat_entity(seat);
        world.set_typed(env, entity, &DealsVerified { count: 1 });
        {{ContractName}}::save_world(env, &world);
    }
}
