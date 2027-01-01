//! LAN TLS identity for the local API (ADR-88 D3, Slice 3 lane B).
//!
//! The LAN listener speaks TLS only, with a certificate chain
//! generated on first enable: a self-signed anchor (the pairing
//! material integrators export and trust) signing one leaf whose
//! SANs are exactly the entered bind IP and `kasirmu.local`,
//! five-year validity, no store, tenant or terminal identity
//! anywhere in either certificate. The chain shape is load-bearing,
//! not ceremony: the exported PEM is used as a trust anchor
//! (`curl --cacert`, Python `cafile=`, Node `ca:`), and a lone
//! self-signed leaf is refused in that role by OpenSSL-based
//! clients, while a lone CA-shaped certificate is refused as an
//! end-entity by webpki-based ones — anchor plus leaf is the one
//! shape both families verify (pinned by the EXTENDING §7.8
//! recipe E2E in `lan_tests`). Pairing is by SHA-256 fingerprint
//! of the anchor DER (displayed grouped for visual comparison)
//! plus the exportable anchor PEM — public material an integrator
//! verifies with, never a verification bypass. The anchor key is
//! used once to sign the leaf and never persisted; rotation mints
//! a fresh anchor and leaf together.
//!
//! Storage is two global-DB settings rows: the chain PEM (leaf
//! block, then anchor block) in [`SETTINGS_LAN_TLS_CERT`] and the
//! leaf private-key PEM sealed under the LAN TLS key at-rest
//! family in [`SETTINGS_LAN_TLS_KEY`]. The pair is written in one
//! transaction, and sealing happens before any write, so a failure
//! persists neither row. A legacy single-block row (the pre-chain
//! self-signed leaf) still loads and serves, but its exported PEM
//! is not anchor-shaped, so documented pairing recipes cannot
//! verify against it — rotation is the remedy.
//!
//! Loading fails closed. Both rows present but undecryptable,
//! unparseable, mismatched as a keypair, expired, not yet valid, or
//! not covering the current bind IP is a refusal with the rows left
//! untouched — an identity integrators may have pinned is never
//! silently regenerated over. Exactly one row present is likewise
//! corrupt, not half an identity to complete. The remedy the refusals
//! name is [`rotate_identity`]: a fresh keypair and certificate,
//! atomically replacing both rows, presenting a new fingerprint.
//!
//! The private key never appears in a public field, `Debug` output,
//! log line or error: [`LanTlsIdentity`] holds it only inside the
//! built [`rustls::ServerConfig`], and its manual `Debug` prints the
//! fingerprint and validity window alone.

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;

use base64::Engine as _;
use chrono::{DateTime, Datelike as _, Duration, Months, TimeZone as _, Utc};
use foundation::time_verdict::{Boundary, WindowVerdict, deadline_verdict, window_verdict};
use rusqlite::Connection;
use sha2::Digest as _;

/// Settings key (global DB): certificate PEM — public pairing material.
pub const SETTINGS_LAN_TLS_CERT: &str = "local_api.lan_tls_cert";
/// Settings key (global DB): private-key PEM sealed under the LAN TLS
/// key at-rest family. Deny-listed and non-exportable (lane A).
pub const SETTINGS_LAN_TLS_KEY: &str = "local_api.lan_tls_key";
/// The one DNS SAN every LAN certificate carries, beside the bind IP.
pub const LAN_TLS_DNS_NAME: &str = "kasirmu.local";

/// Certificate lifetime from generation (ADR-88 D3).
const VALIDITY_MONTHS: u32 = 60;
/// `not_before` is backdated this far so a peer whose clock runs a
/// little behind the register still validates a fresh certificate.
const BACKDATE_DAYS: i64 = 1;

/// Where an identity sits against the ADR-88 D3 expiry warnings
/// (90 and 30 days) and the fail-closed expired refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpiryState {
    /// More than 90 days of validity remain.
    Valid,
    /// 31–90 days remain: first expiry warning.
    ExpiresWithin90Days,
    /// 30 days or fewer remain: second expiry warning.
    ExpiresWithin30Days,
    /// `not_after` has passed; loading refuses rather than serving it.
    Expired,
}

