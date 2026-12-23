// {{module_name}}, ported to Thruput.
//
// A player calls `spawn` to enter the world and receives an entity ID. The
// caller owns that entity, and only the owner can walk it with `move_entity`
// in one of four directions. Every position change emits a typed event so
// off-chain clients can track movement without polling.
//
// The port uses `thruput-sdk` directly and does not depend on `cougr-core`.
// The README lists each difference from the Soroban example and its reason.

use thruput_sdk::storage::{Map, Value};
use thruput_sdk::*;

// ─── Errors ───────────────────────────────────────────────────────────────────

/// The first three codes match `GameError` in the Soroban example.
#[contract_exception]
pub enum Error {
    EntityNotFound = 1,
    NoMovesRemaining = 2,
    InvalidDirection = 3,
    NotOwner = 4,
    EntityLimitReached = 5,
    AlreadyInitialized = 6,
}

// ─── State ────────────────────────────────────────────────────────────────────

/// World-space position of an entity.
#[contract_type]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Position {
    pub x: i32,
    pub y: i32,
}

/// Remaining move budget and last direction taken.
#[contract_type]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Moves {
    pub remaining: u32,
    pub last_direction: u32,
}

/// Everything the contract stores for one entity. It is one storage entry, so
/// a spawn pays one deposit per entity and a move is one exclusive write.
#[contract_type]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entity {
    pub owner: ContractAddress,
    pub position: Position,
    pub moves: Moves,
}

// ─── Events ───────────────────────────────────────────────────────────────────

// Topic 0 of every derived event is its signature, which the SDK makes from
// the package name, the package version, and the type name. Topic 1 is the
// entity ID, so an indexer can follow one entity. The other fields are the
// payload.

/// Emitted by `spawn`. The entity starts at `(x, y)`, the world origin.
#[derive(Event, Clone, Debug)]
pub struct EntitySpawned {
    #[topic]
    pub entity_id: u32,
    pub owner: ContractAddress,
    pub x: i32,
    pub y: i32,
}

/// Emitted by `move_entity`. `(x, y)` is the position after the move.
#[derive(Event, Clone, Debug)]
pub struct EntityMoved {
    #[topic]
    pub entity_id: u32,
    pub x: i32,
    pub y: i32,
    pub direction: u32,
    pub remaining: u32,
}

// ─── Direction constants ──────────────────────────────────────────────────────

pub const NORTH: u32 = 0; // +y
pub const EAST: u32 = 1; // +x
pub const SOUTH: u32 = 2; // -y
pub const WEST: u32 = 3; // -x

pub const DEFAULT_MOVE_BUDGET: u32 = 1_000;

// ─── Contract ─────────────────────────────────────────────────────────────────

#[derive(Debug)]
#[thruput_sdk::storage]
pub struct {{ContractName}} {
    /// The most entities that can ever spawn. Set once by `initialize`.
    max_entities: Value<u32>,
    /// How many entities have spawned. Entity IDs are `1..=entity_count`.
    entity_count: Value<u32>,
    /// One entry per entity. Each key is a separate storage location, so
    /// moves of different entities never conflict.
    entities: Map<u32, Value<Entity>>,
}

#[contract(throws = Error, emits(EntitySpawned, EntityMoved))]
impl {{ContractName}} {
    /// Sets the most entities that can ever spawn. Deploy and initialize in
    /// one transaction (`thruput deploy --init initialize`), so no one else
    /// can choose the limit first. A second call throws.
    ///
    /// The limit bounds the storage that callers can make the contract pay
    /// for: at most `max_entities` entity entries. Until `initialize` runs
    /// the limit reads as 0 and every `spawn` is refused.
    pub fn initialize(&mut self, max_entities: u32) {
        ensure(
            self.max_entities.try_get().none_if_missing().is_none(),
            Error::AlreadyInitialized,
        );
        self.max_entities.set_exclusive(&max_entities);
    }

