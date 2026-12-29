//! Tests for the hardware-profile load gate
//! (`hardware_profile_load.rs`).
//!
//! The decision these pin is fail-closed composition: each input
//! is resolved (and pinned) in `state`, but bootstrap must load
//! only when BOTH resolved — a good identity must not rescue a
//! relative base directory, a good directory must not rescue a
//! refused identity, and when both are missing the directory
//! refusal is the one reported.

use super::*;
use std::path::PathBuf;

fn base() -> PathBuf {
    PathBuf::from("/data/kasir")
}

/// Both inputs resolved loads with the values verbatim — padding
/// in the identity included, matching the spelling the settings
/// doors keyed the profile by.
#[test]
fn both_resolved_loads_verbatim() {
    let base_dir = base();
    assert_eq!(
        decide_hardware_profile_load(Some(&base_dir), Some(" tablet-1 ")),
        HardwareProfileLoad::Load {
            base_dir: base_dir.as_path(),
            terminal_id: " tablet-1 ",
        }
    );
}

/// The unregistered single-terminal identity loads like any other:
/// refusing `"unknown"` would orphan the profile the operator
/// configured under it.
#[test]
fn the_unknown_identity_loads() {
    let base_dir = base();
    assert_eq!(
        decide_hardware_profile_load(Some(&base_dir), Some("unknown")),
        HardwareProfileLoad::Load {
            base_dir: base_dir.as_path(),
            terminal_id: "unknown",
        }
    );
}

/// No absolute base directory refuses even with a good identity:
/// the alternative is reading a profile relative to whatever
/// directory the tablet happened to launch from.
#[test]
fn no_absolute_base_dir_refuses_despite_a_good_identity() {
    assert_eq!(
        decide_hardware_profile_load(None, Some("tablet-1")),
        HardwareProfileLoad::RefuseNoAbsoluteBaseDir
    );
}

/// A refused identity refuses even with a good directory: keying
/// by a blank, garbled, or path-shaped id names no terminal.
#[test]
fn a_refused_identity_refuses_despite_a_good_directory() {
    let base_dir = base();
    assert_eq!(
        decide_hardware_profile_load(Some(&base_dir), None),
        HardwareProfileLoad::RefuseTerminalId
    );
}

/// Both missing reports the directory refusal first — it is the
/// operator-actionable cause, and the refused id has no safe
/// spelling to log.
#[test]
fn both_missing_reports_the_directory_refusal_first() {
    assert_eq!(
        decide_hardware_profile_load(None, None),
        HardwareProfileLoad::RefuseNoAbsoluteBaseDir
    );
}
