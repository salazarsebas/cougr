# {{crate_name}}

{{description}}

Generated with `cougr new --template {{template_id}}`, based on the canonical
[`{{source_example}}`](https://github.com/salazarsebas/Cougr/tree/main/examples/{{source_example}})
example.

## The on-chain / off-chain boundary

Real-time games (Snake, Pong, Asteroids) cannot put every frame on chain.
Stellar's ~5 second ledger close is orders of magnitude slower than a game
loop, and even at fractions of a cent per transaction the volume would be
prohibitive. `docs/ONCHAIN_OFFCHAIN_BOUNDARY.md` recommends exactly this
pattern for games that change faster than one transaction per move.

The **checkpoint pattern** moves ticks off chain and uses the contract only
for what it is good at: ordering, timestamping, and adjudication.

| Off chain | On chain |
| --- | --- |
| Physics simulation, collision detection | `commit_checkpoint` (tick index, state hash, score) |
| Frame-by-frame game state | Dispute window and outcome |
| Sound, animation, rendering | Match start / end authority |

`state_hash` is an opaque `u64`: the contract only compares the committed hash
against a challenger's claimed hash and never interprets it. The hash scheme is
the client's choice (the web client's `hashStateSummary` uses FNV-1a over a
state summary).

## Public contract API

This is the surface `clients/checkpoint-web` and the Godot `cougr_checkpoint`
addon call; both work against this contract unchanged.

| Function | Parameters | Returns | Description |
| --- | --- | --- | --- |
| `start_match` | `player: Address` | `ActionResult` | Open a new match; the caller becomes the sole player |
| `commit_checkpoint` | `player: Address`, `tick: u32`, `state_hash: u64`, `score: u32` | `ActionResult` | Commit a hash of the simulated state at the given tick |
| `dispute_checkpoint` | `challenger: Address`, `tick: u32`, `claimed_hash: u64` | `ActionResult` | Challenge the last committed checkpoint inside the dispute window |
| `finalize_match` | `player: Address` | `ActionResult` | Close a match whose dispute window has passed |
| `get_state` | none | `MatchState` | Current match state |

`MatchState` carries `player`, `last_tick`, `last_hash` (u64), `last_score`,
and `status`: `0` running, `1` finalised, `2` disputed.

`ActionResult.message` is a short reason code on rejection (`success: false`),
never a panic:

| Code | Meaning |
| --- | --- |
| `ok` / `disputed` | The action succeeded |
| `open` | `start_match` while a match is still running or disputed |
| `notrun` | The match is not running (finalised or disputed) |
| `oldtick` | The committed tick is not newer than the last one |
| `notplay` | The caller is not the match player (or is the player disputing its own match) |
| `badtick` | The disputed tick is not the committed tick (or no checkpoint exists yet) |
| `toolate` | The dispute window has already closed |
| `nohash` | The claimed hash equals the committed hash |
| `window` | The dispute window is still open, so the match cannot be finalised yet |

## Architecture overview

```
lib.rs         contract entrypoints: load world, validate, write, save world
  ├─ components.rs   MatchRecord (rich component) + status/window constants
  └─ systems.rs      validate_commit(), validate_dispute(), validate_finalize(),
                     window_open() - pure rules
```

Rules live in `systems.rs` as pure functions over component values. `lib.rs`
owns storage; the rules never touch it.

## Storage model

The `SimpleWorld` lives in **instance storage** under the `"world"` key, wired
by `impl_soroban_game!({{ContractName}}, "world")`. One match per contract
instance; the single `MatchRecord` component hangs off a fixed entity
(`MATCH_ENTITY`). `MatchRecord` uses `impl_rich_component!` because it carries
an `Address`.

## Typical flow

1. The player calls `start_match(player)`. This requires the player's auth and
   refuses (`open`) while a match is still running or disputed; it succeeds
   again once the previous match is finalised.
2. The client simulates the game locally. Every N ticks it calls
   `commit_checkpoint(player, tick, hash, score)` with a hash of its local
   state. Ticks must strictly increase.
3. If a challenger disagrees, they call
   `dispute_checkpoint(challenger, tick, claimed_hash)` naming the committed
   tick and a different hash, before the window closes. The challenger must
   not be the match player. A successful dispute marks the match disputed,
   which cannot be finalised.
4. Once the window has elapsed, the player calls `finalize_match(player)` to
   close the match and lock the last committed score.

## Dispute window

`DISPUTE_WINDOW_LEDGERS` (default `1000`, roughly 83 minutes at ~5 s/ledger) is
measured in ledger sequence numbers (`env.ledger().sequence()`) from the last
`commit_checkpoint`. The window covers ledgers `committed_at` through
`committed_at + DISPUTE_WINDOW_LEDGERS - 1`; at `committed_at +
DISPUTE_WINDOW_LEDGERS` it is closed. A dispute after that is rejected with
`toolate`, and `finalize_match` is accepted from that ledger on.

## Cougr APIs used

| API | Why |
| --- | --- |
| `impl_rich_component!` | `MatchRecord` carries an `Address` and needs XDR storage |
| `SorobanGame` / `impl_soroban_game!` | Removes hand-written world load/save boilerplate |
| `SimpleWorld` | Holds the match record under one entity |
| `test::GameHarness` | Registers the contract in a fresh `Env` for the test suite |

## Build and test

```bash
cougr check
cargo test
stellar contract build
```

`stellar contract build` needs the WASM target and the Stellar CLI:

```bash
rustup target add wasm32v1-none
cargo install --locked stellar-cli
```

The build writes `target/wasm32v1-none/release/{{module_name}}.wasm`, which is
what you deploy with `stellar contract deploy`.

## Known limitations

* **The dispute rule is a template default, not a full fraud proof.** A
  dispute has no resolution step: any address other than the match player can
  raise one inside the window, and doing so freezes the match as disputed
  forever. Do not ship this as an arbiter; real deployments need a resolution
  path (fraud proofs, bonded challengers, or an oracle).
* **Single global match slot.** There is one match per contract instance, and
  any address can open a match and hold the slot until it is finalised. A
  griefer can keep a match running indefinitely; per-player match slots or a
  commit deadline are needed before production use.
* `commit_checkpoint` trusts the player. Proofs of computation (ZK or
  interactive bisection) are out of scope; see `cougr-core`'s ZK primitives if
  you need verifiable off-chain execution.
* No stake or slash logic. Dispute outcomes are recorded but do not move
  tokens.
