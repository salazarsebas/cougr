//! The component trait, mirroring `cougr-core`'s `ComponentTrait` without
//! the Soroban `Env`.
//!
//! `cougr-core` identifies a component type with a Soroban `Symbol`.
//! `thruput-sdk` has no `Symbol` type, so this crate uses a fixed-size
//! `u32` type id instead. It is cheap to store in the per-entity component
//! record, it works directly as a `Map` key, and games can assign ids from
//! a small registry of their own, the same way `cougr-core`'s
//! `ComponentRegistry` hands out `ComponentId`s.

use alloc::vec::Vec;

use crate::error::CougrThruputResult;

/// Fixed-size identifier for a component type.
pub type ComponentTypeId = u32;

/// A component that can be stored in the entity storage adapter.
///
/// This is the same shape as `cougr-core`'s `ComponentTrait`: a type id
/// plus encode and decode to and from bytes, with no host environment.
pub trait ThruputComponent: Sized {
    /// The fixed-size id of this component type. Ids must be unique within
    /// one adapter; two component types sharing an id share one slot.
    const TYPE_ID: ComponentTypeId;

    /// Encodes this component to bytes for storage.
    fn encode(&self) -> CougrThruputResult<Vec<u8>>;

    /// Decodes a component from bytes previously written by
    /// [`encode`](Self::encode).
    fn decode(bytes: &[u8]) -> CougrThruputResult<Self>;
}