/// Why a LAN TLS identity could not be loaded, created or rotated.
///
/// No variant carries key material, sealed or otherwise; `Corrupt`
/// details are fixed descriptions of which check refused.
#[derive(Debug)]
pub enum TlsIdentityError {
    /// The bind address is not a private (RFC 1918) or unique-local
    /// address, so no identity may be minted or served for it.
    InvalidBindIp {
        /// The refused address.
        ip: IpAddr,
        /// Which class it fell into (loopback, public, …).
        reason: &'static str,
    },
    /// Stored rows exist but do not form a usable identity. The rows
    /// are left untouched; rotation is the remedy.
    Corrupt {
        /// Which check refused, without any stored value.
        detail: String,
    },
    /// The stored certificate does not cover the current bind IP
    /// (the register's address moved). Rotate to re-pair.
    SanMismatch {
        /// The bind address the certificate does not cover.
        bind_ip: IpAddr,
    },
    /// The stored certificate has expired; LAN mode must not serve it.
    Expired {
        /// When the certificate expired.
        not_after: DateTime<Utc>,
    },
    /// The stored certificate is not valid yet (clock moved backwards
    /// or rows transplanted from a future-dated install).
    NotYetValid {
        /// When the certificate becomes valid.
        not_before: DateTime<Utc>,
    },
    /// Sealing the fresh private key failed; nothing was stored.
    SealFailed,
    /// Keypair or certificate generation failed.
    GenerationFailed(String),
    /// Reading or writing the settings rows failed.
    StorageFailed(String),
}

impl fmt::Display for TlsIdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBindIp { ip, reason } => write!(
                f,
                "LAN bind address {ip} refused: {reason}; \
                 choose a private LAN address (RFC 1918 or IPv6 unique-local)"
            ),
            Self::Corrupt { detail } => write!(
                f,
                "stored LAN TLS identity is corrupt ({detail}); \
                 rotate the LAN TLS identity in Settings to re-pair"
            ),
            Self::SanMismatch { bind_ip } => write!(
                f,
                "LAN TLS certificate does not cover bind address {bind_ip}; \
                 rotate the LAN TLS identity in Settings to re-pair"
            ),
            Self::Expired { not_after } => write!(
                f,
                "LAN TLS certificate expired at {not_after}; \
                 rotate the LAN TLS identity in Settings to re-pair"
            ),
            Self::NotYetValid { not_before } => write!(
                f,
                "LAN TLS certificate is not valid before {not_before}; \
                 check the register clock or rotate the LAN TLS identity in Settings"
            ),
            Self::SealFailed => {
                write!(
                    f,
                    "sealing the LAN TLS private key failed; nothing was stored"
                )
            }
            Self::GenerationFailed(detail) => {
                write!(f, "generating the LAN TLS identity failed: {detail}")
            }
            Self::StorageFailed(detail) => {
                write!(f, "storing the LAN TLS identity failed: {detail}")
            }
        }
    }
}

impl std::error::Error for TlsIdentityError {}

/// A loaded or freshly minted LAN TLS identity.
///
/// The private key exists only inside the built server config; there
/// is deliberately no accessor for it. What callers get is the
/// pairing material (fingerprint, certificate PEM), the validity
/// window, and the config/acceptor the listener serves with.
pub struct LanTlsIdentity {
    /// The anchor PEM — the exportable pairing material. The leaf
    /// travels only inside the served chain.
    cert_pem: String,
    fingerprint: String,
    /// The leaf's SANs, parsed at build time for the bind check.
    sans: Vec<SubjectAltName>,
    not_before: DateTime<Utc>,
    not_after: DateTime<Utc>,
    config: Arc<rustls::ServerConfig>,
}

impl fmt::Debug for LanTlsIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Fingerprint and validity only — never key material, sealed
        // or otherwise, and not even the (public) certificate body.
        f.debug_struct("LanTlsIdentity")
            .field("fingerprint_sha256", &self.fingerprint)
            .field("not_before", &self.not_before)
            .field("not_after", &self.not_after)
            .finish_non_exhaustive()
    }
}

impl LanTlsIdentity {
    /// SHA-256 of the anchor certificate DER, lowercase hex — the
    /// value an integrator pins.
    pub fn fingerprint_sha256(&self) -> String {
        self.fingerprint.clone()
    }

    /// The fingerprint grouped as uppercase colon-separated byte
    /// pairs, for visual comparison in Settings.
    pub fn fingerprint_display(&self) -> String {
        self.fingerprint
            .as_bytes()
            .chunks(2)
            .map(|pair| std::str::from_utf8(pair).unwrap_or("").to_uppercase())
            .collect::<Vec<_>>()
            .join(":")
    }

