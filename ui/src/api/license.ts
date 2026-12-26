// Specta migration (license): DTOs are generated from Rust.
// `get_license_status` / `check_license_status` are registered on
// both shells (generated/tablet.ts); activation, renewal, pause /
// resume, machine-id / fingerprint and the auth probe are
// desktop-only (generated/desktop.ts), so they reject on tablet
// exactly as the hand-invoked calls did.
//
// Wire truth the hand mirrors got wrong: `ServerLicenseStatus`
// carries `hardwareVerified` (optional, skip-serializing);
// `PauseResumeResponse.pausedAt`/`pausedUntil` are required-nullable,
// not optional; `AuthPingResult.state` is required and `cause`
// required-nullable, not optional.

import { commands } from './generated/tablet';
import { commands as desktopCommands } from './generated/desktop';
import type {
  LicenseStatusDto_Serialize,
  LicenseVerificationStatus as GeneratedLicenseVerificationStatus,
  LinkedAccount_Serialize,
  PairingPollResponse_Serialize,
  PairingSessionStart as GeneratedPairingSessionStart,
  ServerLicenseStatusDto_Serialize,
  VerifiedAccount_Serialize,
  WebSession as GeneratedWebSession,
} from './generated/tablet';
import type {
  AuthPingResult_Serialize,
  PauseResumeDto_Serialize,
} from './generated/desktop';

/** Possible license verification outcomes (generated). */
export type LicenseVerificationStatus = GeneratedLicenseVerificationStatus;

/** License verification status returned by the backend (local, no network) (generated). */
export type LicenseStatusDto = LicenseStatusDto_Serialize;

/**
 * Server-authoritative license status (from the license server)
 * (generated). `deviceRevoked` is server-authored, for DISPLAY:
 * the enforcement is not here and must not be re-implemented here —
 * the shell refuses to open a session, and drops every live one, on
 * the Rust side (`kasirmu-bridge/src/license.rs` calls
 * `invalidate_all_sessions` when this or a hardware mismatch is
 * set), because a client-side check cannot stop the session already
 * open on a stolen tablet. `maxLocations` keeps the historical wire
 * name (1g wire rename pending).
 */
export type ServerLicenseStatus = ServerLicenseStatusDto_Serialize;

/** Get the current license activation and verification status. */
export async function getLicenseStatus(): Promise<LicenseStatusDto> {
  return commands.getLicenseStatus();
}

/** Check license status against the PocketBase server for authoritative current state. */
export async function checkLicenseStatus(): Promise<ServerLicenseStatus> {
  return commands.checkLicenseStatus();
}

/** Get the unique machine identifier for device-bound license activation. */
export async function getMachineId(): Promise<string> {
  return desktopCommands.getMachineId();
}

// Specta migration (desktop-link): DTOs are generated from Rust
// (generated/tablet.ts; both shells register the same eight doors).
// Response shapes re-export the generated `_Serialize` type with the
// pairing status narrowing kept as a documented UI-side
// intersection. Generated calls route through loggedInvoke; the
// Google link door's 300s wait is preserved by the per-command
// timeout in api/tauri.ts (the shell waits five minutes for the
// browser round trip, past the 120s liveness bound).
// Wire truth the hand mirrors got wrong: `terminal` is
// required-nullable (not optional) and its fields are
// required-nullable, including `deviceSecret`; the pairing poll
// tenant_id / email are required-nullable, not optional.

/** The account a device was linked to (ADR #54) (generated). */
export type LinkedAccountDto = LinkedAccount_Serialize;

/**
 * Link this device to the account that signs in with Google (ADR #54 §2.5).
 *
 * Opens the system browser at Google's consent screen and waits for the licence server's
 * one-time code on a loopback port, so this call resolves only once the user has finished
 * (or the wait times out) — several minutes, not milliseconds. The device's own licence
 * credentials are read by the shell; no secret is passed from here.
 */
export async function linkDeviceGoogle(): Promise<LinkedAccountDto> {
  return commands.linkDeviceGoogle();
}

/** The account an emailed code proved (ADR #54 §2.6) (generated). */
export type VerifiedAccountDto = VerifiedAccount_Serialize;

/**
 * Ask the licence server to email a link code to this device's account address.
 *
 * The no-browser route: the tablet cannot use Google's browser flows. The server accepts only
 * the tenant's own address, so a rejected address surfaces as a validation on the email field
 * rather than as an outage.
 */
export async function requestDeviceLinkCode(email: string): Promise<void> {
  await commands.linkDeviceEmailRequest(email);
}

/** Spend the emailed code and return the account it proved. */
export async function consumeDeviceLinkCode(code: string): Promise<VerifiedAccountDto> {
  return commands.linkDeviceEmailConsume(code);
}

/** The session a completed email sign-in earned (generated). */
export type WebSession = GeneratedWebSession;

/**
 * Ask the licence server to email a 6-digit sign-in code.
 *
 * Register-or-login: an address with no account yet signs one up, and the
 * reply is identical either way so the call never reveals whether the account
 * existed. A refusal is a field validation — 429 (too many attempts), 503
 * (no SMTP configured) — so the wizard can explain it rather than say "retry".
 */
export async function requestEmailLoginCode(email: string): Promise<void> {
  await commands.requestEmailLoginCode(email);
}

