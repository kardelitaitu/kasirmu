//! LAN listener for the local API (ADR-88 D1/D2/D5, Slice 4 lane B).
//!
//! A second listener beside loopback, never a widened loopback:
//! loopback keeps `127.0.0.1` and its existing behaviour whether LAN
//! is on or off. The LAN mount is keys-only (every JWT class refused
//! before JWT validation, D1), TLS-only with the self-signed
//! identity from [`crate::tls_identity`] (D3), and subtracts the
//! admin router, public mint and health route by construction
//! (D5) — those paths answer `404`, so the `admin_key: None`
//! dev-open trap is unreachable here rather than backstopped.
//!
//! Settings (global DB, beside the existing `local_api.*` family):
//! `local_api.lan_enabled` (default off), `local_api.lan_bind` (an
//! entered private IP literal), `local_api.lan_port` (default
//! [`DEFAULT_LAN_PORT`]), and `local_api.lan_discovery_enabled`
//! (default off, independent — ADR-88 D8; the advertiser itself
//! lives in [`crate::lan_discovery`] and is owned by the handle,
//! so it starts/stops/re-advertises with this listener). Validation is fail-closed at save
//! ([`validate_lan_save`], including a bind test when enabling) and
//! re-runs at start ([`start_lan`]): if DHCP has moved the register
//! and the entered address is no longer local, LAN mode fails
//! closed and surfaces the error — it never falls back to another
//! interface, a wider bind, or plain HTTP. The listener binds
//! exactly the entered address: never `0.0.0.0`, never `::`.
//!
//! [`suggested_bind`] offers the default-route address as a UI
//! prefill the operator can accept or replace; the suggestion is
//! never silently adopted, persisted, or bound.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::Arc;

use rusqlite::Connection;
use tokio::sync::{Mutex, oneshot};

use crate::lan_discovery::{DiscoveryController, MdnsDiscoveryRegistrar, build_advertisement};
use crate::{ApiKeyMount, LocalApiHandle, StoreApiKeyVerifier, api_keys, tls_identity};

/// Settings key: `"1"` enables LAN mode (default off).
pub const SETTINGS_LAN_ENABLED: &str = "local_api.lan_enabled";
/// Settings key: entered private IP literal to bind (unset = none).
pub const SETTINGS_LAN_BIND: &str = "local_api.lan_bind";
/// Settings key: LAN TCP port (default [`DEFAULT_LAN_PORT`]).
pub const SETTINGS_LAN_PORT: &str = "local_api.lan_port";
/// Settings key: `"1"` enables opt-in mDNS discovery (ADR-88 D8,
/// default off, independent of [`SETTINGS_LAN_ENABLED`] so turning
/// LAN on never silently starts broadcasting).
pub use crate::lan_discovery::SETTINGS_LAN_DISCOVERY_ENABLED;
/// Default LAN port (ADR-88 D2). Distinct from loopback's 3099 and
/// the terminal channel's 9180, which validation refuses outright.
pub const DEFAULT_LAN_PORT: u16 = 3100;

/// The `kasirmu-lan` Noise terminal channel port (ADR-85/88 D9).
/// The integration listener must never take it: the surfaces share
/// a network and a port-number space, and nothing else.
const TERMINAL_CHANNEL_PORT: u16 = 9180;

/// A validated LAN bind: one private IP literal and its port.
/// Construct via [`validate_lan_config`] / [`validate_lan_save`];
/// [`start_lan`] re-validates, so a hand-built value cannot smuggle
/// a public bind or a colliding port past the listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanConfig {
    /// The entered private address to bind exactly.
    pub bind: IpAddr,
    /// The LAN TCP port.
    pub port: u16,
}

/// Persisted LAN settings as read from the global DB. `bind` is the
/// raw entered literal (trimmed, blank = `None`); it is validated
/// by [`validate_lan_save`] / [`validate_lan_config`], not here, so
/// the Settings UI can show and repair a stored value that no
/// longer validates instead of the read hiding it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanSettings {
    /// Whether LAN mode is switched on (persisted intent).
    pub enabled: bool,
    /// Whether opt-in mDNS discovery is switched on (persisted
    /// intent, ADR-88 D8). Independent of `enabled`: the
    /// advertisement exists only while both are on and the
    /// listener is actually running.
    pub discovery_enabled: bool,
    /// Entered bind literal, when one is stored.
    pub bind: Option<String>,
    /// Configured port (default [`DEFAULT_LAN_PORT`]).
    pub port: u16,
}

/// Why `ip` may not carry the LAN listener, or `None` when it is a
/// private (RFC 1918) or unique-local address. Every refusal names
/// its class so the operator hears the actual reason, not a generic
/// "invalid".
fn bind_refusal(ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(v4) => ipv4_bind_refusal(v4),
        IpAddr::V6(v6) => ipv6_bind_refusal(v6),
    }
}

