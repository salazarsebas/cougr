# {{crate_name}}

{{description}}

Generated with `cougr new --template {{template_id}}`.

No canonical example implements checkpoints or disputes, so this template reuses
the structure of
[`{{source_example}}`](https://github.com/salazarsebas/Cougr/tree/main/examples/{{source_example}})
(world load/save, a rich plus a plain component, and a `success` / state /
message result) and adds the checkpoint rules on top. The ledger-sequence window
follows the timeout idiom in `examples/rock_paper_scissors`.

## Purpose and pattern

Some games change faster than one transaction per move. For those, the game runs
off chain and the contract records only what has to be public: a tick index, an
opaque state hash and a score at periodic checkpoints. After each checkpoint a
challenger has a fixed number of ledgers to dispute it. If nobody does, the
player finalises the result. This is the on-chain/off-chain split recommended in
`docs/ONCHAIN_OFFCHAIN_BOUNDARY.md`.

The contract never replays the game. `state_hash` is an opaque `u64`: the
contract only compares the committed hash with the one a challenger claims. How
you derive it from your off-chain state is up to your game; the web client uses
FNV-1a over a state summary.

It is built to be called by the two reference clients in this repository without
changes: `clients/checkpoint-web` (Freighter, Vite) and `clients/godot`.

## Public contract API

| Function | Parameters | Returns | Description |
| --- | --- | --- | --- |
| `start_match` | `player: Address` | `ActionResult` | Open the match. Needs `player`'s auth. Rejected while a match is running or disputed |
| `commit_checkpoint` | `player: Address`, `tick: u32`, `state_hash: u64`, `score: u32` | `ActionResult` | Record a checkpoint and restart the dispute window. Match player only |
| `dispute_checkpoint` | `challenger: Address`, `tick: u32`, `claimed_hash: u64` | `ActionResult` | Dispute the committed checkpoint inside the window. Any address except the match player |
| `finalize_match` | `player: Address` | `ActionResult` | Close the match once the window has passed undisputed. Match player only |
| `get_state` | - | `MatchState` | The current match. Panics if no match has been started |

```
MatchState   { player: Address, last_tick: u32, last_hash: u64, last_score: u32, status: u32 }
ActionResult { success: bool, match_state: MatchState, message: Symbol }
```

`status` uses the constants in `components.rs`: `0` running, `1` finalised, `2`
disputed.

A rejected action is **not** a panic. It is an ordinary successful transaction
that returns `success: false`, the unchanged `match_state`, and one of the codes
below in `message`, so a client reading the simulated return value can show the
reason. `message` is `ok` on success. (Authorisation failures are the exception:
a call missing the required signature fails at the host, as in any Soroban
contract.)

### Rejection codes

| Code | Returned by | Meaning |
| --- | --- | --- |
| `active` | `start_match` | A match is still running or disputed, so the slot is taken |
| `notrun` | all but `start_match` | The match is not running: never started, finalised, or disputed |
| `notplay` | all but `start_match` | `commit_checkpoint` / `finalize_match`: the caller is not the match player. `dispute_checkpoint`: the caller *is* the match player |
| `oldtick` | `commit_checkpoint` | `tick` is not greater than the last committed tick |
| `badtick` | `dispute_checkpoint` | `tick` is not the committed tick, or nothing has been committed yet |
| `toolate` | `dispute_checkpoint` | The dispute window has closed |
| `nohash` | `dispute_checkpoint` | `claimed_hash` equals the committed hash, so there is nothing to dispute |
| `window` | `finalize_match` | The dispute window is still open |

When more than one rule is broken, the first of these checks wins. The order is:

* `commit_checkpoint`: caller, match status, tick.
* `dispute_checkpoint`: caller, match status, tick, window, hash.
* `finalize_match`: caller, match status, window.

If no match exists, `commit_checkpoint`, `dispute_checkpoint` and
`finalize_match` return `notrun`. With nothing stored there is no player to
report, so their `match_state` is an idle placeholder: the caller's address, all
zeros, status `1` (the slot is free).

## Rules

* **Starting.** `start_match` needs the player's auth and cannot overwrite a
  match that is running or disputed. Only a finalised match, or no match at all,
  frees the slot.
* **Committing.** Only the match player commits, with `require_auth`. Ticks must
  strictly increase, so the first commit needs a tick of at least `1`.
* **Disputing.** The challenger must authorise the call, be an address other than
  the match player, name the committed tick, and claim a hash different from the
  committed one. It must arrive before the window closes. A successful dispute
  sets the status to disputed and changes nothing else.
* **Finalising.** The match player authorises it, and it only works after the
  window. A disputed match cannot be finalised.

### The dispute window

`DISPUTE_WINDOW_LEDGERS` (in `components.rs`, default `1000`, about 83 minutes at
roughly five seconds a ledger) is measured in ledger sequence numbers, from the
ledger of the last commit. Before the first commit it is measured from
`start_match`. It is read with `env.ledger().sequence()`.

The window is inclusive. For a commit at ledger `L`:

| Ledger | `dispute_checkpoint` | `finalize_match` |
| --- | --- | --- |
| `L` to `L + DISPUTE_WINDOW_LEDGERS` | accepted | `window` |
| `L + DISPUTE_WINDOW_LEDGERS + 1` onwards | `toolate` | accepted |

Each new commit restarts the window. Both edges are covered by tests.

## Architecture overview

```
lib.rs         contract entrypoints - authorise, load world, validate, write, save world
  ├─ components.rs   MatchPlayer (rich), MatchProgress (plain), status + window constants
  └─ systems.rs      validate_start/commit/dispute/finalize() and the window helpers - pure rules
```

No entrypoint applies a rule itself: it loads the world, asks `systems` whether
the action is allowed, and only then writes. `systems.rs` has no storage and no
`Env`, so each rule, including the window boundary, is a plain function.

## Storage model

The whole `SimpleWorld` lives in **instance storage** under the `"world"` key,
wired by `impl_soroban_game!({{ContractName}}, "world")`. There is one match per
contract instance, so both components hang off a single fixed entity
(`GAME_ENTITY`). `MatchPlayer` holds an `Address`, so it is declared with
`impl_rich_component!`. `MatchProgress` is five scalars (`last_tick`,
`last_hash`, `last_score`, `commit_ledger`, `status`) and uses the cheaper
`impl_component!`. `commit_ledger` is internal: it is not part of `MatchState`.

## Main gameplay flow

1. The player calls `start_match`. The match is running with nothing committed.
2. The game runs off chain. At each checkpoint the player calls
   `commit_checkpoint` with the tick, a hash of the off-chain state and the score.
3. A challenger who replays the play and gets a different hash calls
   `dispute_checkpoint` with that tick and their hash before the window closes.
   The match is now frozen as disputed.
4. If nobody disputes, the player calls `finalize_match` after the window and the
   last checkpoint becomes the result.

## Cougr APIs used

| API | Why |
| --- | --- |
| `impl_rich_component!` | `MatchPlayer` holds an `Address`, which needs XDR storage |
| `impl_component!` | `MatchProgress` is five scalars - no codec required |
| `SorobanGame` / `impl_soroban_game!` | Removes hand-written world load/save boilerplate |
| `SimpleWorld` | Holds both components under one entity |
| `test::GameHarness` | Registers the contract and mints players for the tests |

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
what you deploy with `stellar contract deploy`. Point a client at the deployed
contract: `VITE_CONTRACT_ID` for `clients/checkpoint-web`, `COUGR_CONTRACT_ID`
for the Godot addon.

## Known limitations

This is a template default, **not a fraud proof and not an arbiter**. Do not ship
it as one.

* **A dispute has no resolution step.** `dispute_checkpoint` only compares two
  hashes the caller supplies; it never replays the game or decides who is right.
  A disputed match stays disputed forever: it cannot be committed to, finalised
  or restarted. You need your own resolution (an admin, an on-chain replay, a
  bonded arbiter) before this holds anything of value.
* **Any address other than the match player can raise a dispute**, with any
  differing hash, so anyone can freeze a match for the cost of one transaction.
  Restrict who may challenge, or bond disputes, before relying on it.
* **There is a single global match slot.** `start_match` is open to any address:
  anyone can open a match and hold the slot until they finalise it, and a
  disputed match holds it permanently. A lobby of concurrent matches needs one
  entity per match instead of the fixed `GAME_ENTITY`.
* **Only the latest checkpoint is disputable.** A new commit replaces the
  previous one and restarts the window, so a challenger must act before the
  player's next commit.
* **No stakes, payouts, timeouts or forfeits.** The score is recorded, not
  enforced.
* **`get_state` panics before the first `start_match`**, and the match is not
  reset by redeploying clients - it lives in the contract instance.
