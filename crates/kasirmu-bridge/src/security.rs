//! Security command bodies (Wave B / B3) — the tauri-free half of
//! `apps/desktop-tauri/src/commands/security.rs`.
//!
//! Key functions: the thread-isolated keyring pipeline ([`with_keyring`](crate::security::with_keyring),
//! kept on `std::thread::spawn` so the platform Secret Service backends'
//! private runtimes are never nested inside an async runtime), the two
//! context-free command bodies ([`get_key_rotation_info`](crate::security::get_key_rotation_info),
//! [`rotate_encryption_key`](crate::security::rotate_encryption_key) — they take no state and no session, exactly as
//! the shell defined them), the pure status/rotation steps, and the
//! session-scoped variants, each consuming a [`BridgeCtx`](crate::ctx::BridgeCtx) for the F-017
//! `security:manage` gate.
//!
//! Gate order and error paths are verbatim ports of the command bodies.
//! Keyring failures land on [`BridgeError::Internal`](crate::error::BridgeError::Internal) because the shell's
//! `From<SecurityError> for AppError` produces exactly that variant and text,
//! so the shim's variant-for-variant remap keeps the wire shape unchanged.

use serde::Serialize;

use kasirmu_core::permissions;
use kasirmu_security::Keyring;
use kasirmu_security::install_key::InstallKeyResolution;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// Key name used for the primary encryption key in the OS keyring.
pub const ENCRYPTION_KEY_NAME: &str = "oz-pos/encryption-key";

/// Response for the key rotation status query.
#[derive(Debug, Serialize, specta::Type)]
pub struct KeyRotationStatus {
    /// Whether a key has been created/rotated at least once.
    pub has_key: bool,
    /// ISO 8601 timestamp of when the current key was created.
    /// `None` if no key exists or timestamp is missing.
    pub created_at: Option<String>,
    /// Number of days since the key was created.
    /// `None` if the key age is unknown.
    pub age_days: Option<i64>,
}

/// Map a keyring failure to the wire shape the shell produced.
///
/// The desktop shell's `From<SecurityError> for AppError` lands on
/// `AppError::Internal(e.to_string())`; this local mirror keeps the exact
/// same variant and message text across the shim's remap.
fn keyring_error(e: kasirmu_security::SecurityError) -> BridgeError {
    BridgeError::Internal(e.to_string())
}

/// Build the platform default keyring with the shell's error text.
fn default_keyring() -> Result<Box<dyn Keyring>, BridgeError> {
    default_keyring_from(kasirmu_security::default_keyring())
}

/// The error mapping behind [`default_keyring`], split out so the
/// unavailable-keyring arm is testable without a platform store: the
/// shell's exact `keyring unavailable: ...` Internal text is the wire
/// shape a caller sees when no keychain exists at all.
fn default_keyring_from(
    built: Result<Box<dyn Keyring>, kasirmu_security::SecurityError>,
) -> Result<Box<dyn Keyring>, BridgeError> {
    built.map_err(|e| BridgeError::Internal(format!("keyring unavailable: {e}")))
}

/// Run a keyring operation outside the Tokio runtime context.
///
/// The Linux Secret Service implementation owns a private Tokio runtime and
/// calls `block_on` for its synchronous [`Keyring`] methods. Running the
/// complete operation on a dedicated OS thread prevents that private runtime
/// from being nested inside Tauri's runtime (including `spawn_blocking`, whose
/// threads still belong to the Tokio runtime).
///
/// `E` stays generic so the shell's `AppError`-typed test adapter and the
/// bridge's own `BridgeError` bodies share one implementation
/// (`AppError: From<BridgeError>` via the authz seam).
///
/// # Errors
///
/// Returns the caller's error type: the mapped `create`/`operation` failure,
/// or the worker-stop error when the one-shot receiver is dropped.
pub async fn with_keyring<T, E, C, F>(create: C, operation: F) -> Result<T, E>
where
    T: Send + 'static,
    E: From<BridgeError> + Send + 'static,
    C: FnOnce() -> Result<Box<dyn Keyring>, E> + Send + 'static,
    F: FnOnce(&dyn Keyring) -> Result<T, E> + Send + 'static,
{
    let (sender, receiver) = tokio::sync::oneshot::channel();

    std::thread::spawn(move || {
        let result = (|| {
            let keyring = create()?;
            operation(keyring.as_ref())
        })();

        // The command may be cancelled while the keyring operation is still
        // running; in that case there is no receiver left to notify.
        let _ = sender.send(result);
    });

    receiver.await.map_err(|_| {
        E::from(BridgeError::Internal(
            "keyring worker stopped unexpectedly".into(),
        ))
    })?
}