fn ipv4_bind_refusal(v4: Ipv4Addr) -> Option<&'static str> {
    let [a, b, c, _] = v4.octets();
    if v4.is_private() {
        return None;
    }
    Some(if v4.is_loopback() {
        "loopback is the loopback listener, not LAN"
    } else if v4.is_unspecified() {
        "unspecified would bind every interface"
    } else if v4.is_multicast() {
        "multicast is not a bind address"
    } else if v4.is_link_local() {
        "link-local addresses are ambiguous (no zone to name the interface)"
    } else if v4.is_broadcast() {
        "broadcast is not a bind address"
    } else if a == 100 && (64..=127).contains(&b) {
        // 100.64.0.0/10: carrier-grade NAT space. It looks private
        // and is not RFC 1918; binding it would expose the API to
        // the carrier segment, not the shop LAN.
        "CGNAT shared address space (100.64.0.0/10) is not RFC 1918 private"
    } else if (a, b, c) == (192, 0, 2) || (a, b, c) == (198, 51, 100) || (a, b, c) == (203, 0, 113)
    {
        "documentation address (TEST-NET) is not a real interface address"
    } else if a == 198 && (18..=19).contains(&b) {
        "benchmarking address space (198.18.0.0/15) is not RFC 1918 private"
    } else if a == 0 || a >= 240 {
        "reserved address space is not a bind address"
    } else {
        "public address: LAN mode binds a private shop-LAN address only"
    })
}

fn ipv6_bind_refusal(v6: Ipv6Addr) -> Option<&'static str> {
    if v6.is_unique_local() {
        return None;
    }
    let segments = v6.segments();
    Some(if v6.to_ipv4_mapped().is_some() {
        // ::ffff:a.b.c.d would smuggle an IPv4 bind past the IPv4
        // classification (and past the SAN/Host spellings); the
        // operator enters the IPv4 literal itself instead.
        "IPv4-mapped IPv6 address: enter the IPv4 literal itself"
    } else if v6.is_loopback() {
        "loopback is the loopback listener, not LAN"
    } else if v6.is_unspecified() {
        "unspecified would bind every interface"
    } else if v6.is_multicast() {
        "multicast is not a bind address"
    } else if v6.is_unicast_link_local() {
        "link-local addresses are ambiguous (zone-id ambiguity)"
    } else if segments[0] == 0x2001 && segments[1] == 0x0db8 {
        "documentation address (2001:db8::/32) is not a real interface address"
    } else {
        "public address: LAN mode binds a unique-local (ULA) address only"
    })
}

/// Validate an entered LAN bind/port pair (ADR-88 D2).
///
/// The bind must be an IP literal — a hostname is refused, because
/// resolving a name at start would let DNS choose the segment — and
/// a private one: RFC 1918 IPv4 or IPv6 unique-local. Loopback,
/// unspecified, multicast, link-local, public, CGNAT,
/// documentation and IPv4-mapped addresses are refused with the
/// class named. The port must be `1024..=65535` and collide with
/// neither the loopback port nor the terminal channel's 9180.
///
/// This is shape validation only; it does not prove the address is
/// assigned to a local interface. [`validate_lan_save`] adds that
/// bind test when enabling, and [`start_lan`] re-checks by binding.
pub fn validate_lan_config(bind: &str, port: u16, loopback_port: u16) -> Result<LanConfig, String> {
    let bind = bind.trim();
    if bind.is_empty() {
        return Err(
            "LAN bind address is empty: enter the private IP address of the shop-LAN \
             interface (for example 192.168.1.50)"
                .to_string(),
        );
    }
    if bind.contains('%') {
        return Err(format!(
            "LAN bind address {bind:?} carries a zone id: link-local zone addressing is \
             refused; enter a private IP literal without a zone"
        ));
    }
    let ip: IpAddr = bind.parse().map_err(|_| {
        if bind
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == ':')
        {
            format!(
                "LAN bind address {bind:?} is not a valid IP literal: enter a full \
                 private IPv4 or IPv6 address"
            )
        } else {
            format!(
                "LAN bind address {bind:?} is a hostname: a hostname is refused because \
                 DNS would choose the segment; enter a private IP literal"
            )
        }
    })?;
    if let Some(reason) = bind_refusal(ip) {
        return Err(format!(
            "LAN bind address {ip} refused: {reason}; choose a private LAN address \
             (RFC 1918 or IPv6 unique-local)"
        ));
    }
    validate_lan_port(port, loopback_port)?;
    Ok(LanConfig { bind: ip, port })
}

fn validate_lan_port(port: u16, loopback_port: u16) -> Result<(), String> {
    if port < 1024 {
        return Err(format!(
            "LAN port {port} refused: the port must be in 1024..=65535 \
             (privileged ports need elevation the register does not have)"
        ));
    }
    if port == TERMINAL_CHANNEL_PORT {
        return Err(format!(
            "LAN port {port} refused: 9180 is the terminal channel's port; \
             the integration listener never shares it"
        ));
    }
    if port == loopback_port {
        return Err(format!(
            "LAN port {port} refused: it collides with the loopback API port; \
             LAN is a separate listener and needs its own port"
        ));
    }
    Ok(())
}

/// Read the persisted LAN settings from the global DB.
///
/// Defaults are off / no bind / [`DEFAULT_LAN_PORT`]. A failed read
/// propagates (the `is_enabled` precedent): answering "disabled"
/// for a database fault would silently not start a surface the
/// operator switched on. An absent or unparseable stored port
/// falls back to the default (the `resolve_port` precedent); the
/// save/start validation still refuses a port that collides.
pub fn read_lan_settings(conn: &Connection) -> Result<LanSettings, String> {
    let get = |key: &str| {
        kasirmu_core::Settings::get(conn, key).map_err(|e| format!("reading {key}: {e}"))
    };
    let enabled_raw = get(SETTINGS_LAN_ENABLED)?;
    let enabled = matches!(
        enabled_raw.as_deref().map(str::trim),
        Some("1") | Some("true")
    );
    let discovery_raw = get(SETTINGS_LAN_DISCOVERY_ENABLED)?;
    let discovery_enabled = matches!(
        discovery_raw.as_deref().map(str::trim),
        Some("1") | Some("true")
    );
    let bind = get(SETTINGS_LAN_BIND)?
        .map(|raw| raw.trim().to_string())
        .filter(|raw| !raw.is_empty());
    let port = get(SETTINGS_LAN_PORT)?
        .and_then(|raw| raw.trim().parse::<u16>().ok())
        .filter(|port| *port >= 1024)
        .unwrap_or(DEFAULT_LAN_PORT);
    Ok(LanSettings {
        enabled,
        discovery_enabled,
        bind,
        port,
    })
}

