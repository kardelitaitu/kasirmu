//! noise-psk transports: the encrypted LAN wire extracted from
//! `lib.rs` so the forwarder file stays within the house size limit.
//!
//! Owns both protocol selector bytes, the
//! `Noise_XXpsk3_25519_ChaChaPoly_SHA256` handshakes, the 4-byte
//! length-prefixed frame codec, and the [`PeerTx`] write surface (plain
//! newline-delimited JSON vs encrypted frames).
//!
//! # Versions
//!
//! * **noise-psk-v2** (selector `0x02`, this release's transport):
//!   the PSK is Argon2id over the passphrase with a per-store random salt
//!   ([`derive_psk_v2`], parameters documented on
//!   [`ARGON2_M_COST_KIB`]), and each device presents its **own** Noise
//!   static keypair ([`PskV2Config`]) instead of one identity derived from
//!   the shared secret. The version tag and the salt are bound into the
//!   Noise prologue ([`v2_prologue`]), so a peer that is told a different
//!   version or salt fails the handshake rather than completing on weaker
//!   terms.
//! * **noise-psk-v1** (selector `0x01`, REMOVED 2026-12-26 by owner
//!   ruling): the original transport — SHA-256 of the passphrase as PSK
//!   and a static key derived from that same passphrase. A captured v1
//!   handshake is offline-brute-forceable at SHA-256 speed, so the
//!   selector is now refused outright; an un-upgraded peer must update
//!   and re-pair. The v1 handshake code remains only under `cfg(test)`
//!   so refusal tests can drive a genuine old peer.
//!
//! No handshake ever silently converts a v2 attempt into v1: the responder
//! routes on the selector byte ([`negotiate_version`]) and refuses a v2
//! selector it cannot serve.
//!
//! `lib_tests.rs` exercises the v1 path through `handle_peer`;
//! `noise_tests.rs` owns the v2 derivation, key, negotiation and failure
//! matrix.

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

use argon2::{Algorithm, Argon2, Params, Version};
use rand::Rng;
#[cfg(test)]
use sha2::{Digest, Sha256};

/// LAN passphrase strength gate for set/change doors.
///
/// Re-exported from `foundation::lan_passphrase`, where the canonical
/// rules live: the typed setter in `platform-core` must apply the same
/// gate and cannot depend on this crate (the edge would cycle through
/// `kasirmu-core`), so the pure validator sits in the bottom tier and
/// this module -- the transport whose captured handshake makes a weak
/// passphrase offline-guessable -- is its public face. Derivation
/// ([`PskV2Config::generate`], [`PskV2Config::from_stored`]) is
/// deliberately NOT gated: a store already holding a weak passphrase
/// must keep starting until the operator rotates it.
pub use foundation::lan_passphrase::{
    LAN_PASSPHRASE_MIN_CHARS, LAN_PASSPHRASE_MIN_ENTROPY_BITS, LanPassphraseError,
    estimate_lan_passphrase_entropy_bits, validate_lan_passphrase,
};

/// Noise-PSK-v1 protocol selector byte, retained only so the refusal
/// path (and its tests) can name it. Serving v1 was dropped 2026-12-26;
/// a peer presenting this byte is refused with an upgrade message.
pub(crate) const NOISE_MAGIC_BYTE: u8 = 0x01;

/// Noise handshake pattern for the `noise-psk-v1` LAN transport.
///
/// `XXpsk3` = mutual ephemeral key exchange with the pre-shared key
/// mixed into message 3: the PSK never crosses the wire, and a peer
/// without it cannot complete the handshake. This is the only PSK
/// transport (G2 removed the legacy cleartext hello).
pub(crate) const NOISE_PATTERN: &str = "Noise_XXpsk3_25519_ChaChaPoly_SHA256";

// ── noise-psk-v2 ─────────────────────────────────────────────────────

/// Noise-PSK-v2 protocol selector byte.
///
/// A v2-capable responder answers `0x02` only with a v2 handshake: the
/// selector is the *only* in-band signal of the peer's version, so a v2
/// peer whose selector was rewritten to `0x01` by a man in the middle is
/// answered by the v1 responder and then fails its own handshake (the
/// prologue and the PSK derivation differ) — it never completes on v1.
pub(crate) const NOISE_V2_MAGIC_BYTE: u8 = 0x02;

/// Argon2id memory cost in KiB — **19 MiB**, the OWASP Password Storage
/// Cheat Sheet's minimum for Argon2id (m=19456 KiB, t=2, p=1).
///
/// The v1 derivation was a single SHA-256, which is cheap enough to
/// brute-force offline from one captured handshake. Argon2id makes each
/// guess cost 19 MiB and two passes. Raising these numbers is a
/// deliberate, reviewable act: the constants are asserted in
/// `noise_tests.rs` against the OWASP floor.
pub(crate) const ARGON2_M_COST_KIB: u32 = 19 * 1024;

/// Argon2id time cost (passes). OWASP 2024 minimum: 2.
pub(crate) const ARGON2_T_COST: u32 = 2;

/// Argon2id parallelism. OWASP 2024 minimum: 1. Kept at 1 so a POS
/// terminal's single handshake does not fan out across every core.
pub(crate) const ARGON2_P_COST: u32 = 1;

/// Length of the per-store random LAN PSK salt, in bytes.
///
/// Generated once when the store's v2 material is provisioned and reused
/// for every handshake and every restart — never per handshake (see
/// [`PskV2Config::generate`]).
pub(crate) const LAN_PSK_SALT_LEN: usize = 16;

/// Domain + version tag bound into every v2 handshake prologue.
///
/// The prologue is hashed into the Noise `h`/chaining key, so it is
/// authenticated by message 3: two peers that disagree about the version
/// tag or the salt cannot derive the same keys.
pub(crate) const NOISE_V2_PROLOGUE_TAG: &[u8] = b"kasirmu-lan noise-psk-v2|";

/// Maximum frame (ciphertext) size — the Noise protocol hard cap
/// (65535 bytes, enforced by snow's `write_message`/`read_message`).
pub(crate) const NOISE_MAX_FRAME: usize = 65535;

/// Largest newline-delimited line the PLAIN (cleartext) transport will accept.
///
/// The Noise path has always been capped by [`NOISE_MAX_FRAME`]; the plain path
/// used `BufReader::read_line`, which grows a `String` until it meets a newline.
/// Before the PSK handshake completes — and in every plain session after it —
/// a peer could therefore make this process allocate without bound.
pub(crate) const PLAIN_MAX_LINE: usize = 65535;

