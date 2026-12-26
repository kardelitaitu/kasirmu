//! Media metrics — tests.

use super::{MEDIA_METRICS, MediaMetrics};

#[test]
fn counters_accumulate() {
    let m = MediaMetrics::new();
    m.record_ingest(100);
    m.record_ingest(200);
    m.record_thumbnail();
    m.record_failure();

    let snap = m.snapshot();
    assert_eq!(snap.images_ingested, 2);
    assert_eq!(snap.bytes_ingested, 300);
    assert_eq!(snap.thumbnails_generated, 1);
    assert_eq!(snap.failures, 1);
}

#[test]
fn static_is_accessible() {
    let snap = MEDIA_METRICS.snapshot();
    let _ = snap;
}

#[test]
fn fresh_counters_are_zero() {
    let snap = MediaMetrics::new().snapshot();
    assert_eq!(snap.images_ingested, 0);
    assert_eq!(snap.bytes_ingested, 0);
    assert_eq!(snap.thumbnails_generated, 0);
    assert_eq!(snap.images_compressed, 0);
    assert_eq!(snap.images_cropped, 0);
    assert_eq!(snap.failures, 0);
    assert_eq!(snap.dedup_hits, 0);

    let default_snap = MediaMetrics::default().snapshot();
    assert_eq!(default_snap.images_ingested, 0);
    assert_eq!(default_snap.bytes_ingested, 0);
    assert_eq!(default_snap.dedup_hits, 0);
}

#[test]
fn each_record_increments_only_its_own_counter() {
    // Distinct counts per counter so a swapped/miswired increment
    // (e.g. compression recording into crop) fails this test.
    let m = MediaMetrics::new();
    m.record_ingest(42);
    for _ in 0..2 {
        m.record_thumbnail();
    }
    for _ in 0..3 {
        m.record_compression();
    }
    for _ in 0..4 {
        m.record_crop();
    }
    for _ in 0..5 {
        m.record_failure();
    }
    for _ in 0..6 {
        m.record_dedup();
    }

    let snap = m.snapshot();
    assert_eq!(snap.images_ingested, 1);
    assert_eq!(snap.bytes_ingested, 42);
    assert_eq!(snap.thumbnails_generated, 2);
    assert_eq!(snap.images_compressed, 3);
    assert_eq!(snap.images_cropped, 4);
    assert_eq!(snap.failures, 5);
    assert_eq!(snap.dedup_hits, 6);
}

#[test]
fn ingest_counts_image_even_with_zero_bytes() {
    let m = MediaMetrics::new();
    m.record_ingest(0);
    m.record_ingest(7);
    let snap = m.snapshot();
    assert_eq!(snap.images_ingested, 2);
    assert_eq!(snap.bytes_ingested, 7);
}

#[test]
fn instances_are_isolated() {
    let a = MediaMetrics::new();
    let b = MediaMetrics::new();
    a.record_compression();
    a.record_crop();
    a.record_dedup();

    let snap_b = b.snapshot();
    assert_eq!(snap_b.images_compressed, 0);
    assert_eq!(snap_b.images_cropped, 0);
    assert_eq!(snap_b.dedup_hits, 0);
    assert_eq!(a.snapshot().dedup_hits, 1);
}