    /// The anchor certificate PEM, for export to integrators
    /// (`curl --cacert`, Python `verify=`, Node `ca:`). Public
    /// material; contains no key. This is the trust anchor, not
    /// the leaf the listener presents first in its chain.
    pub fn cert_pem(&self) -> &str {
        &self.cert_pem
    }

    /// Start of the certificate validity window.
    pub fn not_before(&self) -> DateTime<Utc> {
        self.not_before
    }

    /// End of the certificate validity window.
    pub fn not_after(&self) -> DateTime<Utc> {
        self.not_after
    }

    /// Expiry-warning state at `now` (ADR-88 D3: warn at 90 and 30
    /// days; expired is a load-time refusal, reported here too so a
    /// long-running listener can surface it).
    pub fn expiry_state_at(&self, now: DateTime<Utc>) -> ExpiryState {
        if deadline_verdict(now, self.not_after, Boundary::Exclusive).is_expired() {
            ExpiryState::Expired
        } else if self.not_after - now <= Duration::days(30) {
            ExpiryState::ExpiresWithin30Days
        } else if self.not_after - now <= Duration::days(90) {
            ExpiryState::ExpiresWithin90Days
        } else {
            ExpiryState::Valid
        }
    }

    /// The rustls server config the LAN listener serves with: ring
    /// provider selected explicitly, TLS 1.2 floor, ALPN `h2` then
    /// `http/1.1`, no client authentication (the scoped API key is
    /// the credential, ADR-88 D1).
    pub fn server_config(&self) -> Arc<rustls::ServerConfig> {
        Arc::clone(&self.config)
    }

    /// A tokio-rustls acceptor over [`Self::server_config`].
    pub fn tls_acceptor(&self) -> tokio_rustls::TlsAcceptor {
        tokio_rustls::TlsAcceptor::from(self.server_config())
    }
}

/// Load the stored identity for `bind_ip`, generating and persisting
/// one on first use.
///
/// `conn` is the global DB connection, where the `local_api.*`
/// settings live. Refusals (corrupt rows, SAN mismatch, expired or
/// not-yet-valid certificate, non-private bind) leave any stored
/// rows untouched.
pub fn load_or_create_identity(
    conn: &Connection,
    bind_ip: IpAddr,
) -> Result<LanTlsIdentity, TlsIdentityError> {
    validate_bind_ip(bind_ip)?;
    let cert_row = read_row(conn, SETTINGS_LAN_TLS_CERT)?;
    let key_row = read_row(conn, SETTINGS_LAN_TLS_KEY)?;
    match (cert_row, key_row) {
        (None, None) => {
            let (not_before, not_after) = fresh_validity_window(Utc::now());
            generate_and_persist(conn, bind_ip, not_before, not_after)
        }
        (Some(cert_pem), Some(sealed_key)) => {
            let key_pem = kasirmu_core::crypto::decrypt_lan_tls_key(&sealed_key).map_err(|_| {
                TlsIdentityError::Corrupt {
                    detail: "sealed private key does not open".to_string(),
                }
            })?;
            let identity = build_identity(cert_pem, &key_pem)?;
            check_sans(&identity, bind_ip)?;
            check_validity(&identity, Utc::now())?;
            Ok(identity)
        }
        _ => Err(TlsIdentityError::Corrupt {
            detail: "exactly one of the certificate and sealed-key rows is present".to_string(),
        }),
    }
}

/// Whether any identity rows are stored (either row present).
/// The lifecycle uses this to tell a first-enable generation
/// (`cert_generated` security event) from a load, without
/// decrypting anything.
pub fn identity_present(conn: &Connection) -> Result<bool, TlsIdentityError> {
    Ok(read_row(conn, SETTINGS_LAN_TLS_CERT)?.is_some()
        || read_row(conn, SETTINGS_LAN_TLS_KEY)?.is_some())
}

/// Read the stored identity WITHOUT generating one and without
/// the load path's SAN/validity refusals: the Settings status
/// projection must show the fingerprint and expiry state of an
/// expired or bind-moved certificate (that is what makes the
/// rotate remedy legible), and a status read must never mint an
/// identity as a side effect. `Ok(None)` = no rows stored.
/// Corrupt rows (one row only, undecryptable, mismatched pair)
/// still refuse — there is no honest fingerprint to show.
pub fn peek_identity(conn: &Connection) -> Result<Option<LanTlsIdentity>, TlsIdentityError> {
    let cert_row = read_row(conn, SETTINGS_LAN_TLS_CERT)?;
    let key_row = read_row(conn, SETTINGS_LAN_TLS_KEY)?;
    match (cert_row, key_row) {
        (None, None) => Ok(None),
        (Some(cert_pem), Some(sealed_key)) => {
            let key_pem = kasirmu_core::crypto::decrypt_lan_tls_key(&sealed_key).map_err(|_| {
                TlsIdentityError::Corrupt {
                    detail: "sealed private key does not open".to_string(),
                }
            })?;
            Ok(Some(build_identity(cert_pem, &key_pem)?))
        }
        _ => Err(TlsIdentityError::Corrupt {
            detail: "exactly one of the certificate and sealed-key rows is present".to_string(),
        }),
    }
}

