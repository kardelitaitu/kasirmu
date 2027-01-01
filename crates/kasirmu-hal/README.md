<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (1 finding) ·
     Re-audit of the driver table against the tracked tree. The 2026-10-11 pass reported 0 findings
     and verified 26 paths — every one of which still resolves. What it could not see is a file
     that was not in the list: `drivers/bt_android_printer.rs` exists, is `Real` (ESC/POS over an
     Android `BluetoothSocket`), is registered in production through `register_bt_android_printer`
     from `bootstrap.rs:452` (the `register_bt_android_printer` definition at `registry.rs:487`), and appeared in NO row, module description
     or prose. Added to the driver table with its `cfg` scope named (it compiles only for Android —
     the OS gives apps no `/dev/rfcomm*`, which is why the SPP path needs JNI). The `transport`
     row now names `bt_android` and `apk_signature` instead of stopping at "USB/serial/BT/TCP".
     The id paragraph gained the third case it was missing: a port name cannot key an Android
     printer, so it keys off the saved MAC address.
     · A missing row is harder to find than a wrong one — a path verifier only grades what the
     page names, so the way this was found was diffing `ls drivers/*.rs` against the table, not
     checking the table's own citations.
     · CODE DEFECT FLAGGED, NOT PATCHED (also recorded in `docs/records/findings/audit-open-findings.md`):
     `crates/kasirmu-hal/src/transport/bt_android.rs` carries double-encoded UTF-8 in its module
     doc — the bytes are `\xc3\xa2\xe2\x82\xac\xe2\x80\x9d` where an em dash belongs, i.e. the file was
     saved as UTF-8 twice. Cosmetic, but it is the kind of corruption that spreads through copy-paste.
     · NOT re-measured: any real device round-trip, and the JNI transport itself, which cannot run
     off an Android host. -->

# kasirmu-hal

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · Re-audit; the very detailed 2026-08-31 stamp (F1-F10) is merged at the bottom as original evidence. NOTHING HAD ROTTEN, which is worth stating given how much this page claims: every one of the 26 paths it names resolves (6 trait files, 13 driver files including the edc/ subdirectory, escpos.rs, receipt.rs, bootstrap.rs, registry.rs, error.rs, types.rs), and every symbol its example uses is real — `apply_config` as a FREE function at bootstrap.rs:287 (not a method, which F7 fixed), `DriverRegistry::default()` (the derive is at registry.rs:32), `register_tcp_printer(id, addr, info)` at registry.rs:406, `discover_scanners()` at :272, `probe_ports`/`probe_bluetooth` at transport/serial.rs:64/:135, and `HardwareConfig.autodetect_scanners` at bootstrap.rs:204. The crate-root re-export set (lib.rs:55-71) covers every type the page tells a reader to import. The status column is still honest in both directions: the two EDC terminals and HidWeightScale are Stub, and the six drivers F8 relabelled real genuinely do device I/O. · The registry's own header records one OPEN gap the page does not contradict: `discover()` never registers a WeightScale either (no discovery path exists), and register_scale() lost its last caller on 2026-09-27 so the scales map is read-only — the page describes `scale("default")` lookup but does not claim discovery registers one, so it stays accurate. · NOT re-measured: any real device round-trip; the EDC codecs' protocol correctness; and whether `apps/*` still map TerminalProfile to HardwareConfig at the one call site the page names. · Superseded 2026-08-31 body follows as plain quoted text:

Audit stamp: 2026-08-31 · docs-auditor · status: ACCURATE (3 findings repaired) · F1: removed dead `Scanner`/`drivers/scanner.rs` row (file deleted at HEAD; scanners covered by usb/bt/serial_scanner) · F2: added `EdcTerminal` trait row (traits/edc.rs — status/authorize/capture/sale/refund/void/print_receipt/device_info; re-exported with EdcPaymentResult/TerminalStatus) · F3: added EDC drivers WiredEdcTerminal (drivers/edc/wired.rs), WirelessEdcTerminal (drivers/edc/wireless.rs), protocol codecs Ingenico/PAX/Verifone (drivers/edc/protocol/), and MockEdcTerminal (drivers/mock.rs) · verified accurate: remaining traits (barcode/printer/cash_drawer/customer_display/weight_scale), drivers (usb/bt/serial/tcp printer, drawer, serial_display, scale, kds_chit), mocks, escpos consts + format_receipt, receipt format_sales_receipt/SalesReceipt/ReceiptConfig, DriverRegistry methods; unsafe confined to lib.rs with SAFETY comment. NOTE: EdcTerminal migration is now complete — trait (217554f5), drivers (bbd74c01), registry category (459f852c) and the kasirmu-payment switchover (ad908e96, which deleted the duplicate trait and made the commands fail closed) · F4 (31-08, post dc07f32a): documented the new `bootstrap` module (`HardwareConfig` + `apply_config()` → `BootstrapReport`) as the production registration path and corrected the registry example — `discover()` was never wired into startup, so the registry was empty at runtime · CORRECTED 31-08 by DSH-Agent (F5-F7): F5 WiredEdcTerminal/WirelessEdcTerminal were labelled "Real" but every op returns HalError::Unsupported — they are stubs, and the mislabel was on a money path; F6 "registration never blocks" was superseded by 6624df1c (Connection::Usb enumerates the bus); F7 the registry example would not compile — apply_config is a free function not a method, register_tcp_printer takes a DeviceInfo, and the ids shown were discover()-style ones that no command looks up · F8 (31-08, DSH-Agent): six drivers were labelled "Stub" with no evidence — bt_scanner, serial_scanner, usb_printer, bt_printer, tcp_printer, serial_display. All six do real device I/O (rusb write_bulk, tokio TcpStream, serialport read/write) and none contains todo!/unimplemented!/Unsupported. Only HidWeightScale and the two EDC terminals are genuine stubs; the table now says which primitive each driver uses so the claim is checkable. F9: added SerialReceiptPrinter and relabelled BtReceiptPrinter as an alias — drivers/serial_printer.rs is the implementation, and the crate never had a second one. · F10 (01-09, DSH-Agent, 1844626d): "no app calls it today" had become false and "discovery opens serial/Bluetooth ports" had always been false. Scanners are now registered at startup via discover_scanners(); enumeration calls available_ports() and every driver's new() leaves the handle None until connect(). Rewrote the id section around the rule that actually decides it — who picks the id — since a fixed-string lookup and a UI that hands an id back need opposite mechanisms. -->

Hardware Abstraction Layer — the seam between business logic and physical devices (USB, Bluetooth, serial, TCP).

## Traits

| Trait | File | Methods |
|-------|------|---------|
| `BarcodeScanner` | `traits/barcode.rs` | `connect`, `poll`, `cancel` |
| `ReceiptPrinter` | `traits/printer.rs` | `print_receipt`, `print_raw`, `cut` |
| `CashDrawer` | `traits/cash_drawer.rs` | `open`, `is_open` |
| `CustomerDisplay` | `traits/customer_display.rs` | Pole/line display for customer-facing screen |
| `WeightScale` | `traits/weight_scale.rs` | `WeightScale`, `WeightReading` — re-exported at crate root |
| `EdcTerminal` | `traits/edc.rs` | `status`, `authorize`, `capture`, `sale`, `refund`, `void`, `print_receipt`, `device_info` — card-payment terminals; re-exported with `EdcPaymentResult`/`TerminalStatus` |

Business code never imports a specific driver — only traits via `DriverRegistry`.

### Public modules

| Module | Contents |
|--------|----------|
| `error` | `HalError`, `HalErrorKind` — `thiserror`-based error types |
| `transport` | USB/serial/BT/TCP transport abstractions, plus the Android-only `bt_android` RFCOMM bridge (JNI) and `apk_signature` |
| `types` | `Barcode`, `BarcodeSymbology`, `DeviceInfo` |
| `registry` | `DriverRegistry` — auto-discovery, manual registration, and config bootstrap (`apply_config`) |
| `bootstrap` | `HardwareConfig` (printer/display/drawer/terminal) + `apply_config()` → `BootstrapReport` — turns saved operator config into registered drivers (the production registration path) |

## Drivers

