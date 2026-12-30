use super::*;

#[test]
fn chit_contains_order_number() {
    let chit = format_kds_chit(
        Some(42),
        None,
        "Burger x2",
        2,
        "",
        "2026-07-30T12:00:00Z",
        "",
    );
    assert!(chit.text.contains("#42"));
}

#[test]
fn chit_contains_table_number() {
    let chit = format_kds_chit(
        Some(1),
        Some("T5"),
        "Fries",
        1,
        "",
        "2026-07-30T12:00:00Z",
        "",
    );
    assert!(chit.text.contains("Table: T5"));
}

#[test]
fn chit_contains_items() {
    let chit = format_kds_chit(
        Some(7),
        None,
        "Steak x2, Salad x1",
        3,
        "",
        "2026-07-30T12:00:00Z",
        "",
    );
    assert!(chit.text.contains("Steak x2"));
    assert!(chit.text.contains("Salad x1"));
}

#[test]
fn chit_contains_notes() {
    let chit = format_kds_chit(
        Some(3),
        None,
        "Pasta",
        1,
        "No cheese, gluten free",
        "2026-07-30T12:00:00Z",
        "",
    );
    assert!(chit.text.contains("NOTES:"));
    assert!(chit.text.contains("No cheese, gluten free"));
}

#[test]
fn chit_without_table_number_omits_table_line() {
    let chit = format_kds_chit(Some(5), None, "Tea", 1, "", "2026-07-30T12:00:00Z", "");
    assert!(!chit.text.contains("Table:"));
}

#[test]
fn chit_empty_notes_omits_notes_section() {
    let chit = format_kds_chit(Some(2), None, "Coffee", 1, "", "2026-07-30T12:00:00Z", "");
    assert!(!chit.text.contains("NOTES:"));
}

#[test]
fn chit_contains_received_timestamp() {
    let chit = format_kds_chit(Some(1), None, "Item", 1, "", "2026-07-30T12:34:56Z", "");
    assert!(chit.text.contains("Received: 2026-07-30T12:34:56Z"));
}

#[test]
fn chit_starts_with_esc_init() {
    let chit = format_kds_chit(Some(1), None, "Item", 1, "", "2026-07-30T12:00:00Z", "");
    assert!(chit.data.starts_with(escpos::ESC_INIT));
}

#[test]
fn chit_ends_with_full_cut() {
    let chit = format_kds_chit(Some(1), None, "Item", 1, "", "2026-07-30T12:00:00Z", "");
    assert!(chit.data.ends_with(escpos::CUT_FULL));
}

#[test]
fn chit_contains_separator() {
    let chit = format_kds_chit(Some(10), None, "Item", 1, "", "2026-07-30T12:00:00Z", "");
    assert!(chit.text.contains('─'));
}

#[test]
fn chit_contains_kitchen_order_heading() {
    let chit = format_kds_chit(Some(1), None, "Item", 1, "", "2026-07-30T12:00:00Z", "");
    assert!(chit.text.contains("KITCHEN ORDER"));
}

#[test]
fn chit_contains_item_count() {
    let chit = format_kds_chit(Some(1), None, "Item x3", 3, "", "2026-07-30T12:00:00Z", "");
    assert!(chit.text.contains("Items: 3"));
}

#[test]
fn center_text_pads_correctly() {
    let result = center_text("HELLO", 48);
    assert_eq!(result.len(), 48);
    assert_eq!(result.trim(), "HELLO");
}

#[test]
fn center_text_long_string_not_padded() {
    let long = "A".repeat(60);
    let result = center_text(&long, 48);
    assert_eq!(result.len(), 60);
}

#[test]
fn chit_handles_no_display_number() {
    let chit = format_kds_chit(None, None, "Item", 1, "", "2026-07-30T12:00:00Z", "");
    assert!(chit.text.contains("Order: --"));
}

#[test]
fn chit_handles_empty_table_string() {
    let chit = format_kds_chit(Some(1), Some(""), "Item", 1, "", "2026-07-30T12:00:00Z", "");
    assert!(!chit.text.contains("Table:"));
}

#[test]
fn chit_handles_unparseable_timestamp() {
    let chit = format_kds_chit(Some(1), None, "Item", 1, "", "not-a-timestamp", "");
    assert!(chit.text.contains("not-a-timestamp"));
}