/// Read the rotation status off an open keyring (pure, synchronous).
///
/// # Errors
///
/// Returns the keyring failure mapped through the shell's wire shape.
pub fn key_rotation_status(keyring: &dyn Keyring) -> Result<KeyRotationStatus, BridgeError> {
    let created_at: Option<String> = keyring
        .key_created_at(ENCRYPTION_KEY_NAME)
        .map_err(keyring_error)?;

    let age_days = created_at.as_ref().and_then(|ts| {
        let created = chrono::DateTime::parse_from_rfc3339(ts).ok()?;
        let now = chrono::Utc::now();
        let duration = now.signed_duration_since(created);
        Some(duration.num_days())
    });

    Ok(KeyRotationStatus {
        has_key: keyring
            .get_secret(ENCRYPTION_KEY_NAME)
            .map_err(keyring_error)?
            .is_some_and(|secret| !secret.trim().is_empty()),
        created_at,
        age_days,
    })
}

/// Rotate the encryption key on an open keyring (pure, synchronous).
fn rotate_key(keyring: &dyn Keyring) -> Result<kasirmu_security::RotationInfo, BridgeError> {
    let info = keyring
        .rotate_key(ENCRYPTION_KEY_NAME)
        .map_err(keyring_error)?;

    tracing::info!(
        key_name = %info.key_name,
        created_at = %info.created_at,
        "encryption key rotated successfully"
    );

    Ok(info)
}

/// Get the current key rotation status (key age, creation timestamp).
///
/// Returns the status without exposing the key material itself. Takes no
/// context: the shell command was session-free by design and stays that way.
pub async fn get_key_rotation_info() -> Result<KeyRotationStatus, BridgeError> {
    get_key_rotation_info_with(default_keyring).await
}

/// [`get_key_rotation_info`] with the keyring builder injected, so the
/// door itself (not only its pure step) runs in tests: the real builder
/// reaches the platform keychain, which blocks in an unsigned macOS
/// test binary.
async fn get_key_rotation_info_with<C>(create: C) -> Result<KeyRotationStatus, BridgeError>
where
    C: FnOnce() -> Result<Box<dyn Keyring>, BridgeError> + Send + 'static,
{
    with_keyring(create, key_rotation_status).await
}

/// Rotate (re-generate) the encryption key.
///
/// Generates a new random 256-bit AES key, archives the previous key,
/// and stores the creation timestamp. Returns the
/// [`kasirmu_security::RotationInfo`] with the new key's metadata. Takes no
/// context, exactly as the shell command.
pub async fn rotate_encryption_key() -> Result<kasirmu_security::RotationInfo, BridgeError> {
    rotate_encryption_key_with(default_keyring).await
}

/// [`rotate_encryption_key`] with the keyring builder injected: a test
/// must never rotate the operator's real key to prove the door works.
async fn rotate_encryption_key_with<C>(
    create: C,
) -> Result<kasirmu_security::RotationInfo, BridgeError>
where
    C: FnOnce() -> Result<Box<dyn Keyring>, BridgeError> + Send + 'static,
{
    with_keyring(create, rotate_key).await
}

