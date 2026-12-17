//! Integration tests for {{crate_name}}.
//!
//! These run through `cougr_core::test::GameHarness`, the sandbox the canonical
//! examples use. The proof and commitments come from
//! `cougr_core::circuits::test_fixtures`, which ships the artifacts produced by
//! the Circom pipeline - the fixture hand belongs to seat `2` of a 52-card,
//! 5-card-hand table, so the tests seat three players before proving.

use crate::components::{dealer_key, deck_root_key, hand_key, TableConfig};
use crate::systems::{validate_config, TableError, MAX_DECK_SIZE};
use crate::{{ContractName}};
use crate::{{ContractName}}Client;
use cougr_core::circuits::{test_fixtures, CircuitId};
use cougr_core::test::{GameHarness, PlayerSlot};
use soroban_sdk::testutils::{Address as _, MockAuth, MockAuthInvoke};
use soroban_sdk::{Address, BytesN, Env, IntoVal};

const DECK_SIZE: u32 = 52;
const HAND_SIZE: u32 = 5;
/// Seat the pipeline fixture proof was generated for.
const PROVING_SEAT: u32 = 2;

/// A harness with three seated players and an initialised table.
fn seated_table() -> GameHarness {
    seated_table_with_root(None)
}

fn seated_table_with_root(root: Option<[u8; 32]>) -> GameHarness {
    let env = Env::default();
    let mut harness = GameHarness::new(env, {{ContractName}});
    harness.mock_players(3);
    harness.mock_all_auths();

    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let (fixture_root, _) = fixture_commitments(harness.env());
    let root = root
        .map(|bytes| BytesN::from_array(harness.env(), &bytes))
        .unwrap_or(fixture_root);
    client.init_table(harness.player(PlayerSlot(0)), &root, &DECK_SIZE, &HAND_SIZE);
    for slot in 0..3 {
        client.join_table(harness.player(PlayerSlot(slot)));
    }

    harness
}

/// The deck root and hand commitment the fixture proof was built from.
fn fixture_commitments(env: &Env) -> (BytesN<32>, BytesN<32>) {
    let public = test_fixtures::pipeline_public_inputs(env, CircuitId::HiddenCards);
    (
        BytesN::from_array(env, &public[0].bytes.to_array()),
        BytesN::from_array(env, &public[1].bytes.to_array()),
    )
}

#[test]
fn init_table_freezes_the_configuration() {
    let harness = seated_table();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());

    let expected = TableConfig {
        deck_size: DECK_SIZE,
        hand_size: HAND_SIZE,
    };
    assert_eq!(client.table(), Some(expected));
}

#[test]
fn a_hand_larger_than_the_deck_is_rejected() {
    let env = Env::default();
    let harness = GameHarness::new(env, {{ContractName}});
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());

    harness.env().mock_all_auths();
    let dealer = Address::generate(harness.env());
    let (root, _) = fixture_commitments(harness.env());
    assert_eq!(
        client.try_init_table(&dealer, &root, &10, &11),
        Err(Ok(TableError::HandSizeOutOfRange))
    );
    assert_eq!(client.table(), None);
}

#[test]
fn an_oversized_deck_is_rejected() {
    let env = Env::default();
    let harness = GameHarness::new(env, {{ContractName}});
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());

    harness.env().mock_all_auths();
    let dealer = Address::generate(harness.env());
    let (root, _) = fixture_commitments(harness.env());
    assert_eq!(
        client.try_init_table(&dealer, &root, &(MAX_DECK_SIZE + 1), &5),
        Err(Ok(TableError::DeckSizeOutOfRange))
    );
}

#[test]
fn seats_are_handed_out_in_join_order() {
    let harness = seated_table();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());

    for slot in 0..3u32 {
        let player = harness.player(PlayerSlot(slot));
        assert_eq!(client.seat_of(player), Some(slot));
    }
}

