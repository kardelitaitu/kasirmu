use super::*;

#[test]
fn formatted_receipt_starts_with_init() {
    let data = format_receipt("Hello\nWorld");
    assert!(data.starts_with(ESC_INIT), "missing ESC @ init");
}

#[test]
fn formatted_receipt_contains_body_text() {
    let data = format_receipt("Hello\nWorld");
    assert!(
        data.windows(b"Hello".len()).any(|w| w == b"Hello"),
        "missing body text"
    );
}

#[test]
fn formatted_receipt_has_line_feeds() {
    let data = format_receipt("Hello\nWorld");
    assert!(
        data.windows(LF.len()).any(|w| w == LF),
        "missing line feeds"
    );
}

#[test]
fn cut_commands_are_correct() {
    assert_eq!(CUT_FULL, &[0x1D, 0x56, 0x00]);
    assert_eq!(CUT_PARTIAL, &[0x1D, 0x56, 0x01]);
}

#[test]
fn cut_command_selects_the_exact_bytes_for_the_configured_cut() {
    // Exact bytes, not the constants compared to themselves: GS V 0 is
    // a full cut, GS V 1 leaves a tab. This pins the selection the
    // Android Bluetooth driver makes through this seam, since that
    // driver does not compile in a host test run and a swapped arm
    // there was previously invisible.
    assert_eq!(cut_command(false), &[0x1D, 0x56, 0x00]);
    assert_eq!(cut_command(true), &[0x1D, 0x56, 0x01]);
}

#[test]
fn print_payload_at_exactly_the_maximum_is_allowed_and_one_over_is_refused() {
    // MAX_PRINT_PAYLOAD_BYTES is the maximum *allowable* size, so a
    // payload of exactly that length passes and only MAX + 1 refuses.
    // A `>=` gate in the shared check — the gate the Android
    // Bluetooth driver now routes both of its size checks through —
    // must fail here.
    assert!(check_print_payload_len(0).is_ok());
    assert!(check_print_payload_len(MAX_PRINT_PAYLOAD_BYTES).is_ok());
    assert!(matches!(
        check_print_payload_len(MAX_PRINT_PAYLOAD_BYTES + 1),
        Err(crate::error::HalError::Protocol(_))
    ));
}

#[test]
fn kick_drawer_commands_are_correct() {
    // ESC p 0 25 50 — pin 2, 25*2ms on, 50*2ms off
    assert_eq!(KICK_DRAWER_PIN2, &[0x1B, 0x70, 0x00, 0x19, 0x32]);
    // ESC p 1 25 50 — pin 5, 25*2ms on, 50*2ms off
    assert_eq!(KICK_DRAWER_PIN5, &[0x1B, 0x70, 0x01, 0x19, 0x32]);
}

#[test]
fn alignment_commands_are_correct() {
    assert_eq!(ALIGN_LEFT, &[0x1B, 0x61, 0x00]);
    assert_eq!(ALIGN_CENTER, &[0x1B, 0x61, 0x01]);
    assert_eq!(ALIGN_RIGHT, &[0x1B, 0x61, 0x02]);
}

#[test]
fn bold_commands_are_correct() {
    assert_eq!(BOLD_ON, &[0x1B, 0x45, 0x01]);
    assert_eq!(BOLD_OFF, &[0x1B, 0x45, 0x00]);
}

#[test]
fn size_commands_are_correct() {
    assert_eq!(SIZE_NORMAL, &[0x1D, 0x21, 0x00]);
    assert_eq!(DBL_HEIGHT, &[0x1D, 0x21, 0x01]);
    assert_eq!(DBL_WIDTH, &[0x1D, 0x21, 0x10]);
    assert_eq!(DBL_BOTH, &[0x1D, 0x21, 0x11]);
}

#[test]
fn feed_n_produces_correct_bytes() {
    assert_eq!(feed(3), &[0x1B, 0x64, 3]);
    assert_eq!(feed(0), &[0x1B, 0x64, 0]);
}

