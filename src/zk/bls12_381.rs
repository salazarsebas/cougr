//! BLS12-381 curve operation wrappers for Cougr.
//!
//! Provides ergonomic wrappers around Stellar Protocol 22+ BLS12-381
//! host functions. These complement the BN254 wrappers in `crypto.rs`.

use soroban_sdk::crypto::bls12_381::{
    Bls12381Fr, Bls12381G1Affine, Bls12381G2Affine, G2_SERIALIZED_SIZE,
};
use soroban_sdk::{Bytes, BytesN, Env, Vec};

use super::error::ZKError;
use super::types::{Bls12381G1Point, Bls12381G2Point, Bls12381Scalar};

/// Add two BLS12-381 G1 points.
///
/// Wraps `env.crypto().bls12_381().g1_add()`.
pub fn bls12_381_g1_add(
    env: &Env,
    p1: &Bls12381G1Point,
    p2: &Bls12381G1Point,
) -> Result<Bls12381G1Point, ZKError> {
    let a = Bls12381G1Affine::from_bytes(p1.bytes.clone());
    let b = Bls12381G1Affine::from_bytes(p2.bytes.clone());
    let result = env.crypto().bls12_381().g1_add(&a, &b);
    Ok(Bls12381G1Point {
        bytes: result.to_bytes(),
    })
}

/// Multiply a BLS12-381 G1 point by a scalar.
///
/// Wraps `env.crypto().bls12_381().g1_mul()`.
pub fn bls12_381_g1_mul(
    env: &Env,
    point: &Bls12381G1Point,
    scalar: &Bls12381Scalar,
) -> Result<Bls12381G1Point, ZKError> {
    let p = Bls12381G1Affine::from_bytes(point.bytes.clone());
    let s = Bls12381Fr::from_bytes(scalar.bytes.clone());
    let result = env.crypto().bls12_381().g1_mul(&p, &s);
    Ok(Bls12381G1Point {
        bytes: result.to_bytes(),
    })
}

/// Multi-scalar multiplication on BLS12-381 G1.
///
/// Computes `sum(points[i] * scalars[i])` efficiently.
pub fn bls12_381_g1_msm(
    env: &Env,
    points: &[Bls12381G1Point],
    scalars: &[Bls12381Scalar],
) -> Result<Bls12381G1Point, ZKError> {
    if points.len() != scalars.len() {
        return Err(ZKError::InvalidInput);
    }
    if points.is_empty() {
        return Err(ZKError::InvalidInput);
    }

    let mut vp: Vec<Bls12381G1Affine> = Vec::new(env);
    let mut vs: Vec<Bls12381Fr> = Vec::new(env);

    for p in points {
        vp.push_back(Bls12381G1Affine::from_bytes(p.bytes.clone()));
    }
    for s in scalars {
        vs.push_back(Bls12381Fr::from_bytes(s.bytes.clone()));
    }

    let result = env.crypto().bls12_381().g1_msm(vp, vs);
    Ok(Bls12381G1Point {
        bytes: result.to_bytes(),
    })
}

/// BLS12-381 multi-pairing check.
///
/// Returns `true` if the pairing equation holds:
///
/// ```text
/// e(g1[0], g2[0]) * e(g1[1], g2[1]) * ... == 1
/// ```
pub fn bls12_381_pairing_check(
    env: &Env,
    g1_points: &[Bls12381G1Point],
    g2_points: &[Bls12381G2Point],
) -> Result<bool, ZKError> {
    if g1_points.len() != g2_points.len() {
        return Err(ZKError::InvalidInput);
    }
    if g1_points.is_empty() {
        return Err(ZKError::InvalidInput);
    }

    let mut vp1: Vec<Bls12381G1Affine> = Vec::new(env);
    let mut vp2: Vec<Bls12381G2Affine> = Vec::new(env);

    for p in g1_points {
        vp1.push_back(Bls12381G1Affine::from_bytes(p.bytes.clone()));
    }
    for p in g2_points {
        vp2.push_back(Bls12381G2Affine::from_bytes(p.bytes.clone()));
    }

    Ok(env.crypto().bls12_381().pairing_check(vp1, vp2))
}

