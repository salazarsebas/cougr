use {{module_name}}::{
    DEFAULT_MOVE_BUDGET, EAST, EntityMoved, EntitySpawned, Error, Moves, NORTH, Position, SOUTH,
    {{ContractName}}Client, WEST,
};
use thruput_sdk::*;

static NONCE: SHA256Hash = thruput_sdk::sha256_static!("SPAWN_AND_MOVE_NONCE");

/// Large enough that the tests which are not about the limit never reach it.
const MAX_ENTITIES: u32 = 16;

fn alice() -> ContractAddress {
    ContractAddress::named("alice")
}

fn bob() -> ContractAddress {
    ContractAddress::named("bob")
}

/// Deploys the contract and initializes it with `max_entities` in one
/// transaction, as `thruput deploy --init initialize` does. Commits the
/// block, so later transactions see it.
fn deploy(
    env: &TestEnvironmentHandle,
    contract_hash: &SHA256Hash,
    max_entities: u32,
) -> ContractAddress {
    let hash = *contract_hash;
    let address = env
        .transact(|tx| {
            tx.call(&ContractAddress::named("deployer")).run(move || {
                let address = deploy_contract(&NONCE, &hash);
                {{ContractName}}Client::new(&address).initialize(max_entities);
                address
            })
        })
        .assert_return_as::<ContractAddress>();
    env.advance_block();
    address
}

/// `caller` calls `spawn`. The block is not committed.
fn spawn(
    env: &TestEnvironmentHandle,
    address: ContractAddress,
    caller: ContractAddress,
) -> TransactResult {
    env.transact(|tx| {
        tx.call(&caller)
            .run(move || {{ContractName}}Client::new(&address).spawn())
    })
}

/// `caller` spawns an entity in its own block and returns the entity ID.
fn spawn_in_block(
    env: &TestEnvironmentHandle,
    address: ContractAddress,
    caller: ContractAddress,
) -> u32 {
    let entity_id = spawn(env, address, caller).assert_return_as::<u32>();
    env.advance_block();
    entity_id
}

/// `caller` calls `move_entity`. The block is not committed.
fn move_entity(
    env: &TestEnvironmentHandle,
    address: ContractAddress,
    caller: ContractAddress,
    entity_id: u32,
    direction: u32,
) -> TransactResult {
    env.transact(|tx| {
        tx.call(&caller)
            .run(move || {{ContractName}}Client::new(&address).move_entity(entity_id, direction))
    })
}

/// `caller` moves an entity in its own block. The move must land.
fn move_in_block(
    env: &TestEnvironmentHandle,
    address: ContractAddress,
    caller: ContractAddress,
    entity_id: u32,
    direction: u32,
) {
    move_entity(env, address, caller, entity_id, direction).assert_success();
    env.advance_block();
}

/// What the contract's read methods return for one entity.
#[derive(Debug, PartialEq)]
struct EntityView {
    position: Option<Position>,
    moves: Option<Moves>,
    owner: Option<ContractAddress>,
}

/// Reads an entity from the committed state.
fn entity(env: &TestEnvironmentHandle, address: ContractAddress, entity_id: u32) -> EntityView {
    let (position, moves, owner) = env
        .transact(|tx| {
            tx.call(&alice()).run(move || {
                let client = {{ContractName}}Client::new(&address);
                (
                    client.position(entity_id),
                    client.moves(entity_id),
                    client.owner(entity_id),
                )
            })
        })
        .assert_return_as::<(Option<Position>, Option<Moves>, Option<ContractAddress>)>();
    EntityView {
        position,
        moves,
        owner,
    }
}

fn position(env: &TestEnvironmentHandle, address: ContractAddress, entity_id: u32) -> (i32, i32) {
    let position = entity(env, address, entity_id).position.unwrap();
    (position.x, position.y)
}

fn entity_count(env: &TestEnvironmentHandle, address: ContractAddress) -> u32 {
    env.transact(|tx| {
        tx.call(&alice())
            .run(move || {{ContractName}}Client::new(&address).entity_count())
    })
    .assert_return_as::<u32>()
}

/// The topic that `event` publishes at `index`, as it appears on chain.
fn topic_of<E: Event>(event: &E, index: u32) -> Topic {
    Topic::from(event.topic(index).unwrap())
}

// Both test entry points call these functions with their registered contract.