| Driver | File | Status |
|--------|------|--------|
| `UsbHidBarcodeScanner` | `drivers/usb_scanner.rs` | Real — USB HID interrupt read + keycode→ASCII |
| `BtBarcodeScanner` | `drivers/bt_scanner.rs` | Real — reads bytes over a Bluetooth SPP serial port (`port.read`) |
| `SerialBarcodeScanner` | `drivers/serial_scanner.rs` | Real — reads bytes over a serial port |
| `UsbReceiptPrinter` | `drivers/usb_printer.rs` | Real — `rusb` `write_bulk` to the OUT endpoint |
| `SerialReceiptPrinter` | `drivers/serial_printer.rs` | Real — `serialport` write; covers RS-232, USB-serial and Bluetooth SPP alike |
| `BtReceiptPrinter` | `drivers/bt_printer.rs` | **Alias** of `SerialReceiptPrinter`, not a second driver — SPP presents as a serial port |
| `BtAndroidPrinter` | `drivers/bt_android_printer.rs` | Real — ESC/POS over an Android `BluetoothSocket`; **Android only**, `cfg`-excluded elsewhere because the OS hands apps no `/dev/rfcomm*` |
| `TcpReceiptPrinter` | `drivers/tcp_printer.rs` | Real — `tokio::net::TcpStream` to port 9100; a cached stream the peer already closed is detected before writing and reconnected from byte zero rather than reporting a silently discarded receipt as printed (a close still in flight remains undetectable); per-chunk write timeout 10 s, flush 5 s |
| `CashDrawer` | `drivers/drawer.rs` | Real — serial pulse, plus `PrinterKickCashDrawer` which kicks through a printer |
| `SerialCustomerDisplay` | `drivers/serial_display.rs` | Real — serial ESC/POS display commands |
| `HidWeightScale` | `drivers/scale.rs` | **Stub** — `read_weight` always returns `NotFound`; the vid/pid fields are placeholders (`_vendor_id`) |
| `KdsChit` | `drivers/kds_chit.rs` | Chit formatter, not a device driver |
| `WiredEdcTerminal` | `drivers/edc/wired.rs` | Stub — every op fails closed with `HalError::Unsupported`; the Ingenico/PAX/Verifone codecs in `drivers/edc/protocol/` are stubs too |
| `WirelessEdcTerminal` | `drivers/edc/wireless.rs` | Stub — same `Unsupported` behaviour, shares the `drivers/edc/protocol/` codecs |
| `ResilientEdcTerminal` | `drivers/edc/resilient.rs` | Decorator the registry wraps around every EDC terminal: timeout + circuit breaker (Closed/Open/HalfOpen, single probe). A probe whose caller is cancelled before an outcome is recorded releases the probe slot, so the next caller becomes the probe instead of every later call failing fast; fail-fast while Open (or while a probe is in flight) is `HalError::Timeout(0)` |
| `MockBarcodeScanner` | `drivers/mock.rs` | Programmable mock |
| `MockReceiptPrinter` | `drivers/mock.rs` | Programmable mock |
| `MockCashDrawer` | `drivers/mock.rs` | Programmable mock |
| `MockWeightScale` | `drivers/mock.rs` | Programmable mock |
| `MockCustomerDisplay` | `drivers/mock.rs` | Programmable mock |
| `MockEdcTerminal` | `drivers/mock.rs` | Programmable mock |

## Scanner frames and raw printing

- Barcode frames are capped at 1024 bytes on every transport. An oversize USB HID frame is refused whole — prefix and tail alike — and keys are dropped until its Enter terminator, across poll deadlines; an exactly-at-cap code is served whole once its terminator arrives, and is held rather than flushed on a deadline before that proof. Serial/Bluetooth frames that trim to nothing, are not valid UTF-8, or carry an interior control character other than tab (the HID data separator) are discarded and scanning continues with the bytes behind them.
- `ReceiptPrinter::print_raw` sends exact ESC/POS bytes only in drivers that override it (USB, serial/Bluetooth-SPP, TCP, Android Bluetooth, mock). The trait default refuses with `HalError::Unsupported` rather than lossy-decoding into `print_receipt`, so a driver without raw support can never report a cut or drawer kick that did not happen.

## ESC/POS & receipt formatting

All printer drivers share a single ESC/POS module at `drivers::escpos`:

- `escpos::format_receipt(body)` — wraps text in init + font + commands `escpos::barcode(BarcodeType, data)` emits a length-prefixed GS k Function B command (`GS k m n d1..dn`) for UPC-A/E, EAN-13/8, Code 39, ITF, and Code 128; Code 128 data is encoded behind a prepended `{B` code-set selector with every literal `{` doubled (`{{`), callers pass raw data (a pre-added selector is escaped and encoded literally, no code-set C compaction), and the 255-byte ceiling applies to that encoded payload — 253 plain bytes at most, less with braces; empty data, or an encoded payload over 255 bytes, emits no command, and symbology-specific data validity and check digits remain the caller's responsibility.
- `escpos::CUT_FULL` / `CUT_PARTIAL` — cut command bytes
- `escpos::ALIGN_CENTER`, `BOLD_ON`, `BOLD_OFF` — formatting constants
- Receipt formatting lives in `drivers::receipt`: `format_sales_receipt()` builds a full ESC/POS buffer from structured `SalesReceipt` + `ReceiptConfig` data. The bold `BALANCE DUE:` marker prints only for a present, strictly positive balance due — a zero or negative `balance_due` (settled or over-tendered) prints no marker. Column truncation to a zero-cell budget yields empty text, not a one-cell ellipsis (one cell still yields `…`).
- `drivers::receipt::format_kasbon_settlement_slip()` builds the Kasbon settlement slip the same way. On both slips the date/`#number` line is padded so the number ends exactly on the paper margin (32 cells on Narrow, 48 on Standard) when it fits; the gap saturates at zero when date and number together exceed the width.

