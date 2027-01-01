//! CSV cell escaping for bundle sections: formula neutralisation
//! and quoting, shared by the string and streaming row writers.

/// Neutralising prefix for a cell a spreadsheet would evaluate as a
/// formula. The rule matches the CLI writer and the UI escapers
/// (CLI-EXPORT-CSV-FORMULA-01): a cell beginning with `=`, `+`, `-`,
/// `@`, TAB or CR gets a leading `'`, so the CSV surfaces cannot
/// disagree about a cell — negative totals included, deliberately.
///
/// Spreadsheets also trim leading whitespace/control characters before
/// the formula check, so the trigger scan skips that padding (` =2+5`
/// evaluates like `=2+5`) and `|`/`%` triggers are covered too — the
/// same rule the bridge audit export and the CLI writer apply.
pub(crate) fn csv_formula_prefix(value: &str) -> &'static str {
    let formula = value.chars().next().is_some_and(char::is_control)
        || matches!(
            value
                .trim_start_matches(|c: char| c.is_whitespace() || c.is_control())
                .chars()
                .next(),
            Some('=' | '+' | '-' | '@' | '|' | '%')
        );
    if formula { "'" } else { "" }
}

/// Whether a cell must be quoted: it contains the delimiter, a quote,
/// or a line break. A bare CR counts — record-splitting parsers read
/// an unquoted CR as a row break, tearing the field across rows.
pub(crate) fn csv_needs_quotes(value: &str) -> bool {
    value.contains([',', '"', '\n', '\r'])
}

/// CSV escape — neutralises a formula-leading cell, then wraps it in
/// quotes (escaping internal quotes) when it needs them.
pub(crate) fn csv_cell(value: &str) -> String {
    let prefix = csv_formula_prefix(value);
    if csv_needs_quotes(value) {
        format!("\"{prefix}{}\"", value.replace('"', "\"\""))
    } else {
        format!("{prefix}{value}")
    }
}

/// Write a CSV row from an iterator of cells.
#[allow(dead_code)]
pub(crate) fn csv_row(cells: impl Iterator<Item = String>) -> String {
    cells.map(|c| csv_cell(&c)).collect::<Vec<_>>().join(",")
}

pub(crate) fn write_csv_cell<W: std::io::Write>(w: &mut W, value: &str) -> std::io::Result<()> {
    // Streaming twin of `csv_cell` — same neutralisation, same quoting.
    let prefix = csv_formula_prefix(value);
    if csv_needs_quotes(value) {
        w.write_all(b"\"")?;
        w.write_all(prefix.as_bytes())?;
        for byte in value.bytes() {
            if byte == b'"' {
                w.write_all(b"\"\"")?;
            } else {
                w.write_all(&[byte])?;
            }
        }
        w.write_all(b"\"")?;
    } else {
        w.write_all(prefix.as_bytes())?;
        w.write_all(value.as_bytes())?;
    }
    Ok(())
}

pub(crate) fn write_csv_row<W: std::io::Write, I>(w: &mut W, cells: I) -> std::io::Result<()>
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    let mut first = true;
    for c in cells {
        if !first {
            w.write_all(b",")?;
        }
        first = false;
        write_csv_cell(w, c.as_ref())?;
    }
    w.write_all(b"\n")
}