/// Validate a Settings save, fail-closed (ADR-88 D2). Pure
/// validation: this persists nothing; the caller writes the
/// settings only on `Ok`.
///
/// Shape is validated even when disabling: garbage persisted while
/// LAN is off would be inherited the moment it is switched on, so a
/// public bind, a hostname, or a colliding port refuses the save
/// either way. The bind *test* — proving the address is currently
/// assigned to a local interface by binding it and dropping the
/// socket — runs only when enabling, so an operator can save a
/// planned address while LAN is off (or after DHCP moved) without
/// the save refusing. Enabling requires a bind, validates it, and
/// bind-tests it; failure names the reason (not assigned / in use)
/// and the caller persists nothing partial.
///
/// The bind test is inherently racy (the socket is dropped before
/// the real listener binds); it exists to refuse the save early
/// with the operator present, and [`start_lan`] remains the
/// authority that binds for real.
pub fn validate_lan_save(
    enabled: bool,
    bind: Option<&str>,
    port: u16,
    loopback_port: u16,
) -> Result<Option<LanConfig>, String> {
    validate_lan_port(port, loopback_port)?;
    let bind = bind.map(str::trim).filter(|raw| !raw.is_empty());
    let Some(bind) = bind else {
        if enabled {
            return Err(
                "LAN mode needs a bind address: enter the private IP address of the \
                 shop-LAN interface before enabling"
                    .to_string(),
            );
        }
        return Ok(None);
    };
    let config = validate_lan_config(bind, port, loopback_port)?;
    if !enabled {
        return Ok(None);
    }
    std::net::TcpListener::bind((config.bind, config.port)).map_err(|e| {
        bind_failure_message("cannot enable LAN mode", config.bind, config.port, &e)
    })?;
    Ok(Some(config))
}

/// Name a bind failure the way the operator can act on it: an
/// address the machine does not currently have (DHCP moved) is a
/// different remedy from a port another process holds.
fn bind_failure_message(context: &str, bind: IpAddr, port: u16, error: &std::io::Error) -> String {
    let reason = match error.kind() {
        std::io::ErrorKind::AddrNotAvailable => {
            "that address is not assigned to a local interface (DHCP may have moved \
             the register); check the entered bind address"
                .to_string()
        }
        std::io::ErrorKind::AddrInUse => {
            "that address and port are already in use by another process".to_string()
        }
        std::io::ErrorKind::PermissionDenied => {
            "binding was refused for lack of permission".to_string()
        }
        _ => format!("binding failed: {error}"),
    };
    format!("{context}: binding {bind}:{port} refused: {reason}")
}

/// The default-route address as a Settings prefill suggestion, or
/// `None` when there is no usable private route.
///
/// UDP-connect trick: connecting a UDP socket sends no packet, it
/// only makes the kernel choose a source address for the route.
/// The result is returned only when it is RFC 1918 / ULA — a
/// public or loopback source is not a shop-LAN suggestion. This is
/// a suggestion only: never persisted, never adopted, never bound
/// without the operator confirming it into `local_api.lan_bind`,
/// because the default-route interface is not necessarily the
/// shop-LAN interface.
#[must_use]
pub fn suggested_bind() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?; // skipcq: RS-S1006 -- ephemeral connect-only UDP route probe, never receives
    socket.connect(("8.8.8.8", 80)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    bind_refusal(ip).is_none().then_some(ip)
}

/// A running LAN listener and the means to stop it, mirroring
/// [`LocalApiHandle`] plus the pairing material Settings displays.
pub struct LanApiHandle {
    /// The configured bind address (the identity's SAN address).
    pub bind: IpAddr,
    /// The port actually bound (the OS picks for port 0 in tests).
    pub port: u16,
    /// Base URL for integrators, e.g. `https://192.168.1.50:3100/api/v1`.
    pub base_url: String,
    /// SHA-256 fingerprint grouped for visual comparison.
    pub fingerprint: String,
    /// SHA-256 fingerprint as lowercase hex, for pinning clients.
    pub fingerprint_sha256: String,
    /// Certificate PEM for export (`curl --cacert`); public material.
    pub cert_pem: String,
    /// Store whose database this listener serves.
    pub store_id: String,
    shutdown: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
    /// Audit sink this listener was started with, retained so the
    /// lifecycle can record `lan_disabled` / `cert_rotated`
    /// through the same trail (ADR-88 D7, Slice 5 residual).
    audit: Option<Arc<dyn kasirmu_api::api_audit::AuditSink>>,
    /// Aggregated auth-failure summary flusher (D7): aborted with
    /// the listener so no timer outlives the surface it audits.
    flusher: Option<tokio::task::JoinHandle<()>>,
    /// Opt-in mDNS advertiser (D8), owned by the handle so every
    /// stop/restart/rotation/drop stops or re-advertises with the
    /// listener. Behind a mutex because the discovery toggle
    /// reconciles it while the listener keeps running.
    discovery: std::sync::Mutex<DiscoveryController<MdnsDiscoveryRegistrar>>,
}