/** Spend an emailed sign-in code and return the session it proved. */
export async function verifyEmailLoginCode(email: string, code: string): Promise<WebSession> {
  return commands.verifyEmailLoginCode(email, code);
}

/**
 * Sign in with an email address and the account's password.
 *
 * An account that never set a password gets the same generic 401 as a wrong
 * one, by design — so a failure here must offer the code route as the way
 * forward rather than being read as "wrong password".
 */
export async function loginWithEmailPassword(email: string, password: string): Promise<WebSession> {
  return commands.loginWithEmailPassword(email, password);
}

/** Response from starting a device-code pairing session (ADR #56 §2.5 / §5 Q1) (generated). */
export type PairingSessionStart = GeneratedPairingSessionStart;

/** Response from polling an active device-code pairing session (generated, status narrowed). */
export type PairingPollResponse = Omit<PairingPollResponse_Serialize, 'status'> & {
  status: 'pending' | 'claimed';
};

/** Start a device-code pairing session on the licence server. */
export async function startDevicePairing(deviceName?: string): Promise<PairingSessionStart> {
  return commands.startDevicePairing(deviceName ?? null);
}

/** Poll the device-code pairing session. */
export async function pollDevicePairing(pollToken: string): Promise<PairingPollResponse> {
  return commands.pollDevicePairing(pollToken) as Promise<PairingPollResponse>;
}


/**
 * Get the device-level hardware fingerprint (SPEC-2026-TRIAL-LOCK):
 * "hw_" + SHA-256 hex of the hardware anchor, stable across reinstalls.
 * The license server's one-trial-per-device lock keys on it.
 */
export async function getHardwareFingerprint(): Promise<string> {
  return desktopCommands.getHardwareFingerprint();
}

/**
 * Activate the license with a key, email, phone, and machine identifier.
 * Returns true if activation succeeded.
 *
 * `trialVertical` is the optional segmented-trial vertical (C2.1): the
 * server only reads it for trial keys and mints a 14-day Plus / 14-day Pro
 * / 30-day Pro trial per subscription-tiers.md §4 (e.g. detected from a
 * `?v=restaurant` landing-page URL param). Paid keys ignore it.
 *
 * `bundleId` is the optional vertical-bundle id (C3.2): "restaurant_starter"
 * unlocks the kds workspace type at the Plus trial tier (e.g. detected from
 * a `?bundle=restaurant_starter` landing-page URL param). The server honors
 * it for trial keys only.
 *
 * `hardwareFingerprint` is the device-level fingerprint (SPEC-2026-TRIAL-LOCK):
 * the server's one-trial-per-device lock keys on it, falling back to
 * machineId when omitted, and never gates paid keys.
 */
export async function activateLicense(
  key: string,
  email: string,
  machineId: string,
  phone: string,
  trialVertical?: string,
  bundleId?: string,
  hardwareFingerprint?: string
): Promise<boolean> {
  return desktopCommands.activateLicense(
    key,
    email,
    machineId,
    phone,
    trialVertical ?? null,
    bundleId ?? null,
    hardwareFingerprint ?? null,
  );
}

/** Renew an existing license with a new license key. Returns true if renewal succeeded. */
export async function renewLicense(newKey: string): Promise<boolean> {
  return desktopCommands.renewLicense(newKey);
}

/** Pause/resume subscription response from the license server (generated). */
export type PauseResumeResponse = PauseResumeDto_Serialize;

/** Pause the current subscription for 1–3 months. */
export async function pauseSubscription(pauseMonths: number): Promise<PauseResumeResponse> {
  return desktopCommands.pauseSubscription(pauseMonths);
}

/**
 * Pause a subscription resolved from a session token. ADR #7.
 *
 * `pause_subscription_scoped` in crates/kasirmu-bridge/src/license/scoped.rs enforces
 * permissions::SETTINGS_EDIT before delegating. The unscoped command reads the stored API
 * key and calls the billing server with no session and no permission check at all --
 * pausing a subscription is a billing action.
 */
export async function pauseSubscriptionScoped(
  sessionToken: string,
  pauseMonths: number,
): Promise<PauseResumeResponse> {
  return desktopCommands.pauseSubscriptionScoped(sessionToken, pauseMonths);
}

/** Resume a paused subscription. */
export async function resumeSubscription(): Promise<PauseResumeResponse> {
  return desktopCommands.resumeSubscription();
}

/**
 * Resume a subscription resolved from a session token. ADR #7.
 *
 * Same differential as pauseSubscriptionScoped: `resume_subscription_scoped` in
 * crates/kasirmu-bridge/src/license/scoped.rs enforces SETTINGS_EDIT; the unscoped
 * variant checks nothing.
 */
export async function resumeSubscriptionScoped(
  sessionToken: string,
): Promise<PauseResumeResponse> {
  return desktopCommands.resumeSubscriptionScoped(sessionToken);
}

/** Auth-server probe result (generated; `state`/`cause` always sent). */
export type AuthPingResult = AuthPingResult_Serialize;

/**
 * Ping the license server's /api/health endpoint to verify reachability.
 * Unlike checkLicenseStatus, no stored license key is required — the login
 * / lock-screen connection pill uses this so it shows green as soon as the
 * auth server is reachable, before any license is activated.
 */
export async function testAuthConnection(): Promise<AuthPingResult> {
  return desktopCommands.testAuthConnection();
}
