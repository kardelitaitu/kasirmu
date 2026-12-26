//! Shared money wire type re-export shim: [`MoneyDto`] lives in
//! `foundation::dto`; this module keeps `kasirmu_bridge::money::MoneyDto`
//! and the mounted tests resolving.

pub use foundation::dto::MoneyDto;

#[cfg(test)]
#[path = "money_tests.rs"]
mod tests;
