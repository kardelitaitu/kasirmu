//! Bundle-destination preflight: which destinations a CSV bundle
//! may be installed into without destroying entries it does not
//! own. Split out of `lib.rs` when re-judging the destination at
//! install time pushed that file over the per-file production
//! line budget.

use crate::ExportError;

/// Every file a bundle may contain: the metadata completeness marker
/// plus one CSV per report section. Names outside this set in the
/// destination directory are not the bundle's and survive a re-export.
pub(crate) const BUNDLE_FILE_NAMES: [&str; 11] = [
    "metadata.json",
    "daily_revenue.csv",
    "weekly_revenue.csv",
    "monthly_revenue.csv",
    "top_products.csv",
    "hourly_heatmap.csv",
    "category_breakdown.csv",
    "low_stock_alerts.csv",
    "category_popularity.csv",
    "category_forecast.csv",
    "active_stock_alerts.csv",
];

/// Whether `entry_name` names the same directory entry as the bundle
/// file `bundle_name` on a case-insensitive filesystem: ASCII case
/// variants, plus the two non-ASCII characters that Unicode
/// case-fold onto letters the bundle names use — U+017F (long s)
/// folds to `s` and U+212A (Kelvin sign) folds to `k`. Every other
/// non-ASCII character stays distinct from the ASCII bundle names,
/// so an unrelated entry carrying one is not refused.
fn bundle_file_name_collides(entry_name: &str, bundle_name: &str) -> bool {
    fn fold(c: char) -> char {
        match c {
            '\u{17f}' => 's',
            '\u{212a}' => 'k',
            c if c.is_ascii() => c.to_ascii_lowercase(),
            c => c,
        }
    }
    entry_name.chars().count() == bundle_name.len()
        && entry_name
            .chars()
            .zip(bundle_name.chars())
            .all(|(entry, bundle)| fold(entry) == bundle)
}

/// Refuse a bundle destination that cannot be installed into
/// without destroying something the bundle does not own: a path
/// that exists and is not a directory, a directory squatting on a
/// bundle file name, or a case variant of one (see the variant
/// comment inside). Returns `(exists, is_symlink)` for a
/// destination that may proceed. Run before staging and again
/// immediately before installing, so a destination that changed
/// while the bundle staged is re-judged instead of acted on
/// from the stale verdict.
pub(crate) fn preflight_bundle_destination(
    root: &std::path::Path,
    dir: &str,
) -> Result<(bool, bool), ExportError> {
    use std::fs;

    // Preflight, before touching anything: refuse a destination that
    // is not a directory, and a directory squatting on a bundle file
    // name (replacing it would delete a tree this export does not own).
    let mut dest_exists = false;
    let mut dest_is_symlink = false;
    match fs::symlink_metadata(root) {
        Ok(md) if md.file_type().is_symlink() => {
            dest_exists = true;
            dest_is_symlink = true;
        }
        Ok(md) if md.is_dir() => dest_exists = true,
        Ok(_) => {
            return Err(ExportError::Internal(format!(
                "failed to create export directory {dir}: path exists and is not a directory"
            )));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(ExportError::Internal(format!(
                "failed to create export directory {dir}: {e}"
            )));
        }
    }
    if dest_exists {
        for name in BUNDLE_FILE_NAMES {
            if let Ok(md) = fs::symlink_metadata(root.join(name))
                && md.is_dir()
            {
                return Err(ExportError::Internal(format!(
                    "export path {name} in {dir} is a directory; refusing to replace it"
                )));
            }
        }
        // A case variant of a bundle file name is not a bundle file,
        // so it must survive like any unrelated entry — but on a
        // case-insensitive filesystem (default macOS/Windows) it IS
        // the bundle file's directory entry: the in-place install
        // renames over it and reports success, the swap installs the
        // new bundle and then strands the previous directory aside
        // at carry-over, and a now-empty section's variant is
        // deleted as stale. Windows additionally strips trailing
        // dots/spaces, so `metadata.json.` conflates the same way,
        // and ASCII case is not the whole fold: U+017F (long s)
        // case-folds to `s` and U+212A (Kelvin sign) to `k`, so
        // `metadata.jſon` and `low_stocK_alerts.csv`
        // collide with bundle names on APFS exactly as
        // `Metadata.json` does (probed: EEXIST beside the bundle
        // name). Those are the only non-ASCII characters that
        // case-fold onto letters the bundle names use.
        // Refuse before touching anything, on every filesystem, so
        // a bundle directory also stays safe to copy onto a
        // case-insensitive one. Failing to list the destination
        // refuses too: without the listing, no variant can be
        // ruled out.
        let entries = fs::read_dir(root).map_err(|e| {
            ExportError::Internal(format!("failed to read export directory {dir}: {e}"))
        })?;
        for entry in entries {
            let entry = entry.map_err(|e| {
                ExportError::Internal(format!("failed to read export directory {dir}: {e}"))
            })?;
            let entry_name = entry.file_name().to_string_lossy().into_owned();
            let folded = entry_name.trim_end_matches(['.', ' ']);
            if let Some(bundle_name) = BUNDLE_FILE_NAMES
                .iter()
                .find(|name| bundle_file_name_collides(folded, name))
                && entry_name != *bundle_name
            {
                return Err(ExportError::Internal(format!(
                    "export directory {dir} holds {entry_name}, which collides with                      bundle file {bundle_name} on a case-insensitive filesystem;                      refusing to replace it"
                )));
            }
        }
    }
    Ok((dest_exists, dest_is_symlink))
}
