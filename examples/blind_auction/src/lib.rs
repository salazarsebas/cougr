//! blind_auction - canonical Cougr ZK circuits example for sealed-bid reveals.

#![no_std]

use cougr_core::circuits::sealed_bid;
use cougr_core::zk::Groth16Proof;
use soroban_sdk::{
    contract, contractimpl, contracttype, symbol_short, xdr::ToXdr, Address, Bytes, BytesN, Env,
    Symbol,
};

const SECONDS_PER_LEDGER: u64 = 5;
const TTL_MARGIN_LEDGERS: u64 = 100;
const MIN_TTL_LEDGERS: u32 = 1_000;
const MAX_TTL_LEDGERS: u32 = 5_000_000;

#[contracttype]
#[derive(Clone, Debug)]
pub struct AuctionConfig {
    pub max_bid: u32,
    pub auction_id: BytesN<32>,
    pub admin: Address,
    pub commit_deadline: u64,
    pub reveal_deadline: u64,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct BidReveal {
    pub bidder: Address,
    pub revealed_bid: u32,
}

#[contract]
#[derive(Clone)]
pub struct BlindAuction;

#[contractimpl]
impl BlindAuction {
    pub fn init_auction(
        env: Env,
        admin: Address,
        max_bid: u32,
        auction_id: BytesN<32>,
        commit_deadline: u64,
        reveal_deadline: u64,
    ) -> AuctionConfig {
        admin.require_auth();
        if env.storage().instance().has(&auction_key(&env)) {
            panic!("auction already initialized");
        }
        let now = env.ledger().timestamp();
        if commit_deadline <= now {
            panic!("commit deadline must be in the future");
        }
        if reveal_deadline <= commit_deadline {
            panic!("reveal deadline must be after commit deadline");
        }
        let _spec = sealed_bid(&env, max_bid).expect("valid auction");
        let config = AuctionConfig {
            max_bid,
            auction_id,
            admin,
            commit_deadline,
            reveal_deadline,
        };
        env.storage().instance().set(&auction_key(&env), &config);
        config
    }

    pub fn commit_bid(env: Env, bidder: Address, binding: BytesN<32>) {
        bidder.require_auth();
        let config = load_config(&env);
        if env.ledger().timestamp() >= config.commit_deadline {
            panic!("commit phase closed");
        }
        let key = commit_key(&env, &bidder);
        env.storage().persistent().set(&key, &binding);
        extend_persistent_ttl(&env, &key, config.reveal_deadline);
    }

    pub fn reveal_bid(
        env: Env,
        bidder: Address,
        bid_commitment: BytesN<32>,
        revealed_bid: u32,
        proof: Groth16Proof,
    ) -> bool {
        bidder.require_auth();
        let config = load_config(&env);
        let now = env.ledger().timestamp();
        if now <= config.commit_deadline || now >= config.reveal_deadline {
            return false;
        }

        let commit_storage_key = commit_key(&env, &bidder);
        let stored_binding: BytesN<32> = match env.storage().persistent().get(&commit_storage_key) {
            Some(binding) => binding,
            None => return false,
        };
        if stored_binding != binding_hash(&env, &bid_commitment, &bidder) {
            return false;
        }

        let reveal_storage_key = bid_key(&env, &bidder);
        if env.storage().persistent().has(&reveal_storage_key) {
            return false;
        }

        let spec = sealed_bid(&env, config.max_bid).expect("circuit spec");
        let ok = spec
            .verify_bid_reveal(
                &env,
                &proof,
                &config.auction_id,
                &bid_commitment,
                revealed_bid,
            )
            .unwrap_or(false);
        if !ok {
            return false;
        }

        let reveal = BidReveal {
            bidder: bidder.clone(),
            revealed_bid,
        };
        env.storage().persistent().set(&reveal_storage_key, &reveal);
        extend_persistent_ttl(&env, &reveal_storage_key, config.reveal_deadline);
        true
    }

    pub fn bid_reveal(env: Env, bidder: Address) -> BidReveal {
        env.storage()
            .persistent()
            .get(&bid_key(&env, &bidder))
            .expect("no reveal")
    }
}

fn load_config(env: &Env) -> AuctionConfig {
    env.storage()
        .instance()
        .get(&auction_key(env))
        .expect("auction not initialized")
}

fn binding_hash(env: &Env, bid_commitment: &BytesN<32>, bidder: &Address) -> BytesN<32> {
    let mut bytes = Bytes::from_slice(env, &bid_commitment.to_array());
    bytes.append(&bidder.to_xdr(env));
    env.crypto().sha256(&bytes).to_bytes()
}

fn extend_persistent_ttl(env: &Env, key: &(Symbol, Address), reveal_deadline: u64) {
    let now = env.ledger().timestamp();
    let remaining_seconds = reveal_deadline.saturating_sub(now);
    let ledgers = remaining_seconds
        .saturating_div(SECONDS_PER_LEDGER)
        .saturating_add(TTL_MARGIN_LEDGERS);
    let extend_to = (ledgers.min(u64::from(MAX_TTL_LEDGERS)) as u32).max(MIN_TTL_LEDGERS);
    env.storage()
        .persistent()
        .extend_ttl(key, extend_to / 2, extend_to);
}

fn auction_key(_env: &Env) -> Symbol {
    symbol_short!("auction")
}

fn commit_key(_env: &Env, bidder: &Address) -> (Symbol, Address) {
    (symbol_short!("commit"), bidder.clone())
}

fn bid_key(_env: &Env, bidder: &Address) -> (Symbol, Address) {
    (symbol_short!("bid"), bidder.clone())
}

#[cfg(test)]
mod tests;