impl LanApiHandle {
    /// Record one lifecycle security event (`lan_disabled`,
    /// `cert_rotated`) through this handle's audit sink. No sink,
    /// no event — the embedder chose no trail. Restart paths do
    /// NOT call this: a restart is not a disable.
    pub fn record_security_event(&self, kind: &str, detail: &str) {
        if let Some(sink) = &self.audit {
            let now = chrono::Utc::now().timestamp();
            sink.record_security(&kasirmu_api::api_audit::LanSecurityEvent {
                kind: kind.to_string(),
                peer_ip: None,
                surface: "lan".to_string(),
                count: 1,
                first_at: now,
                last_at: now,
                detail: Some(truncate_security_detail(detail)),
            });
        }
    }

    /// Discovery state for status: `(advertising, last_error)`.
    /// A poisoned lock answers not-running with the poison named —
    /// status must render, never fail wholesale.
    pub fn discovery_status(&self) -> (bool, Option<String>) {
        match self.discovery.lock() {
            Ok(controller) => (
                controller.is_running(),
                controller.error().map(str::to_string),
            ),
            Err(_) => (false, Some("discovery state lock poisoned".to_string())),
        }
    }

    /// Reconcile the advertiser to the discovery toggle while the
    /// listener keeps running (same-config re-save). Non-fatal by
    /// construction: a registration failure is recorded for
    /// status, the listener is untouched.
    pub fn set_discovery_enabled(&self, enabled: bool) {
        let desired = if enabled {
            match build_advertisement(self.bind, self.port, &self.fingerprint_sha256) {
                Ok(advertisement) => Some(advertisement),
                Err(e) => {
                    if let Ok(mut controller) = self.discovery.lock() {
                        controller.record_error(e);
                    }
                    return;
                }
            }
        } else {
            None
        };
        if let Ok(mut controller) = self.discovery.lock() {
            controller.reconcile(desired);
        }
    }

    /// Stop advertising, if advertising. Called first by both
    /// stop paths so the broadcast ends before the listener does;
    /// dropping the handle without stopping also unregisters
    /// (controller/registration `Drop`).
    fn stop_discovery(&self) {
        if let Ok(mut controller) = self.discovery.lock() {
            controller.stop();
        }
    }

    /// Signal graceful shutdown and abort the task without waiting.
    /// Prefer [`Self::stop_async`] when an await point is available
    /// — it guarantees the listener socket is released before
    /// returning, so an immediate re-bind cannot race teardown.
    pub fn stop(self) {
        self.stop_discovery();
        let _ = self.shutdown.send(());
        if let Some(flusher) = self.flusher {
            flusher.abort();
        }
        self.task.abort();
        tracing::info!(bind = %self.bind, port = self.port, "LAN API server stopped");
    }

    /// Graceful shutdown awaited up to 2 s (abort fallback). Returns
    /// only after the serve task — and with it the listener — is gone.
    pub async fn stop_async(self) {
        self.stop_discovery();
        let LanApiHandle {
            bind,
            port,
            shutdown,
            mut task,
            flusher,
            ..
        } = self;
        let _ = shutdown.send(());
        if let Some(flusher) = flusher {
            flusher.abort();
        }
        if tokio::time::timeout(std::time::Duration::from_secs(2), &mut task)
            .await
            .is_err()
        {
            task.abort();
            tracing::warn!(%bind, port, "LAN API graceful shutdown timed out, aborted");
        }
        tracing::info!(%bind, port, "LAN API server stopped");
    }
}

/// Everything [`serve_lan`] needs once identity, key store and
/// listener exist, shared by the production entry and the test seam.
struct LanMount {
    db: Arc<Mutex<Connection>>,
    db_path: PathBuf,
    image_dir: PathBuf,
    secret: String,
    audit: Option<Arc<dyn kasirmu_api::api_audit::AuditSink>>,
    tier: Arc<dyn kasirmu_api::lan_tier::LanTierProvider>,
    store_id: String,
    config: LanConfig,
    /// Resolved discovery intent for this start (D8): the
    /// persisted toggle, or the save's explicit value when the
    /// start is part of a config save that has not persisted yet.
    discovery_enabled: bool,
}

/// Refuse the empty-secret start the loopback mount also refuses:
/// on LAN the secret never authorises anything (admin factor is
/// absent), but it still signs nothing the mount accepts and an
/// empty value means the embedder lost the install secret — fail
/// closed before binding rather than serving beside that fault.
fn refuse_empty_secret(secret: &str) -> Result<(), String> {
    if foundation::identity::trimmed_identity_ref(Some(secret)).is_none() {
        return Err(
            "refusing to start the LAN API with an empty secret: the per-install \
             secret is missing, so the embedder state cannot be trusted"
                .to_string(),
        );
    }
    Ok(())
}

/// Re-validate a (possibly hand-built) config at start. The
/// loopback-port collision is save-time policy — `start_lan` is
/// not handed the loopback port, and the two listeners bind
/// different addresses — so the sentinel `0` (below the valid
/// range) checks class, range and the terminal port only. The
/// caller validates against the real loopback port via
/// [`validate_lan_save`] / [`validate_lan_config`] before start.
fn revalidate_config(config: LanConfig) -> Result<LanConfig, String> {
    validate_lan_config(&config.bind.to_string(), config.port, 0)
}

