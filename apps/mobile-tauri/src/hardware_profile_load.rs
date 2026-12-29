//! The hardware-profile load gate at tablet bootstrap.
//!
//! `app_setup.rs` is compiled only for the real app
//! (`#[cfg(not(test))]`), so the decision combining the two already
//! testable resolutions in `state` —
//! `hardware_profile_base_dir` (absolute directory or nothing) and
//! `hardware_profile_terminal_id` (verbatim/`"unknown"` identity or
//! nothing for a blank, garbled, or path-shaped bound id) — lived
//! where no test could reach it. It now lives here, and bootstrap
//! only logs the outcome (same extraction as `lan_dial`).
//!
//! The rule is fail-closed on either input: a profile is read only
//! from an absolute base directory under a named terminal identity.
//! No absolute directory refuses rather than reading a profile
//! relative to the launch directory; no identity refuses rather
//! than keying by an identity that names no terminal. When both are
//! missing the directory refusal is reported first: it is the
//! operator-actionable cause (the database path itself is wrong),
//! and the refused id has no safe spelling to log anyway.

use std::path::Path;

/// What bootstrap should do with the resolved profile inputs.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum HardwareProfileLoad<'a> {
    /// Both inputs resolved: read this terminal's profile from
    /// this absolute base directory, values verbatim.
    Load {
        base_dir: &'a Path,
        terminal_id: &'a str,
    },
    /// No absolute base directory: register no profile rather
    /// than reading one relative to the launch directory.
    RefuseNoAbsoluteBaseDir,
    /// The bound terminal id names no terminal: register no
    /// profile rather than keying by that identity.
    RefuseTerminalId,
}

/// Decide the load from the already-resolved inputs: `base_dir`
/// arrives absolute-or-absent and `terminal_id` verbatim-or-absent
/// (see the `state` helpers); neither is re-judged here.
pub(crate) fn decide_hardware_profile_load<'a>(
    base_dir: Option<&'a Path>,
    terminal_id: Option<&'a str>,
) -> HardwareProfileLoad<'a> {
    match (base_dir, terminal_id) {
        (Some(base_dir), Some(terminal_id)) => HardwareProfileLoad::Load {
            base_dir,
            terminal_id,
        },
        (None, _) => HardwareProfileLoad::RefuseNoAbsoluteBaseDir,
        (Some(_), None) => HardwareProfileLoad::RefuseTerminalId,
    }
}

#[cfg(test)]
#[path = "hardware_profile_load_tests.rs"]
mod tests;