/// Replace the identity with a fresh keypair and certificate for
/// `bind_ip`, atomically replacing both stored rows.
///
/// This is the audited operator remedy for a moved bind address, an
/// expired or corrupt identity, and suspected key compromise.
/// Integrators pinned to the old fingerprint must re-pair; the new
/// fingerprint is on the returned identity. Works from any stored
/// state, including corrupt rows.
pub fn rotate_identity(
    conn: &Connection,
    bind_ip: IpAddr,
) -> Result<LanTlsIdentity, TlsIdentityError> {
    validate_bind_ip(bind_ip)?;
    let (not_before, not_after) = fresh_validity_window(Utc::now());
    let identity = generate_and_persist(conn, bind_ip, not_before, not_after)?;
    tracing::info!(
        fingerprint_sha256 = %identity.fingerprint,
        "local API: LAN TLS identity rotated; integrators must re-pair"
    );
    Ok(identity)
}

/// Only a private LAN address may carry a LAN identity: RFC 1918
/// IPv4 or IPv6 unique-local. Loopback, unspecified, multicast,
/// link-local (zone-id ambiguity), CGNAT, documentation and public
/// addresses are refused by class. The listener slice re-validates
/// at save/start (ADR-88 D2); the identity refuses to mint or serve
/// for a public address regardless.
fn validate_bind_ip(ip: IpAddr) -> Result<(), TlsIdentityError> {
    let reason = match ip {
        IpAddr::V4(v4) if v4.is_private() => return Ok(()),
        IpAddr::V6(v6) if v6.is_unique_local() => return Ok(()),
        IpAddr::V4(v4) if v4.is_loopback() => "loopback is the loopback listener, not LAN",
        IpAddr::V6(v6) if v6.is_loopback() => "loopback is the loopback listener, not LAN",
        IpAddr::V4(v4) if v4.is_unspecified() => "unspecified would bind every interface",
        IpAddr::V6(v6) if v6.is_unspecified() => "unspecified would bind every interface",
        IpAddr::V4(v4) if v4.is_multicast() => "multicast is not a bind address",
        IpAddr::V6(v6) if v6.is_multicast() => "multicast is not a bind address",
        IpAddr::V4(v4) if v4.is_link_local() => "link-local addresses are ambiguous",
        IpAddr::V6(v6) if v6.is_unicast_link_local() => "link-local addresses are ambiguous",
        _ => "not a private (RFC 1918) or unique-local address",
    };
    Err(TlsIdentityError::InvalidBindIp { ip, reason })
}

fn read_row(conn: &Connection, key: &str) -> Result<Option<String>, TlsIdentityError> {
    kasirmu_core::Settings::get(conn, key)
        .map_err(|e| TlsIdentityError::StorageFailed(format!("reading {key}: {e}")))
}

/// Validity window for a fresh certificate, as calendar dates for
/// rcgen: backdated a day against peer clock skew, five years out.
fn fresh_validity_window(now: DateTime<Utc>) -> ((i32, u8, u8), (i32, u8, u8)) {
    let not_before = now - Duration::days(BACKDATE_DAYS);
    let not_after = now
        .checked_add_months(Months::new(VALIDITY_MONTHS))
        .unwrap_or(now + Duration::days(5 * 366));
    (ymd(not_before), ymd(not_after))
}

fn ymd(at: DateTime<Utc>) -> (i32, u8, u8) {
    (
        at.year(),
        u8::try_from(at.month()).unwrap_or(1),
        u8::try_from(at.day()).unwrap_or(1),
    )
}

