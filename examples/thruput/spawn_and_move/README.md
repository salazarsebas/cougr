# spawn_and_move on Thruput

A port of the canonical [`spawn_and_move`](../../spawn_and_move/README.md)
example to Thruput. A player calls `spawn` to create an entity at the origin
with a budget of 1,000 moves, and `move_entity` to walk it one step north,
east, south or west. Indexers follow the entity through typed events.

Thruput is the Stellar Development Foundation's parallel-execution technology
preview. It runs on its own FutureNet, which can be reset, and it is not part
of Stellar mainnet. Stellar testnet stays Cougr's primary target, and the
Soroban example is unchanged.

Thruput runs RV32 contracts built with `thruput-sdk`, not Soroban Wasm, so
this project is standalone. It does not depend on `cougr-core` or
`soroban-sdk`, and it is not a member of the Cougr workspace.

## Public contract API

| Function | Parameters | Returns | Description |
|---|---|---|---|
| `initialize` | `max_entities: u32` | - | Sets the most entities that can ever spawn. Runs once, in the deploy transaction. |
| `spawn` | - | `u32` | Spawns an entity at `(0, 0)`, owned by the caller, and returns its entity ID. |
| `move_entity` | `entity_id: u32`, `direction: u32` | - | Moves the caller's entity one step. `0` = North (+y), `1` = East (+x), `2` = South (-y), `3` = West (-x). |
| `position` | `entity_id: u32` | `Option<Position>` | The entity's position, or `None` if not spawned. |
| `moves` | `entity_id: u32` | `Option<Moves>` | The entity's remaining moves and last direction, or `None` if not spawned. |
| `owner` | `entity_id: u32` | `Option<ContractAddress>` | The entity's owner, or `None` if not spawned. |
| `entity_count` | - | `u32` | How many entities have spawned. |
| `max_entities` | - | `u32` | The entity limit. It is 0 until `initialize` runs. |

A failed call throws one of these errors and changes nothing:

| Error | Code | Thrown when |
|---|---|---|
| `EntityNotFound` | 1 | `move_entity` names an entity that has not spawned. |
| `NoMovesRemaining` | 2 | The entity has used its 1,000 moves. |
| `InvalidDirection` | 3 | `direction` is above 3. |
| `NotOwner` | 4 | The caller of `move_entity` did not spawn the entity. |
| `EntityLimitReached` | 5 | `max_entities` entities already exist, or `initialize` has not run. |
| `AlreadyInitialized` | 6 | `initialize` is called a second time. |

## Concurrency rules

All Thruput transactions in a block read the same committed snapshot, and
writes of the same value to one storage location do not conflict. Two rules
follow from how the contract writes its state.

- **One spawn per block.** Every transaction that spawns in a block reads the
  same entity count. The count is written with `set_exclusive`, so one of
  those transactions lands and the others are excluded from the block. An
  excluded spawn stored nothing. Send it again and it gets its own entity ID.
- **One move per entity per block.** Every transaction that moves an entity in
  a block reads the same position and budget. The entity is written with
  `at_mut_exclusive`, so one of those transactions lands and the others are
  excluded. Moves of different entities share a block, because each entity is
  a separate storage location.

An excluded transaction is not a contract error. The client sends it again in
a later block.

Both rules count transactions, not calls. Calls inside one transaction run one
after another and read each other's writes, so a contract that calls `spawn`
twice in one transaction gets two entity IDs, and two moves of its entity both
count. The entity limit and the move budget hold inside a transaction too.

## Storage and funding

On Thruput the contract pays a deposit for every storage entry it creates.
The deposit is locked from the contract's own balance of native tokens, and a
write the balance cannot cover is excluded from the block. The contract bounds
what callers can make it pay for:

- `initialize` writes one entry, the entity limit.
- The first `spawn` writes one entry, the entity count. Later spawns rewrite
  it.
- Each `spawn` writes one entry that holds the entity's owner, position and
  moves. `move_entity` rewrites that entry and creates none.

So the contract never holds more than `max_entities + 2` entries, and a
refused `spawn` allocates nothing, because the limit is checked before any
write. `spawn` is open to everyone, and one caller can fill the whole limit:
a single caller can create up to `max_entities` entity entries, in one
transaction if its gas allows, after which no one else can spawn. Choose a
limit you are willing to fund.

