use super::*;

#[test]
fn hid_key_parses_letter() {
    assert_eq!(decode_key(0x04, false, false), Some('a'));
}

#[test]
fn hid_key_with_shift_gives_uppercase() {
    assert_eq!(decode_key(0x04, true, false), Some('A'));
}

#[test]
fn hid_key_no_key_returns_none() {
    assert_eq!(decode_key(0x00, false, false), None);
}

#[test]
fn hid_key_enter_is_newline() {
    assert_eq!(decode_key(0x28, false, false), Some('\n'));
}

#[test]
fn hid_key_digit_shifted_gives_symbol() {
    assert_eq!(decode_key(0x1E, true, false), Some('!'));
}

#[test]
fn hid_key_space() {
    assert_eq!(decode_key(0x2C, false, false), Some(' '));
}

/// `MAX_BARCODE_LEN`'s doc must keep stating BYTES, in every copy that survives.
///
/// WHY THIS EXISTS. The constant WAS defined independently in three driver modules --
/// `usb_scanner`, `bt_scanner` and `serial_scanner` -- with no shared source, so their
/// docs could drift while the VALUE agreed. They had: `usb_scanner` said "1024 chars"
/// where the other two said "1024 bytes", and the check in all three is a byte length
/// (`String::len()` for the HID path, `Vec<u8>::len()` for the two byte-buffer paths).
///
/// Harmless at the time -- every entry in the HID table is ASCII, so the counts coincide --
/// but the doc is what a reader trusts, and a non-ASCII key added to that table would make
/// the two diverge under a comment denying it.
///
/// AMENDED for O-M42. The serial and Bluetooth scanners no longer keep their own copy:
/// their one-byte-per-read loops were replaced by the shared, buffered
/// `transport::barcode_reader` loop, which now OWNS `MAX_BARCODE_LEN` (the drivers
/// re-export it, so the public path `drivers::*_scanner::MAX_BARCODE_LEN` still resolves
/// and still equals 1024). The list below therefore names the shared home in place of the
/// two retired copies. The rule is unchanged: any module that DEFINES the constant must
/// state bytes, and must define it as 1024.
///
/// Pinned as a SOURCE assertion because the defect was in the prose, not the behaviour:
/// a byte count cannot observe a wrong unit while the inputs happen to be ASCII.
#[test]
fn max_barcode_len_docs_agree_on_the_unit_across_all_copies() {
    let copies = [
        ("usb_scanner.rs", include_str!("usb_scanner.rs")),
        (
            "transport/barcode_reader.rs",
            include_str!("../transport/barcode_reader.rs"),
        ),
    ];

    for (name, source) in copies {
        let doc = source
            .lines()
            .find(|l| l.contains("Maximum length of a single scanned barcode"))
            .unwrap_or_else(|| panic!("{name} lost the MAX_BARCODE_LEN doc line"));
        let msg =
            format!("{name}'s MAX_BARCODE_LEN doc must state BYTES, because all three bounds are ")
                + "byte lengths (String::len() / Vec<u8>::len()); got: "
                + doc;
        assert!(doc.contains("bytes") && !doc.contains("chars"), "{msg}");
        assert!(
            source.contains("MAX_BARCODE_LEN: usize = 1024;"),
            "{name} must define MAX_BARCODE_LEN = 1024"
        );
    }
}

// ── HAL-4: modifier / keypad decoding ───────────────────────────

#[test]
fn hid_report_ctrl_or_alt_or_gui_combo_is_not_a_character() {
    // Ctrl+A, Alt+A, GUI+A, Ctrl+Enter: control combos must not leak
    // plain characters (or a terminator) into a barcode.
    for modifiers in [0x01u8, 0x04, 0x08, 0x10, 0x40, 0x80, 0x03] {
        let mut acc = HidScanAccumulator::new();
        tap(&mut acc, modifiers, 0x04);
        tap(&mut acc, 0, 0x05); // b
        assert_eq!(
            tap(&mut acc, 0, 0x28).expect("code").code,
            "b",
            "modifiers {modifiers:#04x}"
        );
    }
    let mut acc = HidScanAccumulator::new();
    tap(&mut acc, 0, 0x04); // a
    assert!(
        tap(&mut acc, 0x01, 0x28).is_none(),
        "Ctrl+Enter must not terminate"
    );
    tap(&mut acc, 0, 0x05); // b
    assert_eq!(tap(&mut acc, 0, 0x28).expect("code").code, "ab");
}

