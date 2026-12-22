use crate::component::ComponentStorage;
use crate::simple_world::{EntityId, SimpleWorld, MAX_ENTITY_ID};
use alloc::vec::Vec;
use soroban_sdk::{Bytes, Symbol};

/// First id handed out as a queue-local spawn handle.
///
/// Worlds assign ids at or below [`MAX_ENTITY_ID`], so this range cannot name a
/// real entity until `apply` resolves it.
const FIRST_QUEUE_HANDLE: EntityId = MAX_ENTITY_ID + 1;

/// The kind of structural change to apply.
#[derive(Clone, Copy)]
enum CommandKind {
    Spawn,
    Despawn,
    AddComponent,
    RemoveComponent,
}

/// A single queued structural change.
struct CommandEntry {
    kind: CommandKind,
    entity_id: Option<EntityId>,
    component_type: Option<Symbol>,
    data: Option<Bytes>,
    storage: ComponentStorage,
}

/// A deferred command queue for safe structural changes during system iteration.
///
/// Instead of mutating the world directly while iterating entities,
/// systems can queue commands and apply them after iteration completes.
/// [`CommandQueue::spawn`] returns a queue-local handle that later commands in
/// the same queue can use, so an entity can be spawned and populated in one
/// batch. [`CommandQueue::apply`] resolves every handle to the real entity id
/// assigned by the world and returns those ids in spawn order.
///
/// # Id invariants
///
/// - Real entity ids come from `SimpleWorld::spawn_entity`. They are unique,
///   monotonically increasing, and never reused.
/// - Handles come from the upper half of the `u32` space. They are unique and
///   monotonically increasing within a queue, and no handle ever collides with
///   a real entity id.
/// - A handle is valid only in the queue that issued it, and only after its
///   `spawn` command is queued. Handles are not portable between queues: if
///   another queue issued the same numeric value, that queue resolves it to
///   its own spawn. A reserved-range value with no matching earlier spawn in
///   the queue is a programming error and panics during `apply`.
/// - Two queues in the same stage may issue the same numeric handle. Each
///   queue resolves it against its own spawns, so the resulting real ids stay
///   distinct.
///
/// `apply` currently targets `SimpleWorld`. `ArchetypeWorld` has its own id
/// counter, so a future command queue backend for it must apply the same
/// [`MAX_ENTITY_ID`] limit before reusing these handles.
///
/// # Example
/// ```
/// use cougr_core::commands::CommandQueue;
/// use cougr_core::simple_world::SimpleWorld;
/// use soroban_sdk::{symbol_short, Bytes, Env};
///
/// let env = Env::default();
/// let mut world = SimpleWorld::new(&env);
/// let mut commands = CommandQueue::new();
///
/// let bullet = commands.spawn();
/// commands.add_component(bullet, symbol_short!("bullet"), Bytes::new(&env));
/// let spawned = commands.apply(&mut world);
///
/// assert_ne!(bullet, spawned[0]);
/// assert!(world.has_component(spawned[0], &symbol_short!("bullet")));
/// ```
pub struct CommandQueue {
    commands: Vec<CommandEntry>,
    next_handle: EntityId,
}

impl CommandQueue {
    /// Create an empty command queue.
    pub fn new() -> Self {
        Self {
            commands: Vec::new(),
            next_handle: FIRST_QUEUE_HANDLE,
        }
    }

    /// Queue a new entity spawn and return its queue-local handle.
    ///
    /// Pass the returned handle to other commands on this queue to populate or
    /// remove the entity in the same batch. The world assigns the real entity
    /// id when [`CommandQueue::apply`] runs, and `apply` returns those ids in
    /// spawn order.
    ///
    /// # Panics
    ///
    /// Panics after `u32::MAX - MAX_ENTITY_ID` spawns are queued in one queue.
    pub fn spawn(&mut self) -> EntityId {
        let handle = self.next_handle;
        self.next_handle = handle
            .checked_add(1)
            .expect("CommandQueue spawn handle space exhausted");
        self.commands.push(CommandEntry {
            kind: CommandKind::Spawn,
            entity_id: Some(handle),
            component_type: None,
            data: None,
            storage: ComponentStorage::Table,
        });
        handle
    }

    /// Resolve a real entity id or a handle issued earlier by this queue.
    fn resolve(entity_id: EntityId, resolved: &[(EntityId, EntityId)]) -> EntityId {
        if entity_id <= MAX_ENTITY_ID {
            return entity_id;
        }
        resolved
            .iter()
            .find(|(handle, _)| *handle == entity_id)
            .map(|(_, id)| *id)
            .unwrap_or_else(|| panic!("CommandQueue handle was not spawned by this queue"))
    }