/// Generate a fresh keypair/certificate, seal the key, and persist
/// both rows in one transaction. Sealing precedes the transaction,
/// so a seal failure writes nothing; a storage failure rolls both
/// rows back together.
///
/// The returned identity is built (and its keypair proven against
/// the certificate) but not validity-checked: the load path owns
/// expiry refusal, and the test seam mints already-expired rows
/// through here.
fn generate_and_persist(
    conn: &Connection,
    bind_ip: IpAddr,
    not_before: (i32, u8, u8),
    not_after: (i32, u8, u8),
) -> Result<LanTlsIdentity, TlsIdentityError> {
    validate_bind_ip(bind_ip)?;
    let gen_err = |e: rcgen::Error| TlsIdentityError::GenerationFailed(e.to_string());
    let not_before = rcgen::date_time_ymd(not_before.0, not_before.1, not_before.2);
    let not_after = rcgen::date_time_ymd(not_after.0, not_after.1, not_after.2);

    // The anchor: self-signed, CA:TRUE with pathlen 0 (the
    // narrowest anchor shape — it vouches for its leaf and no CA
    // below it), subject exactly the local name. The subject must
    // not be empty and the shape must be anchor-like, or the
    // exported PEM cannot serve as the trust anchor the pairing
    // recipes hand it to clients as: an empty issuer DN is
    // unfindable (SecureTransport) and a non-CA leaf is refused
    // as an anchor (OpenSSL). No store, tenant or terminal fact
    // anywhere (ADR-88 D3).
    let anchor_key =
        rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).map_err(gen_err)?;
    let mut anchor_params = rcgen::CertificateParams::default();
    anchor_params
        .distinguished_name
        .push(rcgen::DnType::CommonName, LAN_TLS_DNS_NAME);
    anchor_params.not_before = not_before;
    anchor_params.not_after = not_after;
    anchor_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Constrained(0));
    anchor_params.key_usages = vec![
        rcgen::KeyUsagePurpose::DigitalSignature,
        rcgen::KeyUsagePurpose::KeyCertSign,
    ];
    anchor_params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    let anchor_cert = anchor_params.self_signed(&anchor_key).map_err(gen_err)?;
    let issuer = rcgen::Issuer::new(anchor_params, anchor_key);

    // The leaf: the certificate the listener presents, SANs
    // exactly the bind IP and the local name, explicitly not a CA
    // (webpki refuses a CA-shaped end-entity).
    let leaf_key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).map_err(gen_err)?;
    let mut leaf_params = rcgen::CertificateParams::default();
    leaf_params
        .distinguished_name
        .push(rcgen::DnType::CommonName, LAN_TLS_DNS_NAME);
    leaf_params.subject_alt_names = vec![
        rcgen::SanType::IpAddress(bind_ip),
        rcgen::SanType::DnsName(
            rcgen::string::Ia5String::try_from(LAN_TLS_DNS_NAME).map_err(gen_err)?,
        ),
    ];
    leaf_params.not_before = not_before;
    leaf_params.not_after = not_after;
    leaf_params.is_ca = rcgen::IsCa::ExplicitNoCa;
    leaf_params.key_usages = vec![rcgen::KeyUsagePurpose::DigitalSignature];
    leaf_params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    leaf_params.use_authority_key_identifier_extension = true;
    let leaf_cert = leaf_params.signed_by(&leaf_key, &issuer).map_err(gen_err)?;
    // The anchor key dies with `issuer` here: never persisted, so
    // a database leak yields no signing key, and re-issuing a leaf
    // under a pinned anchor is impossible by construction —
    // rotation replaces the whole identity and re-pairs clients.
    drop(issuer);

    let cert_pem = format!("{}{}", leaf_cert.pem(), anchor_cert.pem());
    let key_pem = leaf_key.serialize_pem();

    // Seal before touching storage: a seal failure persists nothing.
    let sealed_key = kasirmu_core::crypto::encrypt_lan_tls_key(&key_pem)
        .map_err(|_| TlsIdentityError::SealFailed)?;

    // Prove the pair before persisting it, so a generation fault
    // cannot store an identity the next load would call corrupt.
    let identity = build_identity(cert_pem.clone(), &key_pem)?;
    check_sans(&identity, bind_ip)?;

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| TlsIdentityError::StorageFailed(e.to_string()))?;
    kasirmu_core::Settings::set(&tx, SETTINGS_LAN_TLS_CERT, &cert_pem).map_err(|e| {
        TlsIdentityError::StorageFailed(format!("writing {SETTINGS_LAN_TLS_CERT}: {e}"))
    })?;
    kasirmu_core::Settings::set(&tx, SETTINGS_LAN_TLS_KEY, &sealed_key).map_err(|e| {
        TlsIdentityError::StorageFailed(format!("writing {SETTINGS_LAN_TLS_KEY}: {e}"))
    })?;
    tx.commit()
        .map_err(|e| TlsIdentityError::StorageFailed(e.to_string()))?;
    Ok(identity)
}