#[test]
fn hid_report_both_shifts_still_shift() {
    let mut acc = HidScanAccumulator::new();
    tap(&mut acc, 0x22, 0x04);
    assert_eq!(tap(&mut acc, 0, 0x28).expect("code").code, "A");
}

#[test]
fn hid_key_keypad_digits_and_enter_decode() {
    // Scanners in numpad mode send keypad usages, not the number row.
    for (usage, expected) in [
        (0x59u8, '1'),
        (0x5A, '2'),
        (0x5B, '3'),
        (0x5C, '4'),
        (0x5D, '5'),
        (0x5E, '6'),
        (0x5F, '7'),
        (0x60, '8'),
        (0x61, '9'),
        (0x62, '0'),
        (0x63, '.'),
        (0x54, '/'),
        (0x55, '*'),
        (0x56, '-'),
        (0x57, '+'),
        (0x58, '\n'),
    ] {
        assert_eq!(
            decode_key(usage, false, false),
            Some(expected),
            "usage {usage:#04x}"
        );
    }
}

#[test]
fn hid_key_tab_decodes() {
    assert_eq!(decode_key(0x2B, false, false), Some('\t'));
}

#[test]
fn hid_key_rollover_and_unknown_usages_are_none() {
    for usage in [0x01u8, 0x02, 0x03, 0x29, 0x3A, 0x39, 0xFF] {
        assert_eq!(decode_key(usage, false, false), None, "usage {usage:#04x}");
    }
}

// ── HAL-4: pure accumulator (extracted from spawn_blocking) ────

fn report(modifiers: u8, keys: &[u8]) -> [u8; 8] {
    let mut r = [0u8; 8];
    r[0] = modifiers;
    r[2..2 + keys.len()].copy_from_slice(keys);
    r
}

/// Feed a press+release pair for one usage, like a real scanner.
fn tap(acc: &mut HidScanAccumulator, modifiers: u8, key: u8) -> Option<Barcode> {
    let out = acc.feed_report(&report(modifiers, &[key]));
    acc.feed_report(&report(0, &[]));
    out
}

#[test]
fn accumulator_multi_key_report_yields_every_key_in_slot_order() {
    let mut acc = HidScanAccumulator::new();
    // 'a','b','c' in ONE report: report[2]-only decoding kept just 'a'.
    assert!(acc.feed_report(&report(0, &[0x04, 0x05, 0x06])).is_none());
    acc.feed_report(&report(0, &[]));
    let code = tap(&mut acc, 0, 0x28).expect("enter completes");
    assert_eq!(code.code, "abc");
}

#[test]
fn accumulator_enter_in_later_slot_terminates() {
    let mut acc = HidScanAccumulator::new();
    let code = acc
        .feed_report(&report(0, &[0x04, 0x05, 0x28]))
        .expect("enter in slot 3 must terminate");
    assert_eq!(code.code, "ab");
}

#[test]
fn accumulator_keys_after_terminator_start_next_code() {
    let mut acc = HidScanAccumulator::new();
    let first = acc
        .feed_report(&report(0, &[0x04, 0x28, 0x05, 0x06]))
        .expect("first code");
    assert_eq!(first.code, "a");
    acc.feed_report(&report(0, &[]));
    let second = tap(&mut acc, 0, 0x28).expect("second code");
    assert_eq!(second.code, "bc", "keys behind the terminator are retained");
}

#[test]
fn accumulator_two_codes_in_one_report_queue_in_order() {
    // The first Enter completes "ab"; the keys behind it, closed by
    // keypad Enter (a distinct usage, so the snapshot dedupe does not
    // eat the second terminator), complete "c" in the same report.
    // The second code queues for the next poll, in order.
    let mut acc = HidScanAccumulator::with_cap(2);
    let first = acc
        .feed_report(&report(0, &[0x04, 0x05, 0x28, 0x06, 0x58]))
        .expect("first");
    assert_eq!(first.code, "ab");
    let second = acc.take_queued().expect("second queued for next poll");
    assert_eq!(second.code, "c");
    assert!(acc.take_queued().is_none());
}