/// Read one newline-terminated line from a plain TCP peer, refusing to buffer
/// more than [`PLAIN_MAX_LINE`] bytes.
///
/// Returns `Ok(None)` on a clean EOF before any byte, `Err(InvalidData)` once
/// the cap is crossed (the peer is dropped), and `Ok(Some(line))` otherwise —
/// the trailing newline is kept, matching what `read_line` used to return.
pub(crate) async fn read_bounded_line(
    reader: &mut BufReader<TcpStream>,
) -> std::io::Result<Option<String>> {
    read_bounded_line_partial(reader, &mut Vec::new()).await
}

/// [`read_bounded_line`] with the partial line retained by the caller.
///
/// Cancellation-safe: the peer phase-3 loop races this read against
/// broadcast/heartbeat in one `select!`, phase 1 races it against the
/// discovery deadline, and the client loop races it against uplink —
/// a cancelled read that already consumed a line prefix must resume
/// the same line, not hand the handler the suffix alone (and the cap
/// accounting must survive cancellation too, or a drip-fed line could
/// reset it). Bytes move into `partial` synchronously after each
/// `fill_buf`, so cancelling at the await loses nothing.
pub(crate) async fn read_bounded_line_partial(
    reader: &mut BufReader<TcpStream>,
    partial: &mut Vec<u8>,
) -> std::io::Result<Option<String>> {
    let bytes = partial;
    loop {
        let available = match reader.fill_buf().await {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if available.is_empty() {
            return if bytes.is_empty() {
                Ok(None)
            } else {
                Ok(Some(
                    String::from_utf8_lossy(std::mem::take(bytes).as_slice()).into_owned(),
                ))
            };
        }
        let (done, used) = match available.iter().position(|&b| b == b'\n') {
            Some(i) => (true, i + 1),
            None => (false, available.len()),
        };
        if bytes.len() + used > PLAIN_MAX_LINE {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("plain line exceeds {PLAIN_MAX_LINE} bytes"),
            ));
        }
        bytes.extend_from_slice(&available[..used]);
        reader.consume(used);
        if done {
            return Ok(Some(
                String::from_utf8_lossy(std::mem::take(bytes).as_slice()).into_owned(),
            ));
        }
    }
}

/// Derive the 32-byte Noise PSK from the configured passphrase.
///
/// snow requires exactly 32 bytes; SHA-256 expands the human-chosen
/// `lan_server.psk` setting deterministically so both ends derive the
/// same key from the shared secret without ever transmitting it.
#[cfg(test)]
pub(crate) fn noise_psk_bytes(psk: &str) -> [u8; 32] {
    Sha256::digest(psk.as_bytes()).into()
}

/// Derive the responder's Noise static private key from the PSK.
///
/// `XXpsk3` requires a responder static key (message 2 carries `s`).
/// Deriving it deterministically from the PSK — domain-separated from
/// [`noise_psk_bytes`] so the two 32-byte keys can never collide —
/// avoids persisting a key file for a LAN-only transport while still
/// binding each peer's advertised identity to the shared secret.
#[cfg(test)]
pub(crate) fn noise_static_secret(psk: &str) -> [u8; 32] {
    Sha256::digest(format!("oz-pos-lan-static|{psk}").as_bytes()).into()
}

// ── noise-psk-v2: Argon2id PSK + per-device static keys ──────────────

/// Why a noise-psk-v2 key could not be derived, generated or unsealed.
#[derive(Debug, thiserror::Error)]
pub enum PskV2Error {
    /// Argon2id rejected its parameters or could not allocate memory.
    #[error("argon2id psk derivation failed: {0}")]
    Argon2(String),
    /// The stored salt is not exactly [LAN_PSK_SALT_LEN] bytes of hex.
    #[error("lan psk salt must be {LAN_PSK_SALT_LEN} bytes of hex")]
    Salt,
    /// The stored static secret is not a 32-byte X25519 key.
    #[error("noise static secret must be 32 bytes")]
    StaticKeyLength,
    /// The stored static secret is the all-zero buffer a failed write
    /// leaves behind — refusing it beats running with a public key.
    #[error("noise static secret is all zero — corrupted, refusing")]
    StaticKeyZero,
    /// snow could not generate a static keypair.
    #[error("noise static keypair generation failed: {0}")]
    Keygen(String),
    /// The sealed blob is not the JSON shape this build writes.
    #[error("sealed noise-psk-v2 material is malformed")]
    Malformed,
    /// The sealed blob names a version this build does not understand.
    #[error("sealed noise-psk-v2 material has unsupported version {0}")]
    UnsupportedVersion(u8),
    /// The at-rest seal/open (the portable_key_checked family) refused.
    #[error("noise-psk-v2 at-rest seal failed: {0}")]
    Seal(String),
    /// The pinned-peer setting is not a JSON array of 32-byte hex keys.
    #[error("lan_server.noise_v2.pinned_peers must be a JSON array of 32-byte hex keys")]
    PinList,
}

/// The cached noise-psk-v2 PSK for one store.
///
/// Holds the salt the key was derived from and the Argon2id output. The
/// key is derived **once**, when the config is built at startup; every
/// handshake, reconnect and packet borrows this value, so Argon2id never
/// runs on the connection path.
pub(crate) struct LanPskV2 {
    salt: [u8; LAN_PSK_SALT_LEN],
    key: [u8; 32],
}

impl LanPskV2 {
    /// Derive the key once for this salt.
    fn derive(passphrase: &str, salt: [u8; LAN_PSK_SALT_LEN]) -> Result<Self, PskV2Error> {
        Ok(Self {
            salt,
            key: derive_psk_v2(passphrase, &salt)?,
        })
    }
}

/// Derive the 32-byte noise-psk-v2 pre-shared key with Argon2id.
///
/// Parameters are the documented OWASP floor
/// ([ARGON2_M_COST_KIB], [ARGON2_T_COST], [ARGON2_P_COST]); the output is
/// exactly the 32 bytes snow's psk slot requires. Callers derive once and
/// keep the result ([PskV2Config]) — this function is deliberately not
/// reachable from the per-frame path.
pub(crate) fn derive_psk_v2(
    passphrase: &str,
    salt: &[u8; LAN_PSK_SALT_LEN],
) -> Result<[u8; 32], PskV2Error> {
    let params = Params::new(ARGON2_M_COST_KIB, ARGON2_T_COST, ARGON2_P_COST, Some(32))
        .map_err(|e| PskV2Error::Argon2(e.to_string()))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = [0u8; 32];
    argon
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|e| PskV2Error::Argon2(e.to_string()))?;
    Ok(key)
}

/// One device's own Noise static private key (X25519, 32 bytes).
///
/// v2 replaced the v1 rule "every device's static key is a hash of the
/// shared PSK" — under which any passphrase holder could impersonate any
/// peer — with a key generated locally and never derived from the
/// passphrase.
pub(crate) struct DeviceStaticKey {
    secret: [u8; 32],
}

