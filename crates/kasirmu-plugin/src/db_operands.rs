//! Target-operand scans for the plugin SQL validator, split out of
//! `db.rs` when the INTO / UPDATE / TABLE scan pushed that file over
//! the production size budget. Both scans name the table operand a
//! keyword position binds, recording both parts of a
//! schema-qualified name through `super::push_table_operand`. The
//! literal-blanking lexical scan the validator runs before those
//! scans lives here too, split out with them.

use super::{ident_end, is_ident_start, push_table_operand, skip_string_literal, skip_ws, word_at};

/// Name every foreign-key parent a REFERENCES clause binds, column-
/// constraint and table-constraint forms alike. Lexical scan skipping
/// string literals (the word REFERENCES inside a value is data, not a
/// clause); the operand goes through `push_table_operand`, so a
/// schema-qualified parent records both names like a FROM operand.
pub(super) fn extract_references_tables(sql: &str, tables: &mut Vec<String>) {
    let bytes = sql.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => i = skip_string_literal(bytes, i),
            b if is_ident_start(b) => {
                let end = ident_end(bytes, i);
                if sql[i..end].eq_ignore_ascii_case("REFERENCES") {
                    let start = skip_ws(bytes, end);
                    if start < bytes.len() && is_ident_start(bytes[start]) {
                        let table_end = ident_end(bytes, start);
                        i = push_table_operand(sql, start, table_end, &[], tables);
                        continue;
                    }
                }
                i = end;
            }
            _ => i += 1,
        }
    }
}

