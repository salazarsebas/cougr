# blind_auction

**Canonical** ZK circuit example demonstrating `circuits::sealed_bid` for sealed-bid reveals.

## Purpose and pattern

This example demonstrates how to run a blind auction on-chain. Bidders commit a bidder-bound hash during a timed commit phase, then reveal their bids and ZK proofs during a timed reveal phase. The proof verifies that the bid matches the original commitment and is within the maximum bid limit, without leaking bid range details.

## Public contract API

| Function | Parameters | Returns | Description |
|---|---|---|---|
| `init_auction` | `admin: Address`, `max_bid: u32`, `auction_id: BytesN<32>`, `commit_deadline: u64`, `reveal_deadline: u64` | `AuctionConfig` | Requires admin auth, validates that the commit deadline is in the future and the reveal deadline is later, and stores the config once. Refuses re-initialization. |
| `commit_bid` | `bidder: Address`, `binding: BytesN<32>` | - | Requires bidder auth. Before `commit_deadline`, stores the bidder's binding in persistent storage. Identical bindings from different bidders are allowed. |
| `reveal_bid` | `bidder: Address`, `bid_commitment: BytesN<32>`, `revealed_bid: u32`, `proof: Groth16Proof` | `bool` | Requires bidder auth. Between `commit_deadline` and `reveal_deadline`, checks the recomputed binding, prevents double reveals, verifies the proof, and stores the reveal in persistent storage. |
| `bid_reveal` | `bidder: Address` | `BidReveal` | Retrieves the revealed bid details for a bidder. |

## Architecture overview

```
                         ┌───────────────┐
                         │    Bidder     │
                         └──────┬────────┘
              commit binding     │     reveal bid & ZK proof
                         ┌──────▼──────┐
                         │ BlindAuction│
                         │  (Soroban)  │
                         └──────┬──────┘
                                │ Loads spec
                     ┌──────────▼──────────┐
                     │ circuits::sealed_bid│
                     └─────────────────────┘
```

## Binding hash

Each commitment and bidder pair maps to a binding:

```
binding = sha256(bid_commitment || bidder_xdr)
```

The commit phase stores only this hash on-chain, so the raw `bid_commitment` stays hidden until the reveal. At reveal time the contract recomputes the binding from the caller's `bid_commitment` and address, and compares it with the stored binding. A reveal submitted under another address fails because the recomputed hash uses that other address. Because reveals are only accepted after `commit_deadline`, an observer cannot see a reveal, copy the commitment, and commit a matching binding in time.

`bid_commitment` must have enough entropy for the binding to hide it. During the commit phase anyone can see the binding hash and test guessed commitments, so a low-entropy commitment can be guessed. The `sealed_bid` circuit builds `bid_commitment = Poseidon(revealed_bid, bid_salt, auction_id)`. Use a large random `bid_salt`.

## Storage model

- **Instance storage**: the `AuctionConfig` record. It is small and loaded on every call.
- **Persistent storage**: per-bidder bindings (keyed by `"commit"` and bidder) and per-bidder reveals (keyed by `"bid"` and bidder). Entries are stored per bidder to avoid instance size limits, and their TTL is extended to outlive `reveal_deadline`.

## Main gameplay flow

1. **Setup**: the admin calls `init_auction` with `max_bid`, `auction_id`, `commit_deadline`, and `reveal_deadline`. The ledger timestamp must be before `commit_deadline`, and `reveal_deadline` must be after `commit_deadline`.
2. **Commit phase**: before `commit_deadline`, each bidder calls `commit_bid` with `sha256(bid_commitment || bidder_xdr)`.
3. **Reveal phase**: after `commit_deadline` and before `reveal_deadline`, each bidder calls `reveal_bid` with the bid, commitment, and proof. The contract checks the stored binding, rejects a second reveal, verifies the proof, and stores the reveal.
4. **After reveal**: call `bid_reveal` to read a recorded bid.

## Cougr APIs used

- `circuits::sealed_bid`: builds the sealed-bid circuit spec and verifies reveal proofs.
- `zk::Groth16Proof`: contains the proof struct representation.
- `test::GameHarness` and `circuits::test_fixtures`: used in tests to exercise the fixture proof.

## Recommended testing approach

Use `GameHarness`, `test_fixtures`, and ledger timestamp changes to cover the honest flow, phase deadlines, binding checks, and rejection paths.

## Build and test commands

```bash
cargo test
stellar contract build
```

## Known limitations

- Simple single-item auction model.
- Winner computation and settlement logic are not included.
- A bidder can still choose not to reveal after seeing other reveals. The example has no deposit or settlement, so this griefing path is not prevented.
- Copying protection depends on reveals being accepted only after `commit_deadline`.
