use thruput_sdk::storage::Value;
use thruput_sdk::*;

const PLAYING: u32 = 0;
const X: u32 = 1;
const O: u32 = 2;
const DRAW: u32 = 3;

const LINES: [[usize; 3]; 8] = [
    [0, 1, 2],
    [3, 4, 5],
    [6, 7, 8],
    [0, 3, 6],
    [1, 4, 7],
    [2, 5, 8],
    [0, 4, 8],
    [2, 4, 6],
];

#[contract_exception]
pub enum Error {
    NotInitialized = 1,
    GameInProgress = 2,
    NotPlayer = 3,
    AlreadyChanged = 4,
    MoveCountOverflow = 5,
}

/// Cells are numbered 0 to 8 in row order. Each holds 0 (empty), 1 (X) or 2 (O).
#[contract_type]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GameState {
    pub cells: [u32; 9],
    pub player_x: ContractAddress,
    pub player_o: ContractAddress,
    pub is_x_turn: bool,
    pub move_count: u32,
    /// 0 while playing, 1 for an X win, 2 for an O win, 3 for a draw.
    pub status: u32,
}

impl GameState {
    fn new(player_x: ContractAddress, player_o: ContractAddress) -> Self {
        Self {
            cells: [0; 9],
            player_x,
            player_o,
            is_x_turn: true,
            move_count: 0,
            status: PLAYING,
        }
    }

    fn is_player(&self, caller: ContractAddress) -> bool {
        caller == self.player_x || caller == self.player_o
    }

    fn winner(&self) -> Option<ContractAddress> {
        match self.status {
            X => Some(self.player_x),
            O => Some(self.player_o),
            _ => None,
        }
    }

    fn outcome(&self, mark: u32) -> u32 {
        // The ninth move can still win.
        for [a, b, c] in LINES {
            if self.cells[a] == mark && self.cells[b] == mark && self.cells[c] == mark {
                return mark;
            }
        }
        if self.move_count == 9 { DRAW } else { PLAYING }
    }
}

#[contract_type]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MoveResult {
    pub success: bool,
    pub game_state: GameState,
    /// The same short codes as the Soroban example, including `ok` on success.
    pub message: BytesM<8>,
}

impl MoveResult {
    fn new(game_state: GameState, code: &'static str) -> Self {
        Self {
            success: code == "ok",
            game_state,
            message: code.try_into().expect("move codes fit in eight bytes"),
        }
    }
}

#[derive(Event, Clone, Debug)]
pub struct MoveMade {
    #[topic]
    pub player: ContractAddress,
    pub position: u32,
    pub mark: u32,
}

/// Follows the final move. A draw has no winner.
#[derive(Event, Clone, Debug)]
pub struct GameEnded {
    pub status: u32,
    pub winner: Option<ContractAddress>,
}

#[derive(Debug, ReadXDR, WriteXDR)]
#[xdrs(crate = "thruput_sdk::xdr")]
struct StoredGame {
    state: GameState,
    last_change_height: i64,
}

#[derive(Debug)]
#[thruput_sdk::storage]
pub struct TicTacToe {
    game: Value<StoredGame>,
}

#[contract(throws = Error, emits(MoveMade, GameEnded))]
impl TicTacToe {
    /// Anyone can start the first match or replace a finished one.
    pub fn init_game(&mut self, player_x: ContractAddress, player_o: ContractAddress) -> GameState {
        let previous = self.load();
        if let Some(game) = &previous {
            ensure(game.state.status != PLAYING, Error::GameInProgress);
        }
        let state = GameState::new(player_x, player_o);
        self.save(previous.as_ref(), state);
        state
    }

    /// A rejected move returns the unchanged board without writing or emitting events.
    pub fn make_move(&mut self, position: u32) -> MoveResult {
        let game = self.load().or_throw(Error::NotInitialized);
        let mut state = game.state;
        if state.status != PLAYING {
            return MoveResult::new(state, "gameover");
        }
        let index = position as usize;
        if index >= state.cells.len() {
            return MoveResult::new(state, "invalid");
        }
        let player = get_caller();
        if !state.is_player(player) {
            return MoveResult::new(state, "notplay");
        }
        let (expected, mark) = if state.is_x_turn {
            (state.player_x, X)
        } else {
            (state.player_o, O)
        };
        if player != expected {
            return MoveResult::new(state, "notturn");
        }
        if state.cells[index] != 0 {
            return MoveResult::new(state, "occupied");
        }

        state.cells[index] = mark;
        state.move_count = state
            .move_count
            .checked_add(1)
            .or_throw(Error::MoveCountOverflow);
        state.status = state.outcome(mark);
        if state.status == PLAYING {
            state.is_x_turn = !state.is_x_turn;
        }
        self.save(Some(&game), state);

        log_event(&MoveMade {
            player,
            position,
            mark,
        });
        if state.status != PLAYING {
            log_event(&GameEnded {
                status: state.status,
                winner: state.winner(),
            });
        }
        MoveResult::new(state, "ok")
    }

    /// Return the board, players and turn, or throw if no match has started.
    #[contract(effect = "readOnly")]
    pub fn get_state(&self) -> GameState {
        self.load().or_throw(Error::NotInitialized).state
    }

    /// Check the square independently of who is asking.
    #[contract(effect = "readOnly")]
    pub fn is_valid_move(&self, position: u32) -> bool {
        self.load().is_some_and(|game| {
            game.state.status == PLAYING && game.state.cells.get(position as usize) == Some(&0)
        })
    }

    /// No winner before initialization, during play or after a draw.
    #[contract(effect = "readOnly")]
    pub fn get_winner(&self) -> Option<ContractAddress> {
        self.load().and_then(|game| game.state.winner())
    }

    /// Either player can clear even a running match. X starts again.
    pub fn reset_game(&mut self) -> GameState {
        let game = self.load().or_throw(Error::NotInitialized);
        ensure(game.state.is_player(get_caller()), Error::NotPlayer);
        let state = GameState::new(game.state.player_x, game.state.player_o);
        self.save(Some(&game), state);
        state
    }

    fn load(&self) -> Option<StoredGame> {
        self.game.try_get().none_if_missing()
    }

    fn save(&mut self, previous: Option<&StoredGame>, state: GameState) {
        // Sequential calls in one transaction see earlier writes. An exclusive
        // write alone only excludes *other* transactions, even for equal moves.
        let height = get_block_height().into_inner();
        if let Some(game) = previous {
            ensure(game.last_change_height != height, Error::AlreadyChanged);
        }
        self.game.set_exclusive(&StoredGame {
            state,
            last_change_height: height,
        });
    }
}