    /// Spawn a new entity at the world origin, owned by the caller.
    ///
    /// Returns the entity ID that the caller must pass to subsequent calls.
    /// Emits `EntitySpawned` so indexers register the spawn. Throws
    /// `EntityLimitReached` once `max_entities` entities exist.
    ///
    /// At most one transaction that spawns lands in a block. The others are
    /// excluded and can be sent again.
    pub fn spawn(&mut self) -> u32 {
        // Refuse past the limit before any write, so a refused spawn
        // allocates no storage.
        let count = self.entity_count();
        ensure(count < self.max_entities(), Error::EntityLimitReached);

        // `count < max_entities <= u32::MAX`, so this cannot overflow. It is
        // checked anyway, because release guest builds wrap silently.
        let entity_id = count.checked_add(1).unwrap();

        // Every spawn in a block reads the same committed count. With a
        // plain `set`, two spawns would write the same next ID, both would
        // land, and both callers would get the same entity. The exclusive
        // write lets one transaction change the count in each block and
        // excludes the others.
        self.entity_count.set_exclusive(&entity_id);

        // The immediate caller owns the entity.
        let owner = get_caller();
        let position = Position { x: 0, y: 0 };
        self.entities.at_mut_exclusive(&entity_id).set(&Entity {
            owner,
            position,
            moves: Moves {
                remaining: DEFAULT_MOVE_BUDGET,
                last_direction: NORTH,
            },
        });

        log_event(&EntitySpawned {
            entity_id,
            owner,
            x: position.x,
            y: position.y,
        });

        entity_id
    }

    /// Move an entity one step in the given direction.
    ///
    /// Directions: `0` = North (+y), `1` = East (+x), `2` = South (-y),
    /// `3` = West (-x).
    ///
    /// Emits `EntityMoved` on success. Throws if the direction is invalid,
    /// the entity does not exist, the caller is not its owner, or it has no
    /// moves remaining.
    ///
    /// At most one transaction that moves a given entity lands in a block.
    /// Moves of different entities do not conflict.
    pub fn move_entity(&mut self, entity_id: u32, direction: u32) {
        ensure(direction <= WEST, Error::InvalidDirection);

        let mut entity = self
            .entities
            .at(&entity_id)
            .try_get()
            .none_if_missing()
            .or_throw(Error::EntityNotFound);

        ensure(get_caller() == entity.owner, Error::NotOwner);
        ensure(entity.moves.remaining > 0, Error::NoMovesRemaining);

        // Release guest builds do not check overflow, so each step uses
        // checked arithmetic and panics instead of wrapping, as `+=` does in
        // Soroban. An entity makes at most 1,000 moves from the origin, so a
        // coordinate stays within -1,000..=1,000 and this never fails.
        let position = &mut entity.position;
        match direction {
            NORTH => position.y = position.y.checked_add(1).unwrap(),
            EAST => position.x = position.x.checked_add(1).unwrap(),
            SOUTH => position.y = position.y.checked_sub(1).unwrap(),
            _ => position.x = position.x.checked_sub(1).unwrap(),
        }
        entity.moves.remaining = entity.moves.remaining.checked_sub(1).unwrap();
        entity.moves.last_direction = direction;

        // Every move of this entity in a block reads the same committed
        // position and budget. With a plain `set`, two equal moves would
        // write the same result, both would land, and the entity would move
        // once while two calls report success. The exclusive write lets one
        // transaction move the entity in each block and excludes the others.
        self.entities.at_mut_exclusive(&entity_id).set(&entity);

        log_event(&EntityMoved {
            entity_id,
            x: entity.position.x,
            y: entity.position.y,
            direction,
            remaining: entity.moves.remaining,
        });
    }

    /// Return the current position of `entity_id`, or `None` if not spawned.
    #[contract(effect = "readOnly")]
    pub fn position(&self, entity_id: u32) -> Option<Position> {
        self.entity(entity_id).map(|entity| entity.position)
    }

    /// Return the moves state of `entity_id`, or `None` if not spawned.
    #[contract(effect = "readOnly")]
    pub fn moves(&self, entity_id: u32) -> Option<Moves> {
        self.entity(entity_id).map(|entity| entity.moves)
    }

    /// Return the owner of `entity_id`, or `None` if not spawned.
    #[contract(effect = "readOnly")]
    pub fn owner(&self, entity_id: u32) -> Option<ContractAddress> {
        self.entity(entity_id).map(|entity| entity.owner)
    }

    /// Return the total number of entities that have spawned.
    #[contract(effect = "readOnly")]
    pub fn entity_count(&self) -> u32 {
        self.entity_count.try_get().none_if_missing().unwrap_or(0)
    }

    /// Return the most entities that can ever spawn. It is 0 until
    /// `initialize` runs.
    #[contract(effect = "readOnly")]
    pub fn max_entities(&self) -> u32 {
        self.max_entities.try_get().none_if_missing().unwrap_or(0)
    }

    fn entity(&self, entity_id: u32) -> Option<Entity> {
        self.entities.at(&entity_id).try_get().none_if_missing()
    }
}
