//! Picker-ticket primitives — thin re-export shim.
//!
//! The HMAC implementation lives in `kasirmu_bridge::picker`, which is
//! tauri-free and shared with the bridge auth/staff/workspaces bodies
//! that actually mint and verify tickets in production. The mobile
//! shell previously carried a verbatim duplicate of that logic which
//! no production call site used — only tests imported it — so the
//! shell tests pinned a dead copy while the production path went
//! unexercised from here, and the two implementations could drift
//! apart silently. This module keeps the
//! `crate::commands::picker_ticket` path the sibling test files
//! import, mirroring the desktop shell's shim.
//!
//! `PICKER_TICKET_TTL_SECS`, `sign_picker_ticket` and
//! `verify_picker_ticket` are re-exported unchanged: ticket format
//! (`{user_id}.{expiry_ts}.{hex}`), the 5-minute TTL and the uniform
//! `None` denial for forged/expired/malformed tickets are defined
//! exactly once, in the bridge.

pub use kasirmu_bridge::picker::{
    PICKER_TICKET_TTL_SECS, sign_picker_ticket, verify_picker_ticket,
};

#[cfg(test)]
#[path = "picker_ticket_tests.rs"]
mod tests;
