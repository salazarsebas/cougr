# {{crate_name}}

{{description}}

Generated with `cougr new --target thruput`, based on the
[`{{source_example}}`](https://github.com/salazarsebas/Cougr/tree/main/examples/{{source_example}})
example.

A player calls `spawn` to create an entity at the origin with a budget of
1,000 moves, and `move_entity` to walk it one step north, east, south or
west. Indexers follow the entity through typed events.

Thruput is SDF's technology preview. It runs on its own FutureNet, which can
be reset, and it is not part of Stellar mainnet. Stellar testnet stays
Cougr's primary target, and the Soroban templates are unchanged.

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
`thruput test` builds the RV32 artifact and runs the same checks in the
guest, through [tests/test_rv32.rs](tests/test_rv32.rs). A pass on the
native path does not prove that the guest works, so both must pass.

## Deploy to FutureNet

FutureNet can be reset, so a deployed address is not permanent. Do not
commit addresses. A deploy saves the new address in `thruput.toml` under the
alias `{{crate_name}}`; keep that change out of git.

```sh
thruput init
thruput airdrop --profile futurenet
thruput build
thruput deploy --profile futurenet --init initialize --init-arg 100 --estimate
```

The estimate reports the minimum funding for the contract code. It does not
include the entries that `initialize` and later calls create, so pass an
explicit `--fund` amount above the minimum that also covers
`max_entities + 2` storage entries. Deploy and initialize in one transaction,
so no one else can set the limit first:

```sh
thruput deploy --profile futurenet --init initialize --init-arg 100 --fund <AMOUNT>
```
