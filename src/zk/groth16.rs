use soroban_sdk::Env;

use super::crypto::{bn254_g1_add, bn254_g1_mul, bn254_g1_neg, bn254_pairing_check};
use super::error::ZKError;
use super::traits::FR_MODULUS_BE;
use super::types::{Groth16Proof, Scalar, VerificationKey};

/// Verify a Groth16 proof against a verification key and public inputs.
///
/// Implements the standard Groth16 verification equation:
///   e(A, B) == e(alpha, beta) * e(vk_x, gamma) * e(C, delta)
///
/// Where `vk_x = IC[0] + sum(public_inputs[i] * IC[i+1])`.
///
/// # Arguments
/// - `env`: Soroban environment
/// - `vk`: Verification key from the trusted setup
/// - `proof`: The Groth16 proof (A, B, C points)
/// - `public_inputs`: Public inputs as BN254 scalars
///
/// # Returns
/// - `Ok(true)` if the proof is valid
/// - `Ok(false)` if the pairing check fails
/// - `Err(ZKError)` if inputs are malformed
///
/// # Verification Contract
///
/// This verifier treats the following as explicit contract guarantees:
/// - `vk.ic.len()` must equal `public_inputs.len() + 1`
/// - malformed verification-key shape returns `InvalidVerificationKey`
/// - mismatched pairing input lengths return `InvalidInput`
/// - every public input must be a canonical BN254 scalar: its big-endian
///   value must be below the scalar field modulus r, otherwise
///   `InvalidScalar` is returned before any pairing is computed. The host
///   reduces scalars modulo r when decoding them, so without this check
///   the byte strings x and x + r would verify as the same public input,
///   and a contract storing a public input as bytes (a nullifier, a
///   commitment, a hand id) could accept one proof twice under two keys.
///
/// This verifier does **not** currently promise subgroup-validation
/// guarantees beyond what Soroban's BN254 host types enforce when decoding
/// points. For that reason the Groth16 verification flow remains part of
/// Cougr's experimental privacy surface.
pub fn validate_groth16_contract(
    vk: &VerificationKey,
    public_inputs: &[Scalar],
) -> Result<(), ZKError> {
    if vk.ic.is_empty() || vk.ic.len() as usize != public_inputs.len() + 1 {
        return Err(ZKError::InvalidVerificationKey);
    }

    // Both sides are 32-byte big-endian values, so a plain byte-wise
    // comparison is a numeric comparison. No host call is needed.
    for input in public_inputs {
        if input.bytes.to_array() >= FR_MODULUS_BE {
            return Err(ZKError::InvalidScalar);
        }
    }

    Ok(())
}

pub fn verify_groth16(
    env: &Env,
    vk: &VerificationKey,
    proof: &Groth16Proof,
    public_inputs: &[Scalar],
) -> Result<bool, ZKError> {
    validate_groth16_contract(vk, public_inputs)?;

    // Compute vk_x = IC[0] + sum(public_inputs[i] * IC[i+1])
    let mut vk_x = vk.ic.get(0).ok_or(ZKError::InvalidVerificationKey)?;

    for (i, input) in public_inputs.iter().enumerate() {
        let ic_point = vk
            .ic
            .get((i + 1) as u32)
            .ok_or(ZKError::InvalidVerificationKey)?;
        let term = bn254_g1_mul(env, &ic_point, input)?;
        vk_x = bn254_g1_add(env, &vk_x, &term)?;
    }

    // Pairing check (snarkjs-compatible):
    //   e(-A, B) * e(alpha, beta) * e(vk_x, gamma) * e(C, delta) == 1
    let neg_a = bn254_g1_neg(env, &proof.a);
    let g1_points = [neg_a, vk.alpha.clone(), vk_x, proof.c.clone()];
    let g2_points = [
        proof.b.clone(),
        vk.beta.clone(),
        vk.gamma.clone(),
        vk.delta.clone(),
    ];

    bn254_pairing_check(env, &g1_points, &g2_points)
}

#[cfg(test)]
mod tests {
    use super::super::types::G1Point;
    use super::*;
    use soroban_sdk::{BytesN, Env, Vec};

    fn make_g1(env: &Env) -> G1Point {
        G1Point {
            bytes: BytesN::from_array(env, &[0u8; 64]),
        }
    }

    fn make_g2(env: &Env) -> super::super::types::G2Point {
        super::super::types::G2Point {
            bytes: BytesN::from_array(env, &[0u8; 128]),
        }
    }

