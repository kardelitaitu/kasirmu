//! Source hygiene: no double-encoded UTF-8 in this crate's Rust sources.
//!
//! HAL-MOJIBAKE-01 was filed against two lines of `kasirmu-hal` and measured
//! out as crate-agnostic: the corruption arrives with a file, not with a
//! character, so a file that passed through a non-UTF-8 pipe carries it in
//! every doc comment that used an em dash. `platform-core`'s
//! `settings/tests.rs` was that file, and it carried THREE shapes the first
//! version of this detector did not know: box-drawing section rules rendered
//! as three CP1252 characters (421 of them) beside the em dash and the arrow,
//! which is why the check below
//! derives its signatures from a general rule (run of CP1252 renderings whose
//! bytes spell valid UTF-8) instead of a table of the two shapes we had seen.
//! A table would have stayed two rows short forever.
//!
//! Nothing else sees this defect: `cargo doc` renders the mangled text as
//! plausible punctuation, rustc has no opinion about a comment's bytes, and a
//! reader only notices the stray characters in a source view, which is the
//! least-read view of a comment.

use std::fs;
use std::path::{Path, PathBuf};

/// Characters that only ever appear in a source file as the CP1252 rendering
/// of a byte: the Latin-1 supplement (`U+00A0..U+00FF`) and the CP1252
/// punctuation slots (euro sign, curly quotes, en/em dash, ellipsis, dagger,
/// trademark). One of them alone is ordinary text -- a Portuguese `â` or a
/// lone `©`. Two or more in a row is not, and a run that spells valid UTF-8
/// when its bytes are put back is double-encoded text by construction.
fn is_mojibake_prone(ch: char) -> bool {
    matches!(ch as u32, 0x00A0..=0x00FF)
        || matches!(
            ch,
            '€' | '‚'
                | 'ƒ'
                | '„'
                | '…'
                | '†'
                | '‡'
                | 'ˆ'
                | '‰'
                | 'Š'
                | '‹'
                | 'Œ'
                | 'Ž'
                | '\u{2018}'
                | '\u{2019}'
                | '\u{201C}'
                | '\u{201D}'
                | '\u{2022}'
                | '\u{2013}'
                | '\u{2014}'
                | '\u{02DC}'
                | '\u{2122}'
                | '\u{0161}'
                | '\u{203A}'
                | '\u{0153}'
                | '\u{017E}'
                | '\u{0178}'
        )
}

/// The byte this character is the CP1252 rendering of, if any. The Latin-1
/// range is its own byte value; the punctuation slots each have one byte, and
/// the four CP1252 slots that decode to nothing (`0x81`, `0x8D`, `0x8F`,
/// `0x90`, `0x9D`) can never appear in a UTF-8 sequence, so they have no
/// reverse mapping.
fn cp1252_byte(ch: char) -> Option<u8> {
    let cp = ch as u32;
    if (0x00A0..=0x00FF).contains(&cp) {
        return Some(cp as u8);
    }
    let byte = match ch {
        '\u{20AC}' => 0x80,
        '\u{201A}' => 0x82,
        '\u{0192}' => 0x83,
        '\u{201E}' => 0x84,
        '\u{2026}' => 0x85,
        '\u{2020}' => 0x86,
        '\u{2021}' => 0x87,
        '\u{02C6}' => 0x88,
        '\u{2030}' => 0x89,
        '\u{0160}' => 0x8A,
        '\u{2039}' => 0x8B,
        '\u{0152}' => 0x8C,
        '\u{017D}' => 0x8E,
        '\u{2018}' => 0x91,
        '\u{2019}' => 0x92,
        '\u{201C}' => 0x93,
        '\u{201D}' => 0x94,
        '\u{2022}' => 0x95,
        '\u{2013}' => 0x96,
        '\u{2014}' => 0x97,
        '\u{02DC}' => 0x98,
        '\u{2122}' => 0x99,
        '\u{0161}' => 0x9A,
        '\u{203A}' => 0x9B,
        '\u{0153}' => 0x9C,
        '\u{017E}' => 0x9E,
        '\u{0178}' => 0x9F,
        _ => return None,
    };
    Some(byte)
}

/// `(the mangled run, what those bytes actually spell)`, one entry per
/// double-encoded run in the text.
fn double_encoded_runs(text: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut runs = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        if !is_mojibake_prone(chars[at]) {
            at += 1;
            continue;
        }
        let start = at;
        while at < chars.len() && is_mojibake_prone(chars[at]) {
            at += 1;
        }
        if at - start < 2 {
            continue;
        }
        let mut bytes: Vec<u8> = Vec::new();
        let mut mappable = true;
        for ch in &chars[start..at] {
            match cp1252_byte(*ch) {
                Some(byte) => bytes.push(byte),
                None => {
                    mappable = false;
                    break;
                }
            }
        }
        if !mappable {
            continue;
        }
        // A run whose bytes are not valid UTF-8 is not a double-encoding of
        // anything, so leave it alone rather than guess.
        if let Ok(recovered) = std::str::from_utf8(&bytes) {
            let run: String = chars[start..at].iter().collect();
            runs.push((run, recovered.to_string()));
        }
    }
    runs
}

/// Every `.rs` file under the crate, skipping build output and the dependency
/// checkout so the test reads sources it owns only.
fn rust_sources(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                match name.as_deref() {
                    Some("target") | Some("node_modules") | Some(".git") => continue,
                    _ => stack.push(path),
                }
            } else if path.extension().map(|e| e == "rs").unwrap_or(false) {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// The detector. RED while any source file in this crate carries a
/// double-encoded run, GREEN once its sources are clean, and red again the
/// moment a commit re-introduces one -- including through an edit that "fixes"
/// a doc by copying text out of a mojibake page, which is how this shape
/// travels. Its twin for the other crate keeps the same rule; a repo-wide
/// detector that would also cover `scripts/` and `ui/` is recorded as a
/// follow-up, not built here, because it would need a runner to be more than a
/// local-only check.
#[test]
fn no_source_file_carries_double_encoded_utf8() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut offenders: Vec<String> = Vec::new();
    for path in rust_sources(root) {
        let Ok(bytes) = fs::read(&path) else { continue };
        let Ok(text) = std::str::from_utf8(&bytes) else {
            offenders.push(format!("{}: is not valid UTF-8", path.display()));
            continue;
        };
        let runs = double_encoded_runs(text);
        if runs.is_empty() {
            continue;
        }
        let shown = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let examples: Vec<String> = runs
            .iter()
            .take(4)
            .map(|(mangled, recovered)| format!("`{mangled}` -> `{recovered}`"))
            .collect();
        offenders.push(format!(
            "{shown}: {} double-encoded run(s), e.g. {}",
            runs.len(),
            examples.join(", ")
        ));
    }
    assert!(
        offenders.is_empty(),
        "double-encoded UTF-8 in platform-core sources (these doc comments were read \
         as CP1252 and written back; repair by replacing each mangled run with the \
         characters its bytes spell):\n  {}",
        offenders.join("\n  ")
    );
}