// ── Barcode commands ─────────────────────────────────────────────

#[test]
fn barcode_code128_starts_with_gs_h() {
    let cmd = barcode(BarcodeType::Code128, b"REC-001");
    // Should start with GS h A0 (set height)
    assert_eq!(cmd[..3], [0x1D, 0x68, 0xA0], "missing GS h height");
    // Should contain GS H 02 (HRI below)
    assert!(cmd.windows(3).any(|w| w == [0x1D, 0x48, 0x02]));
    // Should contain GS k 73 n data (print barcode); n counts the
    // {B code-set selector prepended to the 7 data bytes.
    assert!(cmd.windows(4).any(|w| w == [0x1D, 0x6B, 73, 9]));
    // Data should be present
    let data_start = cmd.windows(7).position(|w| w == b"REC-001");
    assert!(data_start.is_some(), "missing barcode data");
}

#[test]
fn barcode_code128_payload_carries_code_set_b_selector_and_escapes_braces() {
    // GS k CODE128 (m=73) requires the data to open with a code-set
    // selector {A/{B/{C: without one the printer stops command
    // processing and treats the payload as normal text, so the
    // receipt barcode never prints as a barcode at all. A literal
    // "{" in the data must be doubled, or "{A" in a receipt number
    // silently switches code set mid-symbol and encodes different
    // content than the caller asked for.
    let cmd = barcode(BarcodeType::Code128, b"#REC-001");
    assert!(
        cmd.windows(4).any(|w| w == [0x1D, 0x6B, 73, 10]),
        "length byte must count the 2 selector bytes: {cmd:02X?}"
    );
    assert!(cmd.ends_with(b"{B#REC-001"), "{cmd:02X?}");

    let cmd = barcode(BarcodeType::Code128, b"A{B}C");
    assert!(cmd.ends_with(b"{BA{{B}C"), "braces doubled: {cmd:02X?}");
    assert!(cmd.windows(4).any(|w| w == [0x1D, 0x6B, 73, 8]));

    // The 255-byte length ceiling applies to the ENCODED payload:
    // 253 plain bytes + selector exactly fill it, 254 refuse whole.
    let cmd = barcode(BarcodeType::Code128, &vec![b'A'; 253]);
    assert!(cmd.windows(4).any(|w| w == [0x1D, 0x6B, 73, 255]));
    assert!(barcode(BarcodeType::Code128, &vec![b'A'; 254]).is_empty());
    // Brace escaping counts too: 252 bytes with one brace encode to
    // 255 (ok), 253 bytes with one brace encode to 256 (refused).
    let mut data = vec![b'A'; 251];
    data.push(b'{');
    assert!(!barcode(BarcodeType::Code128, &data).is_empty());
    data.push(b'A');
    assert!(barcode(BarcodeType::Code128, &data).is_empty());
}

#[test]
fn barcode_ean13_command_format() {
    let cmd = barcode(BarcodeType::Ean13, b"123456789012");
    // GS k 67 n 12-digit data (Function B selector; 2 is the
    // NUL-terminated Function A form this builder does not emit)
    assert!(cmd.windows(4).any(|w| w == [0x1D, 0x6B, 67, 12]));
    assert!(cmd.windows(12).any(|w| w == b"123456789012"));
}