/// Load (or mint) the TLS identity and open the key store, both
/// fail-closed, from the global DB the key mount names. Identity
/// refusals (SAN mismatch after a bind move, expired certificate)
/// surface with their remedy; nothing serves on a stale identity.
fn prepare_identity_and_keys(
    keys: &ApiKeyMount,
    bind: IpAddr,
) -> Result<
    (
        tls_identity::LanTlsIdentity,
        kasirmu_api::api_key_auth::ApiKeyAuth,
        bool,
        bool,
    ),
    String,
> {
    let global = Connection::open(&keys.global_db_path).map_err(|e| {
        format!(
            "opening global database at {} for the LAN identity: {e}",
            keys.global_db_path.display()
        )
    })?;
    global
        .pragma_update(None, "journal_mode", "WAL")
        .map_err(|e| format!("enabling WAL on the global database: {e}"))?;
    global
        .busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| format!("setting busy_timeout on the global database: {e}"))?;
    let existed = tls_identity::identity_present(&global)
        .map_err(|e| format!("LAN TLS identity refused: {e}"))?;
    let identity = tls_identity::load_or_create_identity(&global, bind)
        .map_err(|e| format!("LAN TLS identity refused: {e}"))?;
    // Discovery intent (D8) rides the same global-DB read.
    // Fail-closed OFF on a read fault — never broadcast on an
    // unreadable setting — but non-fatal: the listener itself
    // does not depend on the advertiser.
    let discovery_enabled = match read_lan_settings(&global) {
        Ok(settings) => settings.discovery_enabled,
        Err(e) => {
            tracing::warn!(error = %e, "cannot read LAN discovery setting; discovery stays off");
            false
        }
    };
    drop(global);

    let store = api_keys::ApiKeyStore::open(&keys.global_db_path).map_err(|e| {
        format!(
            "opening API key store at {}: {e}",
            keys.global_db_path.display()
        )
    })?;
    let api_keys = kasirmu_api::api_key_auth::ApiKeyAuth {
        verifier: Arc::new(StoreApiKeyVerifier {
            store: Arc::new(store),
        }),
        served_store_id: Some(keys.store_id.clone()),
    };
    Ok((identity, api_keys, !existed, discovery_enabled))
}

/// Build the LAN router and spawn the TLS serve loop on an
/// already-bound listener.
fn serve_lan(
    mount: LanMount,
    identity: tls_identity::LanTlsIdentity,
    api_keys: kasirmu_api::api_key_auth::ApiKeyAuth,
    listener: tokio::net::TcpListener,
) -> Result<LanApiHandle, String> {
    let bound_port = listener
        .local_addr()
        .map_err(|e| format!("reading bound LAN address: {e}"))?
        .port();
    let bind = mount.config.bind;

    let api_state = kasirmu_api::AppState {
        db: mount.db,
        pg: None,
        // No admin key on LAN (ADR-88 D5): the admin router and
        // mint are absent by construction, and the admin factor
        // authorises nothing on this surface, so `None` here can
        // never read as the dev-open trap it would be on loopback.
        admin_key: None,
        api_secret: mount.secret,
        db_path: mount.db_path.display().to_string(),
        port: bound_port,
        allow_terminal_credentials: false,
        surface: kasirmu_api::mount::MountSurface::Lan,
        // Fail-closed: no browser origin may call this API.
        cors_origins: Vec::new(),
        image_dir: mount.image_dir,
    };
    std::fs::create_dir_all(&api_state.image_dir)
        .map_err(|e| format!("creating image dir {}: {e}", api_state.image_dir.display()))?;
    // One limiter shared between the router middleware and the
    // summary flusher below, so aggregated auth-failure summaries
    // flush on a timer (D7) instead of waiting for a next request
    // that may never come after a burst.
    let limiter = Arc::new(kasirmu_api::lan_rate_limit::LanRateLimiter::new());
    let audit_sink = mount.audit.clone();
    let app = kasirmu_api::router_with_options(
        api_state,
        kasirmu_api::RouterOptions {
            // Key-gated on this surface (D5): the route inventory
            // is reconnaissance material on a network mount.
            openapi_json: Some(kasirmu_api::spec::lan_spec(bind, bound_port)),
            audit: mount.audit,
            api_keys: Some(api_keys),
            host_allowlist: Some(kasirmu_api::mount::lan_host_allowlist(bind)),
            // Per-request tier gate (D10): the provider is
            // consulted on every request, so a downgrade or lapse
            // lands without restarting this listener.
            lan_tier: Some(mount.tier),
            lan_rate_limiter: Some(limiter.clone()),
        },
    )
    // Deliberately NO foreign-tenant JWT guard layer (the loopback
    // mount's C34 boundary): it parses and validates bearer JWTs
    // before routing, which on LAN would turn the surface into a
    // token-validity oracle and undo D1's refuse-before-validation
    // rule. Keys carry no tenant claim to smuggle, and every JWT
    // class is refused at the auth door unexamined.
    //
    // Same ambiguous-guard-key refusal as the loopback mount: a
    // duplicate Idempotency-Key field must never narrow silently
    // to its first value on a sale submit (see
    // `reject_duplicate_idempotency_key`).
    .layer(axum::middleware::from_fn(
        crate::reject_duplicate_idempotency_key,
    ))
    // Security headers outermost, so even a Host-guard refusal
    // carries them (the loopback mount's MED-4 reasoning).
    .layer(axum::middleware::from_fn(
        kasirmu_api::security_headers_middleware,
    ));

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let acceptor = identity.tls_acceptor();
    let task = tokio::spawn(async move {
        // Door limits (ADR-88 D6): 64 connections, tighter than
        // loopback's 128 because the flood source is the whole
        // segment; the TLS handshake itself is deadline-bound so
        // slow-loris handshakes cannot park unbounded tasks.
        let serve = kasirmu_api::door::serve_tls_with_limits(
            listener,
            app,
            kasirmu_api::door::DoorLimits::new(64),
            acceptor,
            kasirmu_api::door::TLS_HANDSHAKE_TIMEOUT,
            async move {
                let _ = shutdown_rx.await;
            },
        );
        if let Err(e) = serve.await {
            tracing::error!(error = %e, "LAN API server exited with error");
        }
    });

    let bind_host = match bind {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => format!("[{v6}]"),
    };
    let base_url = format!("https://{bind_host}:{bound_port}/api/v1");
    tracing::info!(
        %bind,
        port = bound_port,
        fingerprint_sha256 = %identity.fingerprint_sha256(),
        "LAN API server listening (keys-only, TLS)"
    );
    let flusher = audit_sink
        .as_ref()
        .map(|sink| spawn_summary_flusher(limiter, sink.clone(), SUMMARY_FLUSH_PERIOD));
    // Discovery (D8): advertise only when the toggle is on AND
    // this listener is running — both hold exactly here. Failure
    // is non-fatal (recorded on the controller for status); the
    // listener above is already serving either way.
    let mut discovery = DiscoveryController::new(MdnsDiscoveryRegistrar);
    if mount.discovery_enabled {
        match build_advertisement(bind, bound_port, &identity.fingerprint_sha256()) {
            Ok(advertisement) => discovery.reconcile(Some(advertisement)),
            Err(e) => discovery.record_error(e),
        }
    }
    Ok(LanApiHandle {
        bind,
        port: bound_port,
        base_url,
        fingerprint: identity.fingerprint_display(),
        fingerprint_sha256: identity.fingerprint_sha256(),
        cert_pem: identity.cert_pem().to_string(),
        store_id: mount.store_id,
        shutdown: shutdown_tx,
        task,
        audit: audit_sink,
        flusher,
        discovery: std::sync::Mutex::new(discovery),
    })
}

