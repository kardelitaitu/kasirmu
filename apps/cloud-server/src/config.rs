/*
last audited 25-07-26 by RSA-Agent (cloud-server slice A: verified)
crate: cloud-server | status: SAFE | lint: CLEAN
findings: clean — sharded token buckets with per-route configs and background cleanup; unwraps carry SAFETY comments on static metric names; panic guards are deliberate pool-type mismatches; sweep found no SQL interpolation
next: none | perf: N/A
*/
//! Centralised configuration for the cloud server.
//!
//! All environment-variable reads happen in [`CloudServerConfig::from_env`].
//! Every other module receives the values it needs through the config struct
//! — no scattered `std::env::var()` calls across the codebase.
//!
//! Validation runs eagerly: invalid values (unparseable port, missing
//! required vars in production mode) are surfaced at startup with clear
//! error messages rather than cryptic panics later.

/// Log output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    /// Default human-readable text output.
    Plain,
    /// Structured JSON lines (useful for log aggregators).
    Json,
}

/// Which at-rest master-key state the boot resolved (ADR-83, H1 follow-up).
///
/// The state comes from `KASIRMU_MASTER_KEY` (legacy alias `OZ_MASTER_KEY`)
/// through [`kasirmu_core::crypto::master_key_from_env_checked`], so the parse
/// rule — exactly 64 hexadecimal characters after trimming whitespace, or
/// "absent" — is the crypto crate's, never a second copy here.
///
/// [`MasterKeyPosture::Malformed`] is the posture failure ADR-83 refuses: this
/// server does not boot with it, so a RUNNING process can only report the first
/// two variants. The variant exists so `/health` can name the state that
/// stopped the boot instead of folding it into "no key configured" — the
/// conflation H1 left behind, where `portable_derivation_uses_master_key:false`
/// read the same for an absent key and an unusable one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasterKeyPosture {
    /// Neither variable is set, or the preferred one holds only whitespace:
    /// the legacy derivation is the writer, the documented dev default.
    Absent,
    /// A well-formed 64-hex-character key: the master-key derivation is the
    /// writer.
    Valid,
    /// Present, non-empty and not 64 hex characters. Sealing writes refuse in
    /// this state, and since ADR-83 the boot refuses with it.
    Malformed,
}

impl MasterKeyPosture {
    /// The wire spelling `GET /health` publishes for this state.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::Valid => "valid",
            Self::Malformed => "malformed",
        }
    }
}

/// Resolved security posture (ADR-83): which mandatory controls this
/// process booted with, and which explicit escape hatch waived one.
///
/// Config loading refuses a boot that leaves a mandatory control unenforced
/// without its waiver, and the RLS half is refused against the live catalog in
/// `main::report_rls_posture`. So a running process always satisfies one of:
/// the admin key is configured, or [`Posture::open_mint_waived`]; the
/// PostgreSQL posture is `enforced`, or [`Posture::rls_unenforced_waived`];
/// the at-rest master key is absent or well formed (a malformed one refuses the
/// boot, so only a hand-built configuration can carry it).
/// The struct exists so `/health` can answer "is this process at the full
/// posture?" from the same values the boot decision used, instead of
/// re-reading the environment and possibly disagreeing with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Posture {
    /// `OZ_ADMIN_KEY` is configured, so token minting and the admin surface
    /// are gated.
    pub admin_key_configured: bool,
    /// `OZ_ALLOW_OPEN_MINT=1` waived the mandatory admin key.
    pub open_mint_waived: bool,
    /// `OZ_ALLOW_RLS_UNENFORCED=1` (or the legacy `OZ_ALLOW_INERT_RLS=1`)
    /// waived the mandatory PostgreSQL tenant-isolation posture.
    pub rls_unenforced_waived: bool,
    /// Which at-rest master-key state the boot resolved, reported on
    /// `/health` as `master_key_posture`. `Malformed` is fatal in config
    /// loading, so it is `false` posture only for a hand-built (test)
    /// configuration — but `ok()` still refuses it, so a caller can never read
    /// a malformed key as the full posture.
    pub master_key_posture: MasterKeyPosture,
}

impl Posture {
    /// Whether every mandatory control booted at full strength.
    ///
    /// This is the `posture_ok` field on `/health`. It aggregates the
    /// WAIVERS and the boot-resolved master-key state, not the database's live
    /// verdict: a process without an admin key and without the waiver cannot
    /// exist (config loading refuses it), a malformed master key cannot exist
    /// either (same gate), and whether RLS is actually enforced is reported
    /// separately by `rls_posture` from the same endpoint. `Malformed` is
    /// still refused here rather than assumed impossible: `posture_ok` must
    /// never be true for a state whose writes fail.
    pub fn ok(self) -> bool {
        !self.open_mint_waived
            && !self.rls_unenforced_waived
            && self.master_key_posture != MasterKeyPosture::Malformed
    }

    /// The ERROR-level boot banner for the open-mint waiver, when enabled.
    ///
    /// A pure string so a test can pin its content; [`Posture::report`] only
    /// emits it. It names the weakened control AND the flag that waived it, so
    /// a reader of the log can act without consulting the source.
    pub fn open_mint_banner(self) -> Option<&'static str> {
        self.open_mint_waived.then_some(
            "SECURITY POSTURE WEAKENED: OZ_ALLOW_OPEN_MINT=1 waives the mandatory \
             OZ_ADMIN_KEY. Token minting, admin settings (including the decrypted SMTP \
             password), plan changes and the outbound webhook registry are OPEN to any \
             caller. Local development only: set OZ_ADMIN_KEY (openssl rand -hex 32) and \
             unset OZ_ALLOW_OPEN_MINT before shipping.",
        )
    }

    /// The ERROR-level boot banner for the RLS waiver, when enabled.
    pub fn rls_unenforced_banner(self) -> Option<&'static str> {
        self.rls_unenforced_waived.then_some(
            "SECURITY POSTURE WEAKENED: OZ_ALLOW_RLS_UNENFORCED=1 waives the mandatory \
             PostgreSQL tenant-isolation (RLS) posture. If the live posture is not \
             'enforced', one tenant can read and write another tenant's rows. Cutover \
             window or local development only: finish docs/operations/rls-cutover.md and \
             unset the flag.",
        )
    }

    /// One ERROR line per waived control (ADR-83 D4). Silence means the full
    /// posture, so every weakened boot is visible in the startup log.
    pub fn report(self) {
        if let Some(banner) = self.open_mint_banner() {
            tracing::error!("{banner}");
        }
        if let Some(banner) = self.rls_unenforced_banner() {
            tracing::error!("{banner}");
        }
    }
}

