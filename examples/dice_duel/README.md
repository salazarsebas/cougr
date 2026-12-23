# dice_duel

**Canonical** ZK circuit example demonstrating `circuits::fair_dice` for verifiable dice rolls.

## Purpose and pattern

This example showcases a verifiable on-chain dice rolling game. Players generate random numbers off-chain and submit ZK proofs to prove that their roll result is deterministic, within bounds, and bound to the initial committed seed, preventing manipulation of on-chain randomness.

## Public contract API

| Function | Parameters | Returns | Description |
|---|---|---|---|
| `init_duel` | `admin: Address`, `sides: u32`, `seed_commitment: BytesN<32>` | `DuelConfig` | Registers the dice parameters and the starting cryptographic seed commitment. The admin must authorize the call, and it can only be called once. |
| `submit_roll` | `player: Address`, `roll_result: u32`, `nonce: u32`, `proof: Groth16Proof` | `bool` | Verifies a dice roll ZK proof and records the roll if valid. The player must authorize the call, each player gets one roll, and each nonce can only be used once. |
| `roll_record` | `player: Address` | `RollRecord` | Retrieves the stored roll result for a player. |

## Architecture overview

```
                         ┌───────────────┐
                         │    Player     │
                         └──────┬────────┘
                                │ Rolls & Generates ZK Proof
                     ┌──────────▼──────────┐
                     │      DiceDuel       │
                     │ (Soroban Contract)  │
                     └──────────┬──────────┘
                                │ Loads Spec
                     ┌──────────▼──────────┐
                     │ circuits::          │
                     │  fair_dice          │
                     └─────────────────────┘
```

The player commits a random seed and runs a deterministic calculation. They submit a Groth16 proof showing the calculation output matches the result of their roll.

## Storage model

Dice duel config, player roll history and used nonces are stored in **Instance Storage** on-chain via Soroban instance key-value associations. A nonce is only marked used after its proof verifies, so a failed proof does not burn the nonce or lock the player out.

Adding `admin: Address` to `DuelConfig` changes the serialized storage layout of that struct, so a duel stored by an older build of this example cannot be read back by this one.

## Main gameplay flow

1. **Setup**: The admin calls `init_duel` once to bind the dice properties and seed commitment. A second call is rejected.
2. **Roll**: Players roll dice off-chain and calculate proof.
3. **Submit**: Each player authorizes their own `submit_roll` call to verify and record their one roll on-chain. Reusing a nonce that already recorded a roll is rejected, even from a different player.

## Cougr APIs used

- `circuits::fair_dice`: Implements the dice roll verification boundary specifications.
- `zk::Groth16Proof`: Holds proof payload.

## Recommended testing approach

Integrate `GameHarness` and `Scenario` runner combined with `test_fixtures::pipeline_proof` to simulate individual rolls and multi-player roll scenarios.

## Build and test commands

```bash
cargo test
stellar contract build
```

## Known limitations

- Simple single-roll mechanics.
- The seed is assumed to be cryptographically secure and generated off-chain.
- This example verifies a proof against a single committed seed. That does not stop the seed holder from grinding rolls before committing. Fairness against a malicious seed-holder requires a multi-party or commit-reveal circuit design, which is beyond this example's single-seed circuit.
