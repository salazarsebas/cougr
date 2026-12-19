use super::*;
use cougr_core::circuits::{sealed_bid, test_fixtures, CircuitId};
use cougr_core::test::GameHarness;
use soroban_sdk::{
    testutils::{Address as _, Ledger as _},
    xdr::ToXdr,
    Address, Bytes, BytesN, Env,
};

const COMMIT_DEADLINE: u64 = 2000;
const REVEAL_DEADLINE: u64 = 3000;

fn test_binding_hash(env: &Env, bid_commitment: &BytesN<32>, bidder: &Address) -> BytesN<32> {
    let mut bytes = Bytes::from_slice(env, &bid_commitment.to_array());
    bytes.append(&bidder.to_xdr(env));
    env.crypto().sha256(&bytes).to_bytes()
}

fn init_default_auction(
    env: &Env,
    client: &BlindAuctionClient<'_>,
    auction_id: &BytesN<32>,
) -> (Address, AuctionConfig) {
    env.ledger().set_timestamp(1000);
    let admin = Address::generate(env);
    let config = client.init_auction(
        &admin,
        &1000,
        auction_id,
        &COMMIT_DEADLINE,
        &REVEAL_DEADLINE,
    );
    (admin, config)
}

#[test]
fn init_auction_configures_sealed_bid_circuit() {
    let env = Env::default();
    env.mock_all_auths();
    let harness = GameHarness::new(env, BlindAuction);
    let client = BlindAuctionClient::new(harness.env(), harness.contract_id());
    let auction_id = BytesN::from_array(harness.env(), &[9u8; 32]);

    let (admin, config) = init_default_auction(harness.env(), &client, &auction_id);
    assert_eq!(config.max_bid, 1000);
    assert_eq!(config.auction_id, auction_id);
    assert_eq!(config.admin, admin);
    assert_eq!(config.commit_deadline, COMMIT_DEADLINE);
    assert_eq!(config.reveal_deadline, REVEAL_DEADLINE);

    let spec = sealed_bid(harness.env(), 1000).unwrap();
    assert_eq!(spec.circuit_id, CircuitId::SealedBid);
    assert_eq!(spec.layout.public_input_count(), 4);
}

#[test]
fn init_auction_rejects_reinitialization() {
    let env = Env::default();
    env.mock_all_auths();
    let harness = GameHarness::new(env, BlindAuction);
    let client = BlindAuctionClient::new(harness.env(), harness.contract_id());
    let auction_id = BytesN::from_array(harness.env(), &[9u8; 32]);
    let (admin, _config) = init_default_auction(harness.env(), &client, &auction_id);

    let result = client.try_init_auction(
        &admin,
        &1000,
        &auction_id,
        &COMMIT_DEADLINE,
        &REVEAL_DEADLINE,
    );
    assert!(result.is_err());
}

#[test]
fn init_auction_rejects_invalid_deadlines() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1000);
    let harness = GameHarness::new(env, BlindAuction);
    let client = BlindAuctionClient::new(harness.env(), harness.contract_id());
    let auction_id = BytesN::from_array(harness.env(), &[9u8; 32]);
    let admin = Address::generate(harness.env());

    assert!(client
        .try_init_auction(&admin, &1000, &auction_id, &1000, &REVEAL_DEADLINE)
        .is_err());
    assert!(client
        .try_init_auction(
            &admin,
            &1000,
            &auction_id,
            &COMMIT_DEADLINE,
            &COMMIT_DEADLINE
        )
        .is_err());
}

#[test]
fn honest_flow_accepts_fixture_proof() {
    let env = Env::default();
    env.mock_all_auths();
    let harness = GameHarness::new(env, BlindAuction);
    let client = BlindAuctionClient::new(harness.env(), harness.contract_id());
    let bidder = Address::generate(harness.env());
    let public = test_fixtures::pipeline_public_inputs(harness.env(), CircuitId::SealedBid);
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::SealedBid);
    let auction_id = BytesN::from_array(harness.env(), &public[0].bytes.to_array());
    let commit = BytesN::from_array(harness.env(), &public[1].bytes.to_array());

    init_default_auction(harness.env(), &client, &auction_id);

    let binding = test_binding_hash(harness.env(), &commit, &bidder);
    client.commit_bid(&bidder, &binding);

    harness.env().ledger().set_timestamp(2500);
    assert!(client.reveal_bid(&bidder, &commit, &50, &proof));
    let reveal = client.bid_reveal(&bidder);
    assert_eq!(reveal.revealed_bid, 50);
}

#[test]
fn reveal_bid_rejects_over_max_bid() {
    let env = Env::default();
    env.mock_all_auths();
    let harness = GameHarness::new(env, BlindAuction);
    let client = BlindAuctionClient::new(harness.env(), harness.contract_id());
    let bidder = Address::generate(harness.env());
    let public = test_fixtures::pipeline_public_inputs(harness.env(), CircuitId::SealedBid);
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::SealedBid);
    let auction_id = BytesN::from_array(harness.env(), &public[0].bytes.to_array());
    let commit = BytesN::from_array(harness.env(), &public[1].bytes.to_array());

    init_default_auction(harness.env(), &client, &auction_id);
    let binding = test_binding_hash(harness.env(), &commit, &bidder);
    client.commit_bid(&bidder, &binding);

    harness.env().ledger().set_timestamp(2500);
    assert!(!client.reveal_bid(&bidder, &commit, &1001, &proof));
}