#[test]
fn accumulator_held_key_report_repeat_does_not_duplicate() {
    let mut acc = HidScanAccumulator::new();
    acc.feed_report(&report(0, &[0x04]));
    acc.feed_report(&report(0, &[0x04])); // same snapshot again: still held
    acc.feed_report(&report(0, &[0x04, 0x05])); // b joins, a still held
    acc.feed_report(&report(0, &[]));
    let code = tap(&mut acc, 0, 0x28).expect("code");
    assert_eq!(code.code, "ab");
}

#[test]
fn accumulator_same_key_twice_with_release_between_repeats() {
    let mut acc = HidScanAccumulator::new();
    tap(&mut acc, 0, 0x1E); // '1'
    tap(&mut acc, 0, 0x1E); // '1' again
    let code = tap(&mut acc, 0, 0x28).expect("code");
    assert_eq!(code.code, "11");
}

#[test]
fn accumulator_caps_lock_toggles_letters_and_shift_inverts() {
    let mut acc = HidScanAccumulator::new();
    tap(&mut acc, 0, 0x39); // Caps Lock on
    tap(&mut acc, 0, 0x04); // A
    tap(&mut acc, 0x02, 0x05); // Shift+B under caps -> b
    tap(&mut acc, 0, 0x1E); // caps does not shift digits -> 1
    tap(&mut acc, 0x02, 0x1E); // shift+digit -> !
    tap(&mut acc, 0, 0x39); // Caps Lock off
    tap(&mut acc, 0, 0x06); // c
    let code = tap(&mut acc, 0, 0x28).expect("code");
    assert_eq!(code.code, "Ab1!c");
}

#[test]
fn accumulator_caps_lock_held_report_does_not_retoggle() {
    let mut acc = HidScanAccumulator::new();
    acc.feed_report(&report(0, &[0x39]));
    acc.feed_report(&report(0, &[0x39])); // held, not a second press
    acc.feed_report(&report(0, &[]));
    tap(&mut acc, 0, 0x04);
    let code = tap(&mut acc, 0, 0x28).expect("code");
    assert_eq!(code.code, "A");
}

#[test]
fn accumulator_ctrl_chord_leaks_nothing_and_release_does_not_fire() {
    let mut acc = HidScanAccumulator::new();
    acc.feed_report(&report(0x01, &[0x04])); // Ctrl+A
    acc.feed_report(&report(0, &[0x04])); // Ctrl released, A still held
    acc.feed_report(&report(0, &[]));
    tap(&mut acc, 0, 0x05); // b
    let code = tap(&mut acc, 0, 0x28).expect("code");
    assert_eq!(code.code, "b");
}

#[test]
fn accumulator_spurious_enter_and_whitespace_only_code_are_skipped() {
    let mut acc = HidScanAccumulator::new();
    assert!(tap(&mut acc, 0, 0x28).is_none(), "spurious enter");
    tap(&mut acc, 0, 0x2C); // space
    tap(&mut acc, 0, 0x2C); // space
    assert!(
        tap(&mut acc, 0, 0x28).is_none(),
        "whitespace-only is not a barcode"
    );
    tap(&mut acc, 0, 0x04);
    assert_eq!(tap(&mut acc, 0, 0x28).expect("code").code, "a");
}

#[test]
fn accumulator_finish_partial_trims_and_rejects_whitespace_only() {
    let mut acc = HidScanAccumulator::new();
    assert!(acc.finish_partial().is_none());
    tap(&mut acc, 0, 0x2C);
    tap(&mut acc, 0, 0x04);
    tap(&mut acc, 0, 0x2C);
    assert_eq!(acc.finish_partial().expect("partial").code, "a");
    assert!(acc.finish_partial().is_none(), "handed over exactly once");
    tap(&mut acc, 0, 0x2C);
    assert!(acc.finish_partial().is_none());
}