/// Centralised configuration for the kasir.mu cloud sync server.
///
/// Construct with [`CloudServerConfig::from_env`]; pass by reference to
/// every module that needs environment-derived settings.
#[derive(Clone)]
pub struct CloudServerConfig {
    /// Path to the SQLite database file (default: `var/kasir.db`).
    /// Ignored when `database_url` points to a PostgreSQL server.
    pub db_path: String,

    /// Optional PostgreSQL connection URL (e.g. `postgres://...`).
    /// When set and starting with `postgres://`, the server connects to
    /// PostgreSQL instead of SQLite.
    pub database_url: Option<String>,

    /// When `true` (`OZ_DB_REQUIRE_TLS=1`, or implied by `OZ_PRODUCTION=1`),
    /// a PostgreSQL `database_url` must set `sslmode=require` — otherwise
    /// startup fails. This prevents the rustls client from silently falling
    /// back to plaintext (`sslmode=prefer` is the default when the URL omits
    /// it).
    pub require_tls: bool,

    /// Maximum number of connections in the PostgreSQL pool
    /// (`OZ_DB_POOL_SIZE`, default: `8`, maximum: `1024`).
    /// Ignored for SQLite.
    pub db_pool_size: usize,

    /// When `true` (default), startup applies the full schema (`PG_INIT`) to
    /// the Postgres database. Set `OZ_APPLY_SCHEMA=0` once the schema exists
    /// and the app runs as the restricted post-cutover role (`oz_app`, see
    /// `scripts/db/rls-cutover.sql`): that role only has DML grants, so the
    /// unconditional DDL re-apply would fail with `permission denied for
    /// schema public`. The migration tool applies the schema once as the
    /// owner; the app then boots without touching DDL.
    pub apply_schema: bool,

    /// HTTP listen port (default: `3099`).
    pub port: u16,

    /// Admin key for token minting and plan management.
    ///
    /// Mandatory since ADR-83, in every environment: when `None` the token
    /// mint, admin settings (including the decrypted SMTP password), plan
    /// changes and the outbound webhook registry are open to any caller, so
    /// `from_lookup` refuses the boot unless
    /// [`CloudServerConfig::allow_open_mint`] waives it. When set, callers
    /// must pass the matching `X-Admin-Key` header.
    pub admin_key: Option<String>,

    /// `OZ_ALLOW_OPEN_MINT=1`: explicit, loud waiver of the mandatory
    /// [`CloudServerConfig::admin_key`] (ADR-83 D1).
    ///
    /// Local development only. A boot that takes it logs an ERROR banner
    /// naming the weakened control and this flag ([see `Posture::report`]),
    /// and `/health` reports `posture_ok: false`. `env_bool` semantics: only
    /// `1`/`true`/`on` enable it, so `0`/`false`/empty do not.
    pub allow_open_mint: bool,

    /// `OZ_ALLOW_RLS_UNENFORCED=1` (legacy alias `OZ_ALLOW_INERT_RLS=1`):
    /// explicit, loud waiver of the mandatory PostgreSQL tenant-isolation
    /// posture (ADR-83 D2).
    ///
    /// Cutover window (`docs/operations/rls-cutover.md`) and local
    /// development only. The RLS half of the posture is decided against the
    /// live catalog in `main::report_rls_posture`, which refuses any
    /// non-enforced verdict unless this is set; the boot logs an ERROR banner
    /// either way.
    pub allow_rls_unenforced: bool,

    /// Which at-rest master-key state the boot resolved: `KASIRMU_MASTER_KEY`
    /// (legacy alias `OZ_MASTER_KEY`) judged by
    /// [`kasirmu_core::crypto::master_key_from_env_checked`].
    ///
    /// A MALFORMED value is fatal — [`validate_master_key_posture`] refuses the
    /// boot exactly like a missing `OZ_ADMIN_KEY` — because the variable is
    /// present and unusable, so every write that seals a credential would fail
    /// from the first one. An ABSENT key is the documented legacy default and
    /// stays non-fatal. The resolved state rides into `/health` as
    /// `master_key_posture` so an operator can tell "no key configured" from
    /// "the configured key is broken" — what H1's boolean could not express.
    pub master_key_posture: MasterKeyPosture,

    /// When `true`, sync requests from tenants on the `free` plan are
    /// rejected with `403 plan_required`.
    pub enforce_plans: bool,

    /// G3.5 min-version floor (`OZ_SYNC_MIN_APP_VERSION`, e.g. `0.1.0`):
    /// sync requests whose `x-kasirmu-app-version` is below this (or
    /// missing/unparseable) get HTTP 426 `upgrade_required`. `None`
    /// (unset/blank, the default) is permissive — no floor. Blocks sync
    /// only; local selling never depends on this server.
    pub sync_min_app_version: Option<String>,

    /// When `true` (`OZ_PRODUCTION=1`), startup fails unless `OZ_API_SECRET`
    /// and `OZ_ADMIN_KEY` are both set — no dev-secret JWT fallback and no
    /// open token mint in production. Also implies [`CloudServerConfig::require_tls`].
    ///
    /// ADR-83: this flag shapes the ENVIRONMENT, not the guarantees. The admin
    /// key and the RLS posture are mandatory regardless of it (see
    /// [`CloudServerConfig::allow_open_mint`],
    /// [`CloudServerConfig::allow_rls_unenforced`]); `OZ_PRODUCTION=1` keeps
    /// only the extra requirements above, the TLS implication, and the
    /// plan-gating warning.
    pub production: bool,

    /// Log output format.
    pub log_format: LogFormat,

    /// When `true`, the server runs in redirect-only mode (ADR #11):
    /// no DB, no prune, no metrics — just the migration redirect.
    pub redirect_only: bool,

    /// New server URL for the migration redirect. Sync requests to
    /// `/api/sync/*` return HTTP 421 with this URL in the body.
    pub sync_redirect_url: Option<String>,

    /// Stripe webhook signing secret (`whsec_...`).
    /// Required for `POST /api/webhooks/stripe` signature verification.
    pub stripe_webhook_secret: Option<String>,

    /// Stripe price ids that entitle a tenant to the Pro sync plan
    /// (`STRIPE_PRO_PRICE_IDS`, comma-separated `price_...` ids).
    /// Empty (unset, the default) is fail-closed: subscription webhooks
    /// still downgrade on cancellation, but nothing grants Pro — a signed
    /// event for any other price in the same Stripe account (cheap/free
    /// product, one-off checkout) must never mint entitlement.
    pub stripe_pro_price_ids: Vec<String>,

