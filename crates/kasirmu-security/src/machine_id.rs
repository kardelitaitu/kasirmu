//! Machine identity: the stable hardware id and its two derived fingerprints.
//!
//! `generate_machine_id` prefers a persisted random id, falling back to OS
//! probes; `generate_hardware_fingerprint` hashes the machine id together with
//! the CPU/board values so a re-imaged host does not silently re-activate.
//!
//! Split out of `license.rs` on 2026-09-27. Like `licence::scoped`, this band
//! names NO `license.*` settings key on purpose: the sweep in
//! `settings_tests.rs::license_writer_literals_are_swept_from_license_rs_not_from_
//! `a_transcription` counts those in `license.rs` and needs at least five.
//!
//! Main functions: [`generate_machine_id`], [`generate_hardware_fingerprint`].
//!
//! The probe *parsers* are separate pure functions from the probes that
//! run the commands / read the files: a Linux CI host has no `wmic` or
//! `reg`, and a Windows host has no `/etc/machine-id`, so parsing inline
//! in [`get_system_uuid`] left every host's foreign branches unexercised
//! (and this file at 0% in per-crate measurement — it had no tests at
//! all). Parsing is where the placeholder-UUID refusals live, so it is
//! the part that most needs pinning on every host.

use sha2::{Digest, Sha256};

/// PocketBase requires IDs to be exactly 15 lowercase alphanumeric chars.
const MACHINE_ID_LEN: usize = 15;

/// Parse `wmic csproduct get uuid` output: a header line, then the UUID.
/// All-zero and all-`F` UUIDs are firmware placeholders, not identities —
/// accepting one would give every such machine the same fingerprint.
fn parse_wmic_uuid(stdout: &str) -> Option<String> {
    let lines: Vec<&str> = stdout
        .lines()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let uuid = lines.get(1)?;
    if uuid.is_empty() || is_placeholder_id(uuid) {
        return None;
    }
    Some((*uuid).to_string())
}

/// Parse `reg query ... /v MachineGuid` output: the value is the third
/// whitespace-separated field of the `MachineGuid` line
/// (`MachineGuid    REG_SZ    <guid>`).
fn parse_reg_machine_guid(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        if line.contains("MachineGuid") {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 3 && !is_placeholder_id(parts[2]) {
                return Some(parts[2].to_string());
            }
        }
    }
    None
}

/// Parse a machine-id file (`/etc/machine-id`, dbus fallback): one hex id,
/// possibly newline-terminated. Empty and placeholder contents refuse —
/// including the literal `uninitialized` systemd writes on first boot
/// (machine-id(5)): an image that ships that string without a real ID
/// being committed would otherwise anchor every such machine to the same
/// machine ID and hardware fingerprint.
fn parse_machine_id_file(content: &str) -> Option<String> {
    let id = content.trim();
    if id.is_empty() || id == "uninitialized" || is_placeholder_id(id) {
        return None;
    }
    Some(id.to_string())
}

/// A placeholder hardware id: all zeros or all `f`s, hyphenated or bare,
/// in either case. Firmware and uninitialised installs report these
/// verbatim, so accepting one would derive the same machine id and
/// hardware fingerprint for every such device. A real id is 32 hex
/// digits once hyphens are stripped; anything shorter is not judged a
/// placeholder here.
fn is_placeholder_id(id: &str) -> bool {
    let stripped: String = id.chars().filter(|c| *c != '-').collect();
    stripped.len() == 32
        && (stripped.chars().all(|c| c == '0')
            || stripped.chars().all(|c| c.eq_ignore_ascii_case(&'f')))
}

