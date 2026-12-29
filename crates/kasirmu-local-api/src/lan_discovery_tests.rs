//! ADR-88 D8 discovery tests: the TXT census field-by-field
//! (nothing else broadcast), toggle independence at the
//! controller seam, stop/re-advertise transitions, and the
//! non-fatal failure path. A fake registrar records every
//! advertisement; no test broadcasts on a real network. The one
//! real `mdns-sd` test builds the service record only — it
//! registers nothing.

use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use super::*;

const FINGERPRINT: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const ROTATED_FINGERPRINT: &str =
    "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

fn bind() -> IpAddr {
    "192.168.1.50".parse().unwrap()
}

fn advertisement() -> DiscoveryAdvertisement {
    build_advertisement(bind(), 3100, FINGERPRINT).unwrap()
}

/// Records registrations and stops; can be armed to fail.
#[derive(Default)]
struct FakeRegistrar {
    registered: RegisteredLog,
    stopped: StoppedLog,
    fail_with: Option<String>,
}

struct FakeRegistration {
    fullname: String,
    stopped: StoppedLog,
}

impl DiscoveryRegistration for FakeRegistration {
    fn stop(self: Box<Self>) {
        self.stopped.lock().unwrap().push(self.fullname.clone());
    }
}

impl DiscoveryRegistrar for FakeRegistrar {
    fn register(
        &mut self,
        advertisement: &DiscoveryAdvertisement,
    ) -> Result<Box<dyn DiscoveryRegistration>, String> {
        if let Some(error) = &self.fail_with {
            return Err(error.clone());
        }
        self.registered.lock().unwrap().push(advertisement.clone());
        Ok(Box::new(FakeRegistration {
            fullname: format!(
                "{}.{}",
                advertisement.instance_name, advertisement.service_type
            ),
            stopped: self.stopped.clone(),
        }))
    }
}

type RegisteredLog = Arc<Mutex<Vec<DiscoveryAdvertisement>>>;
type StoppedLog = Arc<Mutex<Vec<String>>>;

fn fake_controller() -> (
    DiscoveryController<FakeRegistrar>,
    RegisteredLog,
    StoppedLog,
) {
    let registrar = FakeRegistrar::default();
    let registered = registrar.registered.clone();
    let stopped = registrar.stopped.clone();
    (DiscoveryController::new(registrar), registered, stopped)
}

#[test]
fn advertisement_is_exactly_the_d8_census() {
    let adv = advertisement();
    // Field-by-field census: every field pinned, so adding a
    // field (or a TXT entry) without updating D8 fails here.
    assert_eq!(adv.service_type, "_kasirmu-api._tcp.local.");
    assert_eq!(adv.instance_name, "kasirmu-api");
    assert_eq!(adv.host_name, "kasirmu.local.");
    assert_eq!(adv.bind, bind());
    assert_eq!(adv.port, 3100);
    assert_eq!(
        adv.txt,
        vec![
            ("v".to_string(), "1".to_string()),
            ("fp".to_string(), "0123456789abcdef".to_string()),
        ],
        "TXT carries exactly v + the 16-hex fingerprint prefix"
    );
    // The prefix is the fingerprint's first 16 hex chars, and the
    // full fingerprint never appears anywhere in the broadcast.
    assert_eq!(adv.txt[1].1, &FINGERPRINT[..16]);
    assert_eq!(adv.txt[1].1.len(), FINGERPRINT_PREFIX_HEX_CHARS);
    let broadcast = format!("{adv:?}");
    assert!(
        !broadcast.contains(FINGERPRINT),
        "full fingerprint must not be broadcast: {broadcast}"
    );
    // No identity-bearing names anywhere: no store, terminal,
    // role, tenant, or machine hostname is representable.
    for forbidden in ["store", "terminal", "role", "tenant", "kasir_"] {
        assert!(
            !broadcast.to_lowercase().contains(forbidden),
            "advertisement leaks {forbidden:?}: {broadcast}"
        );
    }
}

#[test]
fn advertisement_refuses_malformed_fingerprints_and_port_zero() {
    for bad in [
        "",
        "0123",
        // Grouped display form is not the hex form.
        "0123 4567 89ab cdef 0123 4567 89ab cdef 0123 4567 89ab cdef 0123 4567",
        // Uppercase is not the identity layer's hex spelling.
        "0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF",
        "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
    ] {
        let err = build_advertisement(bind(), 3100, bad).unwrap_err();
        assert!(err.contains("fingerprint"), "refusal names it: {err}");
    }
    let err = build_advertisement(bind(), 0, FINGERPRINT).unwrap_err();
    assert!(err.contains("port 0"), "refusal names it: {err}");
}

#[test]
fn controller_starts_stopped_and_reconcile_none_never_registers() {
    // Default off + toggle independence at this seam: a fresh
    // controller (LAN just enabled, discovery off) and a
    // discovery-on-but-listener-down reconcile both register
    // nothing — desired is None until both are on.
    let (mut controller, registered, stopped) = fake_controller();
    assert!(!controller.is_running());
    assert_eq!(controller.error(), None);
    assert_eq!(controller.active_advertisement(), None);
    controller.reconcile(None);
    assert!(!controller.is_running());
    assert!(registered.lock().unwrap().is_empty());
    assert!(stopped.lock().unwrap().is_empty());
}