/// The Soroban spawn tests: IDs count up from 1, `entity_count` follows, and
/// an entity starts at the origin with the full move budget. New here: the
/// caller is recorded as the owner.
pub fn spawns_entities(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy(env, contract_hash, MAX_ENTITIES);
    assert_eq!(entity_count(env, address), 0);

    assert_eq!(spawn_in_block(env, address, alice()), 1);
    assert_eq!(entity_count(env, address), 1);
    assert_eq!(spawn_in_block(env, address, bob()), 2);
    assert_eq!(spawn_in_block(env, address, alice()), 3);
    assert_eq!(entity_count(env, address), 3);

    for (entity_id, owner) in [(1, alice()), (2, bob()), (3, alice())] {
        assert_eq!(
            entity(env, address, entity_id),
            EntityView {
                position: Some(Position { x: 0, y: 0 }),
                moves: Some(Moves {
                    remaining: DEFAULT_MOVE_BUDGET,
                    last_direction: NORTH,
                }),
                owner: Some(owner),
            }
        );
    }
}

/// The Soroban movement tests: each direction changes one coordinate by one,
/// moves accumulate, each move spends one unit of budget and records its
/// direction, and entities move independently.
pub fn moves_entities(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy(env, contract_hash, MAX_ENTITIES);

    for (direction, expected) in [
        (NORTH, (0, 1)),
        (EAST, (1, 0)),
        (SOUTH, (0, -1)),
        (WEST, (-1, 0)),
    ] {
        let entity_id = spawn_in_block(env, address, alice());
        move_in_block(env, address, alice(), entity_id, direction);
        assert_eq!(position(env, address, entity_id), expected);
        assert_eq!(
            entity(env, address, entity_id).moves,
            Some(Moves {
                remaining: DEFAULT_MOVE_BUDGET - 1,
                last_direction: direction,
            })
        );
    }

    let a = spawn_in_block(env, address, alice());
    let b = spawn_in_block(env, address, bob());
    move_in_block(env, address, alice(), a, NORTH);
    move_in_block(env, address, alice(), a, NORTH);
    move_in_block(env, address, alice(), a, EAST);
    move_in_block(env, address, bob(), b, WEST);
    assert_eq!(position(env, address, a), (1, 2));
    assert_eq!(position(env, address, b), (-1, 0));
    assert_eq!(
        entity(env, address, a).moves.unwrap().remaining,
        DEFAULT_MOVE_BUDGET - 3
    );
}

/// The Soroban error tests: an unknown entity reads as `None` and cannot
/// move, and a direction above 3 is refused. A refused move changes nothing.
pub fn refuses_invalid_moves(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy(env, contract_hash, MAX_ENTITIES);
    let entity_id = spawn_in_block(env, address, alice());

    assert_eq!(
        entity(env, address, 999),
        EntityView {
            position: None,
            moves: None,
            owner: None,
        }
    );
    assert_eq!(
        move_entity(env, address, alice(), 999, NORTH).assert_abort_as::<Error>(),
        Error::EntityNotFound
    );
    for direction in [4, 99, u32::MAX] {
        assert_eq!(
            move_entity(env, address, alice(), entity_id, direction).assert_abort_as::<Error>(),
            Error::InvalidDirection
        );
    }
    env.advance_block();

    assert_eq!(position(env, address, entity_id), (0, 0));
    assert_eq!(
        entity(env, address, entity_id).moves.unwrap().remaining,
        DEFAULT_MOVE_BUDGET
    );
}

/// Only the owner can move an entity. Another caller gets `Error::NotOwner`
/// and the entity stays where it is.
pub fn refuses_non_owner(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy(env, contract_hash, MAX_ENTITIES);
    let entity_id = spawn_in_block(env, address, alice());

    assert_eq!(
        move_entity(env, address, bob(), entity_id, NORTH).assert_abort_as::<Error>(),
        Error::NotOwner
    );
    env.advance_block();
    assert_eq!(position(env, address, entity_id), (0, 0));
    assert_eq!(
        entity(env, address, entity_id).moves.unwrap().remaining,
        DEFAULT_MOVE_BUDGET
    );

    move_in_block(env, address, alice(), entity_id, NORTH);
    assert_eq!(position(env, address, entity_id), (0, 1));
}