/// Parse and prove a certificate/key pair into an identity. Any
/// malformation is `Corrupt` with a fixed detail — stored values
/// never echo into the error.
fn build_identity(cert_pem: String, key_pem: &str) -> Result<LanTlsIdentity, TlsIdentityError> {
    let corrupt = |detail: &str| TlsIdentityError::Corrupt {
        detail: detail.to_string(),
    };
    // One block is the legacy self-signed leaf (loads and serves;
    // rotation is the remedy for its un-anchor-shaped export).
    // Two blocks are leaf then anchor, the shape generation
    // writes today. Anything else is corrupt.
    let blocks = pem_blocks_to_der(&cert_pem, "CERTIFICATE")
        .filter(|blocks| (1..=2).contains(&blocks.len()))
        .ok_or_else(|| corrupt("certificate row is not a certificate PEM chain"))?;
    let (_, leaf_der) = &blocks[0];
    let (anchor_pem, anchor_der) = blocks.get(1).unwrap_or(&blocks[0]);
    let leaf = parse_certificate_der(leaf_der)
        .ok_or_else(|| corrupt("leaf certificate does not parse"))?;
    let anchor = parse_certificate_der(anchor_der)
        .ok_or_else(|| corrupt("anchor certificate does not parse"))?;
    let key_der = pem_to_der(key_pem, "PRIVATE KEY")
        .ok_or_else(|| corrupt("unsealed key is not a PKCS#8 private-key PEM"))?;

    // rustls 0.23.48+ deprecates the ring provider for lacking
    // post-quantum key exchange; ADR-88 D3 pins ring explicitly so
    // the tree keeps one crypto provider (pg_transport precedent).
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let chain: Vec<rustls::pki_types::CertificateDer<'static>> = blocks
        .iter()
        .map(|(_, der)| rustls::pki_types::CertificateDer::from(der.clone()))
        .collect();
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|_| corrupt("TLS 1.2/1.3 server configuration refused"))?
        .with_no_client_auth()
        .with_single_cert(
            chain,
            rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(
                key_der,
            )),
        )
        .map_err(|_| corrupt("private key does not match the certificate"))?;
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];

    Ok(LanTlsIdentity {
        cert_pem: anchor_pem.clone(),
        fingerprint: hex::encode(sha2::Sha256::digest(anchor_der)),
        sans: leaf.sans,
        // The chain is only as valid as its narrower window.
        not_before: leaf.not_before.max(anchor.not_before),
        not_after: leaf.not_after.min(anchor.not_after),
        config: Arc::new(config),
    })
}

/// The certificate must cover exactly the bind the operator entered
/// plus the local name; anything else is a moved bind (or foreign
/// rows) and refuses with rotation as the remedy.
fn check_sans(identity: &LanTlsIdentity, bind_ip: IpAddr) -> Result<(), TlsIdentityError> {
    let covers_bind = identity.sans.contains(&SubjectAltName::Ip(bind_ip));
    let covers_name = identity
        .sans
        .iter()
        .any(|san| matches!(san, SubjectAltName::Dns(name) if name == LAN_TLS_DNS_NAME));
    if covers_bind && covers_name {
        Ok(())
    } else {
        Err(TlsIdentityError::SanMismatch { bind_ip })
    }
}

fn check_validity(identity: &LanTlsIdentity, now: DateTime<Utc>) -> Result<(), TlsIdentityError> {
    // X.509 validity is start-inclusive, end-exclusive: at not_after
    // the certificate is already expired.
    match window_verdict(
        now,
        identity.not_before,
        identity.not_after,
        Boundary::Exclusive,
    ) {
        WindowVerdict::Inside => Ok(()),
        WindowVerdict::After => Err(TlsIdentityError::Expired {
            not_after: identity.not_after,
        }),
        WindowVerdict::Before => Err(TlsIdentityError::NotYetValid {
            not_before: identity.not_before,
        }),
    }
}

