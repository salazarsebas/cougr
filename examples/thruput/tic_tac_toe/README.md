# Tic-tac-toe on Thruput

This standalone port of the [Soroban example](../../tic_tac_toe/README.md)
shows how to keep two players from changing the same board in one block.
Thruput is the Stellar Development Foundation's technology preview on its
own FutureNet. Stellar testnet remains Cougr's primary target.

## Public contract API

| Method | Returns | Behavior |
| --- | --- | --- |
| `init_game(player_x: ContractAddress, player_o: ContractAddress)` | `GameState` | Starts a match with X to move. Throws `GameInProgress` during a match. |
| `make_move(position: u32)` | `MoveResult` | Places the caller's mark if the move is legal. |
| `reset_game()` | `GameState` | Clears the board and keeps the players. Throws `NotPlayer` for other callers. |
| `get_state()` | `GameState` | Reads the board, players, turn, move count and status. |
| `is_valid_move(position: u32)` | `bool` | Checks for an empty cell in an active game, regardless of caller. |
| `get_winner()` | `Option<ContractAddress>` | Returns the winner's address or `None` if neither player has won. |

The last three methods are read-only. Before initialization, `is_valid_move`
returns `false` and `get_winner` returns `None`. Reading the state, moving or
resetting throws `NotInitialized`.

Cells run from 0 to 8 in row order. Each holds 0 (empty), 1 (X) or 2 (O).
For example, after initialization, play X at 0, O at 3, X at 1, O at 4 and
X at 2, waiting for each block to commit. X wins the top row. Status is 0
during play, 1 for an X win, 2 for an O win and 3 for a draw.

`MoveResult` includes `success`, `game_state` and `message`. A successful
move returns `ok` and emits `MoveMade` with a player topic and a position
and mark in the payload. A final move also emits `GameEnded` with the status
and optional winner. A rejected move returns the unchanged state and
`gameover`, `invalid`, `notplay`, `notturn` or `occupied`. Rejections,
initialization and resets emit no events.

## One change per block

Transactions in a block read the same committed board. Two identical moves
could both succeed with ordinary writes because they write the same value.
Initialization, moves and resets all call `set_exclusive` on the same
`Value`. At most one competing transaction lands, even for a move racing
a reset. If yours is excluded, read the committed board before retrying.

Calls within one transaction can see earlier writes. The contract stores
`last_change_height` alongside `GameState` and throws `AlreadyChanged` if
another call tries to write at that height.

## Build and test

Install the CLI with `cargo install thruput --locked --version 0.49.1`.
From this directory, run:

```sh
cargo fmt --check
cargo test
thruput build
thruput test
```

`cargo test` runs the shared tests in `tests/common` natively. `thruput test`
runs them in the RV32 guest. Both use `TestEnvironment::no_cost()`, so
neither checks storage deposits.

## Deploy to FutureNet

Set up the CLI and a signing wallet once, fund it with test tokens and
[estimate the deployment](https://www.thruput.network/docs/cli/deploy-and-call/).

```sh
thruput init
thruput airdrop --profile futurenet
thruput deploy --profile futurenet --estimate
```

Set `TOTAL_FUNDING` to the reported minimum for code plus enough native
tokens for one fixed-size storage entry. The first game locks that deposit
from the contract's own free balance. All later games reuse the same entry.
The minimum alone leaves no free balance and cannot be used with `--init`.

Set `PLAYER_X` and `PLAYER_O` to the two wallet contract addresses. Start
the game in the deployment transaction so nobody else can pick the first
players.

```sh
thruput deploy --profile futurenet --fund "$TOTAL_FUNDING" \
  --init init_game --init-arg "$PLAYER_X" --init-arg "$PLAYER_O"
```

A write the contract cannot afford is excluded from the block. To check
the balance and top it up, set `AMOUNT` to the additional native tokens
and use the deployed alias:

```sh
thruput balance tic-tac-toe --profile futurenet
thruput transfer tic-tac-toe "$AMOUNT" --profile futurenet
```

FutureNet can reset. Keep deployed addresses saved in `thruput.toml` out of git.

## Differences from the Soroban version

| Soroban | Thruput | Reason |
| --- | --- | --- |
| Cougr world, components and `Env` | Standalone `thruput-sdk` contract | The guest runs RV32 code and cannot execute Soroban Wasm. |
| `player.require_auth()` | `make_move` and `reset_game` use `get_caller()` without a player argument | Only the immediate caller is visible. A relay or forwarding contract cannot act on a player's behalf. |
| Board vector and turn components in instance storage | One fixed-size value with `[u32; 9]` cells and a change height | The board and turn must change together. Exclusive writes and the height check enforce one change per block. |
| Rent and TTL | `--fund` covers the storage deposit at deployment | The contract pays up front for its single entry. |
| Panics and `Symbol` messages | Typed exceptions and ASCII codes in `BytesM<8>` | The guest can return the same short codes without allocating a string. A rejected move still returns a result. |
| No gameplay events | Typed `MoveMade` and `GameEnded` events | Clients can follow moves and results without polling the board. |
| Release overflow checks enabled | Bounded positions and move counts | The generated release profile disables overflow checks. Only nine cells can be filled. |

## Known limitations

As in the original, anyone can choose the players before the first match or
after a game ends. One address can play both sides. Either player can reset
an active match without the other's consent.
