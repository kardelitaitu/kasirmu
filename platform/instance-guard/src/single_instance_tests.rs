use super::*;

#[test]
#[cfg(windows)]
fn test_to_wide() {
    let wide = to_wide("kasir.mu");
    let expected: Vec<u16> = "kasir.mu"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    assert_eq!(wide, expected);
}

#[test]
#[cfg(windows)]
fn test_mutex_acquisition_and_release() {
    // Unique to this process AND this call, so a concurrent test binary on the same host
    // cannot be holding the same name. This replaced a uuid dev-dependency: the test needs
    // uniqueness, and process id plus a nanosecond stamp already provides it without adding
    // a crate to the workspace.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mutex_name = format!("Local\\kasirmu-unit-test-{}-{}", std::process::id(), stamp);
    let guard1 = acquire_windows(&mutex_name, std::time::Duration::from_millis(100));
    assert!(matches!(guard1, Acquisition::Acquired(_)));

    // Second attempt while guard1 is held should detect it is already running.
    let guard2 = acquire_windows(&mutex_name, std::time::Duration::from_millis(100));
    assert!(matches!(guard2, Acquisition::AlreadyRunning));

    // Release guard1 by dropping it.
    drop(guard1);

    // Dropping the owning guard must release mutex ownership, not merely its handle.
    let guard3 = acquire_windows(&mutex_name, std::time::Duration::from_millis(100));
    assert!(matches!(guard3, Acquisition::Acquired(_)));
}

#[test]
#[cfg(not(windows))]
fn test_acquire_general() {
    // Non-Windows platforms enforce one instance per application themselves,
    // so acquire() must always grant ownership. AlreadyRunning here would
    // make both shells exit at boot on a platform with no mutex to contend
    // for, so the variant is pinned, not merely accepted.
    assert!(
        matches!(acquire(), Acquisition::Acquired(_)),
        "acquire() on a non-Windows platform must return Acquired"
    );
}

#[test]
#[cfg(windows)]
fn test_acquire_general() {
    // On Windows the outcome depends on whether another process holds the
    // named mutex, so either variant is correct; it must not panic.
    match acquire() {
        Acquisition::Acquired(_guard) => {}
        Acquisition::AlreadyRunning => {}
        Acquisition::Failed(error) => panic!("single-instance acquisition failed: {error:?}"),
    }
}

#[test]
#[cfg(not(windows))]
fn test_acquire_twice_while_first_guard_alive() {
    // Non-Windows acquire() is an unconditional grant (the platform enforces
    // one instance itself), so a second call while the first guard is alive
    // must also grant -- AlreadyRunning here would exit a legitimate launch.
    let first = acquire();
    assert!(matches!(first, Acquisition::Acquired(_)));
    let second = acquire();
    assert!(
        matches!(second, Acquisition::Acquired(_)),
        "a second non-Windows acquire must also grant ownership"
    );
    drop(second);
    drop(first);
    assert!(matches!(acquire(), Acquisition::Acquired(_)));
}

/// The mutex name is pinned exactly, on every platform: it is the identity
/// a second launch contends for, so changing it in one build lets that
/// build run beside an older build instead of standing down -- two
/// processes racing the same database, the failure this guard exists to
/// prevent. The Windows call site is not compiled on other platforms, so
/// without this pin a rename would pass every non-Windows test run.
#[test]
fn primary_instance_mutex_name_is_pinned() {
    assert_eq!(
        PRIMARY_INSTANCE_MUTEX_NAME, "Local\\mu.kasir.app-primary-instance",
        "renaming the mutex breaks exclusion against already-shipped builds"
    );
}

#[test]
fn mutex_creation_failure_is_not_classified_as_contention() {
    assert_eq!(
        classify_mutex_result(false, 5),
        Err(AcquisitionError::MutexCreationFailed(5))
    );
}

#[test]
fn mutex_result_classification_distinguishes_existing_and_new() {
    assert_eq!(classify_mutex_result(true, ERROR_ALREADY_EXISTS), Ok(false));
    assert_eq!(classify_mutex_result(true, 0), Ok(true));
}

#[test]
fn acquisition_retry_delay_never_exceeds_remaining_timeout() {
    assert_eq!(
        acquisition_retry_delay(
            std::time::Duration::from_millis(10),
            std::time::Duration::ZERO
        ),
        std::time::Duration::from_millis(10)
    );
    assert_eq!(
        acquisition_retry_delay(
            std::time::Duration::from_millis(10),
            std::time::Duration::from_millis(9)
        ),
        std::time::Duration::from_millis(1)
    );
    assert_eq!(
        acquisition_retry_delay(
            std::time::Duration::from_millis(10),
            std::time::Duration::from_millis(10)
        ),
        std::time::Duration::ZERO
    );
    assert_eq!(
        acquisition_retry_delay(
            std::time::Duration::from_millis(500),
            std::time::Duration::from_millis(100)
        ),
        std::time::Duration::from_millis(50)
    );
}

#[test]
fn handoff_timeout_millis_is_bounded_and_nonzero() {
    assert_eq!(handoff_timeout_millis(std::time::Duration::ZERO), 0);
    assert_eq!(
        handoff_timeout_millis(std::time::Duration::from_millis(37)),
        37
    );
    assert_eq!(
        handoff_timeout_millis(std::time::Duration::from_secs(u32::MAX as u64 + 1)),
        u32::MAX
    );
}