impl DeviceStaticKey {
    /// Accept a stored 32-byte secret, refusing the shapes a corrupt or
    /// failed write produces (wrong length, all zeros).
    fn from_slice(bytes: &[u8]) -> Result<Self, PskV2Error> {
        if bytes.len() != 32 {
            return Err(PskV2Error::StaticKeyLength);
        }
        let mut secret = [0u8; 32];
        secret.copy_from_slice(bytes);
        if secret == [0u8; 32] {
            return Err(PskV2Error::StaticKeyZero);
        }
        Ok(Self { secret })
    }
}

/// Everything one device needs to speak noise-psk-v2.
///
/// Built once at startup from the store's sealed material
/// ([Self::generate] the first time, [Self::unseal] afterwards) and shared
/// behind an Arc by every accepted connection. It carries the per-store
/// Argon2id PSK and this device's own static keypair; the public half is
/// transmitted inside the Noise handshake (message 2 for a responder,
/// message 3 for an initiator), so a paired peer can pin it.
///
/// # Storage
///
/// [Self::seal] writes the salt and the static secret as one value sealed
/// through the existing portable-key family
/// ([kasirmu_core::crypto::encrypt_lan_psk]), and nothing else about this
/// struct is persisted. The private key is never written in plaintext,
/// and the salt is generated once — [Self::generate] is the only
/// random-salt path.
pub struct PskV2Config {
    material: LanPskV2,
    static_key: DeviceStaticKey,
    /// The peer static keys this store accepts, as a pin list. Empty means
    /// 'enrolment still open': [peer_key_allowed](Self::peer_key_allowed)
    /// accepts then, and the accept path logs the learned key so an operator
    /// can pin it.
    pinned: Vec<[u8; 32]>,
}

impl PskV2Config {
    /// Provision a fresh identity: a random per-store salt and a fresh
    /// per-device static keypair.
    ///
    /// Returns the config and this device's static **public** key as
    /// lowercase hex, for logging/discovery. The caller persists the
    /// config with [Self::seal]; the salt inside it is then reused on
    /// every later start (this is the "generate once, never per
    /// handshake" rule).
    ///
    /// # Errors
    ///
    /// [PskV2Error] when Argon2id or the keypair generator fails.
    pub fn generate(passphrase: &str) -> Result<(Self, String), PskV2Error> {
        let mut salt = [0u8; LAN_PSK_SALT_LEN];
        rand::rng().fill_bytes(&mut salt);
        let keypair = snow::Builder::new(noise_params()?)
            .generate_keypair()
            .map_err(|e| PskV2Error::Keygen(e.to_string()))?;
        let config = Self {
            material: LanPskV2::derive(passphrase, salt)?,
            static_key: DeviceStaticKey::from_slice(&keypair.private)?,
            pinned: Vec::new(),
        };
        Ok((config, hex::encode(&keypair.public)))
    }

    /// Rebuild the identity from the hex forms stored in the sealed blob.
    ///
    /// # Errors
    ///
    /// [PskV2Error::Salt] / [PskV2Error::StaticKeyLength] /
    /// [PskV2Error::StaticKeyZero] for malformed key material, and
    /// [PskV2Error::Argon2] if derivation fails.
    pub fn from_stored(
        passphrase: &str,
        salt_hex: &str,
        static_secret_hex: &str,
    ) -> Result<Self, PskV2Error> {
        let salt_bytes = hex::decode(salt_hex).map_err(|_| PskV2Error::Salt)?;
        let salt: [u8; LAN_PSK_SALT_LEN] = salt_bytes
            .as_slice()
            .try_into()
            .map_err(|_| PskV2Error::Salt)?;
        let secret = hex::decode(static_secret_hex).map_err(|_| PskV2Error::StaticKeyLength)?;
        Ok(Self {
            material: LanPskV2::derive(passphrase, salt)?,
            static_key: DeviceStaticKey::from_slice(&secret)?,
            pinned: Vec::new(),
        })
    }

    /// Generate a fresh per-device static secret (hex) for a client
    /// that persists it sealed and presents it on every handshake, so
    /// its identity is stable enough to pin.
    ///
    /// # Errors
    ///
    /// [PskV2Error::Keygen] when the keypair generator fails.
    pub fn fresh_static_secret_hex() -> Result<String, PskV2Error> {
        let keypair = snow::Builder::new(noise_params()?)
            .generate_keypair()
            .map_err(|e| PskV2Error::Keygen(e.to_string()))?;
        Ok(hex::encode(&keypair.private))
    }

    /// The per-store salt, as lowercase hex (public material; printed in
    /// the startup log so an operator can verify both terminals agree).
    pub fn salt_hex(&self) -> String {
        hex::encode(self.material.salt)
    }

    /// Settings key an operator writes to pin peer identities.
    ///
    /// A JSON array of lowercase-hex X25519 public keys. It is public
    /// material, so it lives OUTSIDE the sealed blob: an operator has to be
    /// able to read and edit it without the master key.
    pub const PINNED_PEERS_SETTING: &'static str = "lan_server.noise_v2.pinned_peers";

    /// Adopt a pin list (see [Self::PINNED_PEERS_SETTING]).
    ///
    /// Duplicates are folded and order is not significant — the list is a set.
    #[must_use]
    pub fn with_pinned_peers<I>(mut self, peers: I) -> Self
    where
        I: IntoIterator<Item = [u8; 32]>,
    {
        for key in peers {
            if !self.pinned.contains(&key) {
                self.pinned.push(key);
            }
        }
        self
    }

    /// The configured pins as lowercase hex, for the startup log.
    pub fn pinned_peers_hex(&self) -> Vec<String> {
        self.pinned.iter().map(hex::encode).collect()
    }

    /// Whether the given key is on the pin list. The enrolment observer uses
    /// this to report only unpinned keys as pending; an empty pin
    /// list pins nothing, so every key is unpinned (enrolment open).
    pub fn is_pinned(&self, key: &[u8; 32]) -> bool {
        self.pinned.contains(key)
    }

    /// Whether this store has closed enrolment.
    pub fn requires_pinning(&self) -> bool {
        !self.pinned.is_empty()
    }

    /// Whether the peer that just completed a handshake may proceed.
    ///
    /// An empty pin list accepts — enrolment is still open, and the accept
    /// path logs the learned key so the operator can pin it. With a pin list,
    /// only a listed key proceeds, and a handshake that yielded no remote
    /// static key is refused because it cannot be checked at all.
    pub fn peer_key_allowed(&self, remote: Option<&[u8; 32]>) -> bool {
        if self.pinned.is_empty() {
            return true;
        }
        matches!(remote, Some(key) if self.pinned.contains(key))
    }

