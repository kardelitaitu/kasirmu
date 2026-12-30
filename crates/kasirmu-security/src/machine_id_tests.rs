use super::*;

#[test]
fn wmic_uuid_parses_second_line() {
    let stdout = "UUID\r\n4C4C4544-0044-4210-8032-B3C04F325433\r\n\r\n";
    assert_eq!(
        parse_wmic_uuid(stdout).as_deref(),
        Some("4C4C4544-0044-4210-8032-B3C04F325433")
    );
}

#[test]
fn wmic_placeholder_uuids_refuse() {
    // Firmware placeholders would fingerprint every such machine alike.
    for placeholder in [
        "00000000-0000-0000-0000-000000000000",
        "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF",
        "ffffffff-ffff-ffff-ffff-ffffffffffff",
        "FfFfFfFf-FfFf-FfFf-FfFf-FfFfFfFfFfFf",
    ] {
        assert_eq!(parse_wmic_uuid(&format!("UUID\n{placeholder}\n")), None);
    }
}

#[test]
fn wmic_header_only_and_blank_output_refuse() {
    assert_eq!(parse_wmic_uuid("UUID\n"), None);
    assert_eq!(parse_wmic_uuid(""), None);
    assert_eq!(parse_wmic_uuid("\n\n  \n"), None);
}

#[test]
fn reg_machine_guid_parses_third_field() {
    let stdout = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Cryptography\r\n    MachineGuid    REG_SZ    12345678-1234-1234-1234-123456789abc\r\n";
    assert_eq!(
        parse_reg_machine_guid(stdout).as_deref(),
        Some("12345678-1234-1234-1234-123456789abc")
    );
}

#[test]
fn reg_output_without_a_value_refuses() {
    assert_eq!(parse_reg_machine_guid(""), None);
    assert_eq!(
        parse_reg_machine_guid("HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Cryptography\n"),
        None
    );
    // A MachineGuid line too short to carry a value must not yield the
    // type tag or panic on indexing.
    assert_eq!(parse_reg_machine_guid("    MachineGuid    REG_SZ\n"), None);
}

#[test]
fn reg_placeholder_guids_refuse() {
    for placeholder in [
        "00000000-0000-0000-0000-000000000000",
        "ffffffff-ffff-ffff-ffff-ffffffffffff",
    ] {
        assert_eq!(
            parse_reg_machine_guid(&format!("    MachineGuid    REG_SZ    {placeholder}\r\n")),
            None,
            "registry placeholder {placeholder} must fall through"
        );
    }
}

#[test]
fn machine_id_file_trims_and_accepts() {
    assert_eq!(
        parse_machine_id_file("a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6\n").as_deref(),
        Some("a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6")
    );
}

#[test]
fn machine_id_file_placeholders_refuse() {
    assert_eq!(parse_machine_id_file(""), None);
    assert_eq!(parse_machine_id_file("  \n"), None);
    assert_eq!(
        parse_machine_id_file("00000000-0000-0000-0000-000000000000\n"),
        None
    );
    assert_eq!(
        parse_machine_id_file("ffffffffffffffffffffffffffffffff\n"),
        None
    );
    assert_eq!(
        parse_machine_id_file("00000000000000000000000000000000\n"),
        None
    );
    assert_eq!(
        parse_machine_id_file("FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF\n"),
        None
    );
}

#[test]
fn machine_id_derivation_is_15_lowercase_hex_and_deterministic() {
    let id = machine_id_from_raw("anchor-123");
    assert_eq!(id.len(), 15);
    assert!(
        id.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
        "PocketBase id must be lowercase alphanumeric: {id}"
    );
    assert_eq!(id, machine_id_from_raw("anchor-123"));
    assert_ne!(id, machine_id_from_raw("anchor-124"));
}

#[test]
fn fingerprint_is_hw_prefixed_full_digest_sharing_the_machine_id_prefix() {
    let fingerprint = fingerprint_from_raw("anchor-123");
    assert_eq!(fingerprint.len(), 3 + 64);
    assert!(fingerprint.starts_with("hw_"));
    assert!(
        fingerprint[3..].chars().all(|c| c.is_ascii_hexdigit()),
        "fingerprint body must be hex: {fingerprint}"
    );
    // Same anchor, same digest: the 15-char id is its truncation. If the
    // two derivations ever hashed different inputs, a machine would
    // present two unrelated identities.
    assert_eq!(&fingerprint[3..3 + 15], machine_id_from_raw("anchor-123"));
    assert_ne!(fingerprint, fingerprint_from_raw("anchor-124"));
}

#[test]
fn generated_ids_are_stable_within_the_process() {
    // Whatever anchor this host offers (hardware id or the shared random
    // fallback), repeated calls must agree — activation depends on it.
    assert_eq!(generate_machine_id(), generate_machine_id());
    assert_eq!(
        generate_hardware_fingerprint(),
        generate_hardware_fingerprint()
    );
    assert_eq!(generate_machine_id().len(), 15);
    assert_eq!(
        &generate_hardware_fingerprint()[3..3 + 15],
        generate_machine_id()
    );
}

/// systemd writes the literal string `uninitialized` into
/// /etc/machine-id on first boot (machine-id(5), "First Boot
/// Semantics"), and an image that ships that file without systemd
/// committing a real ID keeps it. Accepting it as an anchor would
/// give every such machine the same machine ID and hardware
/// fingerprint, so it must refuse like the other placeholders and
/// fall through to the next source.
#[test]
fn machine_id_file_uninitialized_placeholder_refuses() {
    assert_eq!(parse_machine_id_file("uninitialized\n"), None);
    assert_eq!(parse_machine_id_file("uninitialized"), None);
}