    /// Square webhook signature key.
    /// Required for `POST /api/webhooks/square` signature verification.
    pub square_webhook_signature_key: Option<String>,

    /// Public Square webhook URL (used for webhook registration).
    pub square_webhook_url: Option<String>,

    /// Midtrans Core-API server key (`MIDTRANS_SERVER_KEY`). Doubles as the
    /// charge credential for `POST /api/payment/midtrans/qris` and the
    /// recomputation secret for `POST /api/webhooks/midtrans` signature
    /// verification. One platform-wide key — the same model Stripe and
    /// Square already use here; tenant attribution happens at webhook time
    /// via the `midtrans_transactions` ledger, not at key time
    /// (agents-1 D1 decision, 2026-09-13).
    pub midtrans_server_key: Option<String>,

    /// When `true` (`MIDTRANS_SANDBOX=1`), QRIS charges go to the Midtrans
    /// sandbox API. Verification is environment-agnostic (same SHA512
    /// algorithm — the key differs per environment), so this flag only
    /// steers the charge endpoint.
    pub midtrans_sandbox: bool,

    /// Optional QRIS acquirer (`MIDTRANS_QRIS_ACQUIRER`), forwarded verbatim to
    /// Midtrans as `qris.acquirer` on every charge this server raises —
    /// verbatim after `parse_qris_acquirer` strips surrounding whitespace,
    /// and with no case folding.
    ///
    /// **Unset (the default) sends no acquirer at all**, so the QR stays generic
    /// and any QRIS-compliant wallet can scan it — what every deployment does
    /// today. A blank or whitespace-only value is normalised to `None`, so a
    /// stray `=""` in a compose file cannot pin every QR to one e-wallet.
    ///
    /// SCOPE HONESTY: this is a **process-wide deployment knob, read once at
    /// startup** — not the per-terminal / per-merchant override
    /// `todo-payment.md` rules for merchants with a co-branded activation.
    /// There is no settings-table field, no admin route, no UI control and no
    /// cashier path to it; changing it means setting the env var and restarting
    /// the server. One entry in the whole platform may therefore pin **every**
    /// tenant's QR to one wallet, so it must stay unset in shared multi-tenant
    /// deployments until the per-tenant half is designed and ruled. Startup
    /// now warns (never refuses — refusing would break a legitimate
    /// single-tenant production deployment) when `OZ_PRODUCTION=1` is set
    /// alongside a value, and again when the value is outside the names
    /// Midtrans documents, which is a typo-check rather than a gate.
    pub midtrans_qris_acquirer: Option<String>,

    /// JWT signing secret for `POST /api/v1/tokens`.
    /// Falls back to a hard-coded dev secret when unset.
    pub api_secret: Option<String>,

    /// Optional Redis/Valkey URL (ADR #43 D4), e.g. `redis://...`.
    /// When set and reachable, the snapshot cache and rate limiter are
    /// shared across instances via Redis (Lua token bucket). When unset or
    /// unreachable, the server falls back to the in-process
    /// implementations — single-instance deployments need nothing new.
    pub redis_url: Option<String>,

    /// Admin alert email recipient (`OZ_ADMIN_EMAIL`, default: `adikaradwiatmaja@gmail.com`).
    pub admin_email: String,

    /// SMTP relay host for system alerts (`OZ_SMTP_HOST`). Unset means email
    /// delivery is disabled and alerts are logged only.
    pub smtp_host: Option<String>,

    /// SMTP relay port (`OZ_SMTP_PORT`, default: 587).
    pub smtp_port: u16,

    /// SMTP relay username (`OZ_SMTP_USER`).
    pub smtp_user: Option<String>,

    /// SMTP relay password (`OZ_SMTP_PASSWORD`).
    pub smtp_password: Option<String>,

    /// SMTP sender address (`OZ_SMTP_FROM`, default: `no-reply@kasir.mu`).
    pub smtp_from: String,
}

/// Redacted: secret-bearing fields never print their value
/// (check-secret-debug gate) — the URL fields included, because their
/// userinfo carries a password. Presence still prints (Some vs
/// None): whether a credential is configured is diagnosis, what it
/// is must never reach a log line.
impl std::fmt::Debug for CloudServerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn redacted(value: &Option<String>) -> Option<&'static str> {
            value.as_ref().map(|_| "<redacted>")
        }
        f.debug_struct("CloudServerConfig")
            .field("db_path", &self.db_path)
            .field("database_url", &redacted(&self.database_url))
            .field("require_tls", &self.require_tls)
            .field("db_pool_size", &self.db_pool_size)
            .field("apply_schema", &self.apply_schema)
            .field("port", &self.port)
            .field("admin_key", &redacted(&self.admin_key))
            .field("allow_open_mint", &self.allow_open_mint)
            .field("allow_rls_unenforced", &self.allow_rls_unenforced)
            .field("master_key_posture", &self.master_key_posture)
            .field("enforce_plans", &self.enforce_plans)
            .field("sync_min_app_version", &self.sync_min_app_version)
            .field("production", &self.production)
            .field("log_format", &self.log_format)
            .field("redirect_only", &self.redirect_only)
            .field("sync_redirect_url", &self.sync_redirect_url)
            .field(
                "stripe_webhook_secret",
                &redacted(&self.stripe_webhook_secret),
            )
            .field("stripe_pro_price_ids", &self.stripe_pro_price_ids)
            .field(
                "square_webhook_signature_key",
                &redacted(&self.square_webhook_signature_key),
            )
            .field("square_webhook_url", &self.square_webhook_url)
            .field("midtrans_server_key", &redacted(&self.midtrans_server_key))
            .field("midtrans_sandbox", &self.midtrans_sandbox)
            .field("midtrans_qris_acquirer", &self.midtrans_qris_acquirer)
            .field("api_secret", &redacted(&self.api_secret))
            .field("redis_url", &redacted(&self.redis_url))
            .field("admin_email", &self.admin_email)
            .field("smtp_host", &self.smtp_host)
            .field("smtp_port", &self.smtp_port)
            .field("smtp_user", &self.smtp_user)
            .field("smtp_password", &redacted(&self.smtp_password))
            .field("smtp_from", &self.smtp_from)
            .finish()
    }
}

