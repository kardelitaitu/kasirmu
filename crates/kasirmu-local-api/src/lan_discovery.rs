//! Opt-in mDNS discovery for the LAN listener (ADR-88 D8,
//! Slice 7).
//!
//! A separate toggle (`local_api.lan_discovery_enabled`, default
//! off, independent of `local_api.lan_enabled`) advertises
//! `_kasirmu-api._tcp` while — and only while — the LAN listener
//! is running, so an integration host can find the register again
//! after a DHCP move. Enabling LAN never starts broadcasting;
//! enabling discovery never starts the listener.
//!
//! The advertisement is near-empty by design, in deliberate
//! contrast to the legacy terminal advertiser
//! (`kasirmu-core`'s `_oz-pos._tcp`, which broadcasts terminal id
//! and role and is neither reused nor extended here): a neutral
//! instance name, the neutral host `kasirmu.local.`, the bind
//! address only, and exactly two TXT entries — protocol version
//! `v=1` and `fp=<first 16 hex chars of the TLS fingerprint>`.
//! No store name, tenant, terminal id, role, hostname, or key
//! material is broadcast. Discovery is a finding convenience, not
//! an authentication input: any device on the segment can
//! advertise the same service type, so clients must still verify
//! TLS against the pinned fingerprint or exported PEM.
//!
//! The advertiser is owned by the LAN handle
//! ([`crate::lan::LanApiHandle`]), so every lifecycle transition
//! that stops or restarts the listener — disable, store switch,
//! secret rotation, certificate rotation (new fingerprint),
//! shutdown — stops or re-advertises with it. Failure is
//! non-fatal: the listener keeps serving, the error is logged and
//! surfaced in LAN status, and the next reconcile retries.
//!
//! [`DiscoveryRegistrar`] is the seam: production registers via
//! `mdns-sd`; tests drive a fake and never broadcast on a real
//! network.

use std::net::IpAddr;

/// Settings key: `"1"` enables discovery (default off). Read via
/// [`crate::lan::read_lan_settings`]; persisted atomically with
/// the other LAN settings by
/// [`crate::lan_doors::persist_lan_settings`].
pub const SETTINGS_LAN_DISCOVERY_ENABLED: &str = "local_api.lan_discovery_enabled";
/// The advertised DNS-SD service type (ADR-88 D8). Distinct from
/// the legacy terminal channel's `_oz-pos._tcp` (D9: the surfaces
/// share a network and nothing else).
pub const DISCOVERY_SERVICE_TYPE: &str = "_kasirmu-api._tcp.local.";
/// Neutral instance name: identifies the service, never the shop,
/// store, terminal, or machine.
pub const DISCOVERY_INSTANCE_NAME: &str = "kasirmu-api";
/// Neutral host name, also a SAN on the LAN certificate (D3).
pub const DISCOVERY_HOST_NAME: &str = "kasirmu.local.";
/// TXT `v` value: discovery protocol version.
pub const DISCOVERY_PROTOCOL_VERSION: &str = "1";
/// Hex chars of the SHA-256 fingerprint broadcast as TXT `fp`:
/// enough for a client that already pinned the full fingerprint
/// to recognise its register, not enough to learn anything new.
pub const FINGERPRINT_PREFIX_HEX_CHARS: usize = 16;

/// One advertisement, fully determined by the running listener:
/// bind address, bound port, and identity fingerprint. Nothing
/// else about the install is representable here, so nothing else
/// can leak into the broadcast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryAdvertisement {
    /// DNS-SD service type ([`DISCOVERY_SERVICE_TYPE`]).
    pub service_type: &'static str,
    /// Instance name ([`DISCOVERY_INSTANCE_NAME`]).
    pub instance_name: &'static str,
    /// Host name ([`DISCOVERY_HOST_NAME`]).
    pub host_name: &'static str,
    /// The one address advertised: the listener's bind address.
    /// Other interfaces' addresses are never broadcast.
    pub bind: IpAddr,
    /// The LAN listener's bound port.
    pub port: u16,
    /// TXT entries, exactly `[("v", "1"), ("fp", <prefix>)]`.
    pub txt: Vec<(String, String)>,
}