/// Aggregate N BLS12-381 G1 signatures into one via iterative G1 add.
///
/// Returns `Err(ZKError::InvalidInput)` when the slice is empty.
pub fn bls12_381_aggregate_signatures(
    env: &Env,
    signatures: &[Bls12381G1Point],
) -> Result<Bls12381G1Point, ZKError> {
    if signatures.is_empty() {
        return Err(ZKError::InvalidInput);
    }
    let mut acc = signatures[0].clone();
    for sig in &signatures[1..] {
        acc = bls12_381_g1_add(env, &acc, sig)?;
    }
    Ok(acc)
}

/// Verify an aggregated BLS12-381 signature against N `(message_hash, pubkey)` pairs.
///
/// Checks:
/// ```text
/// e(sig_agg, -g2_generator) · Π e(H(msg_i), pk_i) == 1
/// ```
///
/// Pass the **negated** BLS12-381 G2 generator as `g2_generator_neg`. Its
/// coordinates are defined in the BLS12-381 IETF specification and are
/// encoded uncompressed as (x_c1 ‖ x_c0 ‖ y_c1 ‖ y_c0).
///
/// Returns `Err(ZKError::InvalidInput)` when lengths are mismatched or empty.
pub fn bls12_381_verify_aggregated(
    env: &Env,
    aggregated_sig: &Bls12381G1Point,
    g2_generator_neg: &Bls12381G2Point,
    messages_hashed: &[Bls12381G1Point],
    pubkeys: &[Bls12381G2Point],
) -> Result<bool, ZKError> {
    if messages_hashed.len() != pubkeys.len() {
        return Err(ZKError::InvalidInput);
    }
    if messages_hashed.is_empty() {
        return Err(ZKError::InvalidInput);
    }

    let mut g1: alloc::vec::Vec<Bls12381G1Point> = alloc::vec::Vec::new();
    let mut g2: alloc::vec::Vec<Bls12381G2Point> = alloc::vec::Vec::new();

    // Pair (sig_agg, -g2_gen) first so that
    // e(sig_agg, -g2_gen) · Π e(H(msg_i), pk_i) == 1
    g1.push(aggregated_sig.clone());
    g2.push(g2_generator_neg.clone());

    for (msg, pk) in messages_hashed.iter().zip(pubkeys.iter()) {
        g1.push(msg.clone());
        g2.push(pk.clone());
    }

    bls12_381_pairing_check(env, &g1, &g2)
}

/// Domain separation tag for hashing messages to G1 before signing.
///
/// Matches the IETF BLS signature ciphersuite for signatures in G1 with the
/// proof-of-possession scheme. Use [`bls12_381_hash_message`] to apply it.
pub const BLS12_381_SIG_DST: &[u8] = b"BLS_SIG_BLS12381G1_XMD:SHA-256_SSWU_RO_POP_";

/// Domain separation tag for proofs of possession.
///
/// Distinct from [`BLS12_381_SIG_DST`], so a signature over a message can never
/// be replayed as a proof of possession, and the other way round.
pub const BLS12_381_POP_DST: &[u8] = b"BLS_POP_BLS12381G1_XMD:SHA-256_SSWU_RO_POP_";

/// Hash a message to a BLS12-381 G1 point with [`BLS12_381_SIG_DST`].
///
/// Wraps `env.crypto().bls12_381().hash_to_g1()`. The result is the
/// `message_hashed` input expected by the aggregate verification functions.
pub fn bls12_381_hash_message(env: &Env, message: &Bytes) -> Bls12381G1Point {
    let dst = Bytes::from_slice(env, BLS12_381_SIG_DST);
    Bls12381G1Point {
        bytes: env
            .crypto()
            .bls12_381()
            .hash_to_g1(message, &dst)
            .to_bytes(),
    }
}