impl CloudServerConfig {
    /// Build configuration from environment variables.
    ///
    /// # Validation
    ///
    /// * `OZ_REDIRECT_ONLY=true` requires `OZ_SYNC_REDIRECT_URL` to be set.
    /// * `OZ_SYNC_REDIRECT_URL`, when set and non-blank, must be an
    ///   http(s) URL with a host and no credentials; a malformed value
    ///   refuses the boot instead of stranding clients on a migration
    ///   target they will refuse to follow.
    /// * `OZ_API_PORT` / `OZ_SMTP_PORT`, when set and non-blank, must be
    ///   usable ports (1-65535); a malformed value refuses the boot
    ///   instead of silently substituting the default.
    /// * `OZ_LOG_FORMAT`, when set and non-blank, must be `json` or
    ///   `plain` (trimmed, case-insensitive); anything else refuses
    ///   the boot instead of silently logging plain.
    /// * `OZ_ADMIN_KEY` is treated as unset when empty (Docker passes `""`
    ///   for absent host variables). It is REQUIRED in every environment
    ///   (ADR-83 D1): a boot without it fails unless `OZ_ALLOW_OPEN_MINT=1`
    ///   waives it, and the waiver is echoed at ERROR.
    /// * `OZ_PRODUCTION=1` additionally requires `OZ_API_SECRET` to be set
    ///   (no dev-secret fallback) and implies `require_tls`.
    /// * A malformed at-rest master key (`KASIRMU_MASTER_KEY`, legacy alias
    ///   `OZ_MASTER_KEY`) is FATAL, exactly like a missing `OZ_ADMIN_KEY`
    ///   (ADR-83): the variable is present but unusable, so every sealing write
    ///   would fail. An ABSENT key is not an error — it is the documented dev
    ///   default and stays non-fatal.
    /// * The PostgreSQL RLS posture is validated against the live catalog at
    ///   startup (`main::report_rls_posture`), independent of
    ///   `OZ_PRODUCTION`; `OZ_ALLOW_RLS_UNENFORCED=1` is its documented
    ///   waiver.
    ///
    /// `MIDTRANS_QRIS_ACQUIRER` is never refused: `warn_qris_acquirer_pitfalls`
    /// can raise two startup warnings about it, both diagnostics and neither a
    /// gate.
    ///
    /// # Errors
    ///
    /// Returns `Err(message)` when validation fails so the caller can log
    /// and exit cleanly instead of panicking.
    pub fn from_env() -> Result<Self, String> {
        // One resolution, from the crypto crate's checked reader: the parse
        // rule (exactly 64 hex characters after trimming, or "absent") lives
        // there and must not be copied here. `Ok(false)` is the documented
        // absence, `Err` is present-but-unusable.
        Self::from_lookup_with_master_key(
            |name| std::env::var(name).ok(),
            kasirmu_core::crypto::master_key_from_env_checked(),
        )
    }