Fund the contract for the worst case, `max_entities` spawned entities, when
you deploy it. See [Deploy to FutureNet](#deploy-to-futurenet).

The tests use `TestEnvironment::no_cost()`, which turns storage costs off, so
they do not exercise deposits.

## Events

`spawn` emits `EntitySpawned` and `move_entity` emits `EntityMoved`. They
stand in for the Soroban example's observed-position event.

| Event | Topic 1 | Payload |
|---|---|---|
| `EntitySpawned` | `entity_id` | `owner`, `x`, `y` |
| `EntityMoved` | `entity_id` | `x`, `y`, `direction`, `remaining` |

Topic 0 is the event signature, not the `COUGR` symbol. The SDK makes the
signature from the package name, the package version and the type name, so it
changes when any of those change. `thruput build` writes both signatures to
`target/thruput/spawn_and_move.spec.json`; read them from there instead of
storing a copy.

## Build and test

Install Rust with [rustup](https://rustup.rs/), then the CLI at the version
this project was scaffolded with. rustup installs the toolchain that
`rust-toolchain.toml` selects the first time you run cargo in this directory.

```sh
cargo install thruput --locked --version 0.49.1
```

```sh
cargo fmt --check
cargo test
thruput build
thruput test
```

`cargo test` runs the checks in [tests/common/mod.rs](tests/common/mod.rs)
with the native executor, through [tests/test.rs](tests/test.rs).
`thruput test` builds the RV32 artifact and runs the same checks in the guest,
through [tests/test_rv32.rs](tests/test_rv32.rs). A pass on the native path
does not prove that the guest works, so both must pass.

| Check | What it shows |
|---|---|
| `spawns_entities` | The Soroban spawn tests: IDs count up from 1, an entity starts at the origin with 1,000 moves, and the caller is its owner. |
| `moves_entities` | The Soroban movement tests: the four directions, accumulated moves, the budget, the last direction, and independent entities. |
| `refuses_invalid_moves` | The Soroban error tests: an unknown entity and an invalid direction. |
| `refuses_non_owner` | A caller that does not own the entity cannot move it. |
| `spends_the_move_budget` | An entity makes 1,000 moves, and the next one is refused. |
| `allows_one_spawn_per_block` | Spawns in one block, by the same caller and by another: one lands, the others are excluded, and a spawn sent again gets a distinct ID. |
| `allows_one_move_per_entity_per_block` | Moves of one entity in one block: one lands. A move of another entity in the same block lands too. |
| `runs_calls_in_one_transaction_in_order` | Two spawns and two moves inside one transaction all count, and the entity limit still holds. |
| `enforces_the_entity_limit` | `spawn` is refused at the limit and before `initialize`, and `initialize` runs once. |
| `emits_position_events` | One typed event per spawn and per move, with its signature, entity ID topic and payload. |

There is no overflow test. A coordinate changes by one per move and an entity
has 1,000 moves, so it stays within -1,000..=1,000 and cannot reach the `i32`
limits. The arithmetic is checked anyway.

`spends_the_move_budget` commits 1,000 blocks, one per move, so it takes about
a minute in each of the two runs.

The scaffold's optional node-backed test (`tests/integration.rs` and the
`thruput-integration-test` feature with its `thruput-json-rpc-client`, `tokio`
and `serde_json` dependencies) is left out. Its dependency tree includes
`webpki-root-certs`, licensed `CDLA-Permissive-2.0`, which Cougr's
`deny.toml` does not allow, so `thruput test --integration` is not available
here.

## Deploy to FutureNet

FutureNet can be reset, so a deployed address is not permanent. Do not commit
addresses. A deploy saves the new address in `thruput.toml` under the alias
`spawn-and-move`; keep that change out of git.

Set up the CLI once. `thruput init` creates the network profiles and offers to
generate a signing key, and the airdrop funds that key's account on FutureNet:

```sh
thruput init
thruput airdrop --profile futurenet
```

Then ask the network what the deployment itself costs. This signs and submits
nothing.

```sh
thruput build
thruput deploy --profile futurenet --init initialize --init-arg 100 --estimate
```

The estimate reports the minimum funding for the contract code. It does not
include the entries that `initialize` and later calls create, and the minimum
leaves no free balance for them. For that reason `--fund minimum` is refused
together with `--init`. Pass an explicit amount above the minimum that also
covers `max_entities + 2` storage entries. `--fund` transfers that amount from
your account to the new contract, and the deposits are locked from it. Deploy
and initialize in one transaction, so no one else can set the limit first:

```sh
thruput deploy --profile futurenet --init initialize --init-arg 100 --fund <AMOUNT>
```

`100` is the entity limit. If the contract's balance runs low later, spawns
are excluded from blocks until you top it up:

```sh
thruput balance spawn-and-move --profile futurenet
thruput transfer spawn-and-move <AMOUNT> --profile futurenet
```

## Differences from the Soroban version

| Soroban | Thruput | Why |
|---|---|---|
| `cougr-core`: `SimpleWorld`, `impl_component!`, `impl_component_observed!`, `SorobanGame` | `thruput-sdk` only: `#[contract_type]` structs in typed storage fields | Cougr's ECS runs on Soroban today. This port is standalone so it builds for the RV32 runtime. |
| The whole world in one instance storage entry | `entities: Map<u32, Value<Entity>>`, plus `entity_count` and `max_entities` values | Each key of a Thruput `Map` is a separate storage location. Moves of different entities do not conflict, and a move rewrites one small entry instead of the world. |
| `world.spawn_entity()` takes the next ID and `save_world` stores it | The next ID is `entity_count + 1`, written with `set_exclusive` | Transactions in one block all read the same count. A plain write of the same next ID would let them all land and return the same entity ID. The exclusive write lets one spawning transaction land in each block. |
| `set_typed` and `save_world` after a move | `entities.at_mut_exclusive(&entity_id).set(..)` | Two equal moves in one block write the same position and budget. With a plain write both would land, and the entity would move once while two calls report success. The exclusive write lets one transaction move an entity in each block. |
| Anyone can move any entity | `spawn` records `get_caller()` as the owner, and `move_entity` throws `NotOwner` for any other caller | This is a behavior change. `get_caller()` is the address that called the method directly, so ownership needs no extra argument or signature. An entity spawned through another contract is owned by that contract. |
| Unbounded `spawn` | `initialize(max_entities)`, and `spawn` throws `EntityLimitReached` at the limit before it writes anything | The contract pays a deposit for every new entry, so an unbounded public `spawn` would let anyone drain its funds. With the limit, callers can create at most `max_entities` entity entries. One caller can take all of them. |
| No constructor | `initialize`, with `AlreadyInitialized` on a second call | Thruput has no constructor. `thruput deploy --init initialize` deploys and initializes in one transaction. |
| Rent and TTL on instance storage | No TTL. The deploy funds the storage deposit with `--fund` | Thruput data stays until it is deleted, and the contract pays for it up front from its own balance. See [Storage and funding](#storage-and-funding). |
| `panic!("entity not found")` and the other panic messages | `#[contract_exception] enum Error`, thrown with `ensure` and `or_throw` | Thruput methods throw typed errors. A throw aborts the call and discards its writes. The first three codes match the Soroban `GameError`. |
| `impl_component_observed!` emits `(COUGR, set, position)` | `log_event(&EntitySpawned { .. })` and `log_event(&EntityMoved { .. })`, declared with `emits(..)` | A derived Thruput event has no topics of its own choosing at index 0. Topic 0 is the event signature, which replaces the `COUGR`, `set` and `position` topics, and topic 1 is the entity ID. |
| `pos.y += 1` and `moves.remaining -= 1`, with `overflow-checks = true` | `checked_add`, `checked_sub` and `unwrap` | Thruput release builds set `overflow-checks = false`, so `+=` would wrap in the guest. |
| One `Env`, many calls in a test | One transaction for each call, and one block for each step | A Thruput transaction must be in a committed block before the next one can read its write. The same-block tests put two transactions in one block on purpose. |
| `position` and `moves` only | Also `owner` and `max_entities` | A client needs them to know who can move an entity and whether a spawn can succeed. |

## Known limitations

- A simple grid without map bounds or collision checks, as in the Soroban
  example.
- At most one spawning transaction lands in each block, so separate players
  enter the world one block apart at best.
- Entities are never deleted, so a spawned entity holds its storage entry and
  its place under the limit for good.
- The entity limit cannot be changed after `initialize`.
