use download_engine::{DownloadTask, Engine};
use shared_types::{DownloadConfig, DownloadError, DownloadStatus::*, NetworkConfig};
use std::{
    num::{NonZeroU16, NonZeroU64},
    time::Duration,
};

fn task(url: &str, path: &str) -> Result<DownloadTask, DownloadError> {
    let timeout = Duration::from_secs(3);
    let network = NetworkConfig::new(timeout, timeout, NonZeroU16::MIN, NonZeroU16::MIN)?;
    DownloadTask::new(
        NonZeroU64::MIN,
        url,
        path.into(),
        DownloadConfig {
            network,
            max_segments: NonZeroU16::MIN,
            max_retries: 1,
        },
    )
}

#[test]
fn pause_resume_and_verify() {
    let mut t = task("https://example.test/file", "file").unwrap();
    assert_eq!(t.status(), Pending);
    for s in [
        Probing,
        Queued,
        Downloading,
        Pausing,
        Paused,
        Probing,
        Queued,
        Downloading,
        Verifying,
        Completed,
    ] {
        t.transition(s).unwrap();
    }
    assert!(t.transition(Cancelled).is_err());
    assert_eq!(t.status(), Completed);
}

#[test]
fn invalid_edges_and_exhaustion_are_atomic() {
    let mut t = task("http://example.test", "file").unwrap();
    assert_eq!(
        t.transition(Completed),
        Err(DownloadError::InvalidTransition {
            from: Pending,
            to: Completed
        })
    );
    for s in [Probing, Retrying, Probing] {
        t.transition(s).unwrap()
    }
    assert_eq!(t.transition(Retrying), Err(DownloadError::RetryLimit));
    assert_eq!((t.status(), t.retries()), (Probing, 1));
    t.transition(Failed).unwrap();
    assert!(t.transition(Probing).is_err());
}

#[test]
fn cancellation_stops_retry() {
    let mut t = task("https://example.test", "f").unwrap();
    for s in [Probing, Retrying, Cancelled] {
        t.transition(s).unwrap()
    }
    assert!(t.transition(Probing).is_err());
}

#[test]
fn rejects_invalid_input_without_disclosing_secrets() {
    for url in [
        "bad",
        "file:///file",
        "https://user:private@example.test/?s=secret",
    ] {
        assert!(matches!(
            task(url, "file"),
            Err(DownloadError::InvalidSource)
        ));
    }
    assert!(matches!(
        task("https://example.test", ""),
        Err(DownloadError::InvalidDestination)
    ));
}

#[test]
fn status_wire_format() {
    let engine = Engine::default();
    let status = serde_json::to_value(engine.status()).unwrap();
    assert_eq!(status["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(status["platform"], std::env::consts::OS);
    assert_eq!(status["architecture"], std::env::consts::ARCH);
    assert!(status["uptimeMs"].as_u64().unwrap() <= engine.status().uptime_ms);
}