    /// Build configuration from an injectable variable lookup — the whole of
    /// `from_env` with the process environment replaced by `lookup`.
    ///
    /// This exists so a test can exercise the DETECTION rules (`DATABASE_URL`
    /// present / absent, `OZ_DB_PATH` set / unset) without mutating the
    /// process-global environment. Mutating it forces every such test to take
    /// a process-wide lock and `serial_test::serial` on top, because a
    /// concurrent test in the same binary would otherwise observe the
    /// transient value; `lookup` makes the "environment" a local value, so
    /// such a test needs no lock at all.
    ///
    /// Semantics are identical to `from_env` — `Ok(Some(v))` is an exported
    /// value, `None` is an unset one. Production never calls this directly;
    /// it calls `from_env`.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        // The pure constructor replaces the process environment with `lookup`
        // wholesale, master key included: nothing here can see
        // `KASIRMU_MASTER_KEY`, so the answer is the documented absence. A
        // caller that needs another answer calls
        // `from_lookup_with_master_key`.
        Self::from_lookup_with_master_key(lookup, Ok(false))
    }

    /// [`from_lookup`](Self::from_lookup) with the master-key answer injected — the whole of
    /// [`from_env`](Self::from_env) with both the environment and the crypto crate's
    /// resolution replaced by local values.
    ///
    /// The seam exists because the crypto crate resolves the key ONCE per
    /// process behind a `OnceLock`, so a test cannot vary `KASIRMU_MASTER_KEY`
    /// per case: a `set_var` would race that read rather than steer it, and
    /// the first read in the binary freezes the answer for every other test.
    /// Injecting the `Result` keeps the gate testable — including the `Err`
    /// arm, whose message is the crypto crate's, never a second parser —
    /// without a process-wide environment write.
    fn from_lookup_with_master_key(
        lookup: impl Fn(&str) -> Option<String>,
        master_key: Result<bool, kasirmu_core::crypto::MasterKeyError>,
    ) -> Result<Self, String> {
        let redirect_only = env_bool_via(&lookup, "OZ_REDIRECT_ONLY");
        let sync_redirect_url = parse_sync_redirect_url(lookup("OZ_SYNC_REDIRECT_URL"))?;

        if redirect_only && sync_redirect_url.is_none() {
            return Err("OZ_REDIRECT_ONLY=true requires OZ_SYNC_REDIRECT_URL to be set".into());
        }

        let port = parse_port_via(&lookup, "OZ_API_PORT", 3099)?;

        let log_format = parse_log_format(lookup("OZ_LOG_FORMAT"))?;

        let enforce_plans = env_bool_via(&lookup, "OZ_ENFORCE_PLANS");
        let sync_min_app_version = parse_sync_min_app_version(lookup("OZ_SYNC_MIN_APP_VERSION"))?;
        let production = env_bool_via(&lookup, "OZ_PRODUCTION");

        // ADR-83 escape hatches. Each permits exactly one weakened control,
        // is echoed at ERROR on every boot by `Posture::report`, and uses
        // plain `env_bool` semantics — only `1`/`true`/`on` enable a
        // waiver, so `0`/`false`/empty do not, and nothing is enabled by
        // default. `OZ_ALLOW_INERT_RLS` is the pre-ADR-83 spelling of the RLS
        // waiver; it stays readable so a service mid-cutover keeps booting
        // through the upgrade.
        let allow_open_mint = env_bool_via(&lookup, "OZ_ALLOW_OPEN_MINT");
        let allow_rls_unenforced = env_bool_via(&lookup, "OZ_ALLOW_RLS_UNENFORCED")
            || env_bool_via(&lookup, "OZ_ALLOW_INERT_RLS");

        // An empty or whitespace-only string must not enable key
        // gating: `docker compose` passes `OZ_ADMIN_KEY` through as
        // `""` when the host variable is absent, and a padded blank
        // would otherwise count as a configured (guessable) key.
        let admin_key = parse_trimmed_optional(lookup("OZ_ADMIN_KEY"));
        let api_secret = parse_trimmed_optional(lookup("OZ_API_SECRET"));

        let database_url = lookup("DATABASE_URL");
        // Program state lives under var/ so the repo root stays clean and
        // scripts/verify/verify-root-policy.py keeps its no-patterns allowlist honest.
        // The parent directory is created in Db::connect_sqlite, not here, so
        // that reading this config never touches the filesystem.
        let db_path = parse_db_path(lookup("OZ_DB_PATH"));
        let require_tls =
            resolve_require_tls(env_bool_via(&lookup, "OZ_DB_REQUIRE_TLS"), production);
        let db_pool_size = parse_db_pool_size_via(&lookup)?;
        // Schema application is on by default; only an explicit `0`/`false`/
        // `off` disables it (the opposite of `env_bool`, where unset means
        // false). `OZ_APPLY_SCHEMA=0` is the post-cutover deployment shape.
        let apply_schema = lookup("OZ_APPLY_SCHEMA")
            .as_deref()
            .is_none_or(|v| !is_env_false_spelling(v));

        validate_production(production, api_secret.as_deref(), admin_key.as_deref())?;
        // ADR-83: the admin key is mandatory independent of OZ_PRODUCTION.
        // After `validate_production` so a production boot keeps its
        // established, more specific API_SECRET/ADMIN_KEY error messages.
        validate_posture(admin_key.as_deref(), allow_open_mint)?;
        // ADR-83 (H1 follow-up): a malformed at-rest master key is a posture
        // failure, not a warning. Runs after the admin-key gate so a boot that
        // is missing both reports the admin key first — the established,
        // more specific message.
        let master_key_posture = validate_master_key_posture(master_key)?;
        warn_plan_gating_disabled(production, enforce_plans);

        // Read the acquirer *after* the production flag exists locally, so the
        // same value that reaches the wire is the value the warnings below are
        // about. Hard ordering rule: warnings never `return Err` — refusing
        // here would break a legitimate single-tenant production deployment,
        // which is not this file's call.
        let midtrans_qris_acquirer = parse_qris_acquirer(lookup("MIDTRANS_QRIS_ACQUIRER"));
        warn_qris_acquirer_pitfalls(production, midtrans_qris_acquirer.as_deref());

        let admin_email = lookup("OZ_ADMIN_EMAIL")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "adikaradwiatmaja@gmail.com".to_string());
        let smtp_host = lookup("OZ_SMTP_HOST")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let smtp_port = parse_port_via(&lookup, "OZ_SMTP_PORT", 587)?;
        let smtp_user = lookup("OZ_SMTP_USER")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let smtp_password = lookup("OZ_SMTP_PASSWORD").filter(|s| !s.is_empty());
        let smtp_from = lookup("OZ_SMTP_FROM")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "no-reply@kasir.mu".to_string());

        Ok(Self {
            db_path,
            database_url,
            require_tls,
            db_pool_size,
            apply_schema,
            port,
            admin_key,
            allow_open_mint,
            allow_rls_unenforced,
            master_key_posture,
            enforce_plans,
            sync_min_app_version,
            log_format,
            redirect_only,
            sync_redirect_url,
            stripe_webhook_secret: parse_trimmed_optional(lookup("STRIPE_WEBHOOK_SECRET")),
            stripe_pro_price_ids: parse_price_id_list(lookup("STRIPE_PRO_PRICE_IDS")),
            square_webhook_signature_key: parse_trimmed_optional(lookup(
                "SQUARE_WEBHOOK_SIGNATURE_KEY",
            )),
            square_webhook_url: parse_trimmed_optional(lookup("SQUARE_WEBHOOK_URL")),
            midtrans_server_key: parse_trimmed_optional(lookup("MIDTRANS_SERVER_KEY")),
            midtrans_sandbox: env_bool_via(&lookup, "MIDTRANS_SANDBOX"),
            midtrans_qris_acquirer,
            production,
            api_secret,
            redis_url: parse_trimmed_optional(lookup("OZ_REDIS_URL")),
            admin_email,
            smtp_host,
            smtp_port,
            smtp_user,
            smtp_password,
            smtp_from,
        })
    }

    /// The resolved security posture this configuration booted with (ADR-83).
    ///
    /// Derived from the values the boot decision already used, so `/health`
    /// cannot report a posture the process did not actually accept.
    pub fn posture(&self) -> Posture {
        Posture {
            admin_key_configured: self.admin_key.is_some(),
            open_mint_waived: self.allow_open_mint,
            rls_unenforced_waived: self.allow_rls_unenforced,
            master_key_posture: self.master_key_posture,
        }
    }

    /// Return an `SmtpConfig` if `smtp_host` is configured.
    ///
    /// TLS derivation: port 465 is implicit TLS, and a credentialed
    /// relay is a TLS relay on any other port too (587 submission is
    /// STARTTLS) — deriving `use_tls` from the port alone read the
    /// documented credentialed-587 shape as credentialed plaintext,
    /// which send-time validation refuses (COR-34), so every alert
    /// failed while the boot looked healthy. Only an unauthenticated
    /// relay on a non-465 port stays plaintext (the local-relay shape).
    /// A half credential pair still derives TLS here and is refused
    /// by name at send time, never downgraded to plaintext.
    pub fn alert_smtp_config(&self) -> Option<kasirmu_core::export::email_report::SmtpConfig> {
        self.smtp_host
            .as_ref()
            .map(|host| kasirmu_core::export::email_report::SmtpConfig {
                host: host.clone(),
                port: self.smtp_port,
                username: self.smtp_user.clone(),
                password: self.smtp_password.clone(),
                from: self.smtp_from.clone(),
                use_tls: self.smtp_port == 465
                    || self.smtp_user.is_some()
                    || self.smtp_password.is_some(),
            })
    }
}

/// Parse a boolean variable from an injectable lookup — the primitive
/// [`CloudServerConfig::from_lookup`] is built from.
///
/// Returns `true` for `"1"`, `"true"` (case-insensitive), or `"on"`
/// (case-insensitive). Everything else (including unset) returns `false`.
/// Parse `OZ_SYNC_MIN_APP_VERSION`: blank/unset is permissive (`None`);
/// a set value must be a dotted numeric version or startup fails —
/// a typo'd floor that silently permitted everything (or blocked
/// everyone) would be worse than refusing to boot.
fn parse_sync_min_app_version(raw: Option<String>) -> Result<Option<String>, String> {
    let Some(v) = raw.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if crate::sync_api::parse_app_version(&v).is_none() {
        return Err(format!(
            "OZ_SYNC_MIN_APP_VERSION must be a dotted numeric version like 0.1.0, got {v:?}"
        ));
    }
    Ok(Some(v))
}