/// An entity can make exactly `DEFAULT_MOVE_BUDGET` moves. The next one
/// throws `Error::NoMovesRemaining` and the entity stays where it is.
pub fn spends_the_move_budget(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy(env, contract_hash, MAX_ENTITIES);
    let entity_id = spawn_in_block(env, address, alice());

    for _ in 0..DEFAULT_MOVE_BUDGET {
        move_in_block(env, address, alice(), entity_id, NORTH);
    }
    assert_eq!(
        position(env, address, entity_id),
        (0, DEFAULT_MOVE_BUDGET as i32)
    );
    assert_eq!(entity(env, address, entity_id).moves.unwrap().remaining, 0);

    assert_eq!(
        move_entity(env, address, alice(), entity_id, SOUTH).assert_abort_as::<Error>(),
        Error::NoMovesRemaining
    );
    env.advance_block();
    assert_eq!(
        position(env, address, entity_id),
        (0, DEFAULT_MOVE_BUDGET as i32)
    );
}

/// Only one spawning transaction can land in a block. The transactions read
/// the same committed count, so the later ones are excluded instead of
/// returning the same entity ID. Sent again in the next block, a spawn gets
/// its own ID.
pub fn allows_one_spawn_per_block(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy(env, contract_hash, MAX_ENTITIES);

    assert_eq!(spawn(env, address, alice()).assert_return_as::<u32>(), 1);
    // The same caller again would write the same count and the same entity,
    // so only the exclusive writes keep this spawn out.
    spawn(env, address, alice()).assert_commit_failed_nondeterministically();
    spawn(env, address, bob()).assert_commit_failed_nondeterministically();
    env.advance_block();

    assert_eq!(entity_count(env, address), 1);
    assert_eq!(entity(env, address, 1).owner, Some(alice()));
    assert_eq!(entity(env, address, 2).owner, None);

    assert_eq!(spawn_in_block(env, address, bob()), 2);
    assert_eq!(entity_count(env, address), 2);
    assert_eq!(entity(env, address, 2).owner, Some(bob()));
}

/// Only one transaction that moves an entity can land in a block. The
/// transactions read the same committed position and budget, so the later
/// ones are excluded instead of reporting a move that did not happen. Moves
/// of different entities share a block, because each entity is a separate
/// storage location.
pub fn allows_one_move_per_entity_per_block(
    env: &TestEnvironmentHandle,
    contract_hash: &SHA256Hash,
) {
    let address = deploy(env, contract_hash, MAX_ENTITIES);
    let a = spawn_in_block(env, address, alice());
    let b = spawn_in_block(env, address, bob());

    move_entity(env, address, alice(), a, NORTH).assert_success();
    // The same move again would write the same position and budget.
    move_entity(env, address, alice(), a, NORTH).assert_commit_failed_nondeterministically();
    // A different move of the same entity conflicts too.
    move_entity(env, address, alice(), a, EAST).assert_commit_failed_nondeterministically();
    // Another entity is not affected.
    move_entity(env, address, bob(), b, EAST).assert_success();
    env.advance_block();

    assert_eq!(position(env, address, a), (0, 1));
    assert_eq!(
        entity(env, address, a).moves.unwrap().remaining,
        DEFAULT_MOVE_BUDGET - 1
    );
    assert_eq!(position(env, address, b), (1, 0));

    move_in_block(env, address, alice(), a, NORTH);
    assert_eq!(position(env, address, a), (0, 2));
}

/// The per-block rules count transactions, not calls. Calls in one
/// transaction run one after another and read each other's writes, so a
/// caller that spawns twice and then moves twice gets two entity IDs and two
/// real moves. The entity limit still holds inside the transaction.
pub fn runs_calls_in_one_transaction_in_order(
    env: &TestEnvironmentHandle,
    contract_hash: &SHA256Hash,
) {
    let address = deploy(env, contract_hash, 2);

    let ids = env
        .transact(|tx| {
            tx.call(&alice()).run(move || {
                let client = {{ContractName}}Client::new(&address);
                let first = client.spawn();
                let second = client.spawn();
                let limit_reached =
                    client.try_spawn().unwrap_err().try_as() == Some(Error::EntityLimitReached);
                client.move_entity(first, NORTH);
                client.move_entity(first, NORTH);
                (first, second, limit_reached)
            })
        })
        .assert_return_as::<(u32, u32, bool)>();
    env.advance_block();

    assert_eq!(ids, (1, 2, true));
    assert_eq!(entity_count(env, address), 2);
    assert_eq!(position(env, address, 1), (0, 2));
    assert_eq!(
        entity(env, address, 1).moves.unwrap().remaining,
        DEFAULT_MOVE_BUDGET - 2
    );
    assert_eq!(position(env, address, 2), (0, 0));
}