/// How often the summary flusher polls for expired aggregation
/// windows. The window itself is 60 s (D7); polling at a quarter
/// of it bounds summary latency after a burst ends without a
/// busy timer on an idle register.
const SUMMARY_FLUSH_PERIOD: std::time::Duration = std::time::Duration::from_secs(15);

/// Spawn the aggregated-summary flusher (ADR-88 D7 residual):
/// expired auth-failure windows are emitted to the audit sink on
/// a timer, so the summary count lands even when the offending
/// peer never sends another request. Aborted by the handle's
/// stop paths; a final poll runs first so a stop does not strand
/// an already-expired summary.
pub(crate) fn spawn_summary_flusher(
    limiter: Arc<kasirmu_api::lan_rate_limit::LanRateLimiter>,
    sink: Arc<dyn kasirmu_api::api_audit::AuditSink>,
    period: std::time::Duration,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(period);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            for event in limiter.poll_summaries(std::time::Instant::now()) {
                sink.record_security(&event);
            }
        }
    })
}

/// Cap a security-event detail at 256 chars (ADR-88 D7). Error
/// strings may carry paths — acceptable in the merchant-local
/// `audit_log`, unbounded length is not. Char-counted so a
/// multi-byte string truncates on a boundary, never mid-char.
fn truncate_security_detail(detail: &str) -> String {
    detail.chars().take(256).collect()
}

/// Record one LAN start attempt in the audit trail (ADR-88 D7):
/// `lan_enabled` with the bound `bind:port` on success,
/// `lan_start_failed` with the capped refusal reason on failure.
/// Called once per attempt from the [`start_lan`] /
/// `start_lan_on_listener` wrappers, so every `Err` path — empty
/// secret, config, identity, bind, serve — is covered exactly
/// once and none can fail silent. No sink, no event: an embedder
/// that supplied no audit sink has no trail to write to.
fn record_lan_start(
    audit: &Option<Arc<dyn kasirmu_api::api_audit::AuditSink>>,
    result: &Result<LanApiHandle, String>,
) {
    let Some(sink) = audit else { return };
    let now = chrono::Utc::now().timestamp();
    let (kind, detail) = match result {
        Ok(handle) => {
            let bind = match handle.bind {
                IpAddr::V4(v4) => v4.to_string(),
                IpAddr::V6(v6) => format!("[{v6}]"),
            };
            ("lan_enabled", format!("{bind}:{}", handle.port))
        }
        Err(error) => ("lan_start_failed", truncate_security_detail(error)),
    };
    sink.record_security(&kasirmu_api::api_audit::LanSecurityEvent {
        kind: kind.to_string(),
        peer_ip: None,
        surface: "lan".to_string(),
        count: 1,
        first_at: now,
        last_at: now,
        detail: Some(detail),
    });
}

