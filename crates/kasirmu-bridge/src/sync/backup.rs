//! Re-export shim: the pre-pull backup family moved to
//! `foundation::pre_pull_backup` (pure `std` path/filesystem logic, no
//! bridge types) in the bridge-size extraction. This module keeps the
//! old path so `sync.rs` and `sync_tests.rs` name the helpers exactly
//! as before; visibility is unchanged (`pub(super)`, private to `sync`).

pub(super) use foundation::pre_pull_backup::{dispose_pre_pull_backup, pre_pull_backup_path};
// Named only by sync_tests.rs through the old path; the matcher is
// re-exported for family completeness even though no bridge test
// names it directly any more.
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use foundation::pre_pull_backup::{
    is_pre_pull_backup, matches_pre_pull_backup_name, prune_pre_pull_backups,
};
