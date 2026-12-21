# {{crate_name}}

{{description}}

Generated with `cougr new --template {{template_id}}`, based on the canonical
[`{{source_example}}`](https://github.com/salazarsebas/Cougr/tree/main/examples/{{source_example}})
example.

> **Experimental**: `cougr_core::circuits` is an experimental API. The circuit
> spec ships with the Cougr development verification key - replace it with your
> own trusted-setup key via `GameCircuitSpec::with_verification_key` before any
> real deployment.

## Purpose and pattern

Players take a seat at a table, then prove - without revealing a card - that the
hand they hold was really dealt from the committed deck. The contract never
learns the hand: it checks a Groth16 proof against public commitments and counts
the deals that verified. This is the reference shape for poker, deck-builders,
and anything else where players hold private state the chain must still trust.

## Public contract API

| Function | Parameters | Returns | Description |
| --- | --- | --- | --- |
| `init_table` | `dealer: Address`, `deck_root: BytesN<32>`, `deck_size: u32`, `hand_size: u32` | `Result<TableConfig, TableError>` | Authenticate the dealer and freeze the root and layout once |
| `join_table` | `player: Address` | `u32` | Take a seat; returns the zero-based seat number |
| `seat_of` | `player: Address` | `Option<u32>` | The seat a player joined with |
| `table` | - | `Option<TableConfig>` | The frozen table configuration |
| `verify_deal` | `player: Address`, `hand_commitment: BytesN<32>`, `proof: Groth16Proof` | `bool` | Authenticate the player and verify their first deal against the stored root |
| `deals_verified` | `player: Address` | `u32` | 0 before success, 1 after the seat has verified its deal |

These signatures replace the original template API: `init_table` now takes a
dealer and deck root and returns a typed error for invalid configuration or repeat
initialization; `verify_deal` no longer accepts a caller-supplied deck root.
`TableConfig` and `DealsVerified` retain their existing fields.

## Architecture overview

```
lib.rs         contract entrypoints - seat lookup, proof verification, counters
  ├─ components.rs   TableConfig, DealsVerified, storage keys, seat → entity map
  └─ systems.rs      validate_config(), circuit_for(), verify_deal() - pure rules
```

The seat number is the hinge of the whole design. It is a public input to the
circuit, so a proof is bound to one seat: replaying another player's proof under
your own address fails verification rather than being caught by an extra check.

## Storage model

| Storage | Contents | Why |
| --- | --- | --- |
| Instance - `table` | `TableConfig` | One tiny value read by every call |
| Instance - `dealer` | Dealer address | Records who authenticated initialization |
| Instance - `deck_root` | Frozen deck commitment | Every proof uses the same root |
| Instance - `(hand, seat)` | First accepted hand commitment | Rejects every subsequent deal for that seat |
| Instance - `(seat, Address)` | Seat number | Direct address → seat lookup, no scan |
| Instance - `world` | `SimpleWorld` with a `DealsVerified` per seat | Per-seat gameplay counters live in the ECS |

Deck order and hands are deliberately **not** stored. Only the deck root and
accepted hand commitments appear on chain and are stored for verification and
replay protection.

## Main gameplay flow

1. Off chain, the dealer commits to a shuffled deck and produces its root.
2. The dealer authorizes `init_table(dealer, deck_root, 52, 5)`, freezing the
   dealer, deck root, and circuit layout. Initialization cannot be repeated.
3. Each player authorizes `join_table` and receives a zero-based seat.
4. Off chain, the dealer produces a hand commitment and Groth16 proof per player.
5. A player authorizes `verify_deal(player, hand_commitment, proof)`. The contract
   verifies against the stored root and that player's seat.
6. The first success stores the hand commitment and sets `DealsVerified.count`
   to 1. Invalid proofs return `false` without consuming the seat. Every later
   submission for that seat returns `false`, even for a different valid hand.

Replay protection uses the seat, not proof bytes: Groth16 proofs can be
re-randomized. A new round needs a new table contract because the circuit has no
round input, and its hand commitment has no salt or round identifier. This guard
is local to one table; it does not bind proofs to a particular contract address.

## Cougr APIs used

| API | Why |
| --- | --- |
| `circuits::hidden_cards` | Pre-built public-input layout for a hidden-card deal - no hand-rolled circuit wiring |
| `zk::Groth16Proof` | Proof accepted directly as a contract argument |
| `impl_component!` | `DealsVerified` is a single scalar per seat |
| `SorobanGame` / `impl_soroban_game!` | Removes hand-written world load/save boilerplate |
| `test::GameHarness`, `circuits::test_fixtures` | Real pipeline proofs in an integration test |

## Build and test

```bash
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

* Ships the Cougr development verification key. Anyone who holds that proving
  key can forge a proof - swap in your own before deploying.
* One verified deal per seat, with no reset. Deploy a new table for each round.
* Seats are never released, and there is no cap on how many players can join.
* Groth16 verification is expensive. Budget for it before adding per-turn proofs.
