//! Generic trait for game circuits and shared scalar encoding helpers.

use soroban_sdk::{unwrap::UnwrapOptimized, Bytes, BytesN, Env, U256};

use super::error::ZKError;
use super::groth16::verify_groth16;
use super::types::{Groth16Proof, Scalar, VerificationKey};

/// BN254 scalar field modulus r, big-endian.
///
/// A canonical BN254 Fr encoding is a big-endian value strictly below r.
/// Anything at or above r is a second encoding of a smaller field element,
/// because the host reduces scalars modulo r when it decodes them.
pub(crate) const FR_MODULUS_BE: [u8; 32] = [
    0x30, 0x64, 0x4e, 0x72, 0xe1, 0x31, 0xa0, 0x29, 0xb8, 0x50, 0x45, 0xb6, 0x81, 0x81, 0x58, 0x5d,
    0x28, 0x33, 0xe8, 0x48, 0x79, 0xb9, 0x70, 0x91, 0x43, 0xe1, 0xf5, 0x93, 0xf0, 0x00, 0x00, 0x01,
];

/// Generic trait for game circuits that verify ZK proofs on-chain.
///
/// Implementors provide a verification key. The default `verify_with_inputs`
/// method handles the common Groth16 verification flow.
///
/// # Example
/// ```no_run
/// use cougr_core::zk::{G1Point, G2Point, Scalar};
/// use cougr_core::zk::experimental::{GameCircuit, Groth16Proof, MovementCircuit, VerificationKey};
/// use soroban_sdk::{BytesN, Env, Vec};
///
/// let env = Env::default();
/// let g1 = G1Point { bytes: BytesN::from_array(&env, &[0u8; 64]) };
/// let g2 = G2Point { bytes: BytesN::from_array(&env, &[0u8; 128]) };
/// let vk = VerificationKey {
///     alpha: g1.clone(),
///     beta: g2.clone(),
///     gamma: g2.clone(),
///     delta: g2,
///     ic: Vec::from_array(&env, [g1.clone()]),
/// };
/// let proof = Groth16Proof { a: g1.clone(), b: vk.beta.clone(), c: g1 };
/// let public_inputs: [Scalar; 0] = [];
/// let circuit = MovementCircuit::new(vk, 10);
/// let _result = circuit.verify_with_inputs(&env, &proof, &public_inputs)?;
/// # Ok::<(), cougr_core::zk::ZKError>(())
/// ```
pub trait GameCircuit {
    /// Get the verification key for this circuit.
    fn verification_key(&self) -> &VerificationKey;

    /// Verify a proof against this circuit's VK and the given public inputs.
    ///
    /// Default implementation delegates to `verify_groth16`.
    fn verify_with_inputs(
        &self,
        env: &Env,
        proof: &Groth16Proof,
        public_inputs: &[Scalar],
    ) -> Result<bool, ZKError> {
        verify_groth16(env, self.verification_key(), proof, public_inputs)
    }
}

/// Encode a `u32` as a canonical big-endian BN254 Fr scalar.
///
/// Circom and snarkjs emit public signals as big-endian field elements, and the
/// Soroban host decodes `Scalar` big-endian too, so this is the only encoding
/// that keeps a value such as `49` equal to the field element 49.
pub fn field_u32_to_scalar(env: &Env, val: u32) -> Scalar {
    scalar_from_u256(&U256::from_u32(env, val))
}

/// Encode a `u64` as a canonical big-endian BN254 Fr scalar.
///
/// Every `u64` is below r, so the result is always canonical.
pub fn field_u64_to_scalar(env: &Env, val: u64) -> Scalar {
    scalar_from_u256(&U256::from_u128(env, u128::from(val)))
}

/// Encode an `i32` as a canonical big-endian BN254 Fr scalar.
///
/// Non-negative values encode as themselves. Negative values encode as `r - |val|`,
/// matching Circom's signed-signal semantics. `unsigned_abs` keeps `i32::MIN`
/// representable, so this never overflows.
pub fn field_i32_to_scalar(env: &Env, val: i32) -> Scalar {
    let magnitude = U256::from_u32(env, val.unsigned_abs());
    if val >= 0 {
        return scalar_from_u256(&magnitude);
    }
    scalar_from_u256(&fr_modulus(env).sub(&magnitude))
}

