//! `cougr-thruput`: Cougr's entity and component storage base for Thruput,
//! SDF's parallel-execution technology preview on its own FutureNet.
//!
//! This crate is separate from `cougr-core` on purpose. `cougr-core` is
//! built on Soroban host types (`Env`, `Symbol`, `Bytes`) and stays
//! unchanged; Thruput contracts are RV32 guests with no `Env`, where
//! storage is declared as typed struct fields and every transaction in a
//! block reads the same committed snapshot. What carries over is the shape:
//! entity ids, a component trait with a type id and byte encode/decode,
//! and the `CougrError` names and codes. What does not is everything that
//! needs the Soroban host, plus the query engine, scheduler and events
//! layer, which stay in `cougr-core` for now.
//!
//! The centre of the crate is [`EntityStorage`], a bounded,
//! conflict-safe storage adapter a game contract embeds as a field. See
//! its docs for the id allocation, component record and storage-bound
//! rules, and the crate README for how this mirrors `cougr-core`.

#![cfg_attr(not(feature = "dev"), no_std)]

extern crate alloc;

thruput_sdk::declare_mock_contract!();

mod component;
mod entity_storage;
mod error;
mod implementation;

pub use component::{ComponentTypeId, ThruputComponent};
pub use entity_storage::{
    EntityStorage, EntityStorageConfig, MAX_COMPONENT_BYTES, MAX_COMPONENTS_PER_ENTITY,
};
pub use error::{CougrThruputError, CougrThruputResult};
pub use implementation::{
    CougrThruputFixture, CougrThruputFixtureClient, Health, Position, Velocity,
};
