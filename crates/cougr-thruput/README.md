# cougr-thruput

Cougr's entity and component storage base for Thruput, SDF's
parallel-execution technology preview on its own FutureNet. Thruput
contracts are RV32 guests built with `thruput-sdk`: there is no `Env`,
storage is declared as typed struct fields, and every transaction in a
block reads the same committed snapshot.

This crate is not published (`publish = false`) and stays out of the root
Cougr workspace, with its own empty `[workspace]` table. It pins a nightly
toolchain and the `riscv32im-unknown-none-elf` target, which the Soroban
workspace must not inherit. The Soroban crate (`cougr-core`, in `src/` at
the repository root) is unchanged by this crate and gains no Thruput
dependency. Stellar testnet stays Cougr's primary target; nothing here
implies Stellar mainnet support, a bridge, or a timeline.

## What mirrors cougr-core, and what does not

Mirrored, in shape:

- Entity ids are `u32`, start at 1, and are never reused.
- `ThruputComponent` is `ComponentTrait` without the host: a component
  type id plus encode and decode to and from bytes.
- `CougrThruputError` keeps the seven `CougrError` variant names and
  numeric codes (1 to 7). Adapter-specific variants follow after them,
  and a test pins every code.

Not mirrored, and why:

- `ComponentTrait` identifies a type with a Soroban `Symbol` and
  serializes through `&Env` into `Bytes`. `thruput-sdk` has no `Symbol`,
  so `ThruputComponent::TYPE_ID` is a fixed-size `u32`. It is cheap to
  store in the per-entity record and works directly as a `Map` key. Games
  assign ids from their own registry, the same way `cougr-core`'s
  `ComponentRegistry` hands out `ComponentId`s.
- `SimpleWorld` keeps its maps inside a `#[contracttype]` struct passed
  around as a value. Here storage is declared as typed fields, so the
  adapter is a `#[thruput_sdk::storage]` struct a contract embeds as
  `Node<EntityStorage>`.
- There is no query engine, scheduler, events layer, or world snapshot.
  This crate is the storage base those would sit on, kept small on
  purpose.

### Soroban vs Thruput

| | Soroban (`cougr-core`) | Thruput (`cougr-thruput`) |
| --- | --- | --- |
| Host access | `Env` passed into every call | No `Env`; methods run as an RV32 guest |
| Component type id | `Symbol` | Fixed-size `u32` (`ThruputComponent::TYPE_ID`) |
| Storage shape | `Map` values inside a `#[contracttype]` struct passed as a value | Typed storage fields declared on a `#[thruput_sdk::storage]` struct |
| Entry lifetime | TTL; entries expire unless extended | No TTL; funded data stays until deleted |
| Writes | Plain writes, one transaction at a time | Snapshot reads; `set_exclusive` for writes that must not commute, like id allocation |
| Overflow checks | On in the release profile | Off in the generated release profile, so arithmetic on caller-influenced values is checked in code |

## The storage adapter

`EntityStorage` provides `initialize`, `spawn`, `despawn`, `set`, `get`,
`remove`, `has`, `entity_count`, plus byte-level `set_bytes` /
`get_bytes` / `has_bytes` / `remove_bytes` for callers that already hold
encoded data. Embed it in a contract like this:

```rust
#[derive(Debug)]
#[thruput_sdk::storage]
pub struct Game {
    entities: thruput_sdk::storage::Node<cougr_thruput::EntityStorage>,
}
```

Call `initialize(max_entities, max_components_per_entity)` once. The
fixture contract in `src/implementation.rs` is a worked example of the
embedding, and the tests drive it in native and RV32 modes.

### Concurrency rules

- **Id allocation is an exclusive write.** Concurrent writes of the same
  value to a `Value` commute, so a plain read-increment-write counter
  would hand the same id to two spawns in one block. `spawn` writes the
  next-id counter (and the live count) with `set_exclusive`, so only one
  spawn transaction per adapter lands per block; the other is excluded
  and retries in the next block. Spawning several entities inside one
  transaction still works. A test covers two spawns in one block.
- **Component entries are a nested map,**
  `Map<entity_id, Map<type_id, Bytestring>>`, so each entity is an
  independent conflict domain. Writes to different entities, or to
  different components of one entity, do not conflict. Adding or
  removing a component type also rewrites that entity's record (below),
  which is the one shared write for that entity.
- **The entity cap is checked against the snapshot and the live count is
  written exclusively,** so a concurrent spawn or despawn in the same
  block cannot sneak past `max_entities`; one of them is excluded.

### Storage bounds

The contract pays a deposit for every storage entry, so everything here
is bounded and every bound is checked before a new entry is written:

- Live entities are capped at `max_entities`, set at initialization.
  `spawn` at the cap fails with `EntityLimitReached` and allocates
  nothing.
- Each entity holds a bounded record of the component type ids it has,
  capped at `max_components_per_entity` (at most 64). Thruput `Map`s
  cannot enumerate their keys, so this record is how `despawn` finds the
  entries to delete. Adding a new type at the cap fails with
  `TooManyComponents`; replacing a held type never counts against it.
- One component's encoded size is capped at `MAX_COMPONENT_BYTES`
  (1024 bytes).

Worst case storage is therefore `max_entities * max_components_per_entity`
component entries of at most 1024 bytes, plus one small record per
entity. `remove` and `despawn` delete their entries, which returns the
deposit, and after `despawn` no component of the entity is readable.
`set` on an entity that was never spawned or has been despawned fails
with `EntityNotFound`.

### Funding the deposit

The deposit is locked from the contract's own free native-token
balance, not paid by the caller. A write the contract cannot cover is
excluded from the block, so an underfunded contract does not fail
loudly; its spawns and sets simply do not land.

Fund for the worst case at the caps you configure:
`max_entities * max_components_per_entity` component entries of up to
`MAX_COMPONENT_BYTES` (1024 bytes) each, plus one component record per
entity, on top of whatever other storage the contract holds. Deleting
entries with `remove` and `despawn` returns their deposit to the free
balance.

At deploy time, pass an explicit `--fund` amount above the deployment
minimum (`thruput deploy --estimate` shows that minimum; on its own it
leaves zero free balance for storage). After deploy, top the contract
up with `thruput transfer` to the contract address, and check the free
balance with `thruput balance`. The tests use
`TestEnvironment::no_cost()`, so they do not exercise any of this.

## Pinned versions

Scaffolded with `thruput new` from Thruput CLI 0.49.1
(`cargo install thruput --locked --version 0.49.1`). The scaffold's
`thruput-sdk` pin (`=0.67.0`), `rust-toolchain.toml`, `.cargo/config.toml`,
`.cargo/contract.toml`, and `build.rs` are kept as generated. The one
manifest change beyond `publish = false` and the empty `[workspace]`
table is the SDK's `alloc` feature on the guest target, because
component data is stored as encoded bytes. Dependencies are only what
the scaffold writes, `Cargo.lock` is committed, and there are no git
dependencies, no path dependencies outside this crate, and no added
build-dependencies. `target/` and built ELF artifacts are gitignored.

## Build and test

```sh
cd crates/cougr-thruput
cargo fmt --check
cargo test
thruput build
thruput test
```

`cargo test` runs the shared behaviour checks in `tests/common/mod.rs`
with the native executor. `thruput test` builds the RV32 artifact
(`target/thruput/cougr_thruput.rv32a`) and runs the same checks through
`tests/test_rv32.rs` in the guest. Native success does not establish
guest execution; run both.

The root workspace is checked separately and must stay green and
unchanged:

```sh
cargo test --workspace --features testutils --exclude cougr-cli
```