/// Verify a proof of possession for a BLS12-381 public key.
///
/// A proof of possession is the key's own signature over its 192-byte
/// uncompressed G2 encoding, hashed to G1 with [`BLS12_381_POP_DST`]:
///
/// ```text
/// pop = sk * H_pop(pk_bytes)
/// e(pop, -g2_generator) · e(H_pop(pk_bytes), pk) == 1
/// ```
///
/// The key is signed in its uncompressed encoding, so a proof made with an
/// IETF `PopProve` implementation over the compressed encoding does not verify.
///
/// Pass the **negated** BLS12-381 G2 generator as `g2_generator_neg`.
///
/// Returns `Ok(false)` when the proof does not match the key, and
/// `Err(ZKError::InvalidPoint)` when the key is not a valid, non-identity G2
/// subgroup point or the proof is not a G1 subgroup point.
pub fn bls12_381_verify_pop(
    env: &Env,
    pubkey: &Bls12381G2Point,
    pop: &Bls12381G1Point,
    g2_generator_neg: &Bls12381G2Point,
) -> Result<bool, ZKError> {
    validate_pubkey(env, pubkey)?;

    let bls = env.crypto().bls12_381();
    let pop_point = Bls12381G1Affine::from_bytes(pop.bytes.clone());
    if !bls.g1_is_on_curve(&pop_point) || !bls.g1_is_in_subgroup(&pop_point) {
        return Err(ZKError::InvalidPoint);
    }

    let pop_message = hash_pop_message(env, pubkey);
    bls12_381_pairing_check(
        env,
        &[pop.clone(), pop_message],
        &[g2_generator_neg.clone(), pubkey.clone()],
    )
}

/// A BLS12-381 public key whose proof of possession has been verified.
///
/// The only way to build one is [`PopVerifiedKey::verify`], so holding a
/// `PopVerifiedKey` means the signer proved knowledge of its secret key. It is
/// deliberately not a contract type: a key read back from storage must have its
/// proof checked again before it can be used for same-message aggregation.
#[derive(Clone, Debug)]
pub struct PopVerifiedKey {
    pubkey: Bls12381G2Point,
}

impl PopVerifiedKey {
    /// Verify `pop` for `pubkey` and wrap the key on success.
    ///
    /// Pass the **negated** BLS12-381 G2 generator as `g2_generator_neg`.
    ///
    /// Returns `Err(ZKError::VerificationFailed)` when the proof does not match
    /// the key, and `Err(ZKError::InvalidPoint)` for the malformed inputs
    /// described in [`bls12_381_verify_pop`].
    pub fn verify(
        env: &Env,
        pubkey: &Bls12381G2Point,
        pop: &Bls12381G1Point,
        g2_generator_neg: &Bls12381G2Point,
    ) -> Result<Self, ZKError> {
        if bls12_381_verify_pop(env, pubkey, pop, g2_generator_neg)? {
            Ok(Self {
                pubkey: pubkey.clone(),
            })
        } else {
            Err(ZKError::VerificationFailed)
        }
    }

    /// The verified public key.
    pub fn pubkey(&self) -> &Bls12381G2Point {
        &self.pubkey
    }
}

/// Optimized aggregation verification for the common case where all signers
/// sign the **same** message.
///
/// Aggregates the PoP-verified pubkeys with iterative G2 add, then performs a
/// 2-pairing check:
/// ```text
/// e(sig_agg, -g2_generator) · e(H(msg), pk_agg) == 1
/// ```
///
/// Same-message aggregation on its own is open to the rogue-key attack: an
/// attacker who registers `pk_evil - sum(honest_pks)` makes the aggregate key
/// equal `pk_evil`, and can then sign for the whole group alone. Requiring a
/// [`PopVerifiedKey`] for every signer stops this, because the attacker cannot
/// produce a proof of possession for a key whose secret they do not know.
///
/// Pass the **negated** BLS12-381 G2 generator as `g2_generator_neg`, and hash
/// the message with [`bls12_381_hash_message`].
///
/// Returns `Err(ZKError::InvalidInput)` when `pubkeys` is empty.
pub fn bls12_381_verify_aggregated_same_msg(
    env: &Env,
    aggregated_sig: &Bls12381G1Point,
    g2_generator_neg: &Bls12381G2Point,
    message_hashed: &Bls12381G1Point,
    pubkeys: &[PopVerifiedKey],
) -> Result<bool, ZKError> {
    if pubkeys.is_empty() {
        return Err(ZKError::InvalidInput);
    }

    let pk_agg = aggregate_g2_points(env, pubkeys.iter().map(PopVerifiedKey::pubkey))?;
    same_msg_pairing_check(
        env,
        aggregated_sig,
        g2_generator_neg,
        message_hashed,
        pk_agg,
    )
}

