use super::*;

#[test]
fn validate_config_live_does_not_panic() {
    // Production entry point — must never panic even in messy environments.
    let _ = validate_config();
}
