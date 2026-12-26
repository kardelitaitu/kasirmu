/*
last audited 25-07-26 by RSA-Agent (cloud-server slice A: verified)
crate: cloud-server | status: SAFE | lint: CLEAN
findings: clean — sharded token buckets with per-route configs and background cleanup; unwraps carry SAFETY comments on static metric names; panic guards are deliberate pool-type mismatches; sweep found no SQL interpolation
next: none | perf: N/A
*/
//! Graceful shutdown signal for the cloud server.
//!
//! Provides [`shutdown_signal`] which resolves when the process receives
//! SIGTERM (Unix) or Ctrl+C (all platforms). The returned future can be
//! passed directly to `axum::serve(...).with_graceful_shutdown(...)`.

use std::future::Future;

use tracing::{info, warn};

/// Wait for a shutdown signal (SIGTERM or Ctrl+C), then log and return.
///
/// On Unix, listens for both SIGTERM (Docker/K8s stop) and SIGINT (Ctrl+C).
/// On Windows, listens for Ctrl+C only (SIGTERM is not a first-class signal).
///
/// # Example
///
/// ```no_run
/// let app = Router::new();
/// let listener = tokio::net::TcpListener::bind("0.0.0.0:3099").await.unwrap();
/// axum::serve(listener, app)
///     .with_graceful_shutdown(shutdown_signal())
///     .await
///     .unwrap();
/// ```
pub async fn shutdown_signal() {
    // RUST-07: signal-handler installation is a recoverable OS interaction.
    // On failure we log a warning and fall back to a never-resolving future so
    // the process keeps running (and can still be terminated externally)
    // instead of panicking during startup.
    let ctrl_c = async { arm(tokio::signal::ctrl_c().await, "Ctrl+C").await };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
                arm(Ok(()), "SIGTERM").await;
            }
            Err(e) => arm(Err(e), "SIGTERM").await,
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    shutdown_when(ctrl_c, terminate).await;
}

/// One signal arm: a delivered signal resolves (the server shuts down); a
/// handler that could not be installed never resolves, so a broken handler
/// can neither shut the server down spuriously nor mask the other arm.
async fn arm(result: std::io::Result<()>, label: &str) {
    match result {
        Ok(()) => info!(
            signal = label,
            "received signal, starting graceful shutdown"
        ),
        Err(e) => {
            warn!(error = %e, signal = label, "failed to install signal handler; graceful shutdown via this signal unavailable");
            std::future::pending::<()>().await;
        }
    }
}

/// Resolve as soon as either signal arm resolves; stay pending while both do.
async fn shutdown_when<C, T>(ctrl_c: C, terminate: T)
where
    C: Future<Output = ()>,
    T: Future<Output = ()>,
{
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}

#[cfg(test)]
#[path = "shutdown_tests.rs"]
mod tests;