    /// Parse the value of [Self::PINNED_PEERS_SETTING].
    ///
    /// A missing or blank value is an empty list (enrolment open). Anything
    /// else must be a JSON array of 32-byte hex keys; a malformed entry refuses
    /// the whole list rather than silently pinning less than the operator asked
    /// for.
    ///
    /// # Errors
    ///
    /// [PskV2Error::PinList] for a non-array, a non-hex entry, or an entry that
    /// is not exactly 32 bytes.
    pub fn parse_pinned_peers(raw: Option<&str>) -> Result<Vec<[u8; 32]>, PskV2Error> {
        let Some(raw) = raw else {
            return Ok(Vec::new());
        };
        if raw.trim().is_empty() {
            return Ok(Vec::new());
        }
        let entries: Vec<String> = serde_json::from_str(raw).map_err(|_| PskV2Error::PinList)?;
        entries
            .iter()
            .map(|key| {
                let bytes = hex::decode(key).map_err(|_| PskV2Error::PinList)?;
                bytes.as_slice().try_into().map_err(|_| PskV2Error::PinList)
            })
            .collect()
    }

    /// Seal the salt + static secret for at-rest storage.
    ///
    /// One value, sealed through the same portable-key family the LAN PSK
    /// itself uses ([kasirmu_core::crypto::encrypt_lan_psk]): the static
    /// secret must never be written in plaintext, and the salt travels
    /// with it so a half-written pair cannot exist. Each call re-seals
    /// under a fresh nonce, so two seals of the same config differ on
    /// disk while decoding to the same identity.
    ///
    /// # Errors
    ///
    /// [PskV2Error::Seal] when the at-rest key is unavailable or the
    /// writer refuses (a malformed master key, for instance).
    pub fn seal(&self) -> Result<String, PskV2Error> {
        let payload = serde_json::json!({
            "v": 2,
            "salt": hex::encode(self.material.salt),
            "static_secret": hex::encode(self.static_key.secret),
        });
        let plaintext = serde_json::to_string(&payload).map_err(|_| PskV2Error::Malformed)?;
        kasirmu_core::crypto::encrypt_lan_psk(&plaintext)
            .map_err(|e| PskV2Error::Seal(e.to_string()))
    }

    /// Open a blob written by [Self::seal] and derive the identity for
    /// the given passphrase.
    ///
    /// A wrong passphrase is **not** an error here — it simply derives a
    /// different PSK, and the handshake is where the mismatch fails. That
    /// keeps "the stored key material is unreadable" (a startup problem,
    /// logged) separate from "this peer has the wrong passphrase" (a
    /// per-connection refusal).
    ///
    /// # Errors
    ///
    /// [PskV2Error::Seal] when the blob cannot be opened with this
    /// install's key material; the malformed/version variants when the
    /// plaintext is not this build's shape.
    pub fn unseal(passphrase: &str, sealed: &str) -> Result<Self, PskV2Error> {
        let plaintext = kasirmu_core::crypto::decrypt_lan_psk(sealed)
            .map_err(|e| PskV2Error::Seal(e.to_string()))?;
        let payload: serde_json::Value =
            serde_json::from_str(&plaintext).map_err(|_| PskV2Error::Malformed)?;
        let version = payload
            .get("v")
            .and_then(serde_json::Value::as_u64)
            .ok_or(PskV2Error::Malformed)?;
        let version = u8::try_from(version).unwrap_or(0);
        if version != 2 {
            return Err(PskV2Error::UnsupportedVersion(version));
        }
        let salt_hex = payload
            .get("salt")
            .and_then(serde_json::Value::as_str)
            .ok_or(PskV2Error::Malformed)?;
        let secret_hex = payload
            .get("static_secret")
            .and_then(serde_json::Value::as_str)
            .ok_or(PskV2Error::Malformed)?;
        Self::from_stored(passphrase, salt_hex, secret_hex)
    }
}

/// The Noise transport version a peer's selector byte negotiates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PskVersion {
    /// Argon2id PSK + per-device static keys (selector 0x02). The only
    /// transport served; v1 (0x01) was removed 2026-12-26.
    V2,
}

/// Route a peer's selector byte to a transport version.
///
/// None means refuse. The v2 selector on a server with no v2 material is
/// refused rather than served as anything weaker: that refusal is the
/// anti-downgrade rule. The v1 selector (0x01) is refused always —
/// serving it was dropped 2026-12-26 because its SHA-256 PSK derivation
/// is offline-brute-forceable from one captured handshake.
pub(crate) fn negotiate_version(selector: u8, v2_capable: bool) -> Option<PskVersion> {
    match selector {
        NOISE_V2_MAGIC_BYTE if v2_capable => Some(PskVersion::V2),
        _ => None,
    }
}

/// The Noise prologue every v2 handshake binds: version tag + store salt.
///
/// Both peers must build the same prologue from material they already
/// hold; it is never transmitted. A peer that is given a different
/// version or salt (by a man in the middle, or by a mis-provisioned
/// store) derives a different handshake hash and fails message 2/3
/// instead of completing on weaker terms.
pub(crate) fn v2_prologue(salt: &[u8; LAN_PSK_SALT_LEN]) -> Vec<u8> {
    let mut prologue = Vec::with_capacity(NOISE_V2_PROLOGUE_TAG.len() + LAN_PSK_SALT_LEN);
    prologue.extend_from_slice(NOISE_V2_PROLOGUE_TAG);
    prologue.extend_from_slice(salt);
    prologue
}

/// Parse the shared handshake pattern, as a [PskV2Error].
fn noise_params() -> Result<snow::params::NoiseParams, PskV2Error> {
    NOISE_PATTERN
        .parse()
        .map_err(|e| PskV2Error::Keygen(format!("pattern: {e}")))
}

/// Read one length-prefixed frame (4-byte big-endian length + payload).
///
/// Generic over any readable stream so the server side can pass the
/// connection-level `BufReader` (bytes already buffered past a previous
/// frame must stay visible in exact wire order); the reference client in
/// `lib_tests.rs` passes the raw socket.
///
/// EOF kinds are load-bearing: `UnexpectedEof` means a clean EOF before
/// the first header byte — the peer closed exactly at a frame boundary,
/// which `PeerTx::read_line` maps to `Ok(None)`. EOF anywhere inside a
/// frame (partial header, truncated payload) is `InvalidData`, as is a
/// length past [`NOISE_MAX_FRAME`], so a peer that vanishes mid-frame
/// can never masquerade as a clean disconnect.
pub(crate) async fn read_frame<R>(stream: &mut R) -> std::io::Result<Vec<u8>>
where
    R: AsyncRead + Unpin,
{
    read_frame_resumable(stream, &mut FrameReadState::default()).await
}

/// Partial-frame state retained across cancelled [`read_frame_resumable`]
/// calls: header bytes and payload bytes consumed so far.
#[derive(Default)]
pub(crate) struct FrameReadState {
    header: [u8; 4],
    header_filled: usize,
    payload: Vec<u8>,
    payload_filled: usize,
    payload_started: bool,
}

