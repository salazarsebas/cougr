//! Fixture contract exercising the entity storage adapter.
//!
//! This is not a game. It is the smallest contract that embeds
//! [`EntityStorage`] the way a game would, so the native and RV32 tests can
//! drive spawn, set, get, remove and despawn through real contract calls,
//! including same-block transactions. A game contract would keep its own
//! methods and call the same adapter API.

use alloc::vec::Vec;

use thruput_sdk::storage::Node;
use thruput_sdk::{contract, throw};

use crate::component::ThruputComponent;
use crate::entity_storage::EntityStorage;
use crate::error::{CougrThruputError, CougrThruputResult};

/// Fixture component, mirroring `cougr-core`'s `Position`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Position {
    pub x: i32,
    pub y: i32,
}

impl ThruputComponent for Position {
    const TYPE_ID: u32 = 1;

    fn encode(&self) -> CougrThruputResult<Vec<u8>> {
        let mut bytes = Vec::with_capacity(8);
        bytes.extend_from_slice(&self.x.to_le_bytes());
        bytes.extend_from_slice(&self.y.to_le_bytes());
        Ok(bytes)
    }

    fn decode(bytes: &[u8]) -> CougrThruputResult<Self> {
        let bytes: &[u8; 8] = bytes
            .try_into()
            .map_err(|_| CougrThruputError::InvalidDataLength)?;
        Ok(Self {
            x: i32::from_le_bytes(bytes[0..4].try_into().unwrap()),
            y: i32::from_le_bytes(bytes[4..8].try_into().unwrap()),
        })
    }
}

/// Fixture component, mirroring `cougr-core`'s `Velocity`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Velocity {
    pub x: i32,
    pub y: i32,
}

impl ThruputComponent for Velocity {
    const TYPE_ID: u32 = 2;

    fn encode(&self) -> CougrThruputResult<Vec<u8>> {
        Position {
            x: self.x,
            y: self.y,
        }
        .encode()
    }

    fn decode(bytes: &[u8]) -> CougrThruputResult<Self> {
        let position = Position::decode(bytes)?;
        Ok(Self {
            x: position.x,
            y: position.y,
        })
    }
}

/// Fixture component with a single counter value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Health {
    pub current: u32,
}

impl ThruputComponent for Health {
    const TYPE_ID: u32 = 3;

    fn encode(&self) -> CougrThruputResult<Vec<u8>> {
        Ok(self.current.to_le_bytes().to_vec())
    }

    fn decode(bytes: &[u8]) -> CougrThruputResult<Self> {
        let bytes: &[u8; 4] = bytes
            .try_into()
            .map_err(|_| CougrThruputError::InvalidDataLength)?;
        Ok(Self {
            current: u32::from_le_bytes(*bytes),
        })
    }
}

/// Fixture contract holding one entity storage adapter.
#[derive(Debug)]
#[thruput_sdk::storage]
pub struct CougrThruputFixture {
    entities: Node<EntityStorage>,
}

fn unwrap_or_throw<T>(result: CougrThruputResult<T>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => throw(error),
    }
}

#[contract(throws = CougrThruputError)]
impl CougrThruputFixture {
    /// Sets the adapter bounds. Call once after deploying.
    pub fn initialize(&mut self, max_entities: u32, max_components_per_entity: u32) {
        unwrap_or_throw(
            self.entities
                .initialize(max_entities, max_components_per_entity),
        )
    }

    /// Spawns an entity and returns its id.
    pub fn spawn(&mut self) -> u32 {
        unwrap_or_throw(self.entities.spawn())
    }

    /// Despawns an entity and deletes all of its components.
    pub fn despawn(&mut self, entity: u32) {
        unwrap_or_throw(self.entities.despawn(entity))
    }

    /// Number of live entities.
    #[contract(effect = "readOnly")]
    pub fn entity_count(&self) -> u32 {
        self.entities.entity_count()
    }

    /// Whether the entity is alive.
    #[contract(effect = "readOnly")]
    pub fn is_alive(&self, entity: u32) -> bool {
        self.entities.is_alive(entity)
    }

    /// Number of component types the entity holds.
    #[contract(effect = "readOnly")]
    pub fn component_count(&self, entity: u32) -> Option<u32> {
        self.entities.component_count(entity)
    }

    /// Stores a raw `u32` payload under an arbitrary component type id.
    /// Tests use this to fill an entity up to its component cap.
    pub fn set_raw(&mut self, entity: u32, type_id: u32, value: u32) {
        unwrap_or_throw(
            self.entities
                .set_bytes(entity, type_id, &value.to_le_bytes()),
        )
    }

    /// Reads a raw `u32` payload stored with `set_raw`.
    #[contract(effect = "readOnly")]
    pub fn get_raw(&self, entity: u32, type_id: u32) -> Option<u32> {
        self.entities
            .get_bytes(entity, type_id)
            .and_then(|bytes| <[u8; 4]>::try_from(bytes.as_slice()).ok())
            .map(u32::from_le_bytes)
    }

    /// Whether the entity holds a component of this type id.
    #[contract(effect = "readOnly")]
    pub fn has_component(&self, entity: u32, type_id: u32) -> bool {
        self.entities.has_bytes(entity, type_id)
    }

    /// Removes a component by type id.
    pub fn remove_component(&mut self, entity: u32, type_id: u32) {
        unwrap_or_throw(self.entities.remove_bytes(entity, type_id))
    }

    pub fn set_position(&mut self, entity: u32, x: i32, y: i32) {
        unwrap_or_throw(self.entities.set(entity, &Position { x, y }))
    }

    #[contract(effect = "readOnly")]
    pub fn get_position(&self, entity: u32) -> Option<(i32, i32)> {
        unwrap_or_throw(self.entities.get::<Position>(entity))
            .map(|position| (position.x, position.y))
    }

    pub fn set_velocity(&mut self, entity: u32, x: i32, y: i32) {
        unwrap_or_throw(self.entities.set(entity, &Velocity { x, y }))
    }

    #[contract(effect = "readOnly")]
    pub fn get_velocity(&self, entity: u32) -> Option<(i32, i32)> {
        unwrap_or_throw(self.entities.get::<Velocity>(entity))
            .map(|velocity| (velocity.x, velocity.y))
    }

    pub fn set_health(&mut self, entity: u32, current: u32) {
        unwrap_or_throw(self.entities.set(entity, &Health { current }))
    }

    #[contract(effect = "readOnly")]
    pub fn get_health(&self, entity: u32) -> Option<u32> {
        unwrap_or_throw(self.entities.get::<Health>(entity)).map(|health| health.current)
    }

    /// Every error variant's numeric code, in declaration order. Tests pin
    /// these so the codes shared with `cougr-core` cannot drift.
    #[contract(effect = "readOnly")]
    pub fn error_codes(&self) -> [u32; 12] {
        [
            CougrThruputError::EntityNotFound as u32,
            CougrThruputError::ComponentNotFound as u32,
            CougrThruputError::DeserializationFailed as u32,
            CougrThruputError::InvalidDataLength as u32,
            CougrThruputError::IndexOutOfBounds as u32,
            CougrThruputError::ResourceNotFound as u32,
            CougrThruputError::StorageError as u32,
            CougrThruputError::EntityLimitReached as u32,
            CougrThruputError::TooManyComponents as u32,
            CougrThruputError::NotInitialized as u32,
            CougrThruputError::AlreadyInitialized as u32,
            CougrThruputError::InvalidConfiguration as u32,
        ]
    }
}
