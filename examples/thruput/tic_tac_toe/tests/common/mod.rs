use thruput_sdk::*;
use tic_tac_toe::{Error, GameEnded, GameState, MoveMade, MoveResult, TicTacToeClient};

// Both executors register the same cases, each with a fresh deployment.
macro_rules! game_tests {
    ($run:ident) => {
        $run!(before_initialization);
        $run!(opening_and_alternating_turns);
        $run!(rejected_moves_preserve_state);
        $run!(winning_lines_and_winners);
        $run!(full_board_draw);
        $run!(reset_and_reinitialize);
        $run!(one_address_can_play_both_sides);
        $run!(exclusive_initialization_and_reset);
        $run!(competing_moves_in_one_block);
        $run!(move_and_reset_in_one_block);
        $run!(move_and_reset_in_one_transaction);
    };
}
pub(crate) use game_tests;

fn x() -> ContractAddress {
    ContractAddress::named("x")
}

fn o() -> ContractAddress {
    ContractAddress::named("o")
}

fn spectator() -> ContractAddress {
    ContractAddress::named("spectator")
}

pub struct Game {
    env: TestEnvironmentHandle,
    address: ContractAddress,
}

pub fn deploy(env: &TestEnvironmentHandle, hash: SHA256Hash) -> Game {
    static NONCE: SHA256Hash = thruput_sdk::sha256_static!("TIC_TAC_TOE_NONCE");
    let address = env
        .transact(|tx| {
            tx.call(&spectator())
                .run(move || deploy_contract(&NONCE, &hash))
        })
        .assert_return_as::<ContractAddress>();
    env.advance_block();
    Game {
        env: env.clone(),
        address,
    }
}

impl Game {
    fn init(&self, player_x: ContractAddress, player_o: ContractAddress) -> TransactResult {
        let address = self.address;
        self.env.transact(|tx| {
            tx.call(&spectator())
                .run(move || TicTacToeClient::new(&address).init_game(player_x, player_o))
        })
    }

    fn start(&self) -> GameState {
        let result = self.init(x(), o());
        result.assert_success();
        let opening = result.assert_return_as::<GameState>();
        result.assert_event_count(0);
        self.env.advance_block();
        opening
    }

    fn read(&self) -> TransactResult {
        let address = self.address;
        self.env.transact(|tx| {
            tx.call(&spectator())
                .run(move || TicTacToeClient::new(&address).get_state())
        })
    }

    fn state(&self) -> GameState {
        self.read().assert_return_as::<GameState>()
    }

    fn valid(&self, position: u32) -> bool {
        let address = self.address;
        self.env
            .transact(|tx| {
                tx.call(&spectator())
                    .run(move || TicTacToeClient::new(&address).is_valid_move(position))
            })
            .assert_return_as::<bool>()
    }

    fn winner(&self) -> Option<ContractAddress> {
        let address = self.address;
        self.env
            .transact(|tx| {
                tx.call(&spectator())
                    .run(move || TicTacToeClient::new(&address).get_winner())
            })
            .assert_return_as::<Option<ContractAddress>>()
    }

    fn reset(&self, caller: ContractAddress) -> TransactResult {
        let address = self.address;
        self.env.transact(|tx| {
            tx.call(&caller)
                .run(move || TicTacToeClient::new(&address).reset_game())
        })
    }

    // Leave the block open so a test can submit competing transactions.
    fn attempt(&self, caller: ContractAddress, position: u32) -> TransactResult {
        let address = self.address;
        self.env.transact(|tx| {
            tx.call(&caller)
                .run(move || TicTacToeClient::new(&address).make_move(position))
        })
    }

    fn rejected(&self, caller: ContractAddress, position: u32, code: &str) {
        let before = self.state();
        let tx = self.attempt(caller, position);
        tx.assert_success();
        let result = tx.assert_return_as::<MoveResult>();
        assert!(!result.success);
        assert_eq!(result.message.as_slice(), code.as_bytes());
        assert_eq!(result.game_state, before);
        tx.assert_event_count(0);
        self.env.advance_block();
        assert_eq!(self.state(), before);
    }