/// `spawn` throws `Error::EntityLimitReached` once `max_entities` entities
/// exist, and a refused spawn stores nothing. `initialize` runs once, and no
/// entity can spawn before it.
pub fn enforces_the_entity_limit(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy(env, contract_hash, 2);
    let max_entities = env
        .transact(|tx| {
            tx.call(&alice())
                .run(move || {{ContractName}}Client::new(&address).max_entities())
        })
        .assert_return_as::<u32>();
    assert_eq!(max_entities, 2);

    assert_eq!(spawn_in_block(env, address, alice()), 1);
    assert_eq!(spawn_in_block(env, address, alice()), 2);
    for caller in [alice(), bob()] {
        assert_eq!(
            spawn(env, address, caller).assert_abort_as::<Error>(),
            Error::EntityLimitReached
        );
        env.advance_block();
    }
    assert_eq!(entity_count(env, address), 2);
    assert_eq!(entity(env, address, 3).owner, None);

    // The limit cannot be raised by a second `initialize`.
    let result = env.transact(|tx| {
        tx.call(&bob())
            .run(move || {{ContractName}}Client::new(&address).initialize(1_000))
    });
    assert_eq!(result.assert_abort_as::<Error>(), Error::AlreadyInitialized);
    env.advance_block();

    // A contract that was deployed without `initialize` has a limit of 0.
    static UNINITIALIZED_NONCE: SHA256Hash =
        thruput_sdk::sha256_static!("SPAWN_AND_MOVE_UNINITIALIZED_NONCE");
    let hash = *contract_hash;
    let uninitialized = env
        .transact(|tx| {
            tx.call(&alice())
                .run(move || deploy_contract(&UNINITIALIZED_NONCE, &hash))
        })
        .assert_return_as::<ContractAddress>();
    env.advance_block();
    assert_eq!(
        spawn(env, uninitialized, alice()).assert_abort_as::<Error>(),
        Error::EntityLimitReached
    );
}

/// The Soroban event tests, with the events checked in full: `spawn` emits
/// one `EntitySpawned` and each move emits one `EntityMoved`, from the
/// contract. Topic 0 is the event signature and topic 1 is the entity ID.
pub fn emits_position_events(env: &TestEnvironmentHandle, contract_hash: &SHA256Hash) {
    let address = deploy(env, contract_hash, MAX_ENTITIES);

    let result = spawn(env, address, alice());
    let entity_id = result.assert_return_as::<u32>();
    result.assert_event_count(1);
    let events = result.filter_events::<EntitySpawned>(&address);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].num_topics(), 2);
    assert_eq!(events[0].topic(0), Some(EntitySpawned::SIGNATURE));
    let expected = EntitySpawned {
        entity_id,
        owner: alice(),
        x: 0,
        y: 0,
    };
    assert_eq!(events[0].topic(1), Some(&topic_of(&expected, 1)));
    assert_eq!(events[0].payload().owner, expected.owner);
    assert_eq!((events[0].payload().x, events[0].payload().y), (0, 0));
    env.advance_block();

    for (step, (direction, (x, y))) in [(EAST, (1, 0)), (SOUTH, (1, -1))].into_iter().enumerate() {
        let result = move_entity(env, address, alice(), entity_id, direction);
        result.assert_success();
        result.assert_event_count(1);
        let events = result.filter_events::<EntityMoved>(&address);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].num_topics(), 2);
        assert_eq!(events[0].topic(0), Some(EntityMoved::SIGNATURE));
        let expected = EntityMoved {
            entity_id,
            x,
            y,
            direction,
            remaining: DEFAULT_MOVE_BUDGET - 1 - step as u32,
        };
        assert_eq!(events[0].topic(1), Some(&topic_of(&expected, 1)));
        let payload = events[0].payload();
        assert_eq!((payload.x, payload.y), (expected.x, expected.y));
        assert_eq!(payload.direction, expected.direction);
        assert_eq!(payload.remaining, expected.remaining);
        env.advance_block();
    }
}