/// [`read_frame`] with the partial frame retained by the caller.
///
/// Cancellation-safe for the same `select!`/deadline races as
/// [`read_bounded_line_partial`]: progress is recorded in `state`
/// after every chunk read, so cancelling mid-header or mid-payload
/// resumes the same frame instead of interpreting payload bytes as
/// the next length prefix and desyncing the connection. Errors are
/// terminal (the caller drops the peer) and reset the state.
pub(crate) async fn read_frame_resumable<R>(
    stream: &mut R,
    state: &mut FrameReadState,
) -> std::io::Result<Vec<u8>>
where
    R: AsyncRead + Unpin,
{
    while !state.payload_started {
        if state.header_filled == state.header.len() {
            let len = u32::from_be_bytes(state.header) as usize;
            if len > NOISE_MAX_FRAME {
                *state = FrameReadState::default();
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("frame too large: {len} > {NOISE_MAX_FRAME}"),
                ));
            }
            state.payload = vec![0u8; len];
            state.payload_filled = 0;
            state.payload_started = true;
            break;
        }
        let filled = state.header_filled;
        match stream.read(&mut state.header[filled..]).await {
            Ok(0) if filled == 0 => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "clean EOF at frame boundary",
                ));
            }
            Ok(0) => {
                *state = FrameReadState::default();
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("truncated frame header: {filled} of 4 length bytes"),
                ));
            }
            Ok(n) => state.header_filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    while state.payload_filled < state.payload.len() {
        let filled = state.payload_filled;
        match stream.read(&mut state.payload[filled..]).await {
            Ok(0) => {
                let len = state.payload.len();
                *state = FrameReadState::default();
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("truncated frame payload: expected {len} bytes"),
                ));
            }
            Ok(n) => state.payload_filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    let payload = std::mem::take(&mut state.payload);
    *state = FrameReadState::default();
    Ok(payload)
}

/// Write one length-prefixed frame (4-byte big-endian length + payload).
///
/// Generic like [`read_frame`]; writes pass straight through to the
/// socket (a `BufReader` delegates writes to its inner stream), so frame
/// bytes never sit in a read buffer. Refuses payloads past
/// [`NOISE_MAX_FRAME`] rather than emitting a frame [`read_frame`]
/// would reject; every caller already propagates the io error.
pub(crate) async fn write_frame<W>(stream: &mut W, data: &[u8]) -> std::io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    if data.len() > NOISE_MAX_FRAME {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "frame too large to write: {} > {NOISE_MAX_FRAME}",
                data.len()
            ),
        ));
    }
    stream.write_all(&(data.len() as u32).to_be_bytes()).await?;
    stream.write_all(data).await
}

/// Handshake step timed out.
fn handshake_timeout(step: &str) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        format!("noise handshake {step} timed out"),
    )
}

/// Handshake step failed cryptographically or on the wire.
fn handshake_failed(step: &str, reason: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("noise handshake {step} failed: {reason}"),
    )
}

/// Perform the server (responder) side of the noise-psk-v1 handshake.
///
/// Reads initiator message 1 (`-> e`), responds with message 2
/// (`<- e ee s es`), then authenticates message 3 (`-> s es psk3`),
/// where the PSK is mixed: a peer without the correct pre-shared key
/// fails here and is dropped, and the PSK itself never crosses the
/// wire. Every step is bounded by `PSK_HANDSHAKE_TIMEOUT_SECS`.
///
/// Takes the transport generically because the server side runs it on
/// the connection-level `BufReader` owned by `handle_peer`: the selector
/// byte read that precedes the handshake can already have buffered
/// message 1 (and everything after it) into that reader, so bypassing it
/// with raw socket reads would reorder the stream. The initiator in
/// `lib_tests.rs` passes the raw socket instead.
#[cfg(test)]
pub(crate) async fn noise_handshake_responder<S>(
    stream: &mut S,
    psk: &str,
) -> std::io::Result<snow::TransportState>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let dur = std::time::Duration::from_secs(crate::PSK_HANDSHAKE_TIMEOUT_SECS);
    let params: snow::params::NoiseParams = NOISE_PATTERN
        .parse()
        .map_err(|e| handshake_failed("pattern", e))?;
    // Bound before the builder chain: `Builder<'builder>` keeps the key
    // references alive for its whole lifetime, so temporaries won't do.
    let static_secret = noise_static_secret(psk);
    let psk_bytes = noise_psk_bytes(psk);
    let mut hs = snow::Builder::new(params)
        .local_private_key(&static_secret)
        .map_err(|e| handshake_failed("static key", e))?
        .psk(3, &psk_bytes)
        .map_err(|e| handshake_failed("psk", e))?
        .build_responder()
        .map_err(|e| handshake_failed("responder init", e))?;
    let mut buf = vec![0u8; NOISE_MAX_FRAME];

    // Message 1: -> e
    let msg1 = match tokio::time::timeout(dur, read_frame(stream)).await {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("msg1 read")),
    };
    if let Err(e) = hs.read_message(&msg1, &mut buf) {
        return Err(handshake_failed("msg1", e));
    }

    // Message 2: <- e ee s es
    let n = hs
        .write_message(&[], &mut buf)
        .map_err(|e| handshake_failed("msg2", e))?;
    match tokio::time::timeout(dur, write_frame(stream, &buf[..n])).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("msg2 write")),
    }

    // Message 3: -> s es psk3 — the PSK authenticates the initiator
    // here; a wrong PSK fails the MAC check and the peer is dropped.
    let msg3 = match tokio::time::timeout(dur, read_frame(stream)).await {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("msg3 read")),
    };
    if let Err(e) = hs.read_message(&msg3, &mut buf) {
        return Err(handshake_failed("msg3 (bad PSK or tampering)", e));
    }

    hs.into_transport_mode()
        .map_err(|e| handshake_failed("transport switch", e))
}