#[test]
fn barcode_every_symbology_uses_function_b_framing() {
    // GS k has two framings: Function A (m 0-6) is data + NUL with NO
    // length byte, Function B (m 65-73) is m + length + data. This
    // builder always emits the length byte, so every symbology must
    // carry its Function B selector: with a Function A selector the
    // printer reads the length byte as the first data character and
    // then keeps consuming following receipt bytes as barcode data
    // until a NUL happens by (the cut command supplies one), so the
    // barcode is wrong and the commands after it are swallowed.
    let cases: [(BarcodeType, u8, &[u8]); 7] = [
        (BarcodeType::UpcA, 65, b"12345678901"),
        (BarcodeType::UpcE, 66, b"012345"),
        (BarcodeType::Ean13, 67, b"123456789012"),
        (BarcodeType::Ean8, 68, b"1234567"),
        (BarcodeType::Code39, 69, b"ABC-123"),
        (BarcodeType::Itf, 70, b"1234"),
        (BarcodeType::Code128, 73, b"REC-001"),
    ];
    for (kind, selector, data) in cases {
        let cmd = barcode(kind, data);
        // CODE128 additionally carries its 2-byte {B selector.
        let payload_len = data.len() + usize::from(kind == BarcodeType::Code128) * 2;
        let header = [0x1D, 0x6B, selector, payload_len as u8];
        assert!(
            cmd.windows(4).any(|w| w == header),
            "{kind:?} must emit GS k {selector} {payload_len}: {cmd:02X?}"
        );
        assert!(
            cmd.ends_with(data),
            "{kind:?} command must end with its data, nothing swallowed or appended: {cmd:02X?}"
        );
    }
}

#[test]
fn barcode_code39_data_integrity() {
    let data = b"0123456789";
    let cmd = barcode(BarcodeType::Code39, data);
    // Data should appear in the command
    assert!(cmd.windows(10).any(|w| w == data));
}

#[test]
fn barcode_over_255_bytes_is_refused_whole_not_truncated() {
    // Was: data clamped to 255, printing a valid-looking barcode for a
    // DIFFERENT (truncated) code than the caller asked for. The GS k
    // length byte cannot carry more, so oversize refuses whole — no
    // command at all, like empty data (HAL-2).
    let large_data = vec![b'A'; 300];
    assert_eq!(barcode(BarcodeType::Code128, &large_data), [] as [u8; 0]);
    assert_eq!(
        barcode(BarcodeType::Code128, &vec![b'A'; 256]),
        [] as [u8; 0]
    );
    // 254 data bytes already overflow once the 2-byte {B selector is
    // prepended (256-byte encoded payload), so they refuse too.
    assert!(barcode(BarcodeType::Code128, &vec![b'A'; 254]).is_empty());
    // Exactly at the length-byte ceiling still prints whole: 253 data
    // bytes plus the 2-byte {B selector fill the 255-byte payload.
    let cmd = barcode(BarcodeType::Code128, &vec![b'A'; 253]);
    assert!(cmd.windows(4).any(|w| w == [0x1D, 0x6B, 73, 255]));
    assert_eq!(cmd.len(), 10 + 255);
}

// ── QR code commands ─────────────────────────────────────────────

#[test]
fn qr_code_starts_with_model_selection() {
    let cmd = qr_code(b"https://example.com/pay", 4);
    // Should start with GS ( k 04 00 31 41 32 00 (model 2)
    assert_eq!(
        cmd[..9],
        [0x1D, 0x28, 0x6B, 0x04, 0x00, 0x31, 0x41, 0x32, 0x00],
        "missing QR model selection"
    );
}

#[test]
fn qr_code_contains_size_and_print_commands() {
    let cmd = qr_code(b"test", 4);
    // Should contain module size: GS ( k 03 00 31 43 04
    assert!(
        cmd.windows(8)
            .any(|w| w == [0x1D, 0x28, 0x6B, 0x03, 0x00, 0x31, 0x43, 4])
    );
    // Should contain print command: GS ( k 03 00 31 51 30
    assert!(
        cmd.windows(8)
            .any(|w| w == [0x1D, 0x28, 0x6B, 0x03, 0x00, 0x31, 0x51, 0x30])
    );
}

#[test]
fn qr_code_contains_data_bytes() {
    let data = b"payment:12345";
    let cmd = qr_code(data, 4);
    // Data should appear in store command
    assert!(cmd.windows(data.len()).any(|w| w == data));
}

#[test]
fn qr_code_module_size_clamps() {
    let cmd_low = qr_code(b"x", 1); // should clamp to 3
    let cmd_high = qr_code(b"x", 10); // should clamp to 8
    let cmd_default = qr_code(b"x", 4);
    // All should still be valid commands
    assert!(cmd_low.len() > 10);
    assert!(cmd_high.len() > 10);
    assert!(cmd_default.len() > 10);
}