/// Convert a `u32` value to a canonical big-endian BN254 scalar.
///
/// Equivalent to [`field_u32_to_scalar`].
pub fn u32_to_scalar(env: &Env, val: u32) -> Scalar {
    field_u32_to_scalar(env, val)
}

/// Convert an `i32` value to a canonical big-endian BN254 scalar.
///
/// Equivalent to [`field_i32_to_scalar`].
pub fn i32_to_scalar(env: &Env, val: i32) -> Scalar {
    field_i32_to_scalar(env, val)
}

/// Convert a `u64` value to a canonical big-endian BN254 scalar.
///
/// Equivalent to [`field_u64_to_scalar`].
pub fn u64_to_scalar(env: &Env, val: u64) -> Scalar {
    field_u64_to_scalar(env, val)
}

/// Wrap a 32-byte value that is already a canonical Fr element.
///
/// This is the identity mapping: the bytes are not validated and not reduced,
/// so the caller must know the input is strictly below [`FR_MODULUS_BE`].
/// Use it for values a circuit already produced as Fr elements, never for a
/// raw hash digest. For a SHA-256 digest use [`bytes32_to_scalar_reduced`], and
/// for input that must be proven canonical use [`try_bytes32_to_scalar`].
pub fn bytes32_to_scalar(val: &BytesN<32>) -> Scalar {
    Scalar { bytes: val.clone() }
}

/// Fallible conversion for a 32-byte value that must already be canonical.
///
/// Rejects any input greater than or equal to the BN254 scalar field modulus
/// with [`ZKError::InvalidScalar`], which is the same check
/// `validate_groth16_contract` performs. Use it for security-sensitive
/// identifiers such as nullifiers, replay keys and commitments, where silently
/// reducing `x` and `x + r` to one field element would let two distinct byte
/// strings share a public input.
pub fn try_bytes32_to_scalar(val: &BytesN<32>) -> Result<Scalar, ZKError> {
    if val.to_array() >= FR_MODULUS_BE {
        return Err(ZKError::InvalidScalar);
    }
    Ok(Scalar { bytes: val.clone() })
}

/// Reduce a 32-byte digest (typically a SHA-256 output) into BN254 Fr.
///
/// The host decodes `Scalar` big-endian and reduces modulo r, so wrapping a raw
/// digest that happens to be `>= FR_MODULUS_BE` would otherwise fail
/// `validate_groth16_contract`. This helper performs the documented reduction
/// eagerly so circuits can hash arbitrary roots.
///
/// # Aliasing
///
/// Reduction is many-to-one: `x` and `x + r` (and `x + 2r`, ...) map to the same
/// scalar. Two distinct 256-bit digests can therefore share a public input.
/// Never use this helper for a value whose uniqueness a contract relies on (a
/// nullifier, a replay key, a nonce commitment); use [`try_bytes32_to_scalar`]
/// and reject non-canonical input instead. The value is unchanged when it is
/// already below r, so canonical fixtures keep their exact bytes.
pub fn bytes32_to_scalar_reduced(env: &Env, val: &BytesN<32>) -> Scalar {
    let value = U256::from_be_bytes(env, &val.to_bytes());
    scalar_from_u256(&value.rem_euclid(&fr_modulus(env)))
}

fn fr_modulus(env: &Env) -> U256 {
    U256::from_be_bytes(env, &Bytes::from_array(env, &FR_MODULUS_BE))
}