/// Name the target operand of every INTO / UPDATE / TABLE keyword,
/// recording both parts of a schema-qualified target through
/// `push_table_operand`. The keyword regexes in
/// `extract_table_references` capture the same positions but only
/// the first identifier, so they stay as the unqualified net and
/// this scan adds the second name they cannot see. The operand
/// rules mirror those patterns: UPDATE skips its optional
/// `OR <conflict>` clause and the two no-table shapes (`ON UPDATE
/// <action>`, `DO UPDATE SET`), TABLE skips `IF [NOT] EXISTS`.
/// String literals are skipped lexically; the caller passes
/// blanked text, so a keyword inside a value is already spaces.
pub(super) fn extract_target_operands(sql: &str, tables: &mut Vec<String>) {
    let bytes = sql.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => i = skip_string_literal(bytes, i),
            b if is_ident_start(b) => {
                let end = ident_end(bytes, i);
                let word = &sql[i..end];
                let is_into = word.eq_ignore_ascii_case("INTO");
                let is_update = word.eq_ignore_ascii_case("UPDATE");
                let is_table = word.eq_ignore_ascii_case("TABLE");
                if !is_into && !is_update && !is_table {
                    i = end;
                    continue;
                }
                let Some((mut start, mut operand_end)) = word_at(bytes, end) else {
                    i = end;
                    continue;
                };
                if is_update {
                    // The two no-table UPDATEs, discriminated by the
                    // preceding word exactly as the UPDATE pattern
                    // discriminates them.
                    let before = sql[..i].trim_end();
                    let prev_start = before
                        .char_indices()
                        .rev()
                        .find(|(_, c)| !c.is_ascii_alphanumeric() && *c != '_')
                        .map_or(0, |(idx, c)| idx + c.len_utf8());
                    let prev = &before[prev_start..];
                    if prev.eq_ignore_ascii_case("ON")
                        || (sql[start..operand_end].eq_ignore_ascii_case("SET")
                            && prev.eq_ignore_ascii_case("DO"))
                    {
                        i = end;
                        continue;
                    }
                    // Optional `OR <conflict>` before the target.
                    if sql[start..operand_end].eq_ignore_ascii_case("OR") {
                        if let Some((conflict_start, conflict_end)) = word_at(bytes, operand_end) {
                            let conflict = &sql[conflict_start..conflict_end];
                            if ["ROLLBACK", "ABORT", "FAIL", "IGNORE", "REPLACE"]
                                .iter()
                                .any(|kw| conflict.eq_ignore_ascii_case(kw))
                            {
                                match word_at(bytes, conflict_end) {
                                    Some((target_start, target_end)) => {
                                        start = target_start;
                                        operand_end = target_end;
                                    }
                                    None => {
                                        i = end;
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                }
                if is_table && sql[start..operand_end].eq_ignore_ascii_case("IF") {
                    // Optional `IF [NOT] EXISTS` before the target;
                    // only the full form is skipped, mirroring
                    // TABLE_PATTERN.
                    let mut probe = operand_end;
                    if let Some((next_start, next_end)) = word_at(bytes, probe) {
                        if sql[next_start..next_end].eq_ignore_ascii_case("NOT") {
                            probe = next_end;
                        }
                    }
                    if let Some((exists_start, exists_end)) = word_at(bytes, probe) {
                        if sql[exists_start..exists_end].eq_ignore_ascii_case("EXISTS") {
                            match word_at(bytes, exists_end) {
                                Some((target_start, target_end)) => {
                                    start = target_start;
                                    operand_end = target_end;
                                }
                                None => {
                                    i = end;
                                    continue;
                                }
                            }
                        }
                    }
                }
                i = push_table_operand(sql, start, operand_end, &[], tables);
            }
            _ => i += 1,
        }
    }
}

/// Refuse a statement nested deeper than
/// `super::MAX_SQL_NESTING_DEPTH` parentheses. Counted on the
/// literal-blanked text the caller passes, so parentheses inside
/// string literals (already spaces there) never count. Runs before
/// the recursive comma-join scan in `super::extract_table_references`
/// can turn nesting depth into host call-stack depth.
pub(super) fn ensure_sql_nesting_within_budget(blanked: &str) -> Result<(), crate::PluginError> {
    let mut depth = 0usize;
    for byte in blanked.bytes() {
        match byte {
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth > super::MAX_SQL_NESTING_DEPTH {
            return Err(crate::PluginError::PermissionDenied(format!(
                "statement nesting exceeds {} parenthesis levels — flatten the statement",
                super::MAX_SQL_NESTING_DEPTH
            )));
        }
    }
    Ok(())
}

/// Refuse statement text longer than `super::MAX_SQL_TEXT_BYTES`.
/// Runs on the raw text before the caller copies/tokenises it for
/// the lexical scans, so the refusal lands before validation has
/// paid for the text several times over.
pub(super) fn ensure_sql_text_within_budget(sql: &str) -> Result<(), crate::PluginError> {
    if sql.len() > super::MAX_SQL_TEXT_BYTES {
        return Err(crate::PluginError::PermissionDenied(format!(
            "SQL text is {} bytes, which exceeds the maximum of {} bytes \
             -- plugin statements are capped at {} bytes; split the \
             statement or batch",
            sql.len(),
            super::MAX_SQL_TEXT_BYTES,
            super::MAX_SQL_TEXT_BYTES
        )));
    }
    Ok(())
}

/// Replace every byte inside a single-quoted string literal with a
/// space, keeping the delimiting quotes and the exact byte length,
/// so offsets in the blanked text still align with the original.
/// `''` inside a literal is an escaped quote and does not end it;
/// an unterminated literal blanks to the end of the text (the
/// quoted-identifier scan rejects it separately, fail-closed).
pub(super) fn blank_string_literals(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut out = bytes.to_vec();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\'' {
            let end = skip_string_literal(bytes, i);
            // Blank the interior; keep both delimiting quotes when the
            // literal terminated (end - 1 is the closing quote).
            let interior_end = if end > i + 1 && bytes[end - 1] == b'\'' {
                end - 1
            } else {
                end
            };
            for slot in &mut out[i + 1..interior_end] {
                *slot = b' ';
            }
            i = end;
        } else {
            i += 1;
        }
    }
    // Only ASCII bytes were replaced with ASCII spaces, so the
    // result is still valid UTF-8 wherever the input was.
    String::from_utf8(out).expect("blanking ASCII bytes preserves UTF-8")
}