#[test]
fn accumulator_exact_cap_code_with_terminator_in_same_report_is_served() {
    // Reaching the cap alone completes nothing (see the oversize tests
    // below); the terminator behind an exact-cap code is the proof
    // that serves it whole, even in the same report.
    let mut acc = HidScanAccumulator::with_cap(3);
    let code = acc
        .feed_report(&report(0, &[0x04, 0x05, 0x06, 0x28]))
        .expect("terminator serves the exact-cap code");
    assert_eq!(code.code, "abc");
}

#[test]
fn accumulator_oversize_frame_is_refused_whole_never_split() {
    // Twin of transport::barcode_reader: a frame longer than the cap is
    // refused entire. Splitting it at the cap would mint two
    // valid-looking codes (the prefix and the tail) out of one frame
    // that was never a barcode, and the prefix could resolve to a
    // product or receipt the operator never scanned.
    let mut acc = HidScanAccumulator::with_cap(3);
    assert!(
        acc.feed_report(&report(0, &[0x04, 0x05, 0x06, 0x07]))
            .is_none(),
        "neither the cap-length prefix nor the tail may surface"
    );
    acc.feed_report(&report(0, &[]));
    assert!(acc.take_queued().is_none());
    assert!(
        tap(&mut acc, 0, 0x28).is_none(),
        "the oversize terminator completes nothing"
    );
    tap(&mut acc, 0, 0x08); // e
    assert_eq!(tap(&mut acc, 0, 0x28).expect("next code").code, "e");
}

#[test]
fn accumulator_exact_cap_code_is_held_until_its_terminator() {
    // A buffer exactly at the cap is unproven: it may be an exact code
    // or the prefix of an oversize frame, so a deadline must not hand
    // it over; the terminator is the proof that serves it whole.
    let mut acc = HidScanAccumulator::with_cap(3);
    assert!(acc.feed_report(&report(0, &[0x04, 0x05, 0x06])).is_none());
    acc.feed_report(&report(0, &[]));
    assert!(
        acc.finish_partial().is_none(),
        "at-cap buffer is held, not flushed"
    );
    assert_eq!(tap(&mut acc, 0, 0x28).expect("exact code").code, "abc");
}

#[test]
fn accumulator_oversize_proof_byte_after_a_deadline_still_refuses_whole() {
    // The cap is reached in one poll and the proof byte arrives in the
    // next: the held prefix must not surface, and neither may the tail.
    let mut acc = HidScanAccumulator::with_cap(3);
    assert!(acc.feed_report(&report(0, &[0x04, 0x05, 0x06])).is_none());
    acc.feed_report(&report(0, &[]));
    assert!(acc.finish_partial().is_none());
    assert!(
        tap(&mut acc, 0, 0x07).is_none(),
        "d proves the frame oversize"
    );
    assert!(
        acc.finish_partial().is_none(),
        "discarding state survives a deadline"
    );
    assert!(tap(&mut acc, 0, 0x28).is_none());
    tap(&mut acc, 0, 0x08); // e
    assert_eq!(tap(&mut acc, 0, 0x28).expect("next code").code, "e");
}

#[test]
fn accumulator_rollover_report_adds_nothing() {
    let mut acc = HidScanAccumulator::new();
    assert!(
        acc.feed_report(&report(0, &[0x01, 0x01, 0x01, 0x01, 0x01, 0x01]))
            .is_none()
    );
    acc.feed_report(&report(0, &[]));
    tap(&mut acc, 0, 0x04);
    assert_eq!(tap(&mut acc, 0, 0x28).expect("code").code, "a");
}

#[test]
fn read_error_timeout_with_partial_returns_it() {
    let mut acc = HidScanAccumulator::new();
    tap(&mut acc, 0, 0x04);
    let (step, drop_handle) = on_read_error(rusb::Error::Timeout, &mut acc);
    assert!(!drop_handle);
    match step {
        PollStep::Done(Ok(Some(code))) => assert_eq!(code.code, "a"),
        _ => panic!("timeout with partial data must return the partial code"),
    }
}