/// Strict PEM decoding for the labels this module stores: exact
/// header/footer lines, base64 bodies, nothing outside the
/// blocks. Returns each block's PEM text beside its DER, in
/// order — the chain row is leaf block then anchor block.
fn pem_blocks_to_der(pem: &str, label: &str) -> Option<Vec<(String, Vec<u8>)>> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let mut blocks = Vec::new();
    let mut body = String::default();
    let mut block_text = String::default();
    let mut inside = false;
    for line in pem.lines() {
        let line = line.trim();
        if !inside {
            if line.is_empty() {
                continue;
            }
            if line != begin {
                return None;
            }
            inside = true;
            body.clear();
            block_text = format!("{begin}\n");
        } else if line == end {
            if body.is_empty() {
                return None;
            }
            let der = base64::engine::general_purpose::STANDARD
                .decode(&body)
                .ok()?;
            block_text.push_str(&format!("{end}\n"));
            blocks.push((std::mem::take(&mut block_text), der));
            inside = false;
        } else {
            body.push_str(line);
            block_text.push_str(line);
            block_text.push('\n');
        }
    }
    if inside || blocks.is_empty() {
        return None;
    }
    Some(blocks)
}

/// [`pem_blocks_to_der`] for the single-block values (the sealed
/// key's plaintext, the exported anchor in tests).
fn pem_to_der(pem: &str, label: &str) -> Option<Vec<u8>> {
    let blocks = pem_blocks_to_der(pem, label)?;
    if blocks.len() != 1 {
        return None;
    }
    blocks.into_iter().next().map(|(_, der)| der)
}

/// One subject alternative name, as much of it as the SAN check and
/// the tests need. Other general-name forms are recorded as `Other`
/// so an unexpected SAN is visible rather than silently skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SubjectAltName {
    Ip(IpAddr),
    Dns(String),
    Other,
}

#[derive(Debug)]
struct ParsedCertificate {
    not_before: DateTime<Utc>,
    not_after: DateTime<Utc>,
    sans: Vec<SubjectAltName>,
}

/// Minimal fail-closed X.509 reader: validity window and SAN
/// extension only. This is deliberately not a general certificate
/// parser — it walks the fixed TBSCertificate field order, refuses
/// anything malformed, truncated or trailing, and extracts the two
/// facts the load path decides on. Signature verification is not
/// its job: the certificate is self-signed pairing material whose
/// fingerprint the operator compares, and rustls proves the keypair
/// matches in [`build_identity`].
fn parse_certificate_der(der: &[u8]) -> Option<ParsedCertificate> {
    let (cert_tag, cert_body, rest) = read_tlv(der)?;
    if cert_tag != 0x30 || !rest.is_empty() {
        return None;
    }
    let (tbs_tag, tbs, _) = read_tlv(cert_body)?;
    if tbs_tag != 0x30 {
        return None;
    }

    let mut fields = tbs;
    // Optional [0] EXPLICIT version.
    let (tag, _, rest) = read_tlv(fields)?;
    if tag == 0xa0 {
        fields = rest;
    }
    // serialNumber, signature, issuer — skipped by shape.
    for expected in [0x02u8, 0x30, 0x30] {
        let (tag, _, rest) = read_tlv(fields)?;
        if tag != expected {
            return None;
        }
        fields = rest;
    }
    // validity ::= SEQUENCE { notBefore, notAfter }
    let (tag, validity, rest) = read_tlv(fields)?;
    if tag != 0x30 {
        return None;
    }
    fields = rest;
    let (nb_tag, nb_body, validity_rest) = read_tlv(validity)?;
    let not_before = parse_cert_time(nb_tag, nb_body)?;
    let (na_tag, na_body, validity_rest) = read_tlv(validity_rest)?;
    let not_after = parse_cert_time(na_tag, na_body)?;
    if !validity_rest.is_empty() {
        return None;
    }
    // subject, subjectPublicKeyInfo — skipped by shape.
    for _ in 0..2 {
        let (tag, _, rest) = read_tlv(fields)?;
        if tag != 0x30 {
            return None;
        }
        fields = rest;
    }
    // Optional [1]/[2] unique identifiers, then [3] extensions.
    let mut sans = Vec::new();
    let mut saw_san_extension = false;
    while !fields.is_empty() {
        let (tag, body, rest) = read_tlv(fields)?;
        fields = rest;
        match tag {
            0x81 | 0x82 => {}
            0xa3 => {
                let (seq_tag, extensions, ext_rest) = read_tlv(body)?;
                if seq_tag != 0x30 || !ext_rest.is_empty() {
                    return None;
                }
                let mut extensions = extensions;
                while !extensions.is_empty() {
                    let (ext_tag, ext_body, rest) = read_tlv(extensions)?;
                    if ext_tag != 0x30 {
                        return None;
                    }
                    extensions = rest;
                    let (oid_tag, oid, ext_fields) = read_tlv(ext_body)?;
                    if oid_tag != 0x06 {
                        return None;
                    }
                    // extnValue is the last field; an optional
                    // critical BOOLEAN may precede it.
                    let (value_tag, value, value_rest) = read_tlv(ext_fields)?;
                    let (value_tag, value) = if value_tag == 0x01 {
                        let (tag, body, rest) = read_tlv(value_rest)?;
                        if !rest.is_empty() {
                            return None;
                        }
                        (tag, body)
                    } else {
                        if !value_rest.is_empty() {
                            return None;
                        }
                        (value_tag, value)
                    };
                    if value_tag != 0x04 {
                        return None;
                    }
                    // subjectAltName ::= 2.5.29.17
                    if oid == [0x55, 0x1d, 0x11] {
                        if saw_san_extension {
                            return None;
                        }
                        saw_san_extension = true;
                        sans = parse_san_extension(value)?;
                    }
                }
            }
            _ => return None,
        }
    }

    Some(ParsedCertificate {
        not_before,
        not_after,
        sans,
    })
}