    // Start from an empty board and commit each turn in its own block.
    fn play(&self, positions: &[u32]) -> GameState {
        for (turn, &position) in positions.iter().enumerate() {
            let (player, mark) = if turn % 2 == 0 { (x(), 1) } else { (o(), 2) };
            let tx = self.attempt(player, position);
            tx.assert_success();
            let result = tx.assert_return_as::<MoveResult>();
            assert!(result.success, "{positions:?}, turn {turn}");
            assert_eq!(result.message.as_slice(), b"ok");
            let state = result.game_state;
            assert_eq!(state.cells[position as usize], mark);
            assert_eq!(state.move_count as usize, turn + 1);
            self.env.advance_block();
            assert_eq!(self.state(), state);

            let moves = tx.filter_events::<MoveMade>(&self.address);
            assert_eq!(moves.len(), 1);
            let expected = MoveMade {
                player,
                position,
                mark,
            };
            assert_eq!(
                moves[0].topic(1),
                Some(&Topic::from(expected.topic(1).unwrap()))
            );
            assert_eq!(moves[0].payload().position, position);
            assert_eq!(moves[0].payload().mark, mark);
            if turn + 1 < positions.len() {
                assert_eq!(state.status, 0);
                assert_eq!(state.is_x_turn, mark == 2);
                tx.assert_event_count(1);
            } else {
                tx.assert_event_count(2);
                let ends = tx.filter_events::<GameEnded>(&self.address);
                assert_eq!(ends.len(), 1);
                assert_eq!(ends[0].payload().status, state.status);
                assert_eq!(ends[0].payload().winner, self.winner());
                assert_eq!(state.is_x_turn, mark == 1);
            }
        }
        self.state()
    }
}

pub fn before_initialization(game: Game) {
    assert!(!game.valid(0));
    assert_eq!(game.winner(), None);
    for tx in [game.read(), game.attempt(x(), 0), game.reset(x())] {
        assert_eq!(tx.assert_abort_as::<Error>(), Error::NotInitialized);
    }
}

pub fn opening_and_alternating_turns(game: Game) {
    let opening = game.start();
    assert_eq!(
        opening,
        GameState {
            cells: [0; 9],
            player_x: x(),
            player_o: o(),
            is_x_turn: true,
            move_count: 0,
            status: 0,
        }
    );
    assert_eq!(game.state(), opening);
    assert_eq!(game.winner(), None);
    assert!((0..9).all(|i| game.valid(i)));
    for i in [9, 10, u32::MAX] {
        assert!(!game.valid(i));
    }
    for (player, position) in [(x(), 0), (o(), 4), (x(), 8)] {
        let tx = game.attempt(player, position);
        let result = tx.assert_return_as::<MoveResult>();
        assert!(result.success);
        game.env.advance_block();
        assert_eq!(game.state(), result.game_state);
        assert!(!game.valid(position));
        assert!(game.valid(1));
    }
    assert_eq!(
        game.state(),
        GameState {
            cells: [1, 0, 0, 0, 2, 0, 0, 0, 1],
            is_x_turn: false,
            move_count: 3,
            ..opening
        }
    );
}

pub fn rejected_moves_preserve_state(game: Game) {
    game.start();
    game.rejected(o(), 0, "notturn");
    game.rejected(spectator(), 0, "notplay");
    game.rejected(x(), 9, "invalid");
    game.rejected(spectator(), u32::MAX, "invalid");
    game.attempt(x(), 0).assert_success();
    game.env.advance_block();
    game.rejected(x(), 1, "notturn");
    game.rejected(x(), 0, "notturn");
    game.rejected(o(), 0, "occupied");
}

pub fn winning_lines_and_winners(game: Game) {
    for positions in [
        [0, 3, 1, 4, 2],
        [3, 0, 4, 1, 5],
        [6, 0, 7, 1, 8],
        [0, 1, 3, 2, 6],
        [1, 0, 4, 2, 7],
        [2, 0, 5, 1, 8],
        [0, 1, 4, 2, 8],
        [2, 0, 4, 1, 6],
    ] {
        game.start();
        assert_eq!(game.play(&positions).status, 1);
        assert_eq!(game.winner(), Some(x()));
    }
    assert!(!game.valid(8));
    game.rejected(o(), 8, "gameover");
    game.rejected(spectator(), 9, "gameover");

    for positions in [[0, 3, 1, 4, 8, 5], [0, 1, 2, 4, 3, 7], [1, 0, 2, 4, 5, 8]] {
        game.start();
        assert_eq!(game.play(&positions).status, 2);
        assert_eq!(game.winner(), Some(o()));
    }

    // A winning line on the ninth move takes precedence over a draw.
    game.start();
    assert_eq!(game.play(&[0, 1, 2, 5, 3, 6, 4, 7, 8]).status, 1);
    assert_eq!(game.winner(), Some(x()));
}

pub fn full_board_draw(game: Game) {
    let opening = game.start();
    let draw = game.play(&[0, 1, 2, 5, 3, 6, 4, 8, 7]);
    assert_eq!((draw.status, draw.move_count), (3, 9));
    assert_eq!(game.winner(), None);
    assert!((0..9).all(|i| !game.valid(i)));
    game.rejected(o(), 0, "gameover");
    assert_eq!(game.start(), opening);
}