    /// Queue an entity despawn.
    ///
    /// Accepts a real entity id or a handle returned by [`CommandQueue::spawn`]
    /// on this queue. Despawning a handle after its spawn command removes any
    /// components queued for that entity before the despawn.
    pub fn despawn(&mut self, entity_id: EntityId) {
        self.commands.push(CommandEntry {
            kind: CommandKind::Despawn,
            entity_id: Some(entity_id),
            component_type: None,
            data: None,
            storage: ComponentStorage::Table,
        });
    }

    /// Queue adding a component (Table storage) to an entity.
    ///
    /// Accepts a real entity id or a handle returned by [`CommandQueue::spawn`]
    /// on this queue.
    pub fn add_component(&mut self, entity_id: EntityId, component_type: Symbol, data: Bytes) {
        self.commands.push(CommandEntry {
            kind: CommandKind::AddComponent,
            entity_id: Some(entity_id),
            component_type: Some(component_type),
            data: Some(data),
            storage: ComponentStorage::Table,
        });
    }

    /// Queue adding a component with Sparse storage to an entity.
    ///
    /// Accepts a real entity id or a handle returned by [`CommandQueue::spawn`]
    /// on this queue.
    pub fn add_sparse_component(
        &mut self,
        entity_id: EntityId,
        component_type: Symbol,
        data: Bytes,
    ) {
        self.commands.push(CommandEntry {
            kind: CommandKind::AddComponent,
            entity_id: Some(entity_id),
            component_type: Some(component_type),
            data: Some(data),
            storage: ComponentStorage::Sparse,
        });
    }

    /// Queue removing a component from an entity.
    ///
    /// Accepts a real entity id or a handle returned by [`CommandQueue::spawn`]
    /// on this queue.
    pub fn remove_component(&mut self, entity_id: EntityId, component_type: Symbol) {
        self.commands.push(CommandEntry {
            kind: CommandKind::RemoveComponent,
            entity_id: Some(entity_id),
            component_type: Some(component_type),
            data: None,
            storage: ComponentStorage::Table,
        });
    }

    /// Apply all queued commands to the world in order.
    ///
    /// Spawn handles from this queue are resolved to the real ids assigned by
    /// the world. A handle can only be used after its spawn command appears in
    /// the queue, so a despawn queued after a spawn removes that newly spawned
    /// entity. Commands after that despawn can still add components, matching
    /// `SimpleWorld::despawn_entity` behavior.
    ///
    /// Returns the real ids of spawned entities in spawn order.
    /// Consumes the queue.
    ///
    /// # Panics
    ///
    /// Panics if a command uses a reserved-range value whose spawn command
    /// does not appear earlier in this queue.
    pub fn apply(self, world: &mut SimpleWorld) -> Vec<EntityId> {
        let mut spawned_ids = Vec::new();
        let mut resolved = Vec::new();

        for entry in self.commands {
            match entry.kind {
                CommandKind::Spawn => {
                    let handle = entry.entity_id.expect("spawn command missing handle");
                    let id = world.spawn_entity();
                    resolved.push((handle, id));
                    spawned_ids.push(id);
                }
                CommandKind::Despawn => {
                    if let Some(entity_id) = entry.entity_id {
                        world.despawn_entity(Self::resolve(entity_id, &resolved));
                    }
                }
                CommandKind::AddComponent => {
                    if let (Some(entity_id), Some(component_type), Some(data)) =
                        (entry.entity_id, entry.component_type, entry.data)
                    {
                        world.add_component_with_storage(
                            Self::resolve(entity_id, &resolved),
                            component_type,
                            data,
                            entry.storage,
                        );
                    }
                }
                CommandKind::RemoveComponent => {
                    if let (Some(entity_id), Some(component_type)) =
                        (entry.entity_id, entry.component_type)
                    {
                        world
                            .remove_component(Self::resolve(entity_id, &resolved), &component_type);
                    }
                }
            }
        }

        spawned_ids
    }

    pub(crate) fn apply_tracked(
        self,
        world: &mut SimpleWorld,
        tracker: &mut crate::change_tracker::ChangeTracker,
    ) -> Vec<EntityId> {
        let mut spawned_ids = Vec::new();

        for entry in self.commands {
            match entry.kind {
                CommandKind::Spawn => {
                    let id = world.spawn_entity();
                    spawned_ids.push(id);
                }
                CommandKind::Despawn => {
                    if let Some(entity_id) = entry.entity_id {
                        if let Some(types) = world.entity_components.get(entity_id) {
                            for index in 0..types.len() {
                                if let Some(component_type) = types.get(index) {
                                    tracker.record_remove(entity_id, component_type);
                                }
                            }
                        }
                        world.despawn_entity(entity_id);
                    }
                }
                CommandKind::AddComponent => {
                    if let (Some(entity_id), Some(component_type), Some(data)) =
                        (entry.entity_id, entry.component_type, entry.data)
                    {
                        let existed = world.has_component(entity_id, &component_type);
                        world.add_component_with_storage(
                            entity_id,
                            component_type.clone(),
                            data,
                            entry.storage,
                        );
                        if existed {
                            tracker.record_modify(entity_id, component_type);
                        } else {
                            tracker.record_add(entity_id, component_type);
                        }
                    }
                }
                CommandKind::RemoveComponent => {
                    if let (Some(entity_id), Some(component_type)) =
                        (entry.entity_id, entry.component_type)
                    {
                        if world.remove_component(entity_id, &component_type) {
                            tracker.record_remove(entity_id, component_type);
                        }
                    }
                }
            }
        }

        spawned_ids
    }