    #[test]
    fn test_verify_groth16_wrong_ic_length() {
        let env = Env::default();
        let g1 = make_g1(&env);
        let g2 = make_g2(&env);

        let mut ic = Vec::new(&env);
        ic.push_back(g1.clone()); // IC has 1 element

        let vk = VerificationKey {
            alpha: g1.clone(),
            beta: g2.clone(),
            gamma: g2.clone(),
            delta: g2,
            ic,
        };

        let proof = Groth16Proof {
            a: g1.clone(),
            b: make_g2(&env),
            c: g1,
        };

        // 1 public input but IC has only 1 element (needs 2)
        let scalar = Scalar {
            bytes: BytesN::from_array(&env, &[0u8; 32]),
        };
        let result = verify_groth16(&env, &vk, &proof, &[scalar]);
        assert_eq!(result, Err(ZKError::InvalidVerificationKey));
    }

    #[test]
    fn test_verify_groth16_empty_ic() {
        let env = Env::default();
        let g1 = make_g1(&env);
        let g2 = make_g2(&env);

        let ic = Vec::new(&env); // empty

        let vk = VerificationKey {
            alpha: g1.clone(),
            beta: g2.clone(),
            gamma: g2.clone(),
            delta: g2,
            ic,
        };

        let proof = Groth16Proof {
            a: g1.clone(),
            b: make_g2(&env),
            c: g1,
        };

        // 0 public inputs but IC has 0 elements (needs 1)
        let result = verify_groth16(&env, &vk, &proof, &[]);
        assert_eq!(result, Err(ZKError::InvalidVerificationKey));
    }

    fn make_vk(env: &Env, ic_len: u32) -> VerificationKey {
        let g1 = make_g1(env);
        let g2 = make_g2(env);
        let mut ic = Vec::new(env);
        for _ in 0..ic_len {
            ic.push_back(g1.clone());
        }
        VerificationKey {
            alpha: g1,
            beta: g2.clone(),
            gamma: g2.clone(),
            delta: g2,
            ic,
        }
    }

    fn scalar(env: &Env, bytes: [u8; 32]) -> Scalar {
        Scalar {
            bytes: BytesN::from_array(env, &bytes),
        }
    }

    #[test]
    fn test_validate_groth16_contract_accepts_zero_and_r_minus_one() {
        let env = Env::default();
        let vk = make_vk(&env, 3);

        let mut r_minus_one = FR_MODULUS_BE;
        r_minus_one[31] -= 1;

        let inputs = [scalar(&env, [0u8; 32]), scalar(&env, r_minus_one)];
        assert_eq!(validate_groth16_contract(&vk, &inputs), Ok(()));
    }

    #[test]
    fn test_validate_groth16_contract_rejects_r_and_above() {
        let env = Env::default();
        let vk = make_vk(&env, 2);

        let mut r_plus_one = FR_MODULUS_BE;
        r_plus_one[31] += 1;

        for bytes in [FR_MODULUS_BE, r_plus_one, [0xffu8; 32]] {
            assert_eq!(
                validate_groth16_contract(&vk, &[scalar(&env, bytes)]),
                Err(ZKError::InvalidScalar)
            );
        }
    }

    #[test]
    fn test_validate_groth16_contract_rejects_non_canonical_later_input() {
        let env = Env::default();
        let vk = make_vk(&env, 3);

        let inputs = [scalar(&env, [0u8; 32]), scalar(&env, FR_MODULUS_BE)];
        assert_eq!(
            validate_groth16_contract(&vk, &inputs),
            Err(ZKError::InvalidScalar)
        );
    }

    #[test]
    fn test_bn254_fr_from_bytes_reduces_mod_r() {
        // Pin down what the host does today (soroban-sdk 29.0.1), because
        // it is the reason the canonical check above exists: from_bytes
        // does not reject values at or above r, it reduces them modulo r.
        // r decodes as 0 and r + 1 decodes as 1, so x and x + r are the
        // same field element once decoded.
        use soroban_sdk::crypto::bn254::Bn254Fr;

        let env = Env::default();

        let at_r = Bn254Fr::from_bytes(BytesN::from_array(&env, &FR_MODULUS_BE));
        assert_eq!(at_r.to_bytes().to_array(), [0u8; 32]);

        let mut r_plus_one = FR_MODULUS_BE;
        r_plus_one[31] += 1;
        let above_r = Bn254Fr::from_bytes(BytesN::from_array(&env, &r_plus_one));
        let mut one = [0u8; 32];
        one[31] = 1;
        assert_eq!(above_r.to_bytes().to_array(), one);
    }

    #[test]
    fn test_validate_groth16_contract_accepts_matching_lengths() {
        let env = Env::default();
        let g1 = make_g1(&env);
        let g2 = make_g2(&env);
        let mut ic = Vec::new(&env);
        ic.push_back(g1.clone());
        ic.push_back(g1);

        let vk = VerificationKey {
            alpha: make_g1(&env),
            beta: g2.clone(),
            gamma: g2.clone(),
            delta: g2,
            ic,
        };

        let scalar = Scalar {
            bytes: BytesN::from_array(&env, &[0u8; 32]),
        };
        assert_eq!(validate_groth16_contract(&vk, &[scalar]), Ok(()));
    }
}
