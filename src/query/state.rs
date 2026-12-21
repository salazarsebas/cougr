use crate::query::SimpleQuery;
use crate::simple_world::EntityId as SimpleEntityId;
use crate::simple_world::SimpleWorld;
use soroban_sdk::{Env, Vec};

/// Identity tag for a `SimpleWorld` cache binding.
///
/// Uses the in-memory world address plus structural state. The address
/// distinguishes simultaneously live worlds, while `version` and
/// `next_entity_id` detect changes at that address. If a world is dropped and
/// another world reuses its address with matching structural state, the tags
/// can collide. This is an in-memory cache only, not a durable world identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SimpleWorldTag {
    ptr: usize,
    version: u64,
    next_entity_id: u32,
}

impl SimpleWorldTag {
    fn from_world(world: &SimpleWorld) -> Self {
        Self {
            ptr: world as *const SimpleWorld as usize,
            version: world.version(),
            next_entity_id: world.next_entity_id(),
        }
    }
}

/// Version-aware cache for a `SimpleQuery`.
#[derive(Debug, Clone)]
pub struct SimpleQueryState {
    query: SimpleQuery,
    cached_results: Vec<SimpleEntityId>,
    cached_tag: Option<SimpleWorldTag>,
}

impl SimpleQueryState {
    pub fn new(query: SimpleQuery, env: &Env) -> Self {
        Self {
            query,
            cached_results: Vec::new(env),
            cached_tag: None,
        }
    }

    pub fn execute<'a>(&'a mut self, world: &SimpleWorld, env: &Env) -> &'a Vec<SimpleEntityId> {
        let tag = SimpleWorldTag::from_world(world);
        if self.cached_tag != Some(tag) {
            self.cached_results = self.query.execute(world, env);
            self.cached_tag = Some(tag);
        }
        &self.cached_results
    }

    pub fn invalidate(&mut self) {
        self.cached_tag = None;
    }

    pub fn is_valid(&self, world_version: u64) -> bool {
        matches!(self.cached_tag, Some(tag) if tag.version == world_version)
    }

    /// Check whether the cache matches this specific world instance.
    pub fn is_valid_for(&self, world: &SimpleWorld) -> bool {
        self.cached_tag == Some(SimpleWorldTag::from_world(world))
    }

    pub fn query(&self) -> &SimpleQuery {
        &self.query
    }
}

/// Cached query for `SimpleWorld` that avoids re-scanning when the world hasn't changed.
///
/// Tracks a single component type and caches matching entity IDs.
/// Automatically invalidates when the world version changes.
///
/// # Example
/// ```
/// use cougr_core::query::SimpleQueryCache;
/// use cougr_core::simple_world::SimpleWorld;
/// use soroban_sdk::{symbol_short, Bytes, Env};
///
/// let env = Env::default();
/// let mut world = SimpleWorld::new(&env);
/// let entity = world.spawn_entity();
/// world.add_component(entity, symbol_short!("position"), Bytes::new(&env));
///
/// let mut cache = SimpleQueryCache::new(symbol_short!("position"), &env);
/// let entities = cache.execute(&world, &env);
/// assert_eq!(entities.len(), 1);
/// let entities2 = cache.execute(&world, &env);
/// assert_eq!(entities2.len(), 1);
/// ```
pub struct SimpleQueryCache {
    state: SimpleQueryState,
}

impl SimpleQueryCache {
    /// Create a new query cache for a specific component type
    pub fn new(component_type: soroban_sdk::Symbol, env: &Env) -> Self {
        Self {
            state: SimpleQueryState::new(SimpleQuery::new(env).with_component(component_type), env),
        }
    }

    /// Create a cache from an explicit `SimpleQuery`.
    pub fn from_query(query: SimpleQuery, env: &Env) -> Self {
        Self {
            state: SimpleQueryState::new(query, env),
        }
    }

    /// Execute the query, returning cached results if the world hasn't changed.
    pub fn execute(&mut self, world: &SimpleWorld, env: &Env) -> &Vec<SimpleEntityId> {
        self.state.execute(world, env)
    }

    /// Force invalidation of the cache.
    pub fn invalidate(&mut self) {
        self.state.invalidate();
    }

    /// Check if the cache is up-to-date with the given world version.
    pub fn is_valid(&self, world_version: u64) -> bool {
        self.state.is_valid(world_version)
    }

    /// Check if the cache is up-to-date for a specific world instance.
    pub fn is_valid_for(&self, world: &SimpleWorld) -> bool {
        self.state.is_valid_for(world)
    }

    /// Returns the underlying query.
    pub fn query(&self) -> &SimpleQuery {
        self.state.query()
    }
}
