/*
last audited (date unknown) by DSH-Agent
crate: kasirmu-hal | status: SAFE | lint: CLEAN
findings: 0 actual unsafe blocks. #![deny(unsafe_code)] at crate root (RUST-06). Mock driver's .expect("poisoned") calls on Mutex locks are documented as test-double convention (mock always compiled per AGENTS.md). No other production unwrap/expect. Registry uses per-category RwLock with fail-open discovery; all 6 hardware traits have mock implementations. The EDC terminal slot was unified 31-08-26 (closing the bypass). WeightScale discovery gap documented in registry stamp.
next: WeightScale discovery path still open; otherwise stable | perf: N/A
*/
// RUST-06: no unsafe code exists today; deny at crate root so any future
// unsafe addition requires an explicit, narrowly-scoped reviewable allow.
#![deny(unsafe_code)]

//! Hardware Abstraction Layer for kasir.mu.
//!
//! `kasirmu-hal` is the seam between business logic and physical devices.
//! Business code only ever sees the trait (`BarcodeScanner`,
//! `ReceiptPrinter`, `CashDrawer`, `CustomerDisplay`, `WeightScale`) — it
//! never imports a specific driver.
//!
//! Implemented device categories: barcode scanners (USB HID, serial,
//! Bluetooth SPP, plus a TCP path), receipt printers (USB, Bluetooth, TCP)
//! with ESC/POS formatting and KDS chits, cash drawers (standalone serial
//! and printer-kick), serial customer pole displays, and weight scales.
//!
//! Card-payment terminals: the [`EdcTerminal`] trait is defined here and its
//! drivers live in `crates/kasirmu-hal/src/drivers/edc/` (`wired`, `wireless`, plus
//! the Ingenico/PAX/Verifone codecs under `drivers/edc/protocol/`), registered
//! through [`registry::DriverRegistry`] by the setup wizard. NFC readers are not
//! implemented at all.
//!
//! Every trait has a programmable mock in [`drivers::mock`]. Tests use
//! the mocks; production code uses real drivers registered through
//! [`registry::DriverRegistry`] at startup.

// `rustdoc::private_intra_doc_links` is allowed crate-wide here, and ONLY
// that lint. Several public items in this crate document their behaviour by
// naming the private helper that enforces it — which is more useful to a
// reader than a prose restatement, and is the reason rustdoc has a lint for
// it rather than an error. `rustdoc::broken_intra_doc_links` is deliberately
// NOT allowed, so a link to an item that does not exist still fails the
// build. Precedent: `kasirmu-crypto/src/lib.rs`, `platform/core/src/lib.rs`.
#![allow(rustdoc::private_intra_doc_links)]
// `async_trait` generates Box<dyn Future> decorated with #[must_use] on methods
// whose signatures already return Result, triggering Clippy's double_must_use lint.
#![allow(clippy::double_must_use)]

/// Turning saved hardware configuration into registered drivers.
pub mod bootstrap;
pub mod drivers;
pub mod error;
pub mod registry;
pub mod traits;
/// USB transport helpers for device enumeration.
pub mod transport;
pub mod types;

pub use bootstrap::{
    BootstrapReport, Connection, DisplayConfig, DrawerConfig, HardwareConfig, PrinterConfig,
    TerminalConfig, TerminalConnection, apply_config,
};
pub use drivers::edc::resilient::{CircuitState, ResilientEdcConfig, ResilientEdcTerminal};
pub use error::{HalError, HalErrorKind};
pub use registry::DriverRegistry;
pub use traits::barcode::BarcodeScanner;
pub use traits::cash_drawer::CashDrawer;
pub use traits::customer_display::CustomerDisplay;
pub use traits::customer_display::DisplayContent;
pub use traits::edc::{
    EdcPaymentResult, EdcResponse, EdcSettlementResult, EdcTerminal, TerminalStatus,
};
pub use traits::printer::{PaperStatus, PrinterStatus, ReceiptPrinter};
pub use traits::weight_scale::WeightReading;
pub use traits::weight_scale::WeightScale;
pub use types::{Barcode, BarcodeSymbology, DeviceInfo};

#[cfg(test)]
#[path = "mojibake_tests.rs"]
mod mojibake_tests;