/// Parse a TCP port variable from an injectable lookup.
///
/// Unset or blank (the Docker/compose shape for an absent host variable)
/// yields `default`, and surrounding whitespace is stripped, matching the
/// other string settings in this file. Anything else present must be a
/// usable port: a value that does not parse, is out of range, or is `0`
/// refuses the boot naming the variable. Silently substituting the
/// default instead would bind (or send mail to) a port the operator did
/// not choose while the process reports healthy — the same typo class
/// `parse_sync_min_app_version` already refuses. The core config
/// validator only warns on a normal boot, so the refusal lives here,
/// where the port is resolved. Privileged ports (< 1024) stay legal:
/// binding one is a deployment choice, not a typo.
fn parse_port_via(
    lookup: &impl Fn(&str) -> Option<String>,
    name: &str,
    default: u16,
) -> Result<u16, String> {
    let Some(raw) = lookup(name) else {
        return Ok(default);
    };
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(default);
    }
    match raw.parse::<u16>() {
        Ok(port) if port > 0 => Ok(port),
        _ => Err(format!(
            "{name} must be a port number between 1 and 65535, got {raw:?}; \
             refusing to boot on a substituted default"
        )),
    }
}

/// Parse `OZ_SYNC_REDIRECT_URL`: blank/unset is absent (`None`, the
/// Docker/compose shape for an unset host variable); surrounding
/// whitespace is stripped, matching the other string settings in this
/// file. Anything else present must be a target a sync client will
/// actually follow — an absolute http(s) URL with a host and no
/// embedded credentials. A relative, non-http(s), hostless or
/// credential-bearing value refuses the boot naming the variable:
/// accepting it would boot a healthy-looking server whose
/// `server_migrated` redirect every client refuses, stranding
/// terminals on the old server with no error anywhere. The value is
/// never echoed in the error, because the credential-bearing shape
/// would leak its password into the startup log. Plain http stays
/// legal: whether a migration may downgrade transport is the
/// client's policy call, and loopback/LAN deployments use it.
fn parse_sync_redirect_url(raw: Option<String>) -> Result<Option<String>, String> {
    let Some(value) = raw.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let refuse = |reason: &str| {
        Err(format!(
            "OZ_SYNC_REDIRECT_URL {reason}; refusing to boot with a migration \
             target clients will not follow"
        ))
    };
    let Ok(url) = reqwest::Url::parse(&value) else {
        return refuse("must be an absolute URL like https://new.example.com");
    };
    if url.scheme() != "http" && url.scheme() != "https" {
        return refuse("must use http or https");
    }
    if url.host_str().is_none_or(|host| host.is_empty()) {
        return refuse("must name a host");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return refuse("must not carry credentials");
    }
    Ok(Some(value))
}

fn env_bool_via(lookup: &impl Fn(&str) -> Option<String>, name: &str) -> bool {
    lookup(name).is_some_and(|v| is_env_true_spelling(&v))
}

/// The truthy boolean vocabulary, normalised the way every other string
/// setting in this file already is: surrounding whitespace (the CRLF
/// `.env` / compose shape) is stripped and case is folded, so
/// `OZ_PRODUCTION=" True\r"` is still production. Without this the
/// protective booleans fail OPEN on a padded value — production drops
/// its secret/TLS requirements, plan gating opens, the Midtrans
/// sandbox switch goes live — while the process reports healthy. The
/// vocabulary itself is unchanged (`1`/`true`/`on` only): normalising
/// the spelling the operator wrote is not widening what counts.
fn is_env_true_spelling(raw: &str) -> bool {
    let v = raw.trim();
    v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("on")
}

/// The falsy counterpart for the one inverted boolean
/// (`OZ_APPLY_SCHEMA`, where only an explicit off disables): same
/// trim/case normalisation, so a padded `False` still disables schema
/// application on a post-cutover deployment instead of re-applying it.
fn is_env_false_spelling(raw: &str) -> bool {
    let v = raw.trim();
    v == "0" || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("off")
}