/// Query the physical motherboard UUID or Windows MachineGuid as a stable hardware identifier.
///
/// The license commands hash this together with the persisted id.
pub fn get_system_uuid() -> Option<String> {
    use std::process::Command;

    // 1. Try motherboard UUID via wmic
    if let Ok(output) = Command::new("wmic")
        .args(["csproduct", "get", "uuid"])
        .output()
        && output.status.success()
        && let Some(uuid) = parse_wmic_uuid(&String::from_utf8_lossy(&output.stdout))
    {
        return Some(uuid);
    }

    // 2. Try Windows MachineGuid from Registry
    if let Ok(output) = Command::new("reg")
        .args([
            "query",
            "HKLM\\SOFTWARE\\Microsoft\\Cryptography",
            "/v",
            "MachineGuid",
        ])
        .output()
        && output.status.success()
        && let Some(guid) = parse_reg_machine_guid(&String::from_utf8_lossy(&output.stdout))
    {
        return Some(guid);
    }

    // 3. Linux/macOS: stable machine-id files (no wmic/reg available).
    //    /etc/machine-id is the canonical systemd identifier and is stable
    //    for the lifetime of an installation — the right hardware anchor
    //    for Linux CI runners and Linux desktops alike. The dbus fallback
    //    covers hosts without systemd.
    for path in ["/etc/machine-id", "/var/lib/dbus/machine-id"] {
        if let Ok(content) = std::fs::read_to_string(path)
            && let Some(id) = parse_machine_id_file(&content)
        {
            return Some(id);
        }
    }

    None
}

/// Per-process fallback machine-ID source, so the last-resort random UUID
/// is drawn once and then reused. Without this cache, a machine with no
/// queryable hardware ID (e.g. a minimal container) would derive a NEW
/// random machine ID on every `generate_machine_id()` call, breaking the
/// determinism guarantee that the 15-char fingerprint depends on.
static FALLBACK_MACHINE_ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The raw anchor both derivations hash: the hardware id when queryable,
/// else the per-process random fallback (shared, so the two derivations
/// always describe the same machine within a process).
fn raw_machine_anchor() -> String {
    get_system_uuid().unwrap_or_else(|| {
        FALLBACK_MACHINE_ID
            .get_or_init(|| uuid::Uuid::new_v4().to_string())
            .clone()
    })
}

/// Derive the 15-char machine id from a raw anchor: the first 15 hex
/// chars of its SHA-256.
fn machine_id_from_raw(raw_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(raw_id.as_bytes());
    let hash = hasher.finalize();
    let hex_str = hex::encode(&hash[..16]);
    hex_str[..MACHINE_ID_LEN].to_string()
}

/// Derive the `hw_<64hex>` fingerprint from a raw anchor: the full
/// SHA-256, so its hex body starts with the same digits
/// [`machine_id_from_raw`] truncates to 15.
fn fingerprint_from_raw(raw_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(raw_id.as_bytes());
    let hash = hasher.finalize();
    format!("hw_{}", hex::encode(hash))
}

/// Generate a stable 15-char lowercase alphanumeric machine ID based on
/// system/hardware UUID, falling back to a random UUID if queries fail.
///
/// Uses the hardware ID hashed with SHA-256 to produce a unique
/// per-installation fingerprint. The ID is persisted in the local
/// Settings table and reused across activations.
pub fn generate_machine_id() -> String {
    machine_id_from_raw(&raw_machine_anchor())
}

/// Compute the canonical `hw_<64hex>` hardware fingerprint from the same
/// hardware anchor `machine_id` derives from (SPEC-2026-TRIAL-LOCK). The
/// FULL SHA-256 digest (64 hex chars) is used — the machine_id only takes
/// the first 15 chars — so the fingerprint is both more collision-resistant
/// and self-describing ("hw_" prefix) in the license server's
/// trial_registrations collection. The random-UUID fallback is shared with
/// `generate_machine_id` so a host with no queryable hardware anchor gets
/// a stable-in-process value rather than a fresh one per call.
pub fn generate_hardware_fingerprint() -> String {
    fingerprint_from_raw(&raw_machine_anchor())
}

#[cfg(test)]
#[path = "machine_id_tests.rs"]
mod tests;