pub fn reset_and_reinitialize(game: Game) {
    let opening = game.start();
    assert_eq!(
        game.init(o(), x()).assert_abort_as::<Error>(),
        Error::GameInProgress
    );
    game.attempt(x(), 4).assert_success();
    game.env.advance_block();
    let active = game.state();
    assert_eq!(
        game.init(o(), x()).assert_abort_as::<Error>(),
        Error::GameInProgress
    );
    assert_eq!(
        game.reset(spectator()).assert_abort_as::<Error>(),
        Error::NotPlayer
    );
    game.env.advance_block();
    assert_eq!(game.state(), active);

    let reset = game.reset(o());
    assert_eq!(reset.assert_return_as::<GameState>(), opening);
    reset.assert_event_count(0);
    game.env.advance_block();
    assert_eq!(game.state(), opening);
    game.play(&[0, 3, 1, 4, 2]);
    assert_eq!(game.reset(x()).assert_return_as::<GameState>(), opening);
    game.env.advance_block();
    assert_eq!(game.state(), opening);
    game.play(&[0, 3, 1, 4, 2]);
    game.init(o(), x()).assert_success();
    game.env.advance_block();
    assert_eq!(
        game.state(),
        GameState {
            player_x: o(),
            player_o: x(),
            ..opening
        }
    );
}

pub fn one_address_can_play_both_sides(game: Game) {
    game.init(x(), x()).assert_success();
    game.env.advance_block();
    for position in [0, 1] {
        assert!(
            game.attempt(x(), position)
                .assert_return_as::<MoveResult>()
                .success
        );
        game.env.advance_block();
    }
    assert_eq!(game.state().cells, [1, 2, 0, 0, 0, 0, 0, 0, 0]);
}

pub fn exclusive_initialization_and_reset(game: Game) {
    let init = game.init(x(), o());
    init.assert_success();
    game.init(x(), o())
        .assert_commit_failed_nondeterministically();
    game.env.advance_block();
    let opening = init.assert_return_as::<GameState>();
    assert_eq!(game.state(), opening);

    // A rejected move must leave the block available for a valid write.
    let rejected = game.attempt(o(), 0);
    rejected.assert_success();
    assert!(!rejected.assert_return_as::<MoveResult>().success);
    game.reset(x()).assert_success();
    game.reset(o()).assert_commit_failed_nondeterministically();
    game.env.advance_block();
    assert_eq!(game.state(), opening);
}

pub fn competing_moves_in_one_block(game: Game) {
    let opening = game.start();
    let tx = game.attempt(x(), 0);
    tx.assert_success();
    let first = tx.assert_return_as::<MoveResult>();
    assert!(first.success);
    // An ordinary non-exclusive write could accept two identical moves.
    game.attempt(x(), 0)
        .assert_commit_failed_nondeterministically();
    game.attempt(x(), 8)
        .assert_commit_failed_nondeterministically();
    game.env.advance_block();
    assert_eq!(
        game.state(),
        GameState {
            cells: [1, 0, 0, 0, 0, 0, 0, 0, 0],
            move_count: 1,
            is_x_turn: false,
            ..opening
        }
    );
    assert_eq!(game.state(), first.game_state);
}

pub fn move_and_reset_in_one_block(game: Game) {
    let opening = game.start();
    game.attempt(x(), 0).assert_success();
    game.env.advance_block();
    let tx = game.attempt(o(), 4);
    tx.assert_success();
    let first = tx.assert_return_as::<MoveResult>();
    assert!(first.success);
    game.reset(x()).assert_commit_failed_nondeterministically();
    game.env.advance_block();
    assert_eq!(
        game.state(),
        GameState {
            cells: [1, 0, 0, 0, 2, 0, 0, 0, 0],
            move_count: 2,
            ..opening
        }
    );
    assert_eq!(game.state(), first.game_state);

    game.reset(o()).assert_success();
    game.attempt(x(), 8)
        .assert_commit_failed_nondeterministically();
    game.env.advance_block();
    assert_eq!(game.state(), opening);
}

pub fn move_and_reset_in_one_transaction(game: Game) {
    let opening = game.start();
    let address = game.address;
    let result = game.env.transact(|tx| {
        tx.call(&x()).run(move || {
            let client = TicTacToeClient::new(&address);
            let moved = client.make_move(4).success;
            let blocked =
                client.try_reset_game().unwrap_err().try_as() == Some(Error::AlreadyChanged);
            (moved, blocked)
        })
    });
    result.assert_success();
    assert_eq!(result.assert_return_as::<(bool, bool)>(), (true, true));
    result.assert_event_count(1);
    game.env.advance_block();
    assert_eq!(
        game.state(),
        GameState {
            cells: [0, 0, 0, 0, 1, 0, 0, 0, 0],
            move_count: 1,
            is_x_turn: false,
            ..opening
        }
    );
}