/// Same-message aggregate verification **without** proof-of-possession checks.
///
/// This is the raw check behind [`bls12_381_verify_aggregated_same_msg`]. It is
/// forgeable by a single participant through the rogue-key attack: a key set
/// to `pk_evil - sum(honest_pks)` makes the aggregate key `pk_evil`, so the
/// attacker's own signature verifies as the whole group's. Only use it when
/// every key in `pubkeys` already passed [`bls12_381_verify_pop`], for example
/// at registration, and the stored keys cannot be changed afterwards.
///
/// Returns `Err(ZKError::InvalidInput)` when `pubkeys` is empty.
pub fn bls12_381_verify_aggregated_same_msg_unchecked(
    env: &Env,
    aggregated_sig: &Bls12381G1Point,
    g2_generator_neg: &Bls12381G2Point,
    message_hashed: &Bls12381G1Point,
    pubkeys: &[Bls12381G2Point],
) -> Result<bool, ZKError> {
    if pubkeys.is_empty() {
        return Err(ZKError::InvalidInput);
    }

    let pk_agg = aggregate_g2_points(env, pubkeys.iter())?;
    same_msg_pairing_check(
        env,
        aggregated_sig,
        g2_generator_neg,
        message_hashed,
        pk_agg,
    )
}

fn same_msg_pairing_check(
    env: &Env,
    aggregated_sig: &Bls12381G1Point,
    g2_generator_neg: &Bls12381G2Point,
    message_hashed: &Bls12381G1Point,
    pk_agg: Bls12381G2Point,
) -> Result<bool, ZKError> {
    bls12_381_pairing_check(
        env,
        &[aggregated_sig.clone(), message_hashed.clone()],
        &[g2_generator_neg.clone(), pk_agg],
    )
}

/// Hash a public key's own encoding to G1 with [`BLS12_381_POP_DST`].
fn hash_pop_message(env: &Env, pubkey: &Bls12381G2Point) -> Bls12381G1Point {
    let dst = Bytes::from_slice(env, BLS12_381_POP_DST);
    let message: Bytes = pubkey.bytes.clone().into();
    Bls12381G1Point {
        bytes: env
            .crypto()
            .bls12_381()
            .hash_to_g1(&message, &dst)
            .to_bytes(),
    }
}

/// Reject keys that are off the curve, outside the G2 subgroup, or the identity.
///
/// The identity key has a trivial proof of possession (the identity in G1), so
/// it is refused explicitly.
fn validate_pubkey(env: &Env, pubkey: &Bls12381G2Point) -> Result<(), ZKError> {
    let bls = env.crypto().bls12_381();
    let point = Bls12381G2Affine::from_bytes(pubkey.bytes.clone());
    if !bls.g2_is_on_curve(&point) || !bls.g2_is_in_subgroup(&point) {
        return Err(ZKError::InvalidPoint);
    }
    let mut identity = [0u8; G2_SERIALIZED_SIZE];
    identity[0] = G2_INFINITY_FLAG;
    if pubkey.bytes == BytesN::from_array(env, &identity) {
        return Err(ZKError::InvalidPoint);
    }
    Ok(())
}

/// Infinity flag bit in the first byte of an uncompressed point encoding.
const G2_INFINITY_FLAG: u8 = 0x40;