## Registry

`DriverRegistry` holds `Arc<dyn Trait>` per device behind `RwLock`. In production it is populated at startup from the operator's saved config via `apply_config()` (apps map their `TerminalProfile` → `HardwareConfig` in `platform_startup::hardware`; the HAL never reads a settings table):

```rust
use kasirmu_hal::{apply_config, DriverRegistry, HardwareConfig};

let registry = DriverRegistry::default();
// Production path — register the devices the operator configured:
let report = apply_config(&registry, &hardware_config).await; // → registered / skipped / rejected
for (id, reason) in &report.rejected {
    tracing::warn!(device = %id, reason = %reason, "configured device not registered");
}

// Manual add — note the id: commands look up fixed strings.
registry.register_tcp_printer("default", "192.168.1.100:9100", info).await;
if let Some(printer) = registry.printer("default").await {
    printer.print_raw(&escpos_bytes).await?; // or print_receipt(&body) for the text path
}
```

**The id is the contract, and who picks it decides how a device is registered.** Receipt printing asks for `printer("default")`, KDS for `printer("kitchen")`, the scale commands for `scale("default")`. `discover()` mints hardware-derived ids like `printer:vendor:model`, so registering those through it leaves every lookup empty — which is exactly how the registry ended up unreadable at runtime. Barcode scanners are the opposite case: no caller names one, the UI lists the registered ids and hands one back, so a discovery id is the right key. The Android Bluetooth printer is a third case — the two above both assume a port name, and Android has none, so it keys off the saved **MAC address**: `register_bt_android_printer` takes the address the wizard stored, and `apply_config()` calls it for a printer whose profile is a Bluetooth one.

`discover_scanners()` runs at startup through `HardwareConfig::autodetect_scanners` and is the only registration path barcode input has. The rest of `discover()` — printers, drawers, displays — is still uncalled, for the id reason above. Enumeration opens no port either way: `probe_ports()` and `probe_bluetooth()` call `available_ports()`, and each driver's `new()` leaves the handle `None` until `connect()`. Addressed transports from `apply_config()` are likewise constructed without touching the device, so a stale profile cannot stall startup — `Connection::Usb` is the exception, since it names no address and has to enumerate the bus.

Registration has a symmetric removal side: `unregister_printer(id)` removes the printer and its companion cash drawer (`drawer:kick:<id>`, which kicks through that printer's port and must not outlive it); `unregister_cash_drawer(id)`, `unregister_display(id)` and `unregister_scanner(id)` remove only their own id. All are no-ops for an absent id, so config reloads can unregister defensively; a standalone drawer registered under its own id is untouched. There is no `unregister_scale`. Scanner autodetect likewise evicts a previously autodetected serial/Bluetooth scanner whose port another device has since claimed, so a stale scanner entry cannot keep offering — and opening — a printer's port; USB HID scanner ids carry a serial, not a port, and are never evicted this way.

## Mocks

Every trait has a programmable mock in `drivers/mock.rs`:

```rust
let scanner = MockBarcodeScanner::new();
scanner.push(Barcode::new("ABC123"));
```

## Identity rules

Saved profile IDs, ports, and addresses are tolerant profile values: padding trims and blank means unconfigured, while a control character makes the value unusable. Loopback EDC transaction IDs are strict minted identities: blank, padded, interior-whitespace, or control-bearing IDs refuse rather than being trimmed into the real transaction. A loopback sale mints only ids those doors accept: a trimmed reference that is itself a strict identity and carries no `|` is spliced in as `LOOPBACK-{reference}-{attempt:04}` (the attempt suffix keeps same-reference retries distinct within the terminal instance); a blank, whitespace/control-bearing, or `|`-carrying reference is not spliced and the sale keeps its attempts-derived `LOOPBACK-{attempt:04}` id, so a minted id is always capturable/refundable verbatim. A skipped display/drawer entry likewise never echoes a garbled id: the report key is `display:`/`drawer:` with the normalised id, empty when the id itself is blank or control-bearing.

## Conventions

- `unsafe` allowed with `// SAFETY:` comment.
- Every trait must have a mock (`Send + Sync + Clone` with `AtomicUsize` counters).
- No `unwrap()` in driver code — map errors to `HalError` at the trait boundary.
- Wrap blocking I/O in `tokio::task::spawn_blocking`.

> last audited 09-12-26 by docs-auditor