/// Perform the client (initiator) side of the noise-psk-v1 handshake.
///
/// Sends the selector byte `0x01`, then message 1 (`-> e`), reads message 2
/// (`<- e ee s es`), then sends message 3 (`-> s es psk3`) where the PSK
/// authenticates the initiator. Every step is bounded by `PSK_HANDSHAKE_TIMEOUT_SECS`.
#[cfg(test)]
pub(crate) async fn noise_handshake_initiator<S>(
    stream: &mut S,
    psk: &str,
) -> std::io::Result<snow::TransportState>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let dur = std::time::Duration::from_secs(crate::PSK_HANDSHAKE_TIMEOUT_SECS);
    match tokio::time::timeout(
        dur,
        tokio::io::AsyncWriteExt::write_all(stream, &[NOISE_MAGIC_BYTE]),
    )
    .await
    {
        Ok(result) => result?,
        Err(_) => return Err(handshake_timeout("selector write")),
    }

    let params: snow::params::NoiseParams = NOISE_PATTERN
        .parse()
        .map_err(|e| handshake_failed("pattern", e))?;
    let static_secret = noise_static_secret(psk);
    let psk_bytes = noise_psk_bytes(psk);
    let mut hs = snow::Builder::new(params)
        .local_private_key(&static_secret)
        .map_err(|e| handshake_failed("static key", e))?
        .psk(3, &psk_bytes)
        .map_err(|e| handshake_failed("psk", e))?
        .build_initiator()
        .map_err(|e| handshake_failed("initiator init", e))?;
    let mut buf = vec![0u8; NOISE_MAX_FRAME];

    // Message 1: -> e
    let n = hs
        .write_message(&[], &mut buf)
        .map_err(|e| handshake_failed("msg1 write", e))?;
    match tokio::time::timeout(dur, write_frame(stream, &buf[..n])).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("msg1 write")),
    }

    // Message 2: <- e ee s es
    let msg2 = match tokio::time::timeout(dur, read_frame(stream)).await {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("msg2 read")),
    };
    let mut pt = vec![0u8; msg2.len()];
    if let Err(e) = hs.read_message(&msg2, &mut pt) {
        return Err(handshake_failed("msg2 read", e));
    }

    // Message 3: -> s es psk3
    let n = hs
        .write_message(&[], &mut buf)
        .map_err(|e| handshake_failed("msg3 write", e))?;
    match tokio::time::timeout(dur, write_frame(stream, &buf[..n])).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("msg3 write")),
    }

    hs.into_transport_mode()
        .map_err(|e| handshake_failed("transport switch", e))
}

/// Copy a peer's static public key out of a finished handshake.
///
/// XX exchanges statics in both directions, so both peers hold one by the
/// time transport mode starts: the responder learns the initiator's static
/// in message 3, the initiator learns the responder's in message 2.
fn remote_static(state: &snow::TransportState) -> Option<[u8; 32]> {
    state
        .get_remote_static()
        .and_then(|raw| raw.try_into().ok())
}

/// Build the v2 responder handshake state for one connection.
///
/// Split out from noise_handshake_responder_v2 so the state machine and the
/// prologue stay testable without a socket. Unlike v1 this uses the device's
/// own static key and the Argon2id PSK, and hashes the version-tagged
/// prologue into the handshake transcript.
fn v2_responder_state(cfg: &PskV2Config) -> std::io::Result<snow::HandshakeState> {
    let params: snow::params::NoiseParams = NOISE_PATTERN
        .parse()
        .map_err(|e| handshake_failed("v2 pattern", e))?;
    let prologue = v2_prologue(&cfg.material.salt);
    snow::Builder::new(params)
        .local_private_key(&cfg.static_key.secret)
        .map_err(|e| handshake_failed("v2 static key", e))?
        .psk(3, &cfg.material.key)
        .map_err(|e| handshake_failed("v2 psk", e))?
        .prologue(&prologue)
        .map_err(|e| handshake_failed("v2 prologue", e))?
        .build_responder()
        .map_err(|e| handshake_failed("v2 responder init", e))
}

/// Build the v2 initiator handshake state for one connection.
///
/// Mirror of v2_responder_state: own static key, Argon2id PSK, both the
/// version tag and the salt in the prologue.
pub(crate) fn v2_initiator_state(cfg: &PskV2Config) -> std::io::Result<snow::HandshakeState> {
    let params: snow::params::NoiseParams = NOISE_PATTERN
        .parse()
        .map_err(|e| handshake_failed("v2 pattern", e))?;
    let prologue = v2_prologue(&cfg.material.salt);
    snow::Builder::new(params)
        .local_private_key(&cfg.static_key.secret)
        .map_err(|e| handshake_failed("v2 static key", e))?
        .psk(3, &cfg.material.key)
        .map_err(|e| handshake_failed("v2 psk", e))?
        .prologue(&prologue)
        .map_err(|e| handshake_failed("v2 prologue", e))?
        .build_initiator()
        .map_err(|e| handshake_failed("v2 initiator init", e))
}

/// Perform the server (responder) side of the noise-psk-v2 handshake.
///
/// Same message flow as v1, but three things differ: the responder presents
/// its own static key instead of one derived from the shared passphrase, the
/// Argon2id key replaces the legacy SHA-256, and both peers hash the same
/// version-tagged prologue into the transcript, so a peer that was told a
/// different version or salt fails here rather than completing on weaker
/// terms.
///
/// Returns the transport state and the initiator's static public key, which
/// is the identity a pairing step can pin. A wrong passphrase, a tampered
/// frame or a mismatched prologue all fail before transport state exists, so
/// no partial session is ever handed back.
pub(crate) async fn noise_handshake_responder_v2<S>(
    stream: &mut S,
    cfg: &PskV2Config,
) -> std::io::Result<(snow::TransportState, Option<[u8; 32]>)>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let dur = std::time::Duration::from_secs(crate::PSK_HANDSHAKE_TIMEOUT_SECS);
    // Salt announcement: the per-store salt is public material (it is
    // printed in the startup log), and a client that was never
    // provisioned with it — the tablet holds only the passphrase —
    // cannot derive the Argon2id PSK without it. Announcing it here is
    // what lets own terminals auto-provision v2 with no pairing step.
    // A man in the middle substituting another salt only breaks the
    // handshake: the PSK and prologue both bind the salt, and deriving
    // a matching PSK still requires the passphrase.
    match tokio::time::timeout(dur, write_frame(stream, &cfg.material.salt)).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("v2 salt write")),
    }
    let mut hs = v2_responder_state(cfg)?;
    let mut buf = vec![0u8; NOISE_MAX_FRAME];

    // Message 1: -> e
    let msg1 = match tokio::time::timeout(dur, read_frame(stream)).await {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("v2 msg1 read")),
    };
    if let Err(e) = hs.read_message(&msg1, &mut buf) {
        return Err(handshake_failed("v2 msg1", e));
    }

    // Message 2: <- e ee s es (carries this device's own static key)
    let n = hs
        .write_message(&[], &mut buf)
        .map_err(|e| handshake_failed("v2 msg2", e))?;
    match tokio::time::timeout(dur, write_frame(stream, &buf[..n])).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("v2 msg2 write")),
    }

    // Message 3: -> s es psk3. The Argon2id PSK authenticates the initiator
    // here: a wrong passphrase or a rewritten prologue fails the MAC and the
    // connection is dropped.
    let msg3 = match tokio::time::timeout(dur, read_frame(stream)).await {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("v2 msg3 read")),
    };
    if let Err(e) = hs.read_message(&msg3, &mut buf) {
        return Err(handshake_failed("v2 msg3 (bad PSK or tampering)", e));
    }

    let state = hs
        .into_transport_mode()
        .map_err(|e| handshake_failed("v2 transport switch", e))?;
    let remote = remote_static(&state);
    Ok((state, remote))
}

