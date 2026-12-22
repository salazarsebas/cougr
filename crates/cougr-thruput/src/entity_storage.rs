//! Bounded entity and component storage for Thruput contracts.
//!
//! Embed [`EntityStorage`] in a contract's storage struct through
//! `Node<EntityStorage>`:
//!
//! ```ignore
//! #[derive(Debug)]
//! #[thruput_sdk::storage]
//! pub struct Game {
//!     entities: thruput_sdk::storage::Node<EntityStorage>,
//! }
//! ```
//!
//! Three rules shape the design, all from how Thruput executes a block:
//!
//! * Every transaction in a block reads the same committed snapshot, and
//!   concurrent writes of the same value to a `Value` commute. A plain
//!   read-increment-write id counter would hand the same id to two spawns
//!   in one block, so [`spawn`](EntityStorage::spawn) allocates ids with an
//!   exclusive write. That allows one spawn transaction per adapter per
//!   block; a second one is excluded from the block and can retry in the
//!   next. Spawning several entities inside one transaction still works,
//!   because the exclusive lock is held by that transaction.
//! * The contract pays a storage deposit for every entry, so live entities
//!   are capped by `max_entities`, components per entity by
//!   `max_components_per_entity`, and one component's encoded size by
//!   [`MAX_COMPONENT_BYTES`]. Caps are checked before any new entry is
//!   written. `remove` and `despawn` delete their entries, which returns
//!   the deposit.
//! * Thruput `Map`s cannot enumerate their keys, so each entity has a
//!   bounded record listing the component type ids it holds. `despawn`
//!   walks that record and deletes every component entry; without it the
//!   entries could not be found again.
//!
//! Component entries live in a nested map,
//! `Map<entity_id, Map<type_id, Bytestring>>`, so each entity is its own
//! conflict domain: writes to different entities, or to different
//! components of one entity, do not conflict with each other. The
//! per-entity record is the one shared write when a component type is
//! first added to or removed from an entity.

use alloc::vec::Vec;

use thruput_sdk::storage::{Bytestring, Map, Value};
use thruput_sdk::{NoneIfMissing, contract_type};

use crate::component::{ComponentTypeId, ThruputComponent};
use crate::error::{CougrThruputError, CougrThruputResult};

/// Largest encoded component this adapter will store, in bytes.
///
/// Together with the entity and component caps this bounds the storage one
/// adapter can ever hold: `max_entities * max_components_per_entity`
/// entries of at most this size, plus one small record per entity.
pub const MAX_COMPONENT_BYTES: usize = 1024;

/// Largest `max_components_per_entity` accepted by
/// [`initialize`](EntityStorage::initialize). The per-entity record is read
/// and rewritten when a component type is added or removed, and walked on
/// despawn, so it stays short on purpose.
pub const MAX_COMPONENTS_PER_ENTITY: u32 = 64;

/// Bounds set once at initialization.
#[contract_type]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EntityStorageConfig {
    /// Maximum number of live entities.
    pub max_entities: u32,
    /// Maximum number of distinct component types on one entity.
    pub max_components_per_entity: u32,
}

/// Entity and component storage, embeddable in a `#[thruput_sdk::storage]`
/// struct as `Node<EntityStorage>`.
#[derive(Debug)]
#[thruput_sdk::storage]
pub struct EntityStorage {
    config: Value<EntityStorageConfig>,
    next_entity_id: Value<u32>,
    live_entities: Value<u32>,
    /// Per-entity record of held component type ids, capped at
    /// `max_components_per_entity`. An entity is alive exactly when it has
    /// a record here, including a freshly spawned entity with no
    /// components yet (an empty record).
    records: Map<u32, Value<Vec<ComponentTypeId>>>,
    /// Component bytes by entity id, then component type id.
    components: Map<u32, Map<ComponentTypeId, Bytestring>>,
}