/// Record `cert_generated` when a start minted the identity
/// (first enable): pairing material appearing is a security
/// event (D7), with the fingerprint as detail — public material,
/// capped like every detail.
fn record_cert_generated(
    audit: &Option<Arc<dyn kasirmu_api::api_audit::AuditSink>>,
    identity: &tls_identity::LanTlsIdentity,
    created: bool,
) {
    if !created {
        return;
    }
    if let Some(sink) = audit {
        let now = chrono::Utc::now().timestamp();
        sink.record_security(&kasirmu_api::api_audit::LanSecurityEvent {
            kind: "cert_generated".to_string(),
            peer_ip: None,
            surface: "lan".to_string(),
            count: 1,
            first_at: now,
            last_at: now,
            detail: Some(truncate_security_detail(&identity.fingerprint_sha256())),
        });
    }
}

/// Start the LAN listener for `config` (ADR-88 D1/D2/D5).
///
/// Fail-closed at every step, in order: empty secret refused,
/// config re-validated (a hand-built public bind cannot slip
/// through), TLS identity loaded or minted for exactly
/// `config.bind` (SAN mismatch / expiry refuse with the remedy),
/// key store opened, and the socket bound to exactly
/// `(config.bind, config.port)` before spawning — a DHCP-moved
/// address or a taken port returns `Err` naming the reason, with
/// no fallback to another interface, a wider bind, or plain HTTP.
///
/// The caller validates the save against the real loopback port
/// ([`validate_lan_save`]) and reads settings
/// ([`read_lan_settings`]); this entry re-checks everything it can
/// see. Loopback is untouched whether this succeeds or fails.
/// Discovery intent is read from the persisted toggle (D8): boot,
/// store-switch and rotation restarts advertise iff it is on.
#[allow(clippy::too_many_arguments)]
pub async fn start_lan(
    db: Arc<Mutex<Connection>>,
    db_path: PathBuf,
    image_dir: PathBuf,
    secret: String,
    audit: Option<Arc<dyn kasirmu_api::api_audit::AuditSink>>,
    keys: ApiKeyMount,
    config: LanConfig,
    tier: Arc<dyn kasirmu_api::lan_tier::LanTierProvider>,
) -> Result<LanApiHandle, String> {
    start_lan_with_discovery(
        db, db_path, image_dir, secret, audit, keys, config, tier, None,
    )
    .await
}

/// [`start_lan`] with the discovery intent stated explicitly
/// (ADR-88 D8): `Some` overrides the persisted toggle, `None`
/// reads it. A config save starts the listener before it
/// persists (so a failed start persists nothing), and the
/// advertiser must honour the save's toggle value, not the
/// not-yet-updated persisted one — turning discovery off in the
/// same save that restarts LAN must not broadcast even briefly.
#[allow(clippy::too_many_arguments)]
pub async fn start_lan_with_discovery(
    db: Arc<Mutex<Connection>>,
    db_path: PathBuf,
    image_dir: PathBuf,
    secret: String,
    audit: Option<Arc<dyn kasirmu_api::api_audit::AuditSink>>,
    keys: ApiKeyMount,
    config: LanConfig,
    tier: Arc<dyn kasirmu_api::lan_tier::LanTierProvider>,
    discovery_enabled: Option<bool>,
) -> Result<LanApiHandle, String> {
    // ADR-88 D7: the sink is cloned before the mount consumes it,
    // so the attempt itself — success or refusal — is auditable.
    let audit_sink = audit.clone();
    let result = start_lan_inner(
        db,
        db_path,
        image_dir,
        secret,
        audit,
        keys,
        config,
        tier,
        discovery_enabled,
    )
    .await;
    record_lan_start(&audit_sink, &result);
    result
}

#[allow(clippy::too_many_arguments)]
async fn start_lan_inner(
    db: Arc<Mutex<Connection>>,
    db_path: PathBuf,
    image_dir: PathBuf,
    secret: String,
    audit: Option<Arc<dyn kasirmu_api::api_audit::AuditSink>>,
    keys: ApiKeyMount,
    config: LanConfig,
    tier: Arc<dyn kasirmu_api::lan_tier::LanTierProvider>,
    discovery_override: Option<bool>,
) -> Result<LanApiHandle, String> {
    refuse_empty_secret(&secret)?;
    let config = revalidate_config(config)?;
    let (identity, api_keys, created, persisted_discovery) =
        prepare_identity_and_keys(&keys, config.bind)?;
    record_cert_generated(&audit, &identity, created);
    let listener = tokio::net::TcpListener::bind(SocketAddr::new(config.bind, config.port))
        .await
        .map_err(|e| bind_failure_message("cannot start LAN mode", config.bind, config.port, &e))?;
    serve_lan(
        LanMount {
            db,
            db_path,
            image_dir,
            secret,
            audit,
            tier,
            store_id: keys.store_id.clone(),
            config,
            discovery_enabled: discovery_override.unwrap_or(persisted_discovery),
        },
        identity,
        api_keys,
        listener,
    )
}

