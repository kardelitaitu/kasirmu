use super::*;
use std::time::Duration;

/// The Ctrl+C arm alone must trigger shutdown: a regression that only
/// honoured SIGTERM would leave a foreground server ignoring Ctrl+C.
#[tokio::test]
async fn shutdown_resolves_when_ctrl_c_arm_completes() {
    tokio::time::timeout(
        Duration::from_secs(1),
        shutdown_when(std::future::ready(()), std::future::pending()),
    )
    .await
    .expect("ctrl_c arm completion must resolve shutdown");
}

/// The SIGTERM arm alone must trigger shutdown: Docker/K8s stop sends
/// SIGTERM, so a regression honouring only Ctrl+C would hard-kill the
/// server mid-request on every deploy.
#[tokio::test]
async fn shutdown_resolves_when_terminate_arm_completes() {
    tokio::time::timeout(
        Duration::from_secs(1),
        shutdown_when(std::future::pending(), std::future::ready(())),
    )
    .await
    .expect("terminate arm completion must resolve shutdown");
}

/// With no signal delivered, shutdown must stay pending -- a spurious
/// resolution would stop a healthy server for no reason.
#[tokio::test]
async fn shutdown_stays_pending_without_a_signal() {
    let result = tokio::time::timeout(
        Duration::from_millis(50),
        shutdown_when(std::future::pending(), std::future::pending()),
    )
    .await;
    assert!(result.is_err(), "shutdown resolved without any signal");
}

/// A handler that failed to install must never resolve its arm: the
/// fallback is "this signal is unavailable", not "shut down now".
#[tokio::test]
async fn failed_handler_install_never_resolves() {
    let err = std::io::Error::new(std::io::ErrorKind::Other, "install refused");
    let result = tokio::time::timeout(Duration::from_millis(50), arm(Err(err), "SIGTERM")).await;
    assert!(
        result.is_err(),
        "failed handler install resolved as if the signal arrived"
    );
}

/// A delivered signal resolves its arm.
#[tokio::test]
async fn delivered_signal_resolves_its_arm() {
    tokio::time::timeout(Duration::from_secs(1), arm(Ok(()), "Ctrl+C"))
        .await
        .expect("delivered signal must resolve its arm");
}
