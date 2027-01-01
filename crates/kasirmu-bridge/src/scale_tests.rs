//! Scale command unit tests (Wave-D test relocation: moved out of
//! `apps/desktop-client/src/commands/scale_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `scale.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the DTOs directly. The tests are pure DTO
//! serialisation assertions with no `AppState` coupling; the bodies port
//! verbatim.
use super::*;

#[test]
fn scale_device_info_debug() {
    let info = ScaleDeviceInfo {
        vendor_id: "0x0922".into(),
        product_id: "0x8001".into(),
        device_path: "/dev/hidraw0".into(),
    };
    let debug = format!("{info:?}");
    assert!(debug.contains("0x0922"));
    assert!(debug.contains("0x8001"));
    assert!(debug.contains("/dev/hidraw0"));
}

#[test]
fn scale_device_info_serialize() {
    let info = ScaleDeviceInfo {
        vendor_id: "0x067B".into(),
        product_id: "0x2303".into(),
        device_path: "COM3".into(),
    };
    let json = serde_json::to_value(&info).unwrap();
    assert_eq!(json["vendor_id"], "0x067B");
    assert_eq!(json["product_id"], "0x2303");
    assert_eq!(json["device_path"], "COM3");
}

#[test]
fn scale_device_info_empty_fields() {
    let info = ScaleDeviceInfo {
        vendor_id: String::default(),
        product_id: String::default(),
        device_path: String::default(),
    };
    let json = serde_json::to_value(&info).unwrap();
    assert_eq!(json["vendor_id"], "");
    assert_eq!(json["product_id"], "");
    assert_eq!(json["device_path"], "");
}

// ── read_scale_weight (unscoped) ────────────────────────────────────

#[tokio::test]
async fn an_unscoped_read_with_no_scale_is_none_not_an_error() {
    // The tablet shell exposes this door, so the body lives here rather than
    // being copied into the shell. No scale bound is a defined state.
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    let reading = read_scale_weight(&ctx).await.unwrap();
    assert!(reading.is_none());
}

#[tokio::test]
async fn an_unscoped_read_does_not_need_a_session() {
    // Deliberately unlike its scoped twin: this body is the tablet's
    // unscoped door and performs no resolution at all, so an empty session
    // store must not turn into an InvalidSession error.
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    assert!(read_scale_weight(&ctx).await.is_ok());
}

// ── list_scale_devices_scoped ───────────────────────────────────────

use kasirmu_hal::drivers::mock::MockWeightScale;
use kasirmu_hal::types::DeviceInfo;
use std::sync::Arc;

/// A bridge with a valid `tok` session and no scale registered.
///
/// The session grants SALES_PROCESS — the leg both scoped scale doors
/// accept (read: SALES_PROCESS or INVENTORY_VIEW; list: SETTINGS_READ
/// or SALES_PROCESS) — seeded as a real role row through
/// `token_granting`, then aliased to `tok` so call sites keep naming
/// the fixture token. A session with no user row would now be denied
/// by both doors, which is the BRIDGE-7 gate working as intended.
async fn signed_in(bridge: crate::testing::TestBridge) -> crate::testing::TestBridge {
    let granted = bridge
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let session = bridge
        .sessions()
        .read()
        .unwrap()
        .get(&granted)
        .expect("token_granting registers its session")
        .clone();
    bridge
        .sessions()
        .write()
        .unwrap()
        .insert("tok".into(), session);
    bridge
}

/// A signed-in bridge whose registry holds one scale under `id`.
async fn bridge_with_scale(id: &str) -> crate::testing::TestBridge {
    let bridge = signed_in(crate::testing::TestBridge::new()).await;
    bridge
        .registry()
        .register_scale(
            id,
            Arc::new(MockWeightScale::with_info(DeviceInfo::new(
                "0x0922",
                "0x8001",
                "/dev/hidraw0",
            ))),
        )
        .await;
    bridge
}

#[tokio::test]
async fn a_registered_scale_is_reported_with_its_identity() {
    let bridge = bridge_with_scale("default").await;
    let ctx = bridge.ctx();
    let devices = list_scale_devices_scoped(&ctx, "tok").await.unwrap();
    assert_eq!(devices.len(), 1, "the registered scale must be listed");
    assert_eq!(devices[0].vendor_id, "0x0922");
    assert_eq!(devices[0].product_id, "0x8001");
    assert_eq!(devices[0].device_path, "/dev/hidraw0");
}

#[tokio::test]
async fn a_register_with_no_scale_reports_an_empty_list_not_an_error() {
    // Absence is a defined state, not a failure: the command resolves the
    // session first (a bad token is still an InvalidSession error) and then
    // reports an empty list, which is what a "no scale configured" UI
    // renders.
    let bridge = signed_in(crate::testing::TestBridge::new()).await;
    let ctx = bridge.ctx();
    let devices = list_scale_devices_scoped(&ctx, "tok").await.unwrap();
    assert!(devices.is_empty());
}