fn scalar_from_u256(value: &U256) -> Scalar {
    Scalar {
        bytes: value.to_be_bytes().try_into().unwrap_optimized(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zk::groth16::validate_groth16_contract;
    use crate::zk::types::{G1Point, G2Point};
    use soroban_sdk::{BytesN, Env, Vec};

    fn vk_for_inputs(env: &Env, input_count: u32) -> VerificationKey {
        let g1 = G1Point {
            bytes: BytesN::from_array(env, &[0u8; 64]),
        };
        let g2 = G2Point {
            bytes: BytesN::from_array(env, &[0u8; 128]),
        };
        let mut ic = Vec::new(env);
        for _ in 0..=input_count {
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

    fn big_endian_u64(val: u64) -> [u8; 32] {
        let mut bytes = [0u8; 32];
        bytes[24..].copy_from_slice(&val.to_be_bytes());
        bytes
    }

    #[test]
    fn field_u32_to_scalar_encodes_big_endian_boundaries() {
        let env = Env::default();

        assert_eq!(field_u32_to_scalar(&env, 0).bytes.to_array(), [0u8; 32]);
        assert_eq!(
            field_u32_to_scalar(&env, 49).bytes.to_array(),
            big_endian_u64(49)
        );
        assert_eq!(
            field_u32_to_scalar(&env, u32::MAX).bytes.to_array(),
            big_endian_u64(u64::from(u32::MAX))
        );
    }

    #[test]
    fn field_u64_to_scalar_encodes_big_endian_boundaries() {
        let env = Env::default();

        assert_eq!(field_u64_to_scalar(&env, 0).bytes.to_array(), [0u8; 32]);
        assert_eq!(
            field_u64_to_scalar(&env, u64::MAX).bytes.to_array(),
            big_endian_u64(u64::MAX)
        );
        assert_eq!(
            field_u64_to_scalar(&env, 0x0102_0304_0506_0708)
                .bytes
                .to_array(),
            big_endian_u64(0x0102_0304_0506_0708)
        );
    }

    #[test]
    fn field_i32_to_scalar_encodes_zero_one_and_min() {
        let env = Env::default();

        assert_eq!(field_i32_to_scalar(&env, 0).bytes.to_array(), [0u8; 32]);

        let mut expected_neg_one = FR_MODULUS_BE;
        expected_neg_one[31] -= 1;
        assert_eq!(
            field_i32_to_scalar(&env, -1).bytes.to_array(),
            expected_neg_one
        );

        let mut expected_min = FR_MODULUS_BE;
        // r - 2^31 borrows nothing: the low 32 bits of r are 0xf0000001.
        expected_min[28] = 0x70;
        assert_eq!(
            field_i32_to_scalar(&env, i32::MIN).bytes.to_array(),
            expected_min
        );
    }

    #[test]
    fn field_i32_to_scalar_handles_min_without_panicking() {
        let env = Env::default();
        let scalar = field_i32_to_scalar(&env, i32::MIN);
        assert!(scalar.bytes.to_array() < FR_MODULUS_BE);
    }

    #[test]
    fn integer_boundaries_pass_groth16_contract_validation() {
        let env = Env::default();
        let inputs = [
            field_u32_to_scalar(&env, 0),
            field_u32_to_scalar(&env, 49),
            field_u32_to_scalar(&env, u32::MAX),
            field_i32_to_scalar(&env, 0),
            field_i32_to_scalar(&env, -1),
            field_i32_to_scalar(&env, i32::MIN),
            field_u64_to_scalar(&env, 0),
            field_u64_to_scalar(&env, u64::MAX),
        ];
        let vk = vk_for_inputs(&env, inputs.len() as u32);
        assert_eq!(validate_groth16_contract(&vk, &inputs), Ok(()));
    }

    #[test]
    fn legacy_helpers_match_the_canonical_field_helpers() {
        let env = Env::default();

        assert_eq!(
            u32_to_scalar(&env, 49).bytes,
            field_u32_to_scalar(&env, 49).bytes
        );
        assert_eq!(
            i32_to_scalar(&env, -1).bytes,
            field_i32_to_scalar(&env, -1).bytes
        );
        assert_eq!(
            i32_to_scalar(&env, -5).bytes,
            field_i32_to_scalar(&env, -5).bytes
        );
        assert_eq!(
            u64_to_scalar(&env, 7).bytes,
            field_u64_to_scalar(&env, 7).bytes
        );

        // Little-endian placement would put 49 in byte 0, which the host reads
        // as 49 * 2^248 and which is above r.
        assert_eq!(u32_to_scalar(&env, 49).bytes.to_array()[0], 0);
        assert!(u32_to_scalar(&env, 49).bytes.to_array() < FR_MODULUS_BE);
    }

    #[test]
    fn try_bytes32_to_scalar_accepts_canonical_and_rejects_at_or_above_r() {
        let env = Env::default();

        let mut r_minus_one = FR_MODULUS_BE;
        r_minus_one[31] -= 1;
        assert_eq!(
            try_bytes32_to_scalar(&BytesN::from_array(&env, &r_minus_one)).map(|s| s.bytes),
            Ok(BytesN::from_array(&env, &r_minus_one))
        );
        assert_eq!(
            try_bytes32_to_scalar(&BytesN::from_array(&env, &[0u8; 32])).map(|s| s.bytes),
            Ok(BytesN::from_array(&env, &[0u8; 32]))
        );
        assert_eq!(
            try_bytes32_to_scalar(&BytesN::from_array(&env, &FR_MODULUS_BE)).map(|s| s.bytes),
            Err(ZKError::InvalidScalar)
        );
        assert_eq!(
            try_bytes32_to_scalar(&BytesN::from_array(&env, &[0xFFu8; 32])).map(|s| s.bytes),
            Err(ZKError::InvalidScalar)
        );
    }

    #[test]
    fn bytes32_to_scalar_is_the_identity_for_canonical_input() {
        let env = Env::default();
        let canonical = BytesN::from_array(&env, &[7u8; 32]);
        assert_eq!(bytes32_to_scalar(&canonical).bytes, canonical);
        assert_eq!(bytes32_to_scalar_reduced(&env, &canonical).bytes, canonical);
    }

    #[test]
    fn reduced_conversion_stays_below_the_modulus() {
        let env = Env::default();

        let mut r_plus_one = FR_MODULUS_BE;
        r_plus_one[31] += 1;

        for bytes in [
            [0u8; 32],
            FR_MODULUS_BE,
            r_plus_one,
            [0xFFu8; 32],
            [0x31u8; 32],
        ] {
            let reduced = bytes32_to_scalar_reduced(&env, &BytesN::from_array(&env, &bytes));
            assert!(
                reduced.bytes.to_array() < FR_MODULUS_BE,
                "reduction must land below r"
            );
        }

        assert_eq!(
            bytes32_to_scalar_reduced(&env, &BytesN::from_array(&env, &FR_MODULUS_BE))
                .bytes
                .to_array(),
            [0u8; 32]
        );
        assert_eq!(
            bytes32_to_scalar_reduced(&env, &BytesN::from_array(&env, &r_plus_one))
                .bytes
                .to_array(),
            big_endian_u64(1)
        );
    }

    #[test]
    fn reduced_sha256_root_conversion_is_deterministic_and_documented_as_aliasing() {
        let env = Env::default();

        let mut root = [0xABu8; 32];
        root[0] = 0x40;
        assert!(
            root >= FR_MODULUS_BE,
            "the sample root must be non-canonical"
        );

        let first = bytes32_to_scalar_reduced(&env, &BytesN::from_array(&env, &root));
        let second = bytes32_to_scalar_reduced(&env, &BytesN::from_array(&env, &root));
        assert_eq!(first.bytes, second.bytes);
        assert!(first.bytes.to_array() < FR_MODULUS_BE);

        // A digest above r is rejected by the strict conversion but reduced by
        // the digest helper, which is exactly the aliasing trade-off documented
        // on `bytes32_to_scalar_reduced`.
        let strict = try_bytes32_to_scalar(&BytesN::from_array(&env, &root));
        assert_eq!(strict.map(|s| s.bytes), Err(ZKError::InvalidScalar));

        let mut alias = root;
        let mut carry = 0u16;
        for i in (0..32).rev() {
            let sum = alias[i] as u16 + FR_MODULUS_BE[i] as u16 + carry;
            alias[i] = sum as u8;
            carry = sum >> 8;
        }
        assert_eq!(carry, 0, "root + r must fit in 32 bytes");
        assert_eq!(
            bytes32_to_scalar_reduced(&env, &BytesN::from_array(&env, &alias)).bytes,
            first.bytes
        );
    }
}