#[test]
fn chit_prefix_renders_before_number() {
    // Render ruling: #{prefix}{n} — no zero-padded alternative arm, so the
    // same daily counter can never print two different ways.
    let chit = format_kds_chit(Some(7), None, "Item", 1, "", "2026-07-30T12:00:00Z", "B");
    assert!(chit.text.contains("Order: #B7"));
}

#[test]
fn chit_empty_prefix_keeps_plain_number() {
    // No stamped prefix (legacy rows, prefix-less locations) = the historic
    // rendering, pinned so the 16 pre-existing assertions stay valid.
    let chit = format_kds_chit(Some(7), None, "Item", 1, "", "2026-07-30T12:00:00Z", "");
    assert!(chit.text.contains("Order: #7"));
}

#[test]
fn chit_prefix_none_number_still_dash() {
    // '--' is unchanged when display_number is None, prefix or not.
    let chit = format_kds_chit(None, None, "Item", 1, "", "2026-07-30T12:00:00Z", "B");
    assert!(chit.text.contains("Order: --"));
}

#[test]
fn chit_bullets_are_formatted() {
    let chit = format_kds_chit(
        Some(1),
        None,
        "Item A, Item B",
        2,
        "",
        "2026-07-30T12:00:00Z",
        "",
    );
    assert!(chit.text.contains("  • Item A"));
    assert!(chit.text.contains("  • Item B"));
}

// ── HAL-1 regression: centering pads by character cells ───────────────

#[test]
fn center_text_is_symmetric_for_multibyte_names() {
    for name in ["Ayam Gepuk", "Kopi ☕", "Sate Padang", "Café"] {
        let centered = center_text(name, 48);
        assert_eq!(
            centered.chars().count(),
            48,
            "{name:?} did not fill the 48-cell chit width"
        );
        let left = centered.len() - centered.trim_start().len();
        let right = centered.chars().count() - centered.trim_end().chars().count();
        assert!(
            left == right || left + 1 == right || right + 1 == left,
            "{name:?} is lopsided: {left} left vs {right} right"
        );
    }
}

#[test]
fn center_text_leaves_over_width_text_untouched() {
    let wide = center_text("x".repeat(60).as_str(), 48);
    assert_eq!(wide.chars().count(), 60);
}

#[test]
fn chit_narrow_58mm_formats_within_32_columns() {
    let chit = format_kds_chit_with_width(
        Some(12),
        Some("T4"),
        "Nasi Goreng x2, Es Teh x2",
        4,
        "Pedas level 3",
        "2026-10-12T14:30:00Z",
        "",
        PaperWidth::Narrow,
    );
    assert!(chit.text.contains("#12"));
    assert!(chit.text.contains("Table: T4"));
    assert!(chit.text.contains("Pedas level 3"));

    for line in chit.text.lines() {
        let dashes = line.chars().filter(|&c| c == '─').count();
        if dashes > 0 {
            assert_eq!(dashes, 32, "separator must be exactly 32 chars on 58mm");
        }
        if line.contains("KITCHEN ORDER") || line.contains("<<< CUT HERE >>>") {
            assert!(
                escpos::cell_width(line) <= 32,
                "header/cut notice exceeds 32 chars: {line:?}"
            );
        }
    }
}

// ── HAL-2: blank fields and control-byte injection ─────────────────

#[test]
fn hal2_kds_blank_table_notes_and_prefix_print_nothing() {
    let blank = format_kds_chit(
        Some(7),
        Some("   "),
        "Tea x1",
        1,
        "   ",
        "2026-07-30T12:00:00Z",
        " ",
    );
    let absent = format_kds_chit(Some(7), None, "Tea x1", 1, "", "2026-07-30T12:00:00Z", "");
    assert_eq!(blank.text, absent.text);
    assert_eq!(blank.data, absent.data);
    assert!(blank.text.contains("Order: #7"), "{}", blank.text);
}

