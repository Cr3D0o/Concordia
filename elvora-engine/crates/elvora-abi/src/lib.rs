//! Shared types for the Elvora guest/host boundary.
//!
//! PS5 imports are resolved by `(module, library, NID)`, not by a bare symbol name. This crate
//! keeps that identity explicit so a missing import is reported against the exact library that
//! asked for it.

use elvora_nid::Nid;
use std::collections::HashMap;

/// The console's page granularity. Native arm64 macOS uses the same 16 KiB pages.
pub const GUEST_PAGE_SIZE: usize = 16 * 1024;

/// The value PS5 APIs return on success.
pub const SCE_OK: i32 = 0;

/// A PS5 API result. Negative values are errors; the exact error constants belong with the
/// library that defines them, not in this shared crate.
pub type SceResult = i32;

/// A guest virtual address.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GuestAddr(pub u64);

impl GuestAddr {
    pub const NULL: Self = Self(0);

    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    pub const fn is_null(self) -> bool {
        self.0 == 0
    }

    pub fn checked_add(self, amount: u64) -> Option<Self> {
        self.0.checked_add(amount).map(Self)
    }

    pub fn checked_sub(self, amount: u64) -> Option<Self> {
        self.0.checked_sub(amount).map(Self)
    }
}

/// A module identifier from a PS5 dynamic table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModuleId(pub u16);

/// A library identifier inside a module.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LibraryId(pub u16);

/// The exact key used to bind one imported function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ImportKey {
    pub module: ModuleId,
    pub library: LibraryId,
    pub nid: Nid,
}

impl ImportKey {
    pub const fn new(module: ModuleId, library: LibraryId, nid: Nid) -> Self {
        Self {
            module,
            library,
            nid,
        }
    }
}

/// An erased host entry point.
///
/// Individual libraries wrap these in their typed function signatures. The registry only needs
/// the address; it never tries to infer a signature from the NID.
pub type HostFn = unsafe extern "C" fn();

/// A host-side export table keyed by the guest's exact import identity.
#[derive(Default)]
pub struct HostRegistry {
    exports: HashMap<ImportKey, HostFn>,
}

impl HostRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an export. Returns the entry that was already present, if any.
    pub fn insert(&mut self, key: ImportKey, function: HostFn) -> Option<HostFn> {
        self.exports.insert(key, function)
    }

    pub fn resolve(&self, key: &ImportKey) -> Option<HostFn> {
        self.exports.get(key).copied()
    }

    pub fn contains(&self, key: &ImportKey) -> bool {
        self.exports.contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.exports.len()
    }

    pub fn is_empty(&self) -> bool {
        self.exports.is_empty()
    }
}

/// Rounds `value` up to `alignment`, which must be a power of two.
pub fn align_up(value: usize, alignment: usize) -> Option<usize> {
    if alignment == 0 || !alignment.is_power_of_two() {
        return None;
    }
    value
        .checked_add(alignment - 1)
        .map(|sum| sum & !(alignment - 1))
}

/// Rounds `value` down to `alignment`, which must be a power of two.
pub fn align_down(value: usize, alignment: usize) -> Option<usize> {
    if alignment == 0 || !alignment.is_power_of_two() {
        return None;
    }
    Some(value & !(alignment - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligns_to_the_guest_page() {
        assert_eq!(align_up(0, GUEST_PAGE_SIZE), Some(0));
        assert_eq!(align_up(1, GUEST_PAGE_SIZE), Some(GUEST_PAGE_SIZE));
        assert_eq!(
            align_up(GUEST_PAGE_SIZE, GUEST_PAGE_SIZE),
            Some(GUEST_PAGE_SIZE)
        );
        assert_eq!(
            align_up(GUEST_PAGE_SIZE + 1, GUEST_PAGE_SIZE),
            Some(2 * GUEST_PAGE_SIZE)
        );
        assert_eq!(align_up(1, 3), None);
        assert_eq!(align_up(1, 0), None);
        assert_eq!(
            align_down(GUEST_PAGE_SIZE, GUEST_PAGE_SIZE),
            Some(GUEST_PAGE_SIZE)
        );
        assert_eq!(
            align_down(GUEST_PAGE_SIZE + 1, GUEST_PAGE_SIZE),
            Some(GUEST_PAGE_SIZE)
        );
        assert_eq!(align_down(1, 3), None);
    }

    #[test]
    fn guest_addresses_are_checked() {
        assert_eq!(GuestAddr::new(8).checked_add(8), Some(GuestAddr(16)));
        assert_eq!(GuestAddr::new(8).checked_sub(8), Some(GuestAddr::NULL));
        assert_eq!(GuestAddr::new(0).checked_sub(1), None);
        assert_eq!(GuestAddr::new(u64::MAX).checked_add(1), None);
    }

    #[test]
    fn registry_resolves_the_exact_import() {
        unsafe extern "C" fn example() {}
        let nid = Nid::for_name("elvoraExample");
        let key = ImportKey::new(ModuleId(1), LibraryId(2), nid);
        let mut registry = HostRegistry::new();
        assert!(registry.resolve(&key).is_none());
        assert!(registry.insert(key, example).is_none());
        assert!(registry.contains(&key));
        assert!(registry.resolve(&key).is_some());
        assert_eq!(registry.len(), 1);

        let other_library = ImportKey::new(ModuleId(1), LibraryId(3), nid);
        assert!(registry.resolve(&other_library).is_none());
    }
}