#[test]
fn reconcile_registers_once_and_same_advertisement_is_a_noop() {
    let (mut controller, registered, stopped) = fake_controller();
    controller.reconcile(Some(advertisement()));
    assert!(controller.is_running());
    assert_eq!(controller.error(), None);
    assert_eq!(controller.active_advertisement(), Some(&advertisement()));
    // Same-config re-save: no goodbye, no re-announce.
    controller.reconcile(Some(advertisement()));
    assert_eq!(registered.lock().unwrap().len(), 1);
    assert!(stopped.lock().unwrap().is_empty());
}

#[test]
fn reconcile_none_and_stop_unregister() {
    let (mut controller, _registered, stopped) = fake_controller();
    controller.reconcile(Some(advertisement()));
    // Toggle off while the listener keeps running.
    controller.reconcile(None);
    assert!(!controller.is_running());
    assert_eq!(controller.error(), None);
    assert_eq!(stopped.lock().unwrap().len(), 1);

    // Listener stop path.
    controller.reconcile(Some(advertisement()));
    controller.stop();
    assert!(!controller.is_running());
    assert_eq!(stopped.lock().unwrap().len(), 2);
    // Stopping a stopped controller is a no-op, not an error.
    controller.stop();
    assert_eq!(stopped.lock().unwrap().len(), 2);
}

#[test]
fn changed_fingerprint_or_bind_readvertises() {
    // Certificate rotation: new fingerprint, same bind/port.
    let (mut controller, registered, stopped) = fake_controller();
    controller.reconcile(Some(advertisement()));
    let rotated = build_advertisement(bind(), 3100, ROTATED_FINGERPRINT).unwrap();
    controller.reconcile(Some(rotated.clone()));
    assert!(controller.is_running());
    assert_eq!(controller.active_advertisement(), Some(&rotated));
    assert_eq!(registered.lock().unwrap().len(), 2);
    assert_eq!(
        stopped.lock().unwrap().len(),
        1,
        "old advertisement unregistered before the new one"
    );
    assert_eq!(rotated.txt[1].1, "fedcba9876543210");

    // Bind/port move (DHCP remedy + restart): same transition.
    let moved =
        build_advertisement("192.168.1.60".parse().unwrap(), 3200, ROTATED_FINGERPRINT).unwrap();
    controller.reconcile(Some(moved.clone()));
    assert_eq!(controller.active_advertisement(), Some(&moved));
    assert_eq!(registered.lock().unwrap().len(), 3);
    assert_eq!(stopped.lock().unwrap().len(), 2);
}

#[test]
fn registration_failure_is_recorded_not_fatal_and_retries() {
    let registrar = FakeRegistrar {
        fail_with: Some("mDNS daemon refused".into()),
        ..FakeRegistrar::default()
    };
    let registered = registrar.registered.clone();
    let mut controller = DiscoveryController::new(registrar);
    controller.reconcile(Some(advertisement()));
    assert!(!controller.is_running());
    assert_eq!(controller.error(), Some("mDNS daemon refused"));
    assert!(registered.lock().unwrap().is_empty());

    // Toggling off clears the surfaced error.
    controller.reconcile(None);
    assert_eq!(controller.error(), None);

    // A later reconcile retries rather than latching the failure.
    controller.registrar.fail_with = None;
    controller.reconcile(Some(advertisement()));
    assert!(controller.is_running());
    assert_eq!(controller.error(), None);
}

#[test]
fn record_error_stops_a_live_advertisement() {
    let (mut controller, _registered, stopped) = fake_controller();
    controller.reconcile(Some(advertisement()));
    controller.record_error("fingerprint invariant broke".into());
    assert!(!controller.is_running());
    assert_eq!(controller.error(), Some("fingerprint invariant broke"));
    assert_eq!(stopped.lock().unwrap().len(), 1);
}

#[test]
fn dropping_the_controller_unregisters() {
    let (mut controller, _registered, stopped) = fake_controller();
    controller.reconcile(Some(advertisement()));
    drop(controller);
    assert_eq!(
        stopped.lock().unwrap().len(),
        1,
        "shutdown/drop must not leave a broadcast running"
    );
}

#[test]
fn service_info_record_matches_the_census_without_registering() {
    // The one real mdns-sd construction: builds the record,
    // registers nothing, broadcasts nothing.
    let info = build_service_info(&advertisement()).unwrap();
    assert_eq!(info.get_fullname(), "kasirmu-api._kasirmu-api._tcp.local.");
    assert_eq!(info.get_hostname(), "kasirmu.local.");
    assert_eq!(info.get_port(), 3100);
    // Bind address only, and addr-auto off so mdns-sd cannot add
    // other interfaces' addresses.
    assert_eq!(info.get_addresses().len(), 1);
    assert!(info.get_addresses().contains(&bind()));
    assert!(!info.is_addr_auto());
    // TXT census on the wire record itself.
    let properties: Vec<(&str, &str)> = info
        .get_properties()
        .iter()
        .map(|prop| (prop.key(), prop.val_str()))
        .collect();
    assert_eq!(properties, vec![("v", "1"), ("fp", "0123456789abcdef")]);
}