/// Build the advertisement for a running listener, refusing a
/// fingerprint that is not the lowercase-hex SHA-256 the identity
/// layer mints (a malformed prefix would broadcast garbage a
/// pinned client can never match) and port 0 (no listener).
pub fn build_advertisement(
    bind: IpAddr,
    port: u16,
    fingerprint_sha256: &str,
) -> Result<DiscoveryAdvertisement, String> {
    if port == 0 {
        return Err("refusing to advertise LAN discovery on port 0: no listener is bound".into());
    }
    let is_fingerprint = fingerprint_sha256.len() == 64
        && fingerprint_sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !is_fingerprint {
        return Err(
            "refusing to advertise LAN discovery: the TLS fingerprint is not a lowercase-hex \
             SHA-256, so no trustworthy prefix exists"
                .into(),
        );
    }
    Ok(DiscoveryAdvertisement {
        service_type: DISCOVERY_SERVICE_TYPE,
        instance_name: DISCOVERY_INSTANCE_NAME,
        host_name: DISCOVERY_HOST_NAME,
        bind,
        port,
        txt: vec![
            ("v".to_string(), DISCOVERY_PROTOCOL_VERSION.to_string()),
            (
                "fp".to_string(),
                fingerprint_sha256[..FINGERPRINT_PREFIX_HEX_CHARS].to_string(),
            ),
        ],
    })
}

/// A live registration; stopping unregisters (goodbye) and
/// releases the advertiser. Dropping without stopping does the
/// same best-effort, so a dropped LAN handle never leaves a
/// broadcast running.
pub trait DiscoveryRegistration: Send {
    /// Unregister and release. Idempotent at the controller level.
    fn stop(self: Box<Self>);
}

/// The registration seam. Production is [`MdnsDiscoveryRegistrar`];
/// tests substitute a fake that records advertisements.
pub trait DiscoveryRegistrar: Send {
    /// Start advertising exactly `advertisement`.
    fn register(
        &mut self,
        advertisement: &DiscoveryAdvertisement,
    ) -> Result<Box<dyn DiscoveryRegistration>, String>;
}

/// Production registrar over `mdns-sd` (the workspace dependency
/// the legacy advertiser already uses; this advertiser is new).
#[derive(Debug, Default)]
pub struct MdnsDiscoveryRegistrar;

impl DiscoveryRegistrar for MdnsDiscoveryRegistrar {
    fn register(
        &mut self,
        advertisement: &DiscoveryAdvertisement,
    ) -> Result<Box<dyn DiscoveryRegistration>, String> {
        let info = build_service_info(advertisement)?;
        let fullname = info.get_fullname().to_string();
        let daemon = mdns_sd::ServiceDaemon::new()
            .map_err(|e| format!("starting the mDNS advertiser: {e}"))?;
        daemon
            .register(info)
            .map_err(|e| format!("registering the mDNS advertisement: {e}"))?;
        tracing::info!(
            bind = %advertisement.bind,
            port = advertisement.port,
            "LAN discovery advertising _kasirmu-api._tcp (v + fingerprint prefix only)"
        );
        Ok(Box::new(MdnsRegistration {
            daemon: Some(daemon),
            fullname,
        }))
    }
}

/// Build the `mdns-sd` service record. Address handling is the
/// privacy point: the explicit bind address is the only address
/// in the record, `enable_addr_auto` is never called (it defaults
/// off in mdns-sd 0.23, so the library cannot add other
/// interfaces' addresses as they come and go), and the service is
/// restricted to the bind address's interface so announcements do
/// not leave on other segments either.
fn build_service_info(
    advertisement: &DiscoveryAdvertisement,
) -> Result<mdns_sd::ServiceInfo, String> {
    let properties: Vec<(&str, &str)> = advertisement
        .txt
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    let mut info = mdns_sd::ServiceInfo::new(
        advertisement.service_type,
        advertisement.instance_name,
        advertisement.host_name,
        advertisement.bind.to_string(),
        advertisement.port,
        properties.as_slice(),
    )
    .map_err(|e| format!("building the mDNS advertisement: {e}"))?;
    info.set_interfaces(vec![mdns_sd::IfKind::Addr(advertisement.bind)]);
    Ok(info)
}