#[test]
fn hal2_empty_barcode_and_qr_emit_no_command() {
    // HAL-2: this pin used to assert the opposite — an empty QR still
    // emitted model/size/store/print commands, and an empty barcode a
    // GS k with n=0. There is nothing to encode, so the honest output is
    // no command at all rather than asking the printer to render nothing.
    assert_eq!(barcode(BarcodeType::Code128, b""), [] as [u8; 0]);
    assert_eq!(qr_code(b"", 4), [] as [u8; 0]);
}

// ── HAL-1 regression: column widths are character cells, not bytes ────

#[test]
fn cell_width_counts_characters_for_every_multibyte_currency_symbol() {
    // Exactly the symbols receipt::currency_symbol returns as 2-3 byte
    // UTF-8. Under the old str::len() arithmetic each of these reported
    // 2-3 cells and stole that much padding from the price column.
    for symbol in ["€", "£", "¥", "₱", "฿", "₩"] {
        assert!(
            symbol.len() > 1,
            "{symbol} must be multi-byte or this test proves nothing"
        );
        assert_eq!(cell_width(symbol), 1, "{symbol} occupies one cell");
    }
}

#[test]
fn byte_based_padding_misaligns_and_cell_based_padding_does_not() {
    let s = "café"; // 4 cells, 5 bytes
    assert_ne!(s.len(), cell_width(s), "precondition: the two differ");

    // What the old code computed for a 10-cell column: pad spaces derived
    // from the byte length, then the value appended (the shape the line-item
    // rows use — `{:>pad$}` applied to an empty string, then the text).
    let old_line = format!("{}{}", " ".repeat(10 - s.len()), s);
    assert_ne!(
        cell_width(&old_line),
        10,
        "byte-based pad must land off-column (that was HAL-1)"
    );

    // What it computes now.
    let new_line = format!("{}{}", " ".repeat(10 - cell_width(s)), s);
    assert_eq!(cell_width(&new_line), 10, "cell-based pad aligns");
}

#[test]
fn max_print_payload_bytes_is_positive_and_bounded() {
    assert_eq!(MAX_PRINT_PAYLOAD_BYTES, 4 * 1024 * 1024);
}

#[test]
fn default_print_job_timeout_is_bounded() {
    // A compile-time bound rather than a runtime assert on a const, which clippy
    // flags as an assertion with a constant value. The intent is unchanged: the
    // default must sit inside a sane window, and this fails the BUILD if it does not.
    const _: () = assert!(DEFAULT_PRINT_JOB_TIMEOUT_SECS >= 5);
    const _: () = assert!(DEFAULT_PRINT_JOB_TIMEOUT_SECS <= 60);
}

#[test]
fn hal2_qr_store_length_never_wraps() {
    // pL/pH are a u16 length (data + 3). Past 65_532 data bytes the length
    // wrapped, so the printer consumed only the wrapped prefix as QR data
    // and read the remaining payload bytes as fresh ESC/POS commands —
    // a long payment link could inject a cut or drawer kick.
    let cmd = qr_code(&vec![b'A'; 70_000], 4);
    // Model (9) + size (8) + store header (8) + capped data + print (8).
    assert_eq!(cmd.len(), 9 + 8 + 8 + 65_532 + 8);
    assert_eq!(
        &cmd[17..25],
        &[0x1D, 0x28, 0x6B, 0xFF, 0xFF, 0x31, 0x50, 0x30],
        "store length must saturate at 0xFFFF, not wrap"
    );
    assert!(cmd[25..25 + 65_532].iter().all(|b| *b == b'A'));
    assert_eq!(
        &cmd[cmd.len() - 8..],
        &[0x1D, 0x28, 0x6B, 0x03, 0x00, 0x31, 0x51, 0x30],
        "print command must follow the stored data"
    );
    // Exactly at the cap nothing is dropped.
    assert_eq!(qr_code(&vec![b'B'; 65_532], 4).len(), cmd.len());
}