/// Session-scoped variant of [`get_key_rotation_info`].
///
/// Gate order mirrors the command body: resolve the session, then enforce
/// `security:manage` scope-aware against the global identity DB.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token and
/// [`BridgeError::PermissionDenied`] without `security:manage`.
pub async fn get_key_rotation_info_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<KeyRotationStatus, BridgeError> {
    get_key_rotation_info_scoped_with(ctx, session_token, get_key_rotation_info()).await
}

/// The scoped status door with the keyring door injected as a future:
/// the gate order (session, then `security:manage`, then the keyring)
/// is the contract, and a passing gate must be provable without
/// touching the platform keychain. The future is only polled after
/// both gates pass, so a refusal never runs the door.
async fn get_key_rotation_info_scoped_with<F>(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    door: F,
) -> Result<KeyRotationStatus, BridgeError>
where
    F: std::future::Future<Output = Result<KeyRotationStatus, BridgeError>>,
{
    let session = ctx.resolve_session(session_token)?;
    // F-017: key age/state is crypto-compliance data — explicit permission.
    ctx.require_session_permission(&session, permissions::SECURITY_MANAGE)
        .await?;
    door.await
}

/// Session-scoped variant of [`rotate_encryption_key`].
///
/// Gate order mirrors the command body: resolve the session, then enforce
/// `security:manage` scope-aware against the global identity DB.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token and
/// [`BridgeError::PermissionDenied`] without `security:manage`.
pub async fn rotate_encryption_key_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<kasirmu_security::RotationInfo, BridgeError> {
    rotate_encryption_key_scoped_with(ctx, session_token, rotate_encryption_key()).await
}

/// The scoped rotate door with the keyring door injected as a future,
/// for the same reason as [`get_key_rotation_info_scoped_with`]: the
/// wildcard-passing leg must not rotate a real key from a test.
async fn rotate_encryption_key_scoped_with<F>(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    door: F,
) -> Result<kasirmu_security::RotationInfo, BridgeError>
where
    F: std::future::Future<Output = Result<kasirmu_security::RotationInfo, BridgeError>>,
{
    let session = ctx.resolve_session(session_token)?;
    // F-017: rotating the at-rest key invalidates every archived key —
    // crypto administration — sensitive key, explicit permission.
    ctx.require_session_permission(&session, permissions::SECURITY_MANAGE)
        .await?;
    door.await
}

/// Install the per-install at-rest key for this process (C1 slice S2b-2b).
///
/// Reads the keychain entry `oz-pos/at-rest-key.v1` (or generates it, once, on a
/// durable keyring) and hands the secret to `kasirmu_crypto::set_install_key`, so
/// every at-rest derivation in this process uses it. Call this **before the first
/// credential is decrypted**; see the ordering note below.
///
/// # Synchronous on purpose
///
/// This is a boot-path call and Tauri's `.setup()` closure is synchronous, so
/// there is no async context to await in and none to nest a keyring backend's
/// private runtime inside. It therefore does the same thing
/// [`with_keyring`] does — run the keyring
/// operation on a dedicated OS thread — but by spawning and joining directly
/// rather than through a oneshot channel. Calling `block_on` from the setup
/// closure would be the alternative and is deliberately avoided: it would enter
/// the runtime the Linux Secret Service backend must stay out of.
///
/// # This never fails boot, deliberately
///
/// A missing or unusable keychain is not an error here, because the whole feature
/// is opt-in: with no key installed the six at-rest families derive exactly as
/// they did before the seam existed (hazard H2). Every outcome is reported as a
/// plain [`InstallKeyOutcome`] so the boot path can log it, and none of them is
/// fatal. Making any of them fatal would stop a machine that worked yesterday
/// from starting today.
///
/// # The H3 refusal is why this returns an outcome rather than a bool
///
/// `resolve_install_key` refuses to generate a key on a non-durable keyring (the
/// in-memory fallback, which starts empty every boot). That refusal must be
/// visible and distinct from "the keychain had nothing and we made one", because
/// they mean opposite things to an operator.
///
/// # Ordering rule (do not move this call later)
///
/// The key must be installed **before the first decrypt of a portable credential**,
/// or that read uses the legacy derivation and, on an install that already has
/// keyed rows, returns a decryption failure for data that is intact. Installing it
/// late is therefore worse than not installing it at all. The desktop shell calls
/// this in its `setup` closure ahead of `AppState::new`.
pub fn install_at_rest_key() -> InstallKeyOutcome {
    install_at_rest_key_with(
        kasirmu_security::default_keyring,
        kasirmu_crypto::set_install_key,
        kasirmu_crypto::set_previous_install_key,
        kasirmu_crypto::require_confidential_at_rest_writes,
    )
}