#[test]
fn reveal_under_another_address_fails() {
    let env = Env::default();
    env.mock_all_auths();
    let harness = GameHarness::new(env, BlindAuction);
    let client = BlindAuctionClient::new(harness.env(), harness.contract_id());
    let bidder = Address::generate(harness.env());
    let thief = Address::generate(harness.env());
    let public = test_fixtures::pipeline_public_inputs(harness.env(), CircuitId::SealedBid);
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::SealedBid);
    let auction_id = BytesN::from_array(harness.env(), &public[0].bytes.to_array());
    let commit = BytesN::from_array(harness.env(), &public[1].bytes.to_array());

    init_default_auction(harness.env(), &client, &auction_id);
    let binding = test_binding_hash(harness.env(), &commit, &bidder);
    client.commit_bid(&bidder, &binding);
    // Identical bindings from different bidders are allowed, but the thief's
    // reveal still fails because the recomputed binding uses the thief address.
    client.commit_bid(&thief, &binding);

    harness.env().ledger().set_timestamp(2500);
    assert!(!client.reveal_bid(&thief, &commit, &50, &proof));
}

#[test]
fn reveal_without_commit_fails() {
    let env = Env::default();
    env.mock_all_auths();
    let harness = GameHarness::new(env, BlindAuction);
    let client = BlindAuctionClient::new(harness.env(), harness.contract_id());
    let bidder = Address::generate(harness.env());
    let public = test_fixtures::pipeline_public_inputs(harness.env(), CircuitId::SealedBid);
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::SealedBid);
    let auction_id = BytesN::from_array(harness.env(), &public[0].bytes.to_array());
    let commit = BytesN::from_array(harness.env(), &public[1].bytes.to_array());

    init_default_auction(harness.env(), &client, &auction_id);

    harness.env().ledger().set_timestamp(2500);
    assert!(!client.reveal_bid(&bidder, &commit, &50, &proof));
}

#[test]
fn commit_after_commit_deadline_fails() {
    let env = Env::default();
    env.mock_all_auths();
    let harness = GameHarness::new(env, BlindAuction);
    let client = BlindAuctionClient::new(harness.env(), harness.contract_id());
    let bidder = Address::generate(harness.env());
    let public = test_fixtures::pipeline_public_inputs(harness.env(), CircuitId::SealedBid);
    let auction_id = BytesN::from_array(harness.env(), &public[0].bytes.to_array());
    let commit = BytesN::from_array(harness.env(), &public[1].bytes.to_array());

    init_default_auction(harness.env(), &client, &auction_id);
    let binding = test_binding_hash(harness.env(), &commit, &bidder);

    harness.env().ledger().set_timestamp(COMMIT_DEADLINE);
    assert!(client.try_commit_bid(&bidder, &binding).is_err());
}

#[test]
fn reveal_bid_enforces_phase_ordering() {
    let env = Env::default();
    env.mock_all_auths();
    let harness = GameHarness::new(env, BlindAuction);
    let client = BlindAuctionClient::new(harness.env(), harness.contract_id());
    let bidder = Address::generate(harness.env());
    let public = test_fixtures::pipeline_public_inputs(harness.env(), CircuitId::SealedBid);
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::SealedBid);
    let auction_id = BytesN::from_array(harness.env(), &public[0].bytes.to_array());
    let commit = BytesN::from_array(harness.env(), &public[1].bytes.to_array());

    init_default_auction(harness.env(), &client, &auction_id);
    let binding = test_binding_hash(harness.env(), &commit, &bidder);
    client.commit_bid(&bidder, &binding);

    harness.env().ledger().set_timestamp(COMMIT_DEADLINE - 1);
    assert!(!client.reveal_bid(&bidder, &commit, &50, &proof));

    harness.env().ledger().set_timestamp(COMMIT_DEADLINE);
    assert!(!client.reveal_bid(&bidder, &commit, &50, &proof));

    harness.env().ledger().set_timestamp(REVEAL_DEADLINE);
    assert!(!client.reveal_bid(&bidder, &commit, &50, &proof));

    harness.env().ledger().set_timestamp(2500);
    assert!(client.reveal_bid(&bidder, &commit, &50, &proof));
}

#[test]
fn double_reveal_fails() {
    let env = Env::default();
    env.mock_all_auths();
    let harness = GameHarness::new(env, BlindAuction);
    let client = BlindAuctionClient::new(harness.env(), harness.contract_id());
    let bidder = Address::generate(harness.env());
    let public = test_fixtures::pipeline_public_inputs(harness.env(), CircuitId::SealedBid);
    let proof = test_fixtures::pipeline_proof(harness.env(), CircuitId::SealedBid);
    let auction_id = BytesN::from_array(harness.env(), &public[0].bytes.to_array());
    let commit = BytesN::from_array(harness.env(), &public[1].bytes.to_array());

    init_default_auction(harness.env(), &client, &auction_id);
    let binding = test_binding_hash(harness.env(), &commit, &bidder);
    client.commit_bid(&bidder, &binding);

    harness.env().ledger().set_timestamp(2500);
    assert!(client.reveal_bid(&bidder, &commit, &50, &proof));
    assert!(!client.reveal_bid(&bidder, &commit, &50, &proof));
}