#[test]
fn joining_twice_keeps_the_same_seat() {
    let harness = seated_table();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let player = harness.player(PlayerSlot(1));

    assert_eq!(client.join_table(player), 1);
    assert_eq!(client.seat_of(player), Some(1));
}

#[test]
fn a_valid_deal_proof_verifies_and_is_counted() {
    let harness = seated_table();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let player = harness.player(PlayerSlot(PROVING_SEAT));
    let (_, hand) = fixture_commitments(harness.env());
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::HiddenCards);

    assert!(client.verify_deal(player, &hand, &proof));
    assert_eq!(client.deals_verified(player), 1);
}

#[test]
fn a_tampered_hand_commitment_does_not_verify() {
    let harness = seated_table();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let player = harness.player(PlayerSlot(PROVING_SEAT));
    let (_, hand) = fixture_commitments(harness.env());
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::HiddenCards);
    let forged = BytesN::from_array(harness.env(), &[0u8; 32]);

    assert!(!client.verify_deal(player, &forged, &proof));
    assert_eq!(client.deals_verified(player), 0);
    assert!(client.verify_deal(player, &hand, &proof));
    assert_eq!(client.deals_verified(player), 1);
}

#[test]
fn a_proof_for_another_seat_does_not_verify() {
    let harness = seated_table();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let other_seat = harness.player(PlayerSlot(0));
    let (_, hand) = fixture_commitments(harness.env());
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::HiddenCards);

    assert!(!client.verify_deal(other_seat, &hand, &proof));
}

#[test]
#[should_panic(expected = "player has not joined the table")]
fn an_unseated_player_cannot_submit_a_deal() {
    let harness = seated_table();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let stranger = Address::generate(harness.env());
    let (_, hand) = fixture_commitments(harness.env());
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::HiddenCards);

    client.verify_deal(&stranger, &hand, &proof);
}

#[test]
fn validate_config_rejects_an_empty_deck() {
    let config = TableConfig {
        deck_size: 0,
        hand_size: 1,
    };

    assert_eq!(
        validate_config(&config),
        Err(TableError::DeckSizeOutOfRange)
    );
}

#[test]
fn a_proof_from_a_different_deck_is_rejected() {
    let harness = seated_table_with_root(Some([0; 32]));
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let player = harness.player(PlayerSlot(PROVING_SEAT));
    let (_, hand) = fixture_commitments(harness.env());
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::HiddenCards);

    assert!(!client.verify_deal(player, &hand, &proof));
    assert_eq!(client.deals_verified(player), 0);
}

#[test]
fn init_table_requires_the_dealers_auth() {
    let env = Env::default();
    let harness = GameHarness::new(env, {{ContractName}});
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let dealer = Address::generate(harness.env());
    let (root, _) = fixture_commitments(harness.env());

    assert!(client
        .try_init_table(&dealer, &root, &DECK_SIZE, &HAND_SIZE)
        .is_err());
    assert_eq!(client.table(), None);
    client
        .mock_auths(&[MockAuth {
            address: &dealer,
            invoke: &MockAuthInvoke {
                contract: harness.contract_id(),
                fn_name: "init_table",
                args: (dealer.clone(), root.clone(), DECK_SIZE, HAND_SIZE).into_val(harness.env()),
                sub_invokes: &[],
            },
        }])
        .init_table(&dealer, &root, &DECK_SIZE, &HAND_SIZE);
    harness.env().as_contract(harness.contract_id(), || {
        assert_eq!(
            harness
                .env()
                .storage()
                .instance()
                .get::<_, Address>(&dealer_key()),
            Some(dealer)
        );
        assert_eq!(
            harness
                .env()
                .storage()
                .instance()
                .get::<_, BytesN<32>>(&deck_root_key()),
            Some(root)
        );
    });
}