#[test]
fn hal2_legacy_receipt_neutralises_control_bytes() {
    // format_receipt is the plain-text path (print_receipt, as opposed to
    // print_raw): body text was copied verbatim, so a product name or note
    // carrying GS V 0 cut the paper and ESC p kicked the drawer. The
    // structured receipt builder already filters this; the legacy path
    // must not be the unfiltered back door.
    let data = format_receipt("Tea\x1d\x56\x00\nDrawer\x1b\x70\x00\x19\x32\nBell\x07Tab\tEnd\x7f");
    assert!(data.starts_with(ESC_INIT));
    assert!(!data.contains(&0x1D), "no GS command may be injected");
    // FONT_A (ESC M 0) is the one legitimate NUL in the stream; the
    // injected NULs must not add to it.
    assert_eq!(data.iter().filter(|b| **b == 0x00).count(), 1);
    assert!(!data.contains(&0x07), "BEL must not reach the printer");
    assert!(!data.contains(&0x7F), "DEL must not reach the printer");
    assert!(
        !data.windows(2).any(|w| w == [0x1B, 0x70]),
        "drawer kick must not be injectable"
    );
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("TeaV"), "visible characters survive: {text}");
    assert!(
        text.contains("Drawerp"),
        "visible characters survive: {text}"
    );
    assert!(
        text.contains("BellTabEnd"),
        "visible characters survive: {text}"
    );
}

#[test]
fn qr_module_size_clamp_pins_the_exact_size_byte() {
    // Length-only assertions let clamp(3, 7) survive: the size byte in
    // the GS ( k function-043 command is the behaviour.
    for (requested, expected) in [(1u8, 3u8), (3, 3), (8, 8), (10, 8)] {
        let cmd = qr_code(b"x", requested);
        assert!(
            cmd.windows(8)
                .any(|w| w == [0x1D, 0x28, 0x6B, 0x03, 0x00, 0x31, 0x43, expected]),
            "module size {requested} must print at {expected}"
        );
    }
}

#[test]
fn qr_store_length_high_byte_carries_past_255_bytes() {
    // Mutation survivor: `ph = ((len + 3) >> 7) & 0xFF` passed, because the
    // only length pin sat at the 65_532 cap where both shifts saturate the
    // header check that existed. Mid-range payloads expose the high byte.
    let cmd = qr_code(&vec![b'A'; 300], 4);
    assert_eq!(
        &cmd[17..25],
        &[0x1D, 0x28, 0x6B, 0x2F, 0x01, 0x31, 0x50, 0x30],
        "303 stored bytes encode pL=0x2F, pH=0x01"
    );
    // 253 payload bytes store 256: pL legitimately wraps to 0, pH carries.
    let cmd = qr_code(&vec![b'A'; 253], 4);
    assert_eq!(
        &cmd[17..25],
        &[0x1D, 0x28, 0x6B, 0x00, 0x01, 0x31, 0x50, 0x30],
        "256 stored bytes encode pL=0x00, pH=0x01"
    );
}

#[test]
fn sanitize_text_drops_c1_control_characters() {
    // Mutation survivor: filtering only ASCII controls passed. U+0085 and
    // U+009F are C1 controls; a printer in a legacy code page can read their
    // second UTF-8 byte as a command parameter, so they drop like ESC/GS.
    assert_eq!(sanitize_text("a\u{85}b\u{9f}c\u{7f}d"), "abcd");
    let data = format_receipt("Tea\u{85}Time\u{9f}");
    assert!(
        !data.windows(2).any(|w| w == [0xC2, 0x85]),
        "U+0085 must not reach the printer"
    );
    assert!(
        !data.windows(2).any(|w| w == [0xC2, 0x9F]),
        "U+009F must not reach the printer"
    );
    assert!(String::from_utf8_lossy(&data).contains("TeaTime"));
}