#[tokio::test]
async fn listing_never_silently_omits_a_listed_scale() {
    // The defect this guards: the loop used to walk `scale_ids()` and
    // `if let Some(..)` each one, so a lookup that came back empty was
    // DROPPED from the result — a shorter list than the registry holds, with
    // no error and no log. The invariant the fixed body holds is that the
    // count matches the snapshot exactly, whatever the registry holds; a
    // silent skip can only ever make it smaller.
    let bridge = signed_in(crate::testing::TestBridge::new()).await;
    bridge
        .registry()
        .register_scale("default", Arc::new(MockWeightScale::new()))
        .await;
    bridge
        .registry()
        .register_scale("front", Arc::new(MockWeightScale::new()))
        .await;
    let ctx = bridge.ctx();
    let listed = list_scale_devices_scoped(&ctx, "tok").await.unwrap();
    assert_eq!(
        listed.len(),
        ctx.registry.scale_ids().await.len(),
        "the listed devices must account for every id the registry reports"
    );
    assert_eq!(listed.len(), 2, "both registered scales must be listed");
}

#[tokio::test]
async fn the_scale_snapshot_pairs_every_id_with_its_driver() {
    // `scales()` is what makes the list impossible to shorten silently: it
    // hands back the id and the driver from the SAME read, so there is no
    // second lookup that can come back empty. A regression that went back to
    // `scale_ids()` + `scale(id)` would still compile, so pin the pairing.
    let bridge = bridge_with_scale("default").await;
    let ctx = bridge.ctx();
    let snapshot = ctx.registry.scales().await;
    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot[0].0, "default");
    assert!(
        snapshot[0].1.is_some(),
        "a registered scale must arrive with its driver, not as an id alone"
    );
    assert_eq!(
        snapshot[0].1.as_ref().unwrap().device_info().serial,
        "/dev/hidraw0"
    );
}

#[tokio::test]
async fn listing_refuses_an_unknown_session() {
    let bridge = bridge_with_scale("default").await;
    let ctx = bridge.ctx();
    let err = list_scale_devices_scoped(&ctx, "nope").await.unwrap_err();
    assert!(matches!(err, BridgeError::InvalidSession));
}

// ── Slice 27b: the read doors' Some/failure arms + snapshot refusal ──

