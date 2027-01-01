//! Tests for `merchant` provider naming and additional-data emptiness.

use super::*;

#[test]
fn provider_guids_map_to_friendly_names() {
    for (guid, name) in [
        ("ID.CO.BANKJATIM.WWW", "Bank Jatim"),
        ("ID.CO.BCA.WWW", "BCA"),
        ("ID.CO.MANDIRI.WWW", "Bank Mandiri"),
        ("ID.CO.BRI.WWW", "BRI"),
        ("ID.CO.BNI.WWW", "BNI"),
        ("ID.CO.GOPAY.WWW", "GoPay"),
        ("ID.CO.OVO.WWW", "OVO"),
        ("ID.CO.DANA.WWW", "DANA"),
        ("ID.CO.SHOPEEPAY.WWW", "ShopeePay"),
        ("ID.CO.AIRPAY.WWW", "ShopeePay"),
        ("ID.CO.LINKAJA.WWW", "LinkAja"),
        ("ID.CO.QRIS.WWW", "QRIS Central Repository"),
        ("ID.CO.UNKNOWNBANK.WWW", "UNKNOWNBANK"),
    ] {
        assert_eq!(format_provider_guid(guid), name, "{guid}");
    }
    // Case-insensitive for known providers.
    assert_eq!(format_provider_guid("id.co.bca.www"), "BCA");
}

#[test]
fn additional_data_is_empty_only_when_nothing_set() {
    assert!(AdditionalData::default().is_empty());
    let ad = AdditionalData {
        purpose: Some("Lunch".into()),
        ..AdditionalData::default()
    };
    assert!(!ad.is_empty());
    let mut ad = AdditionalData::default();
    ad.extra.push((99, "x".into()));
    assert!(!ad.is_empty());
}