#[test]
fn read_error_timeout_without_partial_continues() {
    let mut acc = HidScanAccumulator::new();
    let (step, drop_handle) = on_read_error(rusb::Error::Timeout, &mut acc);
    assert!(!drop_handle);
    assert!(matches!(step, PollStep::Continue));
}

#[test]
fn read_error_no_device_disconnects_and_drops_handle() {
    let mut acc = HidScanAccumulator::new();
    let (step, drop_handle) = on_read_error(rusb::Error::NoDevice, &mut acc);
    assert!(drop_handle);
    assert!(matches!(step, PollStep::Done(Err(HalError::Disconnected))));
}

#[test]
fn read_error_other_is_usb_error_and_keeps_handle() {
    let mut acc = HidScanAccumulator::new();
    let (step, drop_handle) = on_read_error(rusb::Error::Busy, &mut acc);
    assert!(!drop_handle);
    assert!(matches!(step, PollStep::Done(Err(HalError::Usb(_)))));
}

#[test]
fn usb_scanner_try_new_device_info_and_cancel() {
    let scanner = UsbHidBarcodeScanner::try_new(UsbDeviceInfo {
        vid: 0x1234,
        pid: 0x5678,
        manufacturer: "Acme".into(),
        product: "Scanner".into(),
        serial: "SN1".into(),
        interface_number: 0,
        endpoint_in: 0x81,
        endpoint_out: None,
        category: crate::transport::usb::DeviceCategory::Scanner,
        label: "Acme Scanner".into(),
    });
    let info = scanner.device_info();
    assert_eq!(info.vendor, "Acme");
    assert_eq!(info.model, "Scanner");
    assert_eq!(info.serial, "SN1");
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    rt.block_on(scanner.cancel()).expect("cancel ok");
}

#[test]
fn usb_scanner_poll_without_connect_is_not_found() {
    let mut scanner = UsbHidBarcodeScanner::try_new(UsbDeviceInfo {
        vid: 0x1234,
        pid: 0x5678,
        manufacturer: "Acme".into(),
        product: "Scanner".into(),
        serial: "SN1".into(),
        interface_number: 0,
        endpoint_in: 0x81,
        endpoint_out: None,
        category: crate::transport::usb::DeviceCategory::Scanner,
        label: "Acme Scanner".into(),
    });
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    let out = rt.block_on(scanner.poll(10));
    assert!(matches!(out, Err(HalError::NotFound(_))));
}

#[test]
fn usb_scanner_poll_serves_a_queued_code_even_when_disconnected() {
    // Two codes complete in one report: poll returns the first and queues
    // the second. If the device then vanishes (handle dropped) before the
    // next poll, the queued code is already-decoded data — refusing it
    // with "not connected" strands a scan the operator already made.
    let mut scanner = UsbHidBarcodeScanner::try_new(UsbDeviceInfo {
        vid: 0x1234,
        pid: 0x5678,
        manufacturer: "Acme".into(),
        product: "Scanner".into(),
        serial: "SN1".into(),
        interface_number: 0,
        endpoint_in: 0x81,
        endpoint_out: None,
        category: crate::transport::usb::DeviceCategory::Scanner,
        label: "Acme Scanner".into(),
    });
    {
        // Seed the queued state directly: how a code gets queued behind
        // another (cap completion mid-report) is pinned by
        // accumulator_two_codes_in_one_report_queue_in_order.
        let mut scan = scanner.scan.blocking_lock();
        scan.completed.push_back(Barcode::new("b".to_string()));
    }
    // No connect(): handle is None, as after a disconnect dropped it.
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    let out = rt
        .block_on(scanner.poll(10))
        .expect("queued code must be served, not refused as not-connected");
    assert_eq!(out.expect("queued barcode").code, "b");
}

// ── poll_loop seam: scripted interrupt reads, no hardware ─────