/// A scale with a scripted reading (or a scripted disconnect) and a
/// call counter, so a door that reads the wrong register's scale —
/// or reads hardware before resolving the session — is visible.
struct ScriptedScale {
    reading: Option<(f64, bool)>,
    calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl ScriptedScale {
    fn reading(
        weight_grams: f64,
        stable: bool,
    ) -> (Self, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        (
            Self {
                reading: Some((weight_grams, stable)),
                calls: std::sync::Arc::clone(&calls),
            },
            calls,
        )
    }

    fn disconnected() -> Self {
        Self {
            reading: None,
            calls: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }
}

impl kasirmu_hal::WeightScale for ScriptedScale {
    fn read_weight(&self) -> Result<WeightReading, kasirmu_hal::HalError> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        match self.reading {
            Some((weight_grams, stable)) => Ok(WeightReading {
                weight_grams,
                stable,
            }),
            None => Err(kasirmu_hal::HalError::Disconnected),
        }
    }

    fn device_info(&self) -> DeviceInfo {
        DeviceInfo::new("scripted", "ScriptedScale", "s27b")
    }
}

#[tokio::test]
async fn s27b_both_read_doors_return_the_default_scales_reading_verbatim() {
    // A second scale under another id with a different reading: both
    // doors read the register's "default" scale, and the reading —
    // weight and stability alike — passes through unaltered. An
    // unstable reading is still a reading, not an absence.
    let bridge = signed_in(crate::testing::TestBridge::new()).await;
    let (default_scale, default_calls) = ScriptedScale::reading(1234.5, false);
    let (front_scale, front_calls) = ScriptedScale::reading(999.0, true);
    bridge
        .registry()
        .register_scale("default", Arc::new(default_scale))
        .await;
    bridge
        .registry()
        .register_scale("front", Arc::new(front_scale))
        .await;
    let ctx = bridge.ctx();

    for reading in [
        read_scale_weight(&ctx).await.unwrap(),
        read_scale_weight_scoped(&ctx, "tok").await.unwrap(),
    ] {
        let reading = reading.expect("a bound scale yields a reading, not None");
        assert_eq!(reading.weight_grams, 1234.5);
        assert!(!reading.stable, "stability passes through verbatim");
    }
    assert_eq!(
        default_calls.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "each door read the default scale once"
    );
    assert_eq!(
        front_calls.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "no door may read another register's scale"
    );
}

#[tokio::test]
async fn s27b_scoped_read_no_scale_is_none_and_a_bad_session_never_touches_hardware() {
    // Signed in, nothing bound: the scoped door agrees with the
    // unscoped one that absence is Ok(None), not an error.
    let bridge = signed_in(crate::testing::TestBridge::new()).await;
    let ctx = bridge.ctx();
    assert!(
        read_scale_weight_scoped(&ctx, "tok")
            .await
            .unwrap()
            .is_none()
    );

    // Unknown token with a scale bound: InvalidSession, and the
    // hardware is never read — scope resolution comes first.
    let bridge = signed_in(crate::testing::TestBridge::new()).await;
    let (scale, calls) = ScriptedScale::reading(500.0, true);
    bridge
        .registry()
        .register_scale("default", Arc::new(scale))
        .await;
    let ctx = bridge.ctx();
    let err = read_scale_weight_scoped(&ctx, "nope").await.unwrap_err();
    assert!(matches!(err, BridgeError::InvalidSession));
    assert_eq!(
        calls.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a refused session must not reach the device"
    );
}

#[tokio::test]
async fn s27b_a_failing_scale_is_a_hardware_error_on_both_doors_not_none() {
    // Absence and failure stay apart: a bound scale that disconnects
    // mid-read is the driver's Hardware error on both doors, never
    // the Ok(None) a register with no scale reports.
    let bridge = signed_in(crate::testing::TestBridge::new()).await;
    bridge
        .registry()
        .register_scale("default", Arc::new(ScriptedScale::disconnected()))
        .await;
    let ctx = bridge.ctx();

    for result in [
        read_scale_weight(&ctx).await,
        read_scale_weight_scoped(&ctx, "tok").await,
    ] {
        match result {
            Err(BridgeError::Hardware { sub_kind, message }) => {
                assert!(
                    matches!(sub_kind, kasirmu_hal::HalErrorKind::Disconnected),
                    "the driver error kind passes through, got {sub_kind:?}"
                );
                assert_eq!(message, "device disconnected");
            }
            other => panic!("expected the Hardware error, got {other:?}"),
        }
    }
}

#[test]
fn s27b_snapshot_mapping_refuses_an_unresolved_id_instead_of_shortening_the_list() {
    // The registry snapshot cannot produce a None driver today, so
    // the guard is driven directly: a good entry followed by an
    // unresolved id is an Internal naming that id — never a
    // one-device list that silently dropped the second scale.
    let good: Arc<dyn kasirmu_hal::WeightScale> = Arc::new(MockWeightScale::with_info(
        DeviceInfo::new("vendor-a", "model-a", "serial-a"),
    ));
    match scale_device_infos(vec![
        ("default".to_owned(), Some(good)),
        ("front".to_owned(), None),
    ]) {
        Err(BridgeError::Internal(message)) => {
            assert!(
                message.contains("\"front\""),
                "the refusal names the unresolved id, got: {message}"
            );
            assert!(
                message.contains("refusing to report a shorter device list"),
                "got: {message}"
            );
        }
        other => panic!("expected the Internal refusal, got {other:?}"),
    }

    // Empty snapshot, empty list; and the identity fields map
    // vendor/model/serial onto vendor_id/product_id/device_path in
    // snapshot order, with no field transposed.
    assert!(scale_device_infos(Vec::new()).unwrap().is_empty());
    let devices = scale_device_infos(vec![
        (
            "back".to_owned(),
            Some(Arc::new(MockWeightScale::with_info(DeviceInfo::new(
                "vendor-b", "model-b", "serial-b",
            ))) as Arc<dyn kasirmu_hal::WeightScale>),
        ),
        (
            "front".to_owned(),
            Some(Arc::new(MockWeightScale::with_info(DeviceInfo::new(
                "vendor-f", "model-f", "serial-f",
            ))) as Arc<dyn kasirmu_hal::WeightScale>),
        ),
    ])
    .unwrap();
    assert_eq!(devices.len(), 2);
    assert_eq!(devices[0].vendor_id, "vendor-b");
    assert_eq!(devices[0].product_id, "model-b");
    assert_eq!(devices[0].device_path, "serial-b");
    assert_eq!(devices[1].vendor_id, "vendor-f");
    assert_eq!(devices[1].product_id, "model-f");
    assert_eq!(devices[1].device_path, "serial-f");
}

/// BRIDGE-7: the scoped scale doors are permission-gated. Reading a
/// weight is SALES_PROCESS or INVENTORY_VIEW; listing devices (which
/// discloses serials) is SETTINGS_READ or SALES_PROCESS. Each leg
/// alone passes, and a session holding only the other door's leg is
/// refused.
#[tokio::test]
async fn scoped_scale_doors_require_their_permission_legs() {
    let bridge = bridge_with_scale("default").await;
    let settings = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let inventory = bridge
        .token_granting(kasirmu_core::permissions::INVENTORY_VIEW)
        .await;
    let ctx = bridge.ctx();

    // Read door: SETTINGS_READ alone is refused, INVENTORY_VIEW and
    // the fixture's SALES_PROCESS pass.
    assert!(matches!(
        read_scale_weight_scoped(&ctx, &settings).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(read_scale_weight_scoped(&ctx, &inventory).await.is_ok());
    assert!(read_scale_weight_scoped(&ctx, "tok").await.is_ok());

    // List door: INVENTORY_VIEW alone is refused (serial disclosure),
    // SETTINGS_READ and SALES_PROCESS pass.
    assert!(matches!(
        list_scale_devices_scoped(&ctx, &inventory).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert_eq!(
        list_scale_devices_scoped(&ctx, &settings)
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        list_scale_devices_scoped(&ctx, "tok").await.unwrap().len(),
        1
    );
}