impl EntityStorage {
    /// Sets the storage bounds. Call once, before any other method.
    ///
    /// Both bounds must be non-zero and `max_components_per_entity` must
    /// not exceed [`MAX_COMPONENTS_PER_ENTITY`]. Nothing is allocated for
    /// entities here; the caps are enforced by `spawn` and `set` before
    /// they write new entries.
    pub fn initialize(
        &mut self,
        max_entities: u32,
        max_components_per_entity: u32,
    ) -> CougrThruputResult<()> {
        if self.config.try_get().none_if_missing().is_some() {
            return Err(CougrThruputError::AlreadyInitialized);
        }
        if max_entities == 0
            || max_components_per_entity == 0
            || max_components_per_entity > MAX_COMPONENTS_PER_ENTITY
        {
            return Err(CougrThruputError::InvalidConfiguration);
        }
        self.config.set_exclusive(&EntityStorageConfig {
            max_entities,
            max_components_per_entity,
        });
        self.next_entity_id.set_exclusive(&1);
        self.live_entities.set_exclusive(&0);
        Ok(())
    }

    /// The configured bounds, or `None` before `initialize`.
    pub fn config(&self) -> Option<EntityStorageConfig> {
        self.config.try_get().none_if_missing()
    }

    /// Number of live entities.
    pub fn entity_count(&self) -> u32 {
        self.live_entities.try_get().none_if_missing().unwrap_or(0)
    }

    /// Whether `entity` was spawned and has not been despawned.
    pub fn is_alive(&self, entity: u32) -> bool {
        self.record(entity).is_some()
    }

    /// Spawns an entity and returns its id. Ids start at 1 and are never
    /// reused, so a despawned id stays dead.
    ///
    /// The id is allocated with an exclusive write to the counter, so two
    /// spawn transactions in one block cannot both land with the same id:
    /// one is excluded and retries next block. The live count is written
    /// exclusively too, which keeps the `max_entities` check honest against
    /// a concurrent spawn or despawn in the same block.
    ///
    /// Fails with [`EntityLimitReached`](CougrThruputError::EntityLimitReached)
    /// before allocating anything when the cap is already reached.
    pub fn spawn(&mut self) -> CougrThruputResult<u32> {
        let config = self.require_config()?;
        let live = self.entity_count();
        if live >= config.max_entities {
            return Err(CougrThruputError::EntityLimitReached);
        }
        let id = self.next_entity_id.try_get().none_if_missing().unwrap_or(1);
        let next = id.checked_add(1).ok_or(CougrThruputError::StorageError)?;
        let new_live = live.checked_add(1).ok_or(CougrThruputError::StorageError)?;
        self.next_entity_id.set_exclusive(&next);
        self.live_entities.set_exclusive(&new_live);
        self.records.at_mut(&id).set(&Vec::new());
        Ok(id)
    }

    /// Despawns `entity`, deleting every component entry it holds and its
    /// record, which returns their storage deposits.
    ///
    /// Fails with [`EntityNotFound`](CougrThruputError::EntityNotFound) for
    /// an entity that was never spawned or is already despawned.
    pub fn despawn(&mut self, entity: u32) -> CougrThruputResult<()> {
        self.require_config()?;
        let record = self
            .record(entity)
            .ok_or(CougrThruputError::EntityNotFound)?;
        let live = self.entity_count();
        let new_live = live.checked_sub(1).ok_or(CougrThruputError::StorageError)?;
        for type_id in &record {
            self.components.at_mut(&entity).delete_at(type_id);
        }
        self.records.delete_at(&entity);
        self.live_entities.set_exclusive(&new_live);
        Ok(())
    }

    /// Stores `component` on `entity`, replacing any previous component of
    /// the same type.
    ///
    /// Fails with [`EntityNotFound`](CougrThruputError::EntityNotFound) if
    /// the entity is dead, and with
    /// [`TooManyComponents`](CougrThruputError::TooManyComponents), before
    /// allocating the new entry, if this is a new component type and the
    /// entity is already at its cap. Replacing an existing type never
    /// counts against the cap.
    pub fn set<C: ThruputComponent>(
        &mut self,
        entity: u32,
        component: &C,
    ) -> CougrThruputResult<()> {
        self.set_bytes(entity, C::TYPE_ID, &component.encode()?)
    }