#[test]
fn poll_loop_returns_the_code_when_the_terminator_report_arrives() {
    let mut scan = HidScanAccumulator::new();
    let mut reports = VecDeque::from([
        report(0, &[0x04]), // a
        report(0, &[]),     // release
        report(0, &[0x05]), // b
        report(0, &[]),
        report(0, &[0x28]), // Enter
    ]);
    let mut reads = 0;
    let (outcome, drop_handle) = poll_loop(&mut scan, Duration::from_secs(5), |buf, _| {
        reads += 1;
        *buf = reports.pop_front().expect("scripted report");
        Ok(8)
    });
    assert_eq!(outcome.expect("poll ok").expect("barcode").code, "ab");
    assert!(!drop_handle);
    assert_eq!(reads, 5, "loop stops at the terminator, not the deadline");
}

#[test]
fn poll_loop_inter_key_timeout_returns_the_partial_code() {
    // Scanner without a terminator: keys arrive, then reads time out.
    let mut scan = HidScanAccumulator::new();
    tap(&mut scan, 0, 0x04);
    let (outcome, drop_handle) = poll_loop(&mut scan, Duration::from_secs(5), |_, _| {
        Err(rusb::Error::Timeout)
    });
    assert_eq!(outcome.expect("poll ok").expect("partial").code, "a");
    assert!(!drop_handle);
}

#[test]
fn poll_loop_slices_reads_and_stops_at_the_deadline_with_nothing() {
    let mut scan = HidScanAccumulator::new();
    let mut timeouts = Vec::new();
    let started = std::time::Instant::now();
    let (outcome, drop_handle) = poll_loop(&mut scan, Duration::from_millis(120), |_, timeout| {
        timeouts.push(timeout);
        std::thread::sleep(timeout);
        Err(rusb::Error::Timeout)
    });
    assert!(outcome.expect("poll ok").is_none(), "nothing scanned");
    assert!(!drop_handle);
    // Exact slices, not just an upper bound: len>=2 with all<=50ms let
    // a halved 25ms slice pass, and nothing bounded a doubled deadline.
    assert!(
        (2..=3).contains(&timeouts.len()),
        "120ms at 50ms slices is 3 reads (2 only if scheduling ate the tail): {timeouts:?}"
    );
    assert_eq!(
        timeouts[0],
        Duration::from_millis(50),
        "first read must offer the full 50ms slice: {timeouts:?}"
    );
    assert_eq!(
        timeouts[1],
        Duration::from_millis(50),
        "second read must offer the full 50ms slice: {timeouts:?}"
    );
    assert!(
        timeouts.iter().all(|t| *t <= Duration::from_millis(50)),
        "no single read may block past the 50ms slice: {timeouts:?}"
    );
    assert!(
        started.elapsed() >= Duration::from_millis(110),
        "loop must honour the full poll window before giving up"
    );
}

#[test]
fn poll_loop_zero_deadline_returns_partial_without_reading() {
    let mut scan = HidScanAccumulator::new();
    tap(&mut scan, 0, 0x04);
    let (outcome, drop_handle) = poll_loop(&mut scan, Duration::ZERO, |_, _| {
        panic!("an expired deadline must not touch the device")
    });
    assert_eq!(outcome.expect("poll ok").expect("partial").code, "a");
    assert!(!drop_handle);
}

#[test]
fn poll_loop_device_vanishing_mid_scan_disconnects_and_drops_handle() {
    let mut scan = HidScanAccumulator::new();
    tap(&mut scan, 0, 0x04);
    let (outcome, drop_handle) = poll_loop(&mut scan, Duration::from_secs(5), |_, _| {
        Err(rusb::Error::NoDevice)
    });
    assert!(matches!(outcome, Err(HalError::Disconnected)));
    assert!(drop_handle, "caller must drop the dead handle");
    // The partial code survives for inspection/recovery, not silently eaten.
    assert_eq!(scan.finish_partial().expect("partial retained").code, "a");
}

#[test]
fn poll_loop_transport_error_keeps_the_handle() {
    let mut scan = HidScanAccumulator::new();
    let (outcome, drop_handle) = poll_loop(&mut scan, Duration::from_secs(5), |_, _| {
        Err(rusb::Error::Busy)
    });
    assert!(matches!(outcome, Err(HalError::Usb(_))));
    assert!(!drop_handle, "a busy device may still be present");
}