/// Test seam: serve the LAN mount on a pre-bound listener (tests
/// bind `127.0.0.1:0`) while the identity, SANs and Host allowlist
/// still name the private `config.bind`, which a test machine does
/// not own. Everything else — identity load, key store, router,
/// TLS door — is the production path. `cfg(test)` only: production
/// [`start_lan`] binds exactly the validated private address and
/// cannot reach a loopback bind (validation refuses it).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn start_lan_on_listener(
    db: Arc<Mutex<Connection>>,
    db_path: PathBuf,
    image_dir: PathBuf,
    secret: String,
    audit: Option<Arc<dyn kasirmu_api::api_audit::AuditSink>>,
    keys: ApiKeyMount,
    config: LanConfig,
    tier: Arc<dyn kasirmu_api::lan_tier::LanTierProvider>,
    listener: tokio::net::TcpListener,
) -> Result<LanApiHandle, String> {
    // Same lifecycle audit as production [`start_lan`] (ADR-88
    // D7): the seam exists to exercise the production path, and
    // the trail is part of that path.
    let audit_sink = audit.clone();
    let result = start_lan_on_listener_inner(
        db, db_path, image_dir, secret, audit, keys, config, tier, listener,
    )
    .await;
    record_lan_start(&audit_sink, &result);
    result
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
async fn start_lan_on_listener_inner(
    db: Arc<Mutex<Connection>>,
    db_path: PathBuf,
    image_dir: PathBuf,
    secret: String,
    audit: Option<Arc<dyn kasirmu_api::api_audit::AuditSink>>,
    keys: ApiKeyMount,
    config: LanConfig,
    tier: Arc<dyn kasirmu_api::lan_tier::LanTierProvider>,
    listener: tokio::net::TcpListener,
) -> Result<LanApiHandle, String> {
    refuse_empty_secret(&secret)?;
    let config = revalidate_config(config)?;
    let (identity, api_keys, created, _persisted_discovery) =
        prepare_identity_and_keys(&keys, config.bind)?;
    record_cert_generated(&audit, &identity, created);
    serve_lan(
        LanMount {
            db,
            db_path,
            image_dir,
            secret,
            audit,
            tier,
            store_id: keys.store_id.clone(),
            config,
            // Test seam: never broadcast on a real network, even
            // if the fixture's persisted toggle is on.
            discovery_enabled: false,
        },
        identity,
        api_keys,
        listener,
    )
}

/// The desktop lifecycle's pair of listeners: loopback and LAN,
/// each independently optional (either may be disabled), with the
/// restart seams a settings save / store switch drives.
///
/// Restart futures are passed unpolled — build them as
/// `async move { start_...().await }` blocks; creating the future
/// starts nothing, so the old listener is stopped before the new
/// bind is attempted and a same-port restart cannot race itself.
#[derive(Default)]
pub struct LocalApiServers {
    /// Loopback listener, when enabled and running.
    pub loopback: Option<LocalApiHandle>,
    /// LAN listener, when enabled and running.
    pub lan: Option<LanApiHandle>,
}

impl LocalApiServers {
    /// Stop both listeners, LAN first (the network surface closes
    /// before the loopback one), awaiting socket release.
    pub async fn stop_all_async(&mut self) {
        if let Some(lan) = self.lan.take() {
            lan.stop_async().await;
        }
        if let Some(loopback) = self.loopback.take() {
            loopback.stop_async().await;
        }
    }

    /// Restart the LAN listener only (bind/port change, ADR-88
    /// D2); loopback and the terminal channel are untouched.
    ///
    /// Stops the old listener, then awaits `new_start`. On failure,
    /// when a `rollback` future is supplied (typically re-starting
    /// the previous config), it is awaited and its handle kept;
    /// either way the *original* error is surfaced, annotated with
    /// the rollback outcome, so the operator hears why the new
    /// config refused rather than a rollback success masking it.
    /// With no rollback, a failed restart leaves LAN down.
    pub async fn restart_lan<Fut, RFut>(
        &mut self,
        new_start: Fut,
        rollback: Option<RFut>,
    ) -> Result<(), String>
    where
        Fut: Future<Output = Result<LanApiHandle, String>>,
        RFut: Future<Output = Result<LanApiHandle, String>>,
    {
        if let Some(old) = self.lan.take() {
            old.stop_async().await;
        }
        match new_start.await {
            Ok(handle) => {
                self.lan = Some(handle);
                Ok(())
            }
            Err(original) => match rollback {
                Some(rollback) => match rollback.await {
                    Ok(handle) => {
                        self.lan = Some(handle);
                        Err(format!(
                            "{original} (the previous LAN listener was restored)"
                        ))
                    }
                    Err(rollback_error) => Err(format!(
                        "{original} (rollback also failed: {rollback_error}; LAN mode is down)"
                    )),
                },
                None => Err(original),
            },
        }
    }

    /// Restart both listeners (store switch): stop LAN then
    /// loopback, start loopback then LAN.
    ///
    /// Each future resolves to `Ok(Some(handle))` for an enabled
    /// surface or `Ok(None)` for a disabled one. A loopback
    /// failure returns before LAN is attempted (the switch itself
    /// failed; serving the new store on LAN alone would be a
    /// half-switched register). A LAN failure keeps the new
    /// loopback running and surfaces the LAN error — loopback is
    /// the operator's own surface and must not be taken down by a
    /// LAN bind problem.
    pub async fn restart_all<FutL, FutLan>(
        &mut self,
        loopback: FutL,
        lan: FutLan,
    ) -> Result<(), String>
    where
        FutL: Future<Output = Result<Option<LocalApiHandle>, String>>,
        FutLan: Future<Output = Result<Option<LanApiHandle>, String>>,
    {
        self.stop_all_async().await;
        self.loopback = loopback.await?;
        self.lan = lan.await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "lan_tests.rs"]
mod tests;