#[test]
fn hal2_kds_neutralises_control_bytes_in_user_text() {
    // The chit copied caller text verbatim into the ESC/POS stream, so an
    // item or note carrying GS V 0 cut the paper mid-chit — the same
    // injection the receipt builder already filters.
    let chit = format_kds_chit(
        Some(7),
        Some("T5\x1d\x56\x00"),
        "Tea\x1d\x56\x00 x1, Cake\x1b\x70\x00 x2",
        2,
        "cut\x1d\x56\x00 now",
        "2026-07-30T12:00:00Z\x07",
        "B\x1b",
    );
    let cut_commands = chit.data.windows(2).filter(|w| **w == [0x1d, 0x56]).count();
    assert_eq!(cut_commands, 1, "only the chit's own cut may appear");
    // FONT_A (ESC M 0) and CUT_FULL (GS V 0) are the two legitimate NULs
    // in the stream; the injected NULs must not add to them.
    assert_eq!(chit.data.iter().filter(|b| **b == 0x00).count(), 2);
    assert!(!chit.data.contains(&0x07), "BEL must not reach the printer");
    assert!(
        !chit.data.windows(2).any(|w| w == [0x1b, 0x70]),
        "drawer kick must not be injectable"
    );
    assert!(chit.text.contains("Order: #B7"), "{}", chit.text);
    assert!(chit.text.contains("Table: T5V"), "{}", chit.text);
    assert!(chit.text.contains("TeaV x1"), "{}", chit.text);
    assert!(chit.text.contains("NOTES: cutV now"), "{}", chit.text);
    assert!(
        chit.text
            .chars()
            .filter(|c| c.is_control())
            .all(|c| c == '\n'),
        "plain-text chit must carry no controls but newlines: {:?}",
        chit.text
    );
}

// ── Mutation pins (2026-12-30): exact chit shape ────────────────────
// Contains-only assertions let feed count, LF emission, ESC command
// order, the 80mm default width, ITEMS:/CUT HERE wording, odd-width
// centering side, and padded table/timestamp trimming all mutate
// without a test noticing. The kitchen reads this chit as the order,
// so its exact lines and byte framing are the behaviour.

#[test]
fn chit_exact_standard_text_and_escpos_framing() {
    let chit = format_kds_chit(
        Some(7),
        Some(" T5 "),
        "Steak x2, Salad x1",
        3,
        " no onion ",
        " 2026-07-30T12:00:00Z ",
        "B",
    );
    let sep = "─".repeat(48);
    let expected = [
        sep.as_str(),
        // 13 cells in 48: floor division puts the spare cell right.
        "                 KITCHEN ORDER                  ",
        sep.as_str(),
        "",
        "Order: #B7",
        "Table: T5",
        "Items: 3",
        "",
        sep.as_str(),
        "ITEMS:",
        "  • Steak x2",
        "  • Salad x1",
        sep.as_str(),
        "NOTES: no onion",
        sep.as_str(),
        "",
        "Received: 2026-07-30T12:00:00Z",
        sep.as_str(),
        "",
        "                <<< CUT HERE >>>                ",
    ]
    .join("\n");
    assert_eq!(chit.text, expected);

    // Init, line spacing, font A — in that order — then every text
    // line LF-terminated (blank lines included), feed 3, full cut.
    let mut expected_data = Vec::new();
    expected_data.extend_from_slice(&[0x1B, 0x40, 0x1B, 0x32, 0x1B, 0x4D, 0x00]);
    for line in expected.lines() {
        expected_data.extend_from_slice(line.as_bytes());
        expected_data.push(0x0A);
    }
    expected_data.extend_from_slice(&[0x1B, 0x64, 3, 0x1D, 0x56, 0x00]);
    assert_eq!(chit.data, expected_data);
}

#[test]
fn chit_item_split_needs_comma_space_and_skips_blank_segments() {
    // Item names may carry a bare comma; only ", " separates items,
    // and a blank segment between separators prints no bullet.
    let chit = format_kds_chit(
        Some(1),
        None,
        "Nasi,Spesial, , Es Teh",
        2,
        "",
        "2026-07-30T12:00:00Z",
        "",
    );
    let bullets: Vec<&str> = chit
        .text
        .lines()
        .filter(|line| line.contains('•'))
        .collect();
    assert_eq!(bullets, ["  • Nasi,Spesial", "  • Es Teh"]);
}

#[test]
fn center_text_exact_padding_sides() {
    // Odd spare cell goes right; exact-width text is untouched.
    assert_eq!(
        center_text("HELLO", 48),
        format!("{}HELLO{}", " ".repeat(21), " ".repeat(22))
    );
    assert_eq!(center_text(&"A".repeat(48), 48), "A".repeat(48));
}