#[test]
fn a_second_init_cannot_replace_the_table() {
    let harness = seated_table();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let dealer = harness.player(PlayerSlot(0));
    let stranger = Address::generate(harness.env());
    let (root, hand) = fixture_commitments(harness.env());
    let other_root = BytesN::from_array(harness.env(), &[0; 32]);
    for caller in [dealer, &stranger] {
        assert_eq!(
            client.try_init_table(caller, &other_root, &32, &3),
            Err(Ok(TableError::AlreadyInitialised))
        );
    }
    assert_eq!(
        client.table(),
        Some(TableConfig {
            deck_size: DECK_SIZE,
            hand_size: HAND_SIZE
        })
    );
    harness.env().as_contract(harness.contract_id(), || {
        assert_eq!(
            harness
                .env()
                .storage()
                .instance()
                .get::<_, Address>(&dealer_key()),
            Some(dealer.clone())
        );
        assert_eq!(
            harness
                .env()
                .storage()
                .instance()
                .get::<_, BytesN<32>>(&deck_root_key()),
            Some(root)
        );
    });
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::HiddenCards);
    assert!(client.verify_deal(harness.player(PlayerSlot(PROVING_SEAT)), &hand, &proof));
}

#[test]
fn verify_deal_requires_the_seated_players_auth() {
    let harness = seated_table();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let player = harness.player(PlayerSlot(PROVING_SEAT));
    let (_, hand) = fixture_commitments(harness.env());
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::HiddenCards);

    harness.env().mock_auths(&[]);
    assert!(client.try_verify_deal(player, &hand, &proof).is_err());
    assert_eq!(client.deals_verified(player), 0);
    assert!(client
        .mock_auths(&[MockAuth {
            address: player,
            invoke: &MockAuthInvoke {
                contract: harness.contract_id(),
                fn_name: "verify_deal",
                args: (player.clone(), hand.clone(), proof.clone()).into_val(harness.env()),
                sub_invokes: &[],
            },
        }])
        .verify_deal(player, &hand, &proof));
    assert_eq!(client.deals_verified(player), 1);
}

#[test]
fn the_same_proof_cannot_count_twice() {
    let harness = seated_table();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let player = harness.player(PlayerSlot(PROVING_SEAT));
    let (_, hand) = fixture_commitments(harness.env());
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::HiddenCards);

    assert_eq!(client.deals_verified(player), 0);
    assert!(client.verify_deal(player, &hand, &proof));
    assert!(!client.verify_deal(player, &hand, &proof));
    assert_eq!(client.deals_verified(player), 1);
    harness.env().as_contract(harness.contract_id(), || {
        assert_eq!(
            harness
                .env()
                .storage()
                .instance()
                .get::<_, BytesN<32>>(&hand_key(PROVING_SEAT)),
            Some(hand)
        );
    });
}

#[test]
fn a_valid_hand_is_rejected_when_the_seat_has_another_commitment() {
    let harness = seated_table();
    let client = {{ContractName}}Client::new(harness.env(), harness.contract_id());
    let player = harness.player(PlayerSlot(PROVING_SEAT));
    let (root, hand) = fixture_commitments(harness.env());
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::HiddenCards);
    let other_hand = BytesN::from_array(harness.env(), &[1; 32]);
    assert_ne!(hand, other_hand);
    assert!(crate::systems::verify_deal(
        harness.env(),
        &client.table().unwrap(),
        PROVING_SEAT,
        &root,
        &hand,
        &proof
    ));

    // Model an earlier accepted hand without changing the circuit or its single
    // proof fixture. The incoming proof is valid, but this seat is already used.
    harness.env().as_contract(harness.contract_id(), || {
        harness
            .env()
            .storage()
            .instance()
            .set(&hand_key(PROVING_SEAT), &other_hand);
        {{ContractName}}::record_deal(harness.env(), PROVING_SEAT);
    });
    assert!(!client.verify_deal(player, &hand, &proof));
    assert_eq!(client.deals_verified(player), 1);
    harness.env().as_contract(harness.contract_id(), || {
        assert_eq!(
            harness
                .env()
                .storage()
                .instance()
                .get::<_, BytesN<32>>(&hand_key(PROVING_SEAT)),
            Some(other_hand)
        );
    });
}