    /// Byte-level form of [`set`](Self::set), for callers that already hold
    /// encoded component data.
    pub fn set_bytes(
        &mut self,
        entity: u32,
        type_id: ComponentTypeId,
        bytes: &[u8],
    ) -> CougrThruputResult<()> {
        let config = self.require_config()?;
        if bytes.len() > MAX_COMPONENT_BYTES {
            return Err(CougrThruputError::InvalidDataLength);
        }
        let mut record = self
            .record(entity)
            .ok_or(CougrThruputError::EntityNotFound)?;
        let is_new_type = !record.contains(&type_id);
        if is_new_type {
            let held = u32::try_from(record.len()).map_err(|_| CougrThruputError::StorageError)?;
            if held >= config.max_components_per_entity {
                return Err(CougrThruputError::TooManyComponents);
            }
        }
        self.components.at_mut(&entity).at_mut(&type_id).set(bytes);
        if is_new_type {
            record.push(type_id);
            self.records.at_mut(&entity).set(&record);
        }
        Ok(())
    }

    /// Reads a component from `entity`, or `None` if the entity is dead or
    /// does not hold that component type.
    pub fn get<C: ThruputComponent>(&self, entity: u32) -> CougrThruputResult<Option<C>> {
        match self.get_bytes(entity, C::TYPE_ID) {
            Some(bytes) => Ok(Some(C::decode(&bytes)?)),
            None => Ok(None),
        }
    }

    /// Byte-level form of [`get`](Self::get).
    pub fn get_bytes(&self, entity: u32, type_id: ComponentTypeId) -> Option<Vec<u8>> {
        if !self.is_alive(entity) {
            return None;
        }
        self.components
            .at(&entity)
            .at(&type_id)
            .try_get()
            .none_if_missing()
            .map(|bytes| bytes.into_vec())
    }

    /// Whether `entity` currently holds a component of this type.
    pub fn has<C: ThruputComponent>(&self, entity: u32) -> bool {
        self.has_bytes(entity, C::TYPE_ID)
    }

    /// Byte-level form of [`has`](Self::has).
    pub fn has_bytes(&self, entity: u32, type_id: ComponentTypeId) -> bool {
        match self.record(entity) {
            Some(record) => {
                record.contains(&type_id) && self.components.at(&entity).at(&type_id).exists()
            }
            None => false,
        }
    }

    /// Number of component types `entity` holds, or `None` if it is dead.
    pub fn component_count(&self, entity: u32) -> Option<u32> {
        self.record(entity)
            .and_then(|record| u32::try_from(record.len()).ok())
    }

    /// Removes one component from `entity`, deleting its entry so the
    /// deposit is returned.
    ///
    /// Fails with [`EntityNotFound`](CougrThruputError::EntityNotFound) if
    /// the entity is dead and
    /// [`ComponentNotFound`](CougrThruputError::ComponentNotFound) if it
    /// does not hold that type.
    pub fn remove<C: ThruputComponent>(&mut self, entity: u32) -> CougrThruputResult<()> {
        self.remove_bytes(entity, C::TYPE_ID)
    }

    /// Byte-level form of [`remove`](Self::remove).
    pub fn remove_bytes(
        &mut self,
        entity: u32,
        type_id: ComponentTypeId,
    ) -> CougrThruputResult<()> {
        self.require_config()?;
        let mut record = self
            .record(entity)
            .ok_or(CougrThruputError::EntityNotFound)?;
        let position = record
            .iter()
            .position(|held| *held == type_id)
            .ok_or(CougrThruputError::ComponentNotFound)?;
        self.components.at_mut(&entity).delete_at(&type_id);
        record.remove(position);
        self.records.at_mut(&entity).set(&record);
        Ok(())
    }

    fn require_config(&self) -> CougrThruputResult<EntityStorageConfig> {
        self.config().ok_or(CougrThruputError::NotInitialized)
    }

    fn record(&self, entity: u32) -> Option<Vec<ComponentTypeId>> {
        self.records.at(&entity).try_get().none_if_missing()
    }
}