/// Aggregate BLS12-381 G2 points via iterative G2 add.
///
/// Returns `Err(ZKError::InvalidInput)` when `points` is empty.
fn aggregate_g2_points<'a>(
    env: &Env,
    mut points: impl Iterator<Item = &'a Bls12381G2Point>,
) -> Result<Bls12381G2Point, ZKError> {
    let bls = env.crypto().bls12_381();
    let first = points.next().ok_or(ZKError::InvalidInput)?;
    let mut acc = Bls12381G2Affine::from_bytes(first.bytes.clone());
    for p in points {
        acc = bls.g2_add(&acc, &Bls12381G2Affine::from_bytes(p.bytes.clone()));
    }
    Ok(Bls12381G2Point {
        bytes: acc.to_bytes(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::{Bytes, BytesN, Env};

    #[test]
    fn test_bls12_381_pairing_check_empty_fails() {
        let result = bls12_381_pairing_check(&Env::default(), &[], &[]);
        assert_eq!(result, Err(ZKError::InvalidInput));
    }

    #[test]
    fn test_bls12_381_pairing_check_mismatched_lengths() {
        let env = Env::default();
        let g1 = Bls12381G1Point {
            bytes: BytesN::from_array(&env, &[0u8; 96]),
        };
        let result = bls12_381_pairing_check(&env, &[g1], &[]);
        assert_eq!(result, Err(ZKError::InvalidInput));
    }

    #[test]
    fn test_bls12_381_g1_msm_empty_fails() {
        let result = bls12_381_g1_msm(&Env::default(), &[], &[]);
        assert_eq!(result.unwrap_err(), ZKError::InvalidInput);
    }

    #[test]
    fn test_bls12_381_g1_msm_mismatched_lengths() {
        let env = Env::default();
        let g1 = Bls12381G1Point {
            bytes: BytesN::from_array(&env, &[0u8; 96]),
        };
        let result = bls12_381_g1_msm(&env, &[g1], &[]);
        assert_eq!(result.unwrap_err(), ZKError::InvalidInput);
    }

    #[test]
    fn test_bls12_381_g1_point_type_creation() {
        let env = Env::default();
        let point = Bls12381G1Point {
            bytes: BytesN::from_array(&env, &[0u8; 96]),
        };
        assert_eq!(point.bytes.len(), 96);
    }

    #[test]
    fn test_bls12_381_g2_point_type_creation() {
        let env = Env::default();
        let point = Bls12381G2Point {
            bytes: BytesN::from_array(&env, &[0u8; 192]),
        };
        assert_eq!(point.bytes.len(), 192);
    }

    #[test]
    fn test_bls12_381_scalar_type_creation() {
        let env = Env::default();
        let scalar = Bls12381Scalar {
            bytes: BytesN::from_array(&env, &[0u8; 32]),
        };
        assert_eq!(scalar.bytes.len(), 32);
    }

    // ─── Proof of possession and rogue-key tests ───────────────

    /// BLS12-381 G2 generator, uncompressed as (x_c1 ‖ x_c0 ‖ y_c1 ‖ y_c0).
    const G2_GENERATOR_HEX: &str = concat!(
        "13e02b6052719f607dacd3a088274f65596bd0d09920b61ab5da61bbdc7f5049334cf11213945d57e5ac7d055d042b7e",
        "024aa2b2f08f0a91260805272dc51051c6e47ad4fa403b02b4510b647ae3d1770bac0326a805bbefd48056c8c121bdb8",
        "0606c4a02ea734cc32acd2b02bc28b99cb3e287e85a763af267492ab572e99ab3f370d275cec1da1aaa9075ff05f79be",
        "0ce5d527727d6e118cc9cdc6da2e351aadfd9baa8cbdd3a76d429a695160d12c923ac9cc3baca289e193548608b82801",
    );

    struct Signer {
        sk: Bls12381Fr,
        pk: Bls12381G2Point,
    }

    fn bls_env() -> Env {
        let env = Env::default();
        env.cost_estimate().budget().reset_unlimited();
        env
    }

    fn g2_generator(env: &Env) -> Bls12381G2Affine {
        let mut bytes = [0u8; G2_SERIALIZED_SIZE];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&G2_GENERATOR_HEX[2 * i..2 * i + 2], 16).unwrap();
        }
        let generator = Bls12381G2Affine::from_bytes(BytesN::from_array(env, &bytes));
        assert!(generator.is_in_subgroup());
        generator
    }

    fn g2_generator_neg(env: &Env) -> Bls12381G2Point {
        Bls12381G2Point {
            bytes: (-g2_generator(env)).to_bytes(),
        }
    }

    fn scalar(env: &Env, value: u64) -> Bls12381Fr {
        let mut bytes = [0u8; 32];
        bytes[24..].copy_from_slice(&value.to_be_bytes());
        Bls12381Fr::from_bytes(BytesN::from_array(env, &bytes))
    }

    fn signer(env: &Env, secret: u64) -> Signer {
        let sk = scalar(env, secret);
        let pk = env.crypto().bls12_381().g2_mul(&g2_generator(env), &sk);
        Signer {
            sk,
            pk: Bls12381G2Point {
                bytes: pk.to_bytes(),
            },
        }
    }

    fn sign_point(env: &Env, point: &Bls12381G1Point, sk: &Bls12381Fr) -> Bls12381G1Point {
        let p = Bls12381G1Affine::from_bytes(point.bytes.clone());
        Bls12381G1Point {
            bytes: env.crypto().bls12_381().g1_mul(&p, sk).to_bytes(),
        }
    }

    fn prove_possession(env: &Env, signer: &Signer) -> Bls12381G1Point {
        sign_point(env, &hash_pop_message(env, &signer.pk), &signer.sk)
    }

    fn verified(env: &Env, signer: &Signer) -> PopVerifiedKey {
        PopVerifiedKey::verify(
            env,
            &signer.pk,
            &prove_possession(env, signer),
            &g2_generator_neg(env),
        )
        .unwrap()
    }

    fn vote_message(env: &Env) -> Bls12381G1Point {
        bls12_381_hash_message(env, &Bytes::from_slice(env, b"match 42: player A wins"))
    }

    fn g2_sum(env: &Env, points: &[&Bls12381G2Point]) -> Bls12381G2Affine {
        let bls = env.crypto().bls12_381();
        let mut acc = Bls12381G2Affine::from_bytes(points[0].bytes.clone());
        for p in &points[1..] {
            acc = bls.g2_add(&acc, &Bls12381G2Affine::from_bytes(p.bytes.clone()));
        }
        acc
    }

    #[test]
    fn test_pop_dst_differs_from_message_dst() {
        assert_ne!(BLS12_381_POP_DST, BLS12_381_SIG_DST);
    }

    #[test]
    fn test_honest_pop_verifies() {
        let env = bls_env();
        let alice = signer(&env, 11);
        let pop = prove_possession(&env, &alice);
        assert_eq!(
            bls12_381_verify_pop(&env, &alice.pk, &pop, &g2_generator_neg(&env)),
            Ok(true)
        );
    }

    #[test]
    fn test_honest_same_msg_aggregate_passes() {
        let env = bls_env();
        let signers = [signer(&env, 11), signer(&env, 22), signer(&env, 33)];
        let message = vote_message(&env);

        let keys: alloc::vec::Vec<PopVerifiedKey> =
            signers.iter().map(|s| verified(&env, s)).collect();
        let sigs: alloc::vec::Vec<Bls12381G1Point> = signers
            .iter()
            .map(|s| sign_point(&env, &message, &s.sk))
            .collect();
        let aggregated = bls12_381_aggregate_signatures(&env, &sigs).unwrap();

        let result = bls12_381_verify_aggregated_same_msg(
            &env,
            &aggregated,
            &g2_generator_neg(&env),
            &message,
            &keys,
        );
        assert_eq!(result, Ok(true));
    }

    #[test]
    fn test_same_msg_aggregate_rejects_other_message() {
        let env = bls_env();
        let signers = [signer(&env, 11), signer(&env, 22)];
        let message = vote_message(&env);
        let other = bls12_381_hash_message(&env, &Bytes::from_slice(&env, b"match 42: B wins"));

        let keys: alloc::vec::Vec<PopVerifiedKey> =
            signers.iter().map(|s| verified(&env, s)).collect();
        let sigs: alloc::vec::Vec<Bls12381G1Point> = signers
            .iter()
            .map(|s| sign_point(&env, &message, &s.sk))
            .collect();
        let aggregated = bls12_381_aggregate_signatures(&env, &sigs).unwrap();

        let result = bls12_381_verify_aggregated_same_msg(
            &env,
            &aggregated,
            &g2_generator_neg(&env),
            &other,
            &keys,
        );
        assert_eq!(result, Ok(false));
    }

    #[test]
    fn test_rogue_key_forges_unchecked_but_fails_with_pop() {
        let env = bls_env();
        let bls = env.crypto().bls12_381();
        let honest = [signer(&env, 11), signer(&env, 22)];
        let message = vote_message(&env);
        let g2_neg = g2_generator_neg(&env);

        // The attacker knows only `a`. Their rogue key is pk_evil - sum(honest_pks),
        // so the aggregate of all three keys is pk_evil = a * g2.
        let attacker_sk = scalar(&env, 666);
        let pk_evil = bls.g2_mul(&g2_generator(&env), &attacker_sk);
        let honest_sum = g2_sum(&env, &[&honest[0].pk, &honest[1].pk]);
        let rogue_pk = Bls12381G2Point {
            bytes: bls.g2_add(&pk_evil, &(-honest_sum)).to_bytes(),
        };
        let forged = sign_point(&env, &message, &attacker_sk);

        // Without proof of possession, the attacker's lone signature passes as the group's.
        let unchecked = bls12_381_verify_aggregated_same_msg_unchecked(
            &env,
            &forged,
            &g2_neg,
            &message,
            &[honest[0].pk.clone(), honest[1].pk.clone(), rogue_pk.clone()],
        );
        assert_eq!(unchecked, Ok(true));

        // The attacker cannot prove possession of the rogue key: their best attempt,
        // signing its PoP message with the only secret they hold, is refused.
        let rogue_pop = sign_point(&env, &hash_pop_message(&env, &rogue_pk), &attacker_sk);
        assert_eq!(
            bls12_381_verify_pop(&env, &rogue_pk, &rogue_pop, &g2_neg),
            Ok(false)
        );
        assert_eq!(
            PopVerifiedKey::verify(&env, &rogue_pk, &rogue_pop, &g2_neg).unwrap_err(),
            ZKError::VerificationFailed
        );

        // With only PoP-verified keys, the forged signature no longer verifies.
        let keys = [verified(&env, &honest[0]), verified(&env, &honest[1])];
        let checked = bls12_381_verify_aggregated_same_msg(&env, &forged, &g2_neg, &message, &keys);
        assert_eq!(checked, Ok(false));
    }

    #[test]
    fn test_pop_from_another_key_is_refused() {
        let env = bls_env();
        let alice = signer(&env, 11);
        let bob = signer(&env, 22);
        let bob_pop = prove_possession(&env, &bob);

        let result = PopVerifiedKey::verify(&env, &alice.pk, &bob_pop, &g2_generator_neg(&env));
        assert_eq!(result.unwrap_err(), ZKError::VerificationFailed);
    }

    #[test]
    fn test_pop_signed_with_message_dst_is_refused() {
        let env = bls_env();
        let alice = signer(&env, 11);
        let pk_bytes: Bytes = alice.pk.bytes.clone().into();
        let wrong_domain = sign_point(&env, &bls12_381_hash_message(&env, &pk_bytes), &alice.sk);

        let result = bls12_381_verify_pop(&env, &alice.pk, &wrong_domain, &g2_generator_neg(&env));
        assert_eq!(result, Ok(false));
    }

    #[test]
    fn test_identity_pubkey_is_refused() {
        let env = bls_env();
        let mut identity = [0u8; G2_SERIALIZED_SIZE];
        identity[0] = G2_INFINITY_FLAG;
        let pk = Bls12381G2Point {
            bytes: BytesN::from_array(&env, &identity),
        };
        let mut g1_identity = [0u8; 96];
        g1_identity[0] = 0x40;
        let pop = Bls12381G1Point {
            bytes: BytesN::from_array(&env, &g1_identity),
        };

        let result = PopVerifiedKey::verify(&env, &pk, &pop, &g2_generator_neg(&env));
        assert_eq!(result.unwrap_err(), ZKError::InvalidPoint);
    }

    #[test]
    fn test_same_msg_empty_keys_fails() {
        let env = bls_env();
        let message = vote_message(&env);
        let sig = Bls12381G1Point {
            bytes: BytesN::from_array(&env, &[0u8; 96]),
        };
        let g2_neg = g2_generator_neg(&env);

        assert_eq!(
            bls12_381_verify_aggregated_same_msg(&env, &sig, &g2_neg, &message, &[]),
            Err(ZKError::InvalidInput)
        );
        assert_eq!(
            bls12_381_verify_aggregated_same_msg_unchecked(&env, &sig, &g2_neg, &message, &[]),
            Err(ZKError::InvalidInput)
        );
    }
}