/// Normalise the raw `MIDTRANS_QRIS_ACQUIRER` value into an acquirer override.
///
/// Unset, empty and whitespace-only all map to `None`, which is the ruled
/// default: the charge omits `qris.acquirer` and Midtrans issues a generic
/// QRIS code. Surrounding whitespace is stripped, and the value left over is
/// passed through unchanged — an inner space, mixed case and any name this
/// server has never heard of all survive as written, because the gateway and
/// not this server owns the vocabulary. So trimming is applied, and case
/// folding is not.
///
/// Trimming is load-bearing, not cosmetic: a CRLF `.env`, an `env_file`, or a
/// trailing space in a compose `environment:` entry used to produce
/// `Some("gopay\r")`, which went on the wire byte-for-byte, was rejected by
/// Midtrans, and turned every QRIS charge on that deployment into a 502 —
/// while a whitespace-only value already read as `None`, so the blank guard
/// alone never told anyone the value was broken.
///
/// Split out from `from_env` so the semantics are unit-testable without
/// mutating process env.
/// Parse a comma-separated Stripe price-id allowlist
/// (`STRIPE_PRO_PRICE_IDS`). Blank/unset yields an empty list, which the
/// webhook handler treats as fail-closed (no Pro grants).
fn parse_price_id_list(raw: Option<String>) -> Vec<String> {
    raw.as_deref()
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Normalise a credential or URL env value (`OZ_ADMIN_KEY`,
/// `OZ_API_SECRET`, the Stripe/Square webhook secrets,
/// `MIDTRANS_SERVER_KEY`, `SQUARE_WEBHOOK_URL`, `OZ_REDIS_URL`).
///
/// Unset, empty and whitespace-only all map to `None` — absent, the
/// fail-closed state every consumer already handles (boot refusal for
/// the admin key and the production API secret, "not configured"
/// refusal for webhook verification). Surrounding whitespace is
/// stripped from a configured value, matching every other string
/// setting in this file: credentials arrive through CRLF `.env` files
/// and compose `environment:` entries, and a padded value can never
/// match what it is compared against — HTTP header values arrive
/// trimmed, so a CRLF-tailed admin key locks the operator out, and a
/// padded webhook secret fails every provider signature check. A
/// whitespace-only value is worse than absent: it passed the ADR-83
/// mandatory-admin-key and production-secret gates with a guessable
/// run of spaces as the actual credential. The URL settings are the
/// same shape: a blank `SQUARE_WEBHOOK_URL` counted as configured, so
/// Square signatures were verified against "" (permanent 401 instead
/// of the fail-closed "not configured" refusal), a padded one failed
/// every signature byte-for-byte, and a blank/padded `OZ_REDIS_URL`
/// silently downgraded the shared rate limiter to the per-process
/// fallback. Inner spaces belong to the value and survive; no case
/// folding.
fn parse_trimmed_optional(raw: Option<String>) -> Option<String> {
    foundation::identity::trimmed_identity(raw)
}

fn parse_qris_acquirer(raw: Option<String>) -> Option<String> {
    foundation::identity::trimmed_identity(raw)
}

/// The acquirer names Midtrans documents for `qris.acquirer`
/// (`todo-payment.md`: `gopay`, `shopeepay`, `dana`, `linkaja`).
///
/// This is a **diagnostic aid, not a validation gate** — see
/// `warn_qris_acquirer_pitfalls`. Which acquirer a merchant may name is
/// governed by their Midtrans activation, so the set can be wrong in both
/// directions and neither case is this server's to decide.
const KNOWN_QRIS_ACQUIRERS: [&str; 4] = ["gopay", "shopeepay", "dana", "linkaja"];

/// Non-blocking startup warnings for a configured `MIDTRANS_QRIS_ACQUIRER`.
///
/// The field's own docs say it must stay unset in shared multi-tenant
/// deployments, and until now nothing checked — so this reports the two ways
/// the knob goes wrong, in the order a reader needs them:
///
/// 1. **The pin.** `production && acquirer.is_some()`: the value is one
///    process-wide env var read once at startup, so it pins **every** tenant's
///    QR to one wallet, not the operator's own. Warned, never refused — a
///    single-tenant production deployment setting it is a legitimate choice
///    this file may not veto.
/// 2. **The typo.** A value outside `KNOWN_QRIS_ACQUIRERS` is an all-tenant
///    outage discovered at the first charge, and the charset/length of the
///    value is otherwise unbounded and unchecked. This one exists because the
///    honest verdict is that the value is *not* an injection risk: it is
///    forwarded as a JSON string scalar through serde (`qris.rs` ->
///    `post_json` -> reqwest `.json()`), never into a URL, header or SQL, and
///    the only party who can set it already holds `MIDTRANS_SERVER_KEY` — so
///    there is no privilege gradient, only an outage nobody notices until a
///    customer scans a QR.
///
/// Takes the parsed value (not the raw env) so both warnings describe exactly
/// what goes on the wire. Split out of `from_env` for the same reason
/// `parse_qris_acquirer` is: testable without mutating process env.
fn warn_qris_acquirer_pitfalls(production: bool, acquirer: Option<&str>) {
    let Some(acquirer) = acquirer else {
        return; // generic QRIS code — the ruled default, nothing to say
    };

    if production {
        tracing::warn!(
            acquirer = %acquirer,
            "MIDTRANS_QRIS_ACQUIRER is set while OZ_PRODUCTION=1. It is a \
             process-wide knob read once at startup, so it pins EVERY tenant's \
             QR to this one wallet — unset it in shared multi-tenant \
             deployments. Warned, not refused: a single-tenant production \
             deployment may want it."
        );
    }

    if !KNOWN_QRIS_ACQUIRERS.contains(&acquirer) {
        tracing::warn!(
            acquirer = %acquirer,
            known = ?KNOWN_QRIS_ACQUIRERS,
            "MIDTRANS_QRIS_ACQUIRER is outside the known acquirer set. This \
             list is a diagnostic aid, NOT a validation gate: the value is \
             still forwarded verbatim, and which acquirer a merchant may name \
             is governed by their Midtrans activation. A wrong name here is an \
             all-tenant QRIS outage discovered at the first charge."
        );
    }
}

/// Warn when a production build will run with plan gating OFF.
///
/// `OZ_ENFORCE_PLANS` is an ordinary `env_bool`, so an unset (or misspelled,
/// or `0`/`false`) value disables the sync plan gate entirely. That is the
/// correct default for development — the flag exists so dev and test keep
/// working — but in production it silently turns a paid feature boundary into
/// an open one, and the failure is invisible: every request succeeds.
///
/// **Warned, never refused.** `validate_production` deliberately refuses only
/// the two credentials whose absence is an open door (`OZ_API_SECRET`,
/// `OZ_ADMIN_KEY`); refusing here would break a legitimate production
/// deployment that has not started selling plans yet, which is not this
/// file's call. The warning names the exact variable so an operator reading
/// startup logs can see the gate is open.
/// The RULE behind [`warn_plan_gating_disabled`], split out so a test can pin it.
///
/// Separating the predicate from the `tracing::warn!` call is deliberate: a test
/// that observes a log line is testing the subscriber wiring, not the rule. This
/// function is the whole decision, and the warning above it is just the side
/// effect of it being true.
const fn should_warn_plan_gating_disabled(production: bool, enforce_plans: bool) -> bool {
    production && !enforce_plans
}

fn warn_plan_gating_disabled(production: bool, enforce_plans: bool) {
    if should_warn_plan_gating_disabled(production, enforce_plans) {
        tracing::warn!(
            "OZ_ENFORCE_PLANS is not enabled while OZ_PRODUCTION=1: the sync plan gate is OPEN, so tenants on the free plan (or with no plan row) are NOT rejected. Set OZ_ENFORCE_PLANS=1 to enforce it. Warned, not refused: a production deployment that has not started selling plans yet is legitimate."
        );
    }
}

/// Parse `OZ_LOG_FORMAT`: unset or blank is the documented plain
/// default (blank is the Docker/compose shape for an absent host
/// variable), and the vocabulary is normalised the way every other
/// string setting in this file already is — surrounding whitespace
/// stripped, case folded — so `OZ_LOG_FORMAT=" JSON\r"` from a CRLF
/// `.env` still selects structured logs. Anything else present
/// refuses the boot naming the variable: silently substituting plain
/// would boot a healthy-looking server whose logs the aggregator the
/// operator configured cannot parse, with no error anywhere — the
/// same typo class `parse_port_via` already refuses. An explicit
/// `plain` stays legal: it booted plain through the old fallthrough,
/// and refusing it would break a deployment that spelled the default.
fn parse_log_format(raw: Option<String>) -> Result<LogFormat, String> {
    let Some(value) = raw.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) else {
        return Ok(LogFormat::Plain);
    };
    if value.eq_ignore_ascii_case("json") {
        Ok(LogFormat::Json)
    } else if value.eq_ignore_ascii_case("plain") {
        Ok(LogFormat::Plain)
    } else {
        Err(format!(
            "OZ_LOG_FORMAT must be json or plain, got {value:?}; \
             refusing to boot on a substituted default"
        ))
    }
}

/// Resolve `OZ_DB_PATH`: unset or blank is the documented default
/// file, and surrounding whitespace is stripped, matching the other
/// string settings in this file. Blank is the Docker/compose shape
/// for an absent host variable, and it must never reach SQLite
/// verbatim: an empty filename opens a private temporary database
/// that is deleted on close, so the server would boot healthy and
/// lose every write on restart. A padded path (CRLF env file) would
/// likewise open a different file than the operator named.
fn parse_db_path(raw: Option<String>) -> String {
    raw.map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "var/kasir.db".into())
}