/// `GeneralNames ::= SEQUENCE OF GeneralName`; dNSName is [2] IA5,
/// iPAddress is [7] OCTET (4 or 16 bytes).
fn parse_san_extension(value: &[u8]) -> Option<Vec<SubjectAltName>> {
    let (tag, names, rest) = read_tlv(value)?;
    if tag != 0x30 || !rest.is_empty() {
        return None;
    }
    let mut sans = Vec::new();
    let mut names = names;
    while !names.is_empty() {
        let (tag, body, rest) = read_tlv(names)?;
        names = rest;
        sans.push(match tag {
            0x82 => SubjectAltName::Dns(std::str::from_utf8(body).ok()?.to_string()),
            0x87 if body.len() == 4 => {
                SubjectAltName::Ip(IpAddr::from(<[u8; 4]>::try_from(body).ok()?))
            }
            0x87 if body.len() == 16 => {
                SubjectAltName::Ip(IpAddr::from(<[u8; 16]>::try_from(body).ok()?))
            }
            0x87 => return None,
            _ => SubjectAltName::Other,
        });
    }
    Some(sans)
}

/// UTCTime (`YYMMDDHHMMSSZ`, RFC 5280 pivot at 2050) and
/// GeneralizedTime (`YYYYMMDDHHMMSSZ`), Zulu form only — the only
/// forms rcgen emits and the only ones accepted back.
fn parse_cert_time(tag: u8, body: &[u8]) -> Option<DateTime<Utc>> {
    let text = std::str::from_utf8(body).ok()?;
    let digits = text.strip_suffix('Z')?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let field = |range: std::ops::Range<usize>| digits.get(range)?.parse::<u32>().ok();
    let (year, rest) = match tag {
        0x17 if digits.len() == 12 => {
            let yy = field(0..2)?;
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, 2)
        }
        0x18 if digits.len() == 14 => (field(0..4)?, 4),
        _ => return None,
    };
    Utc.with_ymd_and_hms(
        i32::try_from(year).ok()?,
        field(rest..rest + 2)?,
        field(rest + 2..rest + 4)?,
        field(rest + 4..rest + 6)?,
        field(rest + 6..rest + 8)?,
        field(rest + 8..rest + 10)?,
    )
    .single()
}

/// One DER TLV with a single-byte tag (every tag in a certificate
/// this module reads is single-byte) and definite length.
/// Indefinite lengths and multi-byte tags refuse.
fn read_tlv(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    if tag & 0x1f == 0x1f {
        return None;
    }
    let (&first_len, rest) = rest.split_first()?;
    let (len, rest) = if first_len < 0x80 {
        (usize::from(first_len), rest)
    } else {
        let len_bytes = usize::from(first_len & 0x7f);
        if len_bytes == 0 || len_bytes > 4 || rest.len() < len_bytes {
            return None;
        }
        let mut len = 0usize;
        for &byte in &rest[..len_bytes] {
            len = len.checked_shl(8)?.checked_add(usize::from(byte))?;
        }
        // DER requires the shortest length encoding.
        if len < 0x80 {
            return None;
        }
        (len, &rest[len_bytes..])
    };
    if rest.len() < len {
        return None;
    }
    Some((tag, &rest[..len], &rest[len..]))
}

#[cfg(test)]
#[path = "tls_identity_tests.rs"]
mod tests;