/// [`install_at_rest_key`] with the keyring builder and the
/// process-global setters injected.
///
/// The real builder reaches the platform keychain (which blocks in an
/// unsigned macOS test binary) and the real setters write `OnceLock`
/// slots that cannot be undone, so neither can run in a test. This
/// seam keeps both fake while everything between them — the worker
/// thread, the join, the resolution, the outcome mapping — runs for
/// real, which is the part a boot regression would break.
fn install_at_rest_key_with<C>(
    create: C,
    install_current: impl FnOnce([u8; 32]) -> bool,
    install_previous: impl FnOnce([u8; 32]) -> bool,
    require_confidential: impl FnOnce(),
) -> InstallKeyOutcome
where
    C: FnOnce() -> Result<Box<dyn Keyring>, kasirmu_security::SecurityError> + Send + 'static,
{
    // The worker's result type. `InstallKeyOutcome` is not `Send`-constrained by
    // anything but is a plain enum, so it crosses the join boundary fine.
    let worker = std::thread::spawn(
        move || -> Result<(InstallKeyResolution, Option<[u8; 32]>), String> {
            let keyring = create().map_err(|e| e.to_string())?;
            resolve_at_rest_keys(keyring.as_ref())
        },
    );

    install_at_rest_key_from(
        join_install_worker(worker),
        install_current,
        install_previous,
        require_confidential,
    )
}

/// What the install worker resolves: the current key, the parked
/// outgoing key if a rotation is in flight, or the reason neither
/// could be read.
type InstallKeyResolutionPair = Result<(InstallKeyResolution, Option<[u8; 32]>), String>;

/// Join the install worker, mapping a panic to the unavailable reason.
///
/// A panicked worker must not take the boot path down with it: the whole
/// point of [`install_at_rest_key`] is that no keychain outcome is fatal.
/// Split out so the panic arm is reachable from a test — the real worker
/// only panics inside a platform keychain call.
fn join_install_worker(
    worker: std::thread::JoinHandle<InstallKeyResolutionPair>,
) -> InstallKeyResolutionPair {
    match worker.join() {
        Ok(result) => result,
        Err(_) => Err("the keychain worker thread panicked".to_string()),
    }
}