/// Perform the client (initiator) side of the noise-psk-v2 handshake.
///
/// Sends the v2 selector byte, then message 1 -> e, reads message 2 (the
/// responder's own static key), then sends message 3 with the PSK bound.
/// Returns the transport state and the responder's static public key.
///
/// This initiator never falls back to v1: if the responder answers with a v1
/// handshake, the prologue and PSK differ and the handshake fails. That is
/// deliberate - an automatic retry is exactly what a downgrade attack needs.
#[cfg(test)]
pub(crate) async fn noise_handshake_initiator_v2<S>(
    stream: &mut S,
    cfg: &PskV2Config,
) -> std::io::Result<(snow::TransportState, Option<[u8; 32]>)>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let dur = std::time::Duration::from_secs(crate::PSK_HANDSHAKE_TIMEOUT_SECS);
    match tokio::time::timeout(
        dur,
        tokio::io::AsyncWriteExt::write_all(stream, &[NOISE_V2_MAGIC_BYTE]),
    )
    .await
    {
        Ok(result) => result?,
        Err(_) => return Err(handshake_timeout("v2 selector write")),
    }
    // The responder announces its public per-store salt before message 1
    // (see noise_handshake_responder_v2). A config built for a different
    // salt refuses here instead of failing obscurely in message 2.
    let announced = read_salt_announcement(stream).await?;
    if announced != cfg.material.salt {
        return Err(handshake_failed(
            "v2 salt announcement",
            "responder salt does not match this device's provisioned salt",
        ));
    }
    v2_initiator_messages(stream, cfg).await
}

/// Read the responder's salt announcement frame (exactly
/// [`LAN_PSK_SALT_LEN`] bytes), bounded by the handshake timeout.
async fn read_salt_announcement<S>(stream: &mut S) -> std::io::Result<[u8; LAN_PSK_SALT_LEN]>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let dur = std::time::Duration::from_secs(crate::PSK_HANDSHAKE_TIMEOUT_SECS);
    let frame = match tokio::time::timeout(dur, read_frame(stream)).await {
        Ok(Ok(f)) => f,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("v2 salt read")),
    };
    frame.as_slice().try_into().map_err(|_| {
        handshake_failed(
            "v2 salt announcement",
            format!(
                "expected {LAN_PSK_SALT_LEN} salt bytes, got {}",
                frame.len()
            ),
        )
    })
}

/// Derived v2 material cached across reconnects by a passphrase-only
/// initiator, plus the store salt once it is *proven*.
///
/// The announced salt is public and unauthenticated when it arrives,
/// so deriving Argon2id from whatever salt a responder announces is
/// expensive work (19 MiB, two passes) an unauthenticated fake server
/// can force at reconnect cadence by announcing a fresh salt every
/// time. The cache therefore has two states:
///
/// - **Unproven** (no authenticated session yet): trust-on-first-use.
///   Material is derived once per announced salt and kept even if the
///   handshake then fails, so a same-salt retry never re-derives.
/// - **Proven** ([`Self::mark_proven`], called only after a session
///   proved possession of the derived PSK — a decrypted discovery
///   response, since handshake message 2 does not mix the PSK): the
///   salt is pinned. A different announced salt is refused *before*
///   any derivation, mirroring the salt-mismatch refusal in
///   [`noise_handshake_initiator_v2`]. A legitimately re-provisioned
///   store (new salt) is picked up when the client restarts and the
///   in-memory cache is empty again.
#[derive(Default)]
pub(crate) struct V2InitiatorCache {
    material: Option<std::sync::Arc<PskV2Config>>,
    proven_salt: Option<[u8; LAN_PSK_SALT_LEN]>,
}

impl V2InitiatorCache {
    /// Material for `announced`, deriving Argon2id at most once per
    /// salt and never for a salt that contradicts the proven one.
    pub(crate) fn material_for(
        &mut self,
        passphrase: &str,
        static_secret_hex: &str,
        announced: [u8; LAN_PSK_SALT_LEN],
    ) -> std::io::Result<std::sync::Arc<PskV2Config>> {
        if let Some(proven) = self.proven_salt
            && announced != proven
        {
            return Err(handshake_failed(
                "v2 salt announcement",
                "responder salt does not match the proven store salt; \
                 refusing to derive from an unauthenticated salt",
            ));
        }
        if let Some(cfg) = &self.material
            && cfg.material.salt == announced
        {
            return Ok(cfg.clone());
        }
        let cfg = std::sync::Arc::new(
            PskV2Config::from_stored(passphrase, &hex::encode(announced), static_secret_hex)
                .map_err(|e| handshake_failed("v2 client material", e))?,
        );
        self.material = Some(cfg.clone());
        Ok(cfg)
    }

    /// Pin the current material's salt as proven. Call only after the
    /// peer proved possession of the derived PSK (see type docs);
    /// handshake completion alone proves nothing, because the PSK is
    /// first mixed in message 3, which the initiator sends.
    pub(crate) fn mark_proven(&mut self) {
        if let Some(cfg) = &self.material {
            self.proven_salt = Some(cfg.material.salt);
        }
    }
}

/// Initiator handshake for a client that holds only the passphrase and
/// its own static secret — the tablet shape. The responder announces
/// the public store salt; [`V2InitiatorCache`] decides whether that
/// salt may be derived from at all, so Argon2id runs once per store
/// salt and never per reconnect or per fake-server salt churn. No v1
/// fallback exists.
pub(crate) async fn noise_handshake_initiator_v2_passphrase<S>(
    stream: &mut S,
    passphrase: &str,
    static_secret_hex: &str,
    cache: &mut V2InitiatorCache,
) -> std::io::Result<(snow::TransportState, Option<[u8; 32]>)>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let dur = std::time::Duration::from_secs(crate::PSK_HANDSHAKE_TIMEOUT_SECS);
    match tokio::time::timeout(
        dur,
        tokio::io::AsyncWriteExt::write_all(stream, &[NOISE_V2_MAGIC_BYTE]),
    )
    .await
    {
        Ok(result) => result?,
        Err(_) => return Err(handshake_timeout("v2 selector write")),
    }
    let announced = read_salt_announcement(stream).await?;
    let cfg = cache.material_for(passphrase, static_secret_hex, announced)?;
    v2_initiator_messages(stream, &cfg).await
}

