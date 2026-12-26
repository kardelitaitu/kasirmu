//! Media storage — PLANNED stub tests.
//!
//! Both backends are documented stubs: construction records its config
//! with no validation and every I/O method returns
//! [`MediaError::NotImplemented`]. Roundtrip / missing-key / overwrite
//! semantics therefore cannot be exercised yet — these tests pin the
//! honest stub behaviour (including that traversal-shaped and empty
//! keys write nothing) so a partial implementation cannot land
//! silently without updating the docs and these tests.

use crate::storage::{LocalStorage, MediaStorage, ObjectStorage};
use crate::{ImageFormat, MediaError};

fn assert_not_implemented<T: std::fmt::Debug>(result: Result<T, MediaError>, op: &str) {
    assert!(
        matches!(result, Err(MediaError::NotImplemented(_))),
        "{op}: expected NotImplemented error, got {result:?}"
    );
}

fn local() -> LocalStorage {
    LocalStorage::new("/fixtures/media")
}

fn object() -> ObjectStorage {
    // No network is touched: the stub refuses before any I/O, so an
    // unroutable endpoint is safe and proves nothing is dialled.
    ObjectStorage::new("http://127.0.0.1:9", "media-bucket", "test-access-key")
}

#[tokio::test]
async fn local_put_returns_not_implemented() {
    assert_not_implemented(
        local()
            .put("products/a/photo.jpg", vec![1, 2, 3], ImageFormat::Jpeg)
            .await,
        "local put",
    );
}

#[tokio::test]
async fn local_get_returns_not_implemented() {
    assert_not_implemented(local().get("products/a/photo.jpg").await, "local get");
}

#[tokio::test]
async fn local_delete_returns_not_implemented() {
    assert_not_implemented(local().delete("products/a/photo.jpg").await, "local delete");
}

#[tokio::test]
async fn local_exists_returns_not_implemented() {
    assert_not_implemented(local().exists("products/a/photo.jpg").await, "local exists");
}

#[tokio::test]
async fn object_put_returns_not_implemented() {
    assert_not_implemented(
        object()
            .put("products/a/photo.webp", vec![1, 2, 3], ImageFormat::WebP)
            .await,
        "object put",
    );
}

#[tokio::test]
async fn object_get_returns_not_implemented() {
    assert_not_implemented(object().get("products/a/photo.webp").await, "object get");
}

#[tokio::test]
async fn object_delete_returns_not_implemented() {
    assert_not_implemented(
        object().delete("products/a/photo.webp").await,
        "object delete",
    );
}

#[tokio::test]
async fn object_exists_returns_not_implemented() {
    assert_not_implemented(
        object().exists("products/a/photo.webp").await,
        "object exists",
    );
}

#[tokio::test]
async fn local_stub_writes_nothing_for_traversal_or_empty_keys() {
    let pid = std::process::id();
    let root = std::env::temp_dir().join(format!("kasirmu-media-storage-test-{pid}"));
    std::fs::create_dir_all(&root).expect("create temp root");
    let escape_name = format!("kasirmu-media-escape-{pid}.jpg");
    let store = LocalStorage::new(root.to_string_lossy().into_owned());

    for key in [
        format!("../{escape_name}"),
        format!("a/../../{escape_name}"),
        String::default(),
        "/absolute/photo.jpg".to_string(),
    ] {
        assert_not_implemented(
            store.put(&key, vec![9, 9, 9], ImageFormat::Png).await,
            "local put traversal/empty",
        );
        assert_not_implemented(store.get(&key).await, "local get traversal/empty");
        assert_not_implemented(store.delete(&key).await, "local delete traversal/empty");
        assert_not_implemented(store.exists(&key).await, "local exists traversal/empty");
    }

    assert!(
        !root.join(&escape_name).exists(),
        "stub must not write inside the root"
    );
    assert!(
        !std::env::temp_dir().join(&escape_name).exists(),
        "stub must not write outside the root"
    );
    assert_eq!(
        std::fs::read_dir(&root).expect("read temp root").count(),
        0,
        "stub must leave the root empty"
    );
    std::fs::remove_dir_all(&root).expect("remove temp root");
}

#[tokio::test]
async fn object_stub_refuses_traversal_and_empty_keys() {
    assert_not_implemented(object().get("../escape.jpg").await, "object get traversal");
    assert_not_implemented(object().exists("").await, "object exists empty key");
}

#[tokio::test]
async fn local_construction_accepts_empty_root_without_validation() {
    // Documented stub behaviour: no validation at construction; the
    // refusal surfaces as NotImplemented on use, not at `new`.
    let store = LocalStorage::new("");
    assert_not_implemented(store.exists("photo.jpg").await, "local exists empty root");
}

#[tokio::test]
async fn object_construction_accepts_empty_config_without_validation() {
    // Documented stub behaviour: endpoint/bucket/access-key are recorded
    // as given; empty values are not refused at construction.
    let store = ObjectStorage::new("", "", "");
    assert_not_implemented(
        store.put("photo.png", Vec::new(), ImageFormat::Png).await,
        "object put empty config",
    );
    assert_not_implemented(store.get("photo.png").await, "object get empty config");
}