/// Turn a resolved key pair into the boot outcome, installing through
/// the injected process-global setters.
///
/// Split out from [`install_at_rest_key`] because the setters write
/// process-global `OnceLock` slots: driving the real ones from a unit
/// test would change the at-rest derivation for every sibling case in
/// the binary, and could not be undone. The ordering and the
/// fail-loud arms are the contract here, and both are observable
/// through the injected setters:
///
/// - the parked (previous) key installs FIRST, so both slots are
///   populated before any decrypt runs; it is a READ candidate only —
///   `portable_key` never consults it — so a write still always uses
///   the current key;
/// - an unavailable or refused resolution arms
///   `require_confidential_at_rest_writes`, so new credential writes
///   refuse the public-constant derivation instead of silently
///   downgrading.
fn install_at_rest_key_from(
    resolved: InstallKeyResolutionPair,
    install_current: impl FnOnce([u8; 32]) -> bool,
    install_previous: impl FnOnce([u8; 32]) -> bool,
    require_confidential: impl FnOnce(),
) -> InstallKeyOutcome {
    use kasirmu_security::install_key::InstallKeySource as SecSource;

    let (current, previous) = match resolved {
        Ok(pair) => pair,
        Err(reason) => {
            require_confidential();
            return InstallKeyOutcome::Unavailable(reason);
        }
    };

    if let Some(secret) = previous {
        let installed_now = install_previous(secret);
        tracing::warn!(
            installed_now,
            "at-rest key rotation in flight: the outgoing key is parked and installed as a read \
             candidate; rows under it stay readable until `oz rekey` completes and retires it"
        );
    }

    match current {
        InstallKeyResolution::Ready { secret, source } => {
            // `set_install_key` returning false means another boot path already
            // installed this key — the documented non-failure (see its doc).
            let installed_now = install_current(secret);
            InstallKeyOutcome::Ready {
                installed_now,
                source: match source {
                    SecSource::Loaded => InstallKeySource::Loaded,
                    SecSource::Generated => InstallKeySource::Generated,
                    // `InstallKeySource` is `#[non_exhaustive]` upstream, so a new
                    // arm must not break this build. Treat an unknown origin as
                    // `Generated`: that is the arm telling an operator the key did
                    // not pre-exist, which is the more cautious reading.
                    _ => InstallKeySource::Generated,
                },
            }
        }
        InstallKeyResolution::RefusedNonDurableKeyring => {
            // Fail loud, not silent: new credential writes refuse the
            // public-constant derivation until a durable keyring works.
            require_confidential();
            InstallKeyOutcome::RefusedNonDurableKeyring
        }
    }
}

/// Resolve BOTH at-rest keys from `keyring`: the current one, and the OUTGOING key
/// parked by an in-flight rotation if there is one (C1 slice S2c).
///
/// Split out from [`install_at_rest_key`] so the resolution is testable without
/// touching the process-global key slots: installing one in the unit-test binary
/// would change the derivation for every sibling case, which is why the crypto
/// crate's own tests drive the injectable cores instead.
///
/// A malformed entry in either slot is an error, not a `None`: the parked key may
/// be the only thing that reads rows the sweep has not reached.
fn resolve_at_rest_keys(keyring: &dyn Keyring) -> InstallKeyResolutionPair {
    let current =
        kasirmu_security::install_key::resolve_install_key(keyring).map_err(|e| e.to_string())?;
    let previous = kasirmu_security::install_key::resolve_previous_install_key(keyring)
        .map_err(|e| e.to_string())?;
    Ok((current, previous))
}

/// How [`install_at_rest_key`] resolved, for the caller to log.
///
/// A plain data type rather than a `Result`, because **no arm is a failure the
/// caller should propagate**: each one leaves the process on a well-defined
/// derivation, and the operator-facing decision is what to log, not whether to
/// abort.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum InstallKeyOutcome {
    /// A key is installed. `installed_now` is false when a previous boot path
    /// had already installed it (not an error).
    Ready {
        /// Whether this call performed the install.
        installed_now: bool,
        /// Whether the key was read from the keychain or freshly generated.
        source: InstallKeySource,
    },
    /// No key was generated because the keyring is not durable (hazard H3).
    /// The process stays on the previous derivation.
    RefusedNonDurableKeyring,
    /// The keychain could not be read or written. The process stays on the
    /// previous derivation. Carries the reason for the log, never key material.
    Unavailable(String),
}

/// Whether a per-install at-rest key was loaded or generated.
///
/// Mirrors `kasirmu_security::InstallKeySource` so a caller of this bridge
/// function does not have to import the security crate, and so the mapping is
/// exhaustive here (where the source enum is non-exhaustive upstream).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKeySource {
    /// The keychain already held a usable key.
    Loaded,
    /// No entry existed and a fresh key was generated and stored.
    Generated,
}

#[cfg(test)]
#[path = "security_tests.rs"]
mod tests;