/// A live `mdns-sd` registration and its daemon. One daemon per
/// registration keeps stop/shutdown ownership trivial: unregister
/// (goodbye), then shut the daemon down.
struct MdnsRegistration {
    daemon: Option<mdns_sd::ServiceDaemon>,
    fullname: String,
}

impl MdnsRegistration {
    fn shutdown(&mut self) {
        if let Some(daemon) = self.daemon.take() {
            if let Err(e) = daemon.unregister(&self.fullname) {
                tracing::warn!(error = %e, "mDNS unregister failed; shutting the advertiser down anyway");
            }
            if let Err(e) = daemon.shutdown() {
                tracing::warn!(error = %e, "mDNS advertiser shutdown failed");
            }
        }
    }
}

impl DiscoveryRegistration for MdnsRegistration {
    fn stop(mut self: Box<Self>) {
        self.shutdown();
        tracing::info!("LAN discovery advertisement stopped");
    }
}

impl Drop for MdnsRegistration {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Owns the advertiser state for one LAN handle: the active
/// registration (if any) and the last failure (if any).
/// [`Self::reconcile`] is the only transition and is non-fatal —
/// a registration failure is logged, recorded for status, and
/// retried on the next reconcile; it never takes the listener
/// down with it.
pub struct DiscoveryController<R: DiscoveryRegistrar> {
    registrar: R,
    active: Option<(DiscoveryAdvertisement, Box<dyn DiscoveryRegistration>)>,
    error: Option<String>,
}

impl<R: DiscoveryRegistrar> DiscoveryController<R> {
    /// A stopped controller with no recorded error: the default
    /// state of every fresh handle (discovery default-off).
    pub fn new(registrar: R) -> Self {
        Self {
            registrar,
            active: None,
            error: None,
        }
    }

    /// Whether an advertisement is currently registered.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.active.is_some()
    }

    /// The last registration failure, for LAN status; `None`
    /// while running or while discovery is simply off.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The advertisement currently registered, if any.
    #[must_use]
    pub fn active_advertisement(&self) -> Option<&DiscoveryAdvertisement> {
        self.active.as_ref().map(|(advertisement, _)| advertisement)
    }

    /// Drive the advertiser to `desired`: `None` stops it (toggle
    /// off, listener stopping), `Some` registers exactly that
    /// advertisement. Reconciling to the advertisement already
    /// active is a no-op (no goodbye/re-announce churn on a
    /// same-config re-save); a changed bind/port/fingerprint
    /// stops the old registration before registering the new one,
    /// so two advertisements for this register never coexist.
    pub fn reconcile(&mut self, desired: Option<DiscoveryAdvertisement>) {
        let Some(desired) = desired else {
            self.stop_active();
            self.error = None;
            return;
        };
        if self.active_advertisement() == Some(&desired) {
            self.error = None;
            return;
        }
        self.stop_active();
        match self.registrar.register(&desired) {
            Ok(registration) => {
                self.active = Some((desired, registration));
                self.error = None;
            }
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "LAN discovery failed to start; the LAN listener keeps serving"
                );
                self.error = Some(e);
            }
        }
    }

    /// Record a failure to even build the advertisement (the
    /// handle's fingerprint invariant broke): stop advertising —
    /// a stale prefix is worse than none — and surface the error.
    pub fn record_error(&mut self, error: String) {
        self.stop_active();
        tracing::warn!(
            error = %error,
            "LAN discovery advertisement refused; the LAN listener keeps serving"
        );
        self.error = Some(error);
    }

    /// Stop advertising (listener stop/shutdown). The recorded
    /// error clears with the handle that owned it.
    pub fn stop(&mut self) {
        self.stop_active();
        self.error = None;
    }

    fn stop_active(&mut self) {
        if let Some((_, registration)) = self.active.take() {
            registration.stop();
        }
    }
}

impl<R: DiscoveryRegistrar> Drop for DiscoveryController<R> {
    fn drop(&mut self) {
        self.stop_active();
    }
}

#[cfg(test)]
#[path = "lan_discovery_tests.rs"]
mod tests;