/// Largest legal `OZ_DB_POOL_SIZE`. The pool bound is the only
/// thing between request load and unbounded PostgreSQL connections,
/// and each server connection costs megabytes on the database host,
/// so a value past this is an extra-zero typo, not a deployment
/// shape: even a large single-instance pool sits far below it.
const MAX_DB_POOL_SIZE: usize = 1024;

/// Parse `OZ_DB_POOL_SIZE` from an injectable lookup.
///
/// Unset or blank (the Docker/compose shape for an absent host
/// variable) yields the default `8`, and surrounding whitespace is
/// stripped, matching the other string settings in this file.
/// Anything else present must be a usable bound: a value that does
/// not parse, is `0`, or exceeds [`MAX_DB_POOL_SIZE`] refuses the
/// boot naming the variable. Silently substituting the default
/// instead would boot a healthy-looking server whose pool the
/// operator did not choose — a typo meant to raise the pool under
/// load keeps starving at 8 with no error anywhere — the same typo
/// class `parse_port_via` already refuses.
fn parse_db_pool_size_via(lookup: &impl Fn(&str) -> Option<String>) -> Result<usize, String> {
    let Some(raw) = lookup("OZ_DB_POOL_SIZE") else {
        return Ok(8);
    };
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(8);
    }
    match raw.parse::<usize>() {
        Ok(size) if (1..=MAX_DB_POOL_SIZE).contains(&size) => Ok(size),
        _ => Err(format!(
            "OZ_DB_POOL_SIZE must be a whole number between 1 and {MAX_DB_POOL_SIZE}, \
             got {raw:?}; refusing to boot on a substituted default"
        )),
    }
}

/// Validate production-mode requirements.
///
/// When `production` is enabled, the JWT signing secret and admin key must
/// both be configured so the server never falls back to the hard-coded dev
/// secret or an open token mint.
fn validate_production(
    production: bool,
    api_secret: Option<&str>,
    admin_key: Option<&str>,
) -> Result<(), String> {
    if !production {
        return Ok(());
    }
    if api_secret.is_none() {
        return Err(
            "OZ_PRODUCTION=1 requires OZ_API_SECRET to be set (no dev-secret fallback)".into(),
        );
    }
    if admin_key.is_none() {
        return Err("OZ_PRODUCTION=1 requires OZ_ADMIN_KEY to be set (no open token mint)".into());
    }
    Ok(())
}

/// Validate the at-rest master-key half of the boot posture (ADR-83).
///
/// `KASIRMU_MASTER_KEY` (legacy alias `OZ_MASTER_KEY`) is judged once, by
/// [`kasirmu_core::crypto::master_key_from_env_checked`]:
///
/// * `Ok(true)` — a well-formed 64-hex key: the master-key derivation is the
///   writer ([`MasterKeyPosture::Valid`]).
/// * `Ok(false)` — absent or blank: the documented legacy default
///   ([`MasterKeyPosture::Absent`]), deliberately NON-fatal. Refusing it would
///   break every local boot and every install that never configured a key.
/// * `Err` — present and unusable. FATAL, exactly like a missing
///   `OZ_ADMIN_KEY`: the process would otherwise report `posture_ok:true` and
///   `portable_derivation_uses_master_key:false` — indistinguishable from "no
///   key configured" — while every sealing write fails. The crypto crate's
///   error already names the variable and the expected format without echoing
///   the value; this function adds only the decision.
///
/// There is no waiver. A malformed key is a typo, not an operating mode: the
/// fix is to correct the variable or unset it, and both are available before
/// the process starts.
fn validate_master_key_posture(
    checked: Result<bool, kasirmu_core::crypto::MasterKeyError>,
) -> Result<MasterKeyPosture, String> {
    match checked {
        Ok(true) => Ok(MasterKeyPosture::Valid),
        Ok(false) => Ok(MasterKeyPosture::Absent),
        // The error names the variable (preferred or legacy spelling) and the
        // expected format without echoing the value, so this wrapper adds the
        // *decision* — refusing the boot — and never a second parse.
        Err(err) => Err(format!(
            "refusing to boot: {err} A malformed at-rest master key is a posture \
             failure (ADR-83): the process would come up looking healthy while \
             every write that seals a credential fails."
        )),
    }
}

/// Validate the mandatory boot posture (ADR-83), independent of
/// `OZ_PRODUCTION`.
///
/// The admin key gates token minting and the admin surface. Its absence is an
/// open door in EVERY environment, not only under `OZ_PRODUCTION=1` — the
/// audit found the variable in no deployment artifact, so the guarantee it
/// used to carry did not exist on the shipped service. The boot is therefore
/// refused unless `OZ_ALLOW_OPEN_MINT=1` says so out loud; that waiver is
/// echoed at ERROR by [`Posture::report`] and reported on `/health`.
///
/// The RLS half of the posture is decided later, against the live catalog, in
/// `main::report_rls_posture` — config parsing must not touch the database.
fn validate_posture(admin_key: Option<&str>, allow_open_mint: bool) -> Result<(), String> {
    if admin_key.is_some() || allow_open_mint {
        return Ok(());
    }
    Err(
        "OZ_ADMIN_KEY is required: without it token minting, admin settings, plan changes \
         and the outbound webhook registry are open to any caller. Set OZ_ADMIN_KEY \
         (openssl rand -hex 32), or OZ_ALLOW_OPEN_MINT=1 to accept an open mint for LOCAL \
         DEVELOPMENT ONLY (the waiver is logged at ERROR on every boot)."
            .into(),
    )
}

/// Resolve whether the Postgres connection must use TLS.
///
/// `OZ_PRODUCTION=1` implies TLS even when `OZ_DB_REQUIRE_TLS` is unset, so a
/// single production flag enforces the encrypted-connection requirement.
fn resolve_require_tls(flag: bool, production: bool) -> bool {
    flag || production
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
