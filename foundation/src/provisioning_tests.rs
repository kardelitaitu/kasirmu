use super::*;

#[test]
fn mode_parse_and_as_str_round_trip() {
    assert_eq!(
        ProvisioningMode::parse("local").unwrap(),
        ProvisioningMode::Local
    );
    assert_eq!(
        ProvisioningMode::parse("linked").unwrap(),
        ProvisioningMode::Linked
    );
    assert_eq!(ProvisioningMode::Local.as_str(), "local");
    assert_eq!(ProvisioningMode::Linked.as_str(), "linked");
    let err = ProvisioningMode::parse("LOCAL").unwrap_err();
    assert_eq!(err.field, "mode");
    assert!(err.message.contains("local or linked"));
}

#[test]
fn location_kind_parse_as_str_and_workspace_types() {
    assert_eq!(LocationKind::parse("retail").unwrap(), LocationKind::Retail);
    assert_eq!(
        LocationKind::parse("restaurant").unwrap(),
        LocationKind::Restaurant
    );
    assert_eq!(LocationKind::Retail.as_str(), "retail");
    assert_eq!(LocationKind::Restaurant.as_str(), "restaurant");
    assert_eq!(
        LocationKind::Retail.workspace_types(),
        ["store-pos", "warehouse", "admin"]
    );
    assert_eq!(
        LocationKind::Restaurant.workspace_types(),
        ["restaurant-pos", "warehouse", "admin", "kds"]
    );
    let err = LocationKind::parse("cafe").unwrap_err();
    assert_eq!(err.field, "location_kind");
}

#[test]
fn first_run_state_carries_the_record() {
    let record = ProvisioningRecord {
        terminal_id: "term-1".into(),
        tenant_id: None,
        location_id: Some("loc-1".into()),
        owner_user_id: Some("owner-1".into()),
        device_id: None,
        mode: ProvisioningMode::Local,
        home_region: "id".into(),
        provisioned_at: "2027-01-01T00:00:00Z".into(),
    };
    assert_eq!(
        FirstRunState::Provisioned(record.clone()),
        FirstRunState::Provisioned(record)
    );
    assert_ne!(
        FirstRunState::Unprovisioned,
        FirstRunState::Provisioned(ProvisioningRecord {
            terminal_id: "term-1".into(),
            tenant_id: None,
            location_id: None,
            owner_user_id: None,
            device_id: None,
            mode: ProvisioningMode::Local,
            home_region: String::default(),
            provisioned_at: String::default(),
        })
    );
}