    /// Returns whether the queue is empty.
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    /// Returns the number of queued commands.
    pub fn len(&self) -> usize {
        self.commands.len()
    }
}

impl Default for CommandQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::{symbol_short, Env};

    #[test]
    fn test_empty_queue() {
        let queue = CommandQueue::new();
        assert!(queue.is_empty());
        assert_eq!(queue.len(), 0);

        let env = Env::default();
        let mut world = SimpleWorld::new(&env);
        let spawned = queue.apply(&mut world);
        assert!(spawned.is_empty());
    }

    #[test]
    fn test_spawn_via_queue() {
        let env = Env::default();
        let mut world = SimpleWorld::new(&env);
        let mut queue = CommandQueue::new();

        queue.spawn();
        queue.spawn();
        assert_eq!(queue.len(), 2);

        let spawned = queue.apply(&mut world);
        assert_eq!(spawned.len(), 2);
        assert_eq!(spawned[0], 1);
        assert_eq!(spawned[1], 2);
    }

    #[test]
    fn test_despawn_via_queue() {
        let env = Env::default();
        let mut world = SimpleWorld::new(&env);
        let e1 = world.spawn_entity();
        let data = Bytes::from_array(&env, &[1]);
        world.add_component(e1, symbol_short!("pos"), data);

        let mut queue = CommandQueue::new();
        queue.despawn(e1);
        queue.apply(&mut world);

        assert!(!world.has_component(e1, &symbol_short!("pos")));
    }

    #[test]
    fn test_add_component_via_queue() {
        let env = Env::default();
        let mut world = SimpleWorld::new(&env);
        let e1 = world.spawn_entity();

        let mut queue = CommandQueue::new();
        let data = Bytes::from_array(&env, &[1, 2, 3]);
        queue.add_component(e1, symbol_short!("pos"), data.clone());
        queue.apply(&mut world);

        assert!(world.has_component(e1, &symbol_short!("pos")));
        assert_eq!(world.get_component(e1, &symbol_short!("pos")), Some(data));
    }

    #[test]
    fn test_add_sparse_component_via_queue() {
        let env = Env::default();
        let mut world = SimpleWorld::new(&env);
        let e1 = world.spawn_entity();

        let mut queue = CommandQueue::new();
        let data = Bytes::from_array(&env, &[0xAA]);
        queue.add_sparse_component(e1, symbol_short!("tag"), data.clone());
        queue.apply(&mut world);

        assert!(world.has_component(e1, &symbol_short!("tag")));
        assert_eq!(world.table_component_count(&symbol_short!("tag")), 0);
        assert_eq!(world.component_count(&symbol_short!("tag")), 1);
    }

    #[test]
    fn test_remove_component_via_queue() {
        let env = Env::default();
        let mut world = SimpleWorld::new(&env);
        let e1 = world.spawn_entity();
        let data = Bytes::from_array(&env, &[1]);
        world.add_component(e1, symbol_short!("pos"), data);

        let mut queue = CommandQueue::new();
        queue.remove_component(e1, symbol_short!("pos"));
        queue.apply(&mut world);

        assert!(!world.has_component(e1, &symbol_short!("pos")));
    }

    #[test]
    fn test_mixed_operations() {
        let env = Env::default();
        let mut world = SimpleWorld::new(&env);

        // Pre-existing entity
        let e1 = world.spawn_entity();
        let data = Bytes::from_array(&env, &[1]);
        world.add_component(e1, symbol_short!("old"), data);

        let mut queue = CommandQueue::new();
        // Queue: spawn new entity, add component to e1, remove "old" from e1
        queue.spawn();
        let new_data = Bytes::from_array(&env, &[2, 3]);
        queue.add_component(e1, symbol_short!("new"), new_data.clone());
        queue.remove_component(e1, symbol_short!("old"));

        let spawned = queue.apply(&mut world);
        assert_eq!(spawned.len(), 1);
        assert_eq!(spawned[0], 2); // second entity
        assert!(world.has_component(e1, &symbol_short!("new")));
        assert!(!world.has_component(e1, &symbol_short!("old")));
    }

    #[test]
    fn test_queue_len_tracking() {
        let env = Env::default();
        let mut queue = CommandQueue::new();
        assert_eq!(queue.len(), 0);
        assert!(queue.is_empty());

        queue.spawn();
        assert_eq!(queue.len(), 1);
        assert!(!queue.is_empty());

        let data = Bytes::from_array(&env, &[1]);
        queue.add_component(1, symbol_short!("test"), data);
        assert_eq!(queue.len(), 2);

        queue.remove_component(1, symbol_short!("test"));
        assert_eq!(queue.len(), 3);

        queue.despawn(1);
        assert_eq!(queue.len(), 4);
    }

    #[test]
    fn test_spawn_handle_populates_entity_in_one_queue() {
        let env = Env::default();
        let mut world = SimpleWorld::new(&env);
        let mut queue = CommandQueue::new();

        let handle = queue.spawn();
        assert!(handle > MAX_ENTITY_ID);
        let table_data = Bytes::from_array(&env, &[7]);
        let sparse_data = Bytes::from_array(&env, &[8]);
        queue.add_component(handle, symbol_short!("pos"), table_data.clone());
        queue.add_sparse_component(handle, symbol_short!("tag"), sparse_data.clone());

        let spawned = queue.apply(&mut world);

        assert_eq!(spawned.len(), 1);
        assert_ne!(handle, spawned[0]);
        assert_eq!(
            world.get_component(spawned[0], &symbol_short!("pos")),
            Some(table_data)
        );
        assert_eq!(
            world.get_component(spawned[0], &symbol_short!("tag")),
            Some(sparse_data)
        );
        assert_eq!(world.table_component_count(&symbol_short!("pos")), 1);
        assert_eq!(world.table_component_count(&symbol_short!("tag")), 0);
    }

    #[test]
    fn test_reserved_handles_are_unique_and_monotonic() {
        let env = Env::default();
        let mut world = SimpleWorld::new(&env);
        let mut queue = CommandQueue::new();

        let first = queue.spawn();
        let second = queue.spawn();
        let third = queue.spawn();

        assert!(first > MAX_ENTITY_ID);
        assert!(first < second);
        assert!(second < third);

        let spawned = queue.apply(&mut world);
        assert_eq!(spawned.len(), 3);
        assert_eq!(spawned[0] + 1, spawned[1]);
        assert_eq!(spawned[1] + 1, spawned[2]);
    }

    #[test]
    fn test_two_queues_resolve_the_same_handle_separately() {
        let env = Env::default();
        let mut world = SimpleWorld::new(&env);

        let mut first_queue = CommandQueue::new();
        let first_handle = first_queue.spawn();
        first_queue.add_component(
            first_handle,
            symbol_short!("pos"),
            Bytes::from_array(&env, &[1]),
        );

        let mut second_queue = CommandQueue::new();
        let second_handle = second_queue.spawn();
        assert_eq!(first_handle, second_handle);
        second_queue.add_component(
            second_handle,
            symbol_short!("pos"),
            Bytes::from_array(&env, &[2]),
        );

        let first_ids = first_queue.apply(&mut world);
        let second_ids = second_queue.apply(&mut world);

        assert_ne!(first_ids[0], second_ids[0]);
        assert_eq!(
            world
                .get_component(first_ids[0], &symbol_short!("pos"))
                .unwrap()
                .get(0),
            Some(1)
        );
        assert_eq!(
            world
                .get_component(second_ids[0], &symbol_short!("pos"))
                .unwrap()
                .get(0),
            Some(2)
        );
    }

    #[test]
    fn test_despawn_reserved_entity_then_add_component() {
        let env = Env::default();
        let mut world = SimpleWorld::new(&env);
        let mut queue = CommandQueue::new();

        let handle = queue.spawn();
        queue.add_component(handle, symbol_short!("pos"), Bytes::from_array(&env, &[1]));
        queue.despawn(handle);
        queue.add_component(
            handle,
            symbol_short!("after"),
            Bytes::from_array(&env, &[2]),
        );

        let spawned = queue.apply(&mut world);

        assert_eq!(spawned.len(), 1);
        assert!(!world.has_component(spawned[0], &symbol_short!("pos")));
        assert!(world.has_component(spawned[0], &symbol_short!("after")));
        assert_eq!(world.next_entity_id(), 2);
    }

    #[test]
    #[should_panic(expected = "CommandQueue handle was not spawned by this queue")]
    fn test_handle_used_before_its_spawn_panics() {
        let env = Env::default();
        let mut world = SimpleWorld::new(&env);
        let mut queue = CommandQueue::new();

        queue.add_component(FIRST_QUEUE_HANDLE, symbol_short!("pos"), Bytes::new(&env));
        queue.spawn();
        queue.apply(&mut world);
    }
}