/// Messages 1-3 of the v2 initiator handshake, after the selector and
/// salt announcement have been exchanged.
async fn v2_initiator_messages<S>(
    stream: &mut S,
    cfg: &PskV2Config,
) -> std::io::Result<(snow::TransportState, Option<[u8; 32]>)>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let dur = std::time::Duration::from_secs(crate::PSK_HANDSHAKE_TIMEOUT_SECS);
    let mut hs = v2_initiator_state(cfg)?;
    let mut buf = vec![0u8; NOISE_MAX_FRAME];

    // Message 1: -> e
    let n = hs
        .write_message(&[], &mut buf)
        .map_err(|e| handshake_failed("v2 msg1 write", e))?;
    match tokio::time::timeout(dur, write_frame(stream, &buf[..n])).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("v2 msg1 write")),
    }

    // Message 2: <- e ee s es (the responder's own static key)
    let msg2 = match tokio::time::timeout(dur, read_frame(stream)).await {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("v2 msg2 read")),
    };
    let mut pt = vec![0u8; msg2.len()];
    if let Err(e) = hs.read_message(&msg2, &mut pt) {
        return Err(handshake_failed(
            "v2 msg2 read (wrong version, salt or passphrase)",
            e,
        ));
    }

    // Message 3: -> s es psk3
    let n = hs
        .write_message(&[], &mut buf)
        .map_err(|e| handshake_failed("v2 msg3 write", e))?;
    match tokio::time::timeout(dur, write_frame(stream, &buf[..n])).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(handshake_timeout("v2 msg3 write")),
    }

    let state = hs
        .into_transport_mode()
        .map_err(|e| handshake_failed("v2 transport switch", e))?;
    let remote = remote_static(&state);
    Ok((state, remote))
}

/// Write surface for one authenticated peer session.
///
/// `Plain` preserves the original wire format (newline-delimited JSON).
/// `Noise` wraps each event in one encrypted frame — the frame boundary
/// replaces the newline, so the JSON payload inside a frame carries no
/// trailing `\n`. Events past the transport cap cannot be carried
/// at all; [`PeerTx::can_carry`] is the gate callers check before
/// sending or buffering one.
///
/// A line past the transport cap can never be delivered to this
/// peer — not now, not on replay: a Noise frame caps plaintext at
/// [`NOISE_MAX_FRAME`] minus the 16-byte tag, and a plain line
/// (newline included) at [`PLAIN_MAX_LINE`], which the bounded
/// client reader enforces by dropping the connection. Callers
/// must drop such a line loudly instead of treating it as a
/// transient write failure: buffering it parks an undeliverable
/// line at the head of the replay queue, where every reconnect
/// fails on it before live streaming and the terminal wedges
/// permanently behind one oversized event (a large CRDT batch is
/// the realistic shape).
///
/// Both variants own the connection-level `BufReader` rather than the
/// raw socket: the reader is created once in `handle_peer` before the
/// first byte is read and serves every read on the connection (phase-0
/// selector, phase-1 discovery), so bytes buffered past a newline
/// survive the phase handoff instead of being dropped with a transient
/// reader. Writes go straight to the inner socket via `get_mut()` (tokio
/// `BufReader` does not buffer writes; `get_mut()` just makes the
/// bypass explicit).
pub(crate) enum PeerTx {
    /// Plain reader plus the partial line a cancelled read consumed.
    Plain(BufReader<TcpStream>, Vec<u8>),
    /// Noise reader, transport state, write buffer, and the partial
    /// frame a cancelled read consumed.
    Noise(
        BufReader<TcpStream>,
        snow::TransportState,
        Vec<u8>,
        FrameReadState,
    ),
}

impl PeerTx {
    /// Create a new `Noise` peer transmitter with a pre-allocated reusable buffer (O-L19).
    pub(crate) fn new_noise(stream: BufReader<TcpStream>, state: snow::TransportState) -> Self {
        PeerTx::Noise(
            stream,
            state,
            Vec::with_capacity(1024),
            FrameReadState::default(),
        )
    }

    /// Create a new `Plain` peer transmitter with no partial line.
    pub(crate) fn new_plain(stream: BufReader<TcpStream>) -> Self {
        PeerTx::Plain(stream, Vec::new())
    }

    /// Whether `line` fits this transport at all (see the type
    /// docs): `false` means undeliverable forever, not retryable.
    pub(crate) fn can_carry(&self, line: &str) -> bool {
        match self {
            // The newline send_line appends counts against the cap
            // the bounded reader enforces.
            PeerTx::Plain(..) => line.len() < PLAIN_MAX_LINE,
            PeerTx::Noise(..) => line.len() <= NOISE_MAX_FRAME - 16,
        }
    }

    /// Write one event or heartbeat: a JSON line for plain peers, one
    /// encrypted frame for noise peers.
    pub(crate) async fn send_line(&mut self, line: &str) -> std::io::Result<()> {
        match self {
            PeerTx::Plain(stream, _) => {
                let sock = stream.get_mut();
                sock.write_all(line.as_bytes()).await?;
                sock.write_all(b"\n").await
            }
            PeerTx::Noise(stream, state, write_buf, _) => {
                let needed = line.len() + 32;
                if write_buf.len() < needed {
                    write_buf.resize(needed, 0);
                }
                let n = state
                    .write_message(line.as_bytes(), &mut write_buf[..needed])
                    .map_err(|e| {
                        std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("noise encrypt failed: {e}"),
                        )
                    })?;
                write_frame(stream.get_mut(), &write_buf[..n]).await
            }
        }
    }

    /// Read one incoming message from the peer: a newline-delimited JSON line
    /// for plain peers, or one decrypted frame for noise peers. Returns `None` on EOF.
    ///
    /// Cancellation-safe: partial line/frame progress is retained in
    /// `self`, so the phase-3 `select!` (broadcast/heartbeat winning
    /// over a half-arrived uplink) and the phase-1 discovery deadline
    /// resume the same message on the next call instead of losing its
    /// prefix or desyncing framing.
    pub(crate) async fn read_line(&mut self) -> std::io::Result<Option<String>> {
        match self {
            PeerTx::Plain(reader, partial) => read_bounded_line_partial(reader, partial).await,
            PeerTx::Noise(reader, state, _, frame_state) => {
                let frame = match read_frame_resumable(reader, frame_state).await {
                    Ok(f) => f,
                    Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
                    Err(e) => return Err(e),
                };
                if frame.is_empty() {
                    // A real transport message carries at least the
                    // 16-byte ChaChaPoly tag; a zero-length frame is
                    // protocol garbage, not a clean disconnect.
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "empty noise frame",
                    ));
                }
                let mut out = vec![0u8; frame.len() + 16];
                let n = state.read_message(&frame, &mut out).map_err(|e| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("noise decrypt failed: {e}"),
                    )
                })?;
                let text = std::str::from_utf8(&out[..n])
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?
                    .to_string();
                Ok(Some(text))
            }
        }
    }
}

#[cfg(test)]
#[path = "noise_tests.rs"]
mod tests;
