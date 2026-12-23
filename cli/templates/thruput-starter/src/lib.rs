#![cfg_attr(not(feature = "dev"), no_std)]

thruput_sdk::declare_mock_contract!();

mod implementation;

pub use implementation::DEFAULT_MOVE_BUDGET;
pub use implementation::{EAST, NORTH, SOUTH, WEST};
pub use implementation::{Entity, Moves, Position};
pub use implementation::{EntityMoved, EntitySpawned};
pub use implementation::{Error, {{ContractName}}, {{ContractName}}Client};
