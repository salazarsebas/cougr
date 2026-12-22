//! Error type for the Thruput adapter.
//!
//! The first seven variants keep the names and numeric codes of
//! `cougr-core`'s `CougrError` (`src/error.rs` in the repository root), so a
//! game moving between Soroban and Thruput sees the same codes for the same
//! failures. Adapter-specific variants are added after them.

use thruput_sdk::contract_exception;

/// Errors thrown by the entity storage adapter.
///
/// Codes 1 to 7 mirror `cougr-core`'s `CougrError`. Codes 8 and up are
/// specific to this adapter.
#[contract_exception]
pub enum CougrThruputError {
    /// Entity with the given ID was not found (never spawned, or despawned).
    EntityNotFound = 1,
    /// Component not found for the given entity.
    ComponentNotFound = 2,
    /// Failed to deserialize component data.
    DeserializationFailed = 3,
    /// Data length does not match the expected size.
    InvalidDataLength = 4,
    /// Index out of bounds during storage access.
    IndexOutOfBounds = 5,
    /// Resource with the given type was not found.
    ResourceNotFound = 6,
    /// Storage operation failed.
    StorageError = 7,
    /// The live entity count is already at the configured `max_entities` cap.
    EntityLimitReached = 8,
    /// The entity already holds the configured maximum number of components.
    TooManyComponents = 9,
    /// The adapter was used before `initialize` set its bounds.
    NotInitialized = 10,
    /// `initialize` was called on an adapter that is already initialized.
    AlreadyInitialized = 11,
    /// The bounds passed to `initialize` are not usable.
    InvalidConfiguration = 12,
}

/// Convenience type alias for results using [`CougrThruputError`].
pub type CougrThruputResult<T> = Result<T, CougrThruputError>;
