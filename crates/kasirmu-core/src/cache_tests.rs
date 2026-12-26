use super::*;
use crate::Money;

fn usd() -> crate::Currency {
    "USD".parse().unwrap()
}

fn make_product(sku: &str) -> ProductWithDetails {
    ProductWithDetails {
        product: crate::Product::new(
            sku,
            "Test Product",
            Money {
                minor_units: 100,
                currency: usd(),
            },
        ),
        category_name: None,
        stock_qty: None,
        popularity_score: 0.0,
        images: Vec::new(),
    }
}

// ── NoopCache tests ─────────────────────────────────────────────────────────

#[test]
fn noop_cache_get_product_returns_none() {
    let cache = NoopCache;
    assert!(cache.get_product("anything").is_none());
}

#[test]
fn noop_cache_get_inventory_returns_none() {
    let cache = NoopCache;
    assert!(cache.get_inventory("any-id").is_none());
}

#[test]
fn noop_cache_set_product_is_noop() {
    let cache = NoopCache;
    let p = make_product("SKU");
    cache.set_product("sku", &p);
    assert!(cache.get_product("sku").is_none());
}

#[test]
fn noop_cache_set_inventory_is_noop() {
    let cache = NoopCache;
    cache.set_inventory("p", 50);
    assert!(cache.get_inventory("p").is_none());
}

#[test]
fn noop_cache_invalidation_is_noop() {
    let cache = NoopCache;
    cache.invalidate_product("sku");
    cache.invalidate_inventory("p");
}

#[test]
fn noop_cache_is_not_healthy() {
    let cache = NoopCache;
    assert!(!cache.is_healthy());
}

#[test]
fn noop_cache_start_inventory_pubsub_returns_none() {
    let cache = NoopCache;
    let arc_cache: Arc<dyn Cache> = Arc::new(NoopCache);
    assert!(cache.start_inventory_pubsub(arc_cache, None).is_none());
}

#[test]
fn create_cache_falls_back_to_noop() {
    let cache = create_cache("redis://127.0.0.1:1/", 300);
    assert!(!cache.is_healthy());
}

// ── Cache trait contract via MockCache ───────────────────────────────────────

/// A mock cache implementation to verify the trait contract.
struct MockCache {
    products: std::sync::Mutex<std::collections::HashMap<String, ProductWithDetails>>,
    inventory: std::sync::Mutex<std::collections::HashMap<String, i64>>,
}

impl MockCache {
    fn new() -> Self {
        Self {
            products: std::sync::Mutex::new(std::collections::HashMap::new()),
            inventory: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }
}

impl Cache for MockCache {
    fn get_product(&self, sku: &str) -> Option<ProductWithDetails> {
        self.products.lock().unwrap().get(sku).cloned()
    }

    fn set_product(&self, sku: &str, product: &ProductWithDetails) {
        self.products
            .lock()
            .unwrap()
            .insert(sku.to_string(), product.clone());
    }

    fn invalidate_product(&self, sku: &str) {
        self.products.lock().unwrap().remove(sku);
    }

    fn get_inventory(&self, product_id: &str) -> Option<i64> {
        self.inventory.lock().unwrap().get(product_id).copied()
    }

    fn set_inventory(&self, product_id: &str, qty: i64) {
        self.inventory
            .lock()
            .unwrap()
            .insert(product_id.to_string(), qty);
    }

    fn invalidate_inventory(&self, product_id: &str) {
        self.inventory.lock().unwrap().remove(product_id);
    }

    fn is_healthy(&self) -> bool {
        true
    }
}

#[test]
fn mock_cache_set_and_get_product() {
    let cache = MockCache::new();
    let p = make_product("SKU-1");
    cache.set_product("SKU-1", &p);
    assert!(cache.get_product("SKU-1").is_some());
    assert_eq!(
        cache.get_product("SKU-1").unwrap().product.sku.to_string(),
        "SKU-1"
    );
}

#[test]
fn mock_cache_get_miss_returns_none() {
    let cache = MockCache::new();
    assert!(cache.get_product("nonexistent").is_none());
}

#[test]
fn mock_cache_invalidate_product() {
    let cache = MockCache::new();
    let p = make_product("SKU-2");
    cache.set_product("SKU-2", &p);
    assert!(cache.get_product("SKU-2").is_some());
    cache.invalidate_product("SKU-2");
    assert!(cache.get_product("SKU-2").is_none());
}

#[test]
fn mock_cache_set_and_get_inventory() {
    let cache = MockCache::new();
    cache.set_inventory("prod-1", 42);
    assert_eq!(cache.get_inventory("prod-1"), Some(42));
}

#[test]
fn mock_cache_inventory_miss_returns_none() {
    let cache = MockCache::new();
    assert!(cache.get_inventory("nonexistent").is_none());
}

#[test]
fn mock_cache_invalidate_inventory() {
    let cache = MockCache::new();
    cache.set_inventory("prod-2", 100);
    assert_eq!(cache.get_inventory("prod-2"), Some(100));
    cache.invalidate_inventory("prod-2");
    assert!(cache.get_inventory("prod-2").is_none());
}

#[test]
fn mock_cache_overwrite_product() {
    let cache = MockCache::new();
    let p1 = make_product("SKU-A");
    let p2 = make_product("SKU-A");
    cache.set_product("SKU-A", &p1);
    cache.set_product("SKU-A", &p2);
    assert_eq!(
        cache.get_product("SKU-A").unwrap().product.sku.to_string(),
        "SKU-A"
    );
}

#[test]
fn mock_cache_is_healthy() {
    let cache = MockCache::new();
    assert!(cache.is_healthy());
}

// ── Arc<dyn Cache> dynamic dispatch ──────────────────────────────────────────

#[test]
fn arc_dyn_cache_works() {
    let cache: Arc<dyn Cache> = Arc::new(MockCache::new());
    cache.set_inventory("prod-3", 99);
    assert_eq!(cache.get_inventory("prod-3"), Some(99));
}

#[test]
fn arc_dyn_cache_noop_fallback() {
    let cache: Arc<dyn Cache> = Arc::new(NoopCache);
    assert!(!cache.is_healthy());
    assert!(cache.get_product("x").is_none());
}

// ── Send + Sync traits ───────────────────────────────────────────────────────

#[test]
fn noop_cache_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<NoopCache>();
}

#[test]
fn mock_cache_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<MockCache>();
}

// ── create_cache edge cases ──────────────────────────────────────────────────

#[test]
fn create_cache_with_various_invalid_urls() {
    // All should fall back to NoopCache
    let urls = ["", "not-a-url", "redis://", "redis://invalid-host:99999/"];
    for url in &urls {
        let cache = create_cache(url, 300);
        assert!(!cache.is_healthy(), "URL {url} should fall back to noop");
    }
}

#[test]
fn create_cache_with_various_ttl_values() {
    // TTL shouldn't affect the fallback behavior
    for ttl in [0, 1, 300, 86400] {
        let cache = create_cache("redis://invalid:1/", ttl);
        assert!(!cache.is_healthy());
    }
}

// ── Default trait method behavior ────────────────────────────────────────────

#[test]
fn default_publish_inventory_change_is_noop() {
    let cache = NoopCache;
    // Should not panic
    cache.publish_inventory_change("pid", "sku", 10, Some("term-1"));
    cache.publish_inventory_change("pid", "sku", 10, None);
}

#[test]
fn default_publish_negative_stock_event_is_noop() {
    let cache = NoopCache;
    // Should not panic
    cache.publish_negative_stock_event("pid", "sku", "loc-1", -5, -5, Some("term-1"));
    cache.publish_negative_stock_event("pid", "sku", "loc-1", -5, -5, None);
}

// ── Edge cases ───────────────────────────────────────────────────────────────

#[test]
fn empty_string_product_id() {
    // SKU cannot be empty (enforced by Sku type), but product_id is a plain String
    let cache = MockCache::new();
    cache.set_inventory("", 0);
    assert_eq!(cache.get_inventory(""), Some(0));
    cache.invalidate_inventory("");
    assert!(cache.get_inventory("").is_none());
}

#[test]
fn large_inventory_values() {
    let cache = MockCache::new();
    cache.set_inventory("p", i64::MAX);
    assert_eq!(cache.get_inventory("p"), Some(i64::MAX));
    cache.set_inventory("p", i64::MIN);
    assert_eq!(cache.get_inventory("p"), Some(i64::MIN));
}

#[test]
fn many_products_cached() {
    let cache = MockCache::new();
    for i in 0..1000 {
        let sku = format!("SKU-{i:04}");
        cache.set_product(&sku, &make_product(&sku));
    }
    // All should be retrievable
    for i in 0..1000 {
        let sku = format!("SKU-{i:04}");
        assert!(cache.get_product(&sku).is_some());
    }
    // Invalidate half
    for i in 0..500 {
        let sku = format!("SKU-{i:04}");
        cache.invalidate_product(&sku);
    }
    // First half gone, second half still there
    assert!(cache.get_product("SKU-0000").is_none());
    assert!(cache.get_product("SKU-0500").is_some());
}

#[test]
fn unicode_sku() {
    let cache = MockCache::new();
    let p = make_product("SKU-日本語");
    cache.set_product("SKU-日本語", &p);
    assert!(cache.get_product("SKU-日本語").is_some());
    cache.invalidate_product("SKU-日本語");
    assert!(cache.get_product("SKU-日本語").is_none());
}

// ── Default trait methods on implementations that do not override them ───────

#[test]
fn mock_cache_default_pubsub_is_none() {
    let cache = MockCache::new();
    let arc: Arc<dyn Cache> = Arc::new(MockCache::new());
    assert!(
        cache
            .start_inventory_pubsub(arc, Some("T1".into()))
            .is_none()
    );
}

#[test]
fn mock_cache_default_negative_stock_event_is_noop() {
    let cache = MockCache::new();
    cache.publish_negative_stock_event("pid", "sku", "loc-1", -5, -5, Some("term-1"));
    cache.publish_negative_stock_event("pid", "sku", "loc-1", -5, -5, None);
}

// ── RedisCache tests (gated on OZ_TEST_REDIS_URL) ────────────────────────────

#[cfg(feature = "cache-redis")]
mod redis_cache_tests {
    use super::*;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use super::super::redis_cache::RedisCache;

    fn redis_url() -> Option<String> {
        let url = std::env::var("OZ_TEST_REDIS_URL").ok()?;
        if url.trim().is_empty() {
            None
        } else {
            Some(url)
        }
    }

    fn unique_id(tag: &str) -> String {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        format!("P4-{tag}-{}-{nanos}", std::process::id())
    }

    fn live_cache() -> Option<RedisCache> {
        let url = redis_url()?;
        match RedisCache::connect(&url, 60) {
            Ok(cache) => Some(cache),
            Err(e) => panic!("OZ_TEST_REDIS_URL is set but RedisCache::connect failed: {e}"),
        }
    }

    #[test]
    fn create_cache_reaches_redis_and_is_healthy() {
        let Some(url) = redis_url() else { return };
        let cache = create_cache(&url, 60);
        assert!(
            cache.is_healthy(),
            "OZ_TEST_REDIS_URL is set but create_cache fell back to noop"
        );
        let id = unique_id("health");
        cache.set_inventory(&id, 7);
        assert_eq!(cache.get_inventory(&id), Some(7));
        cache.invalidate_inventory(&id);
    }

    #[test]
    fn redis_cache_product_round_trips() {
        let Some(cache) = live_cache() else { return };
        let sku = unique_id("SKU");
        let product = make_product(&sku);
        cache.set_product(&sku, &product);
        assert_eq!(cache.get_product(&sku), Some(product.clone()));
        cache.invalidate_product(&sku);
        assert_eq!(cache.get_product(&sku), None);
    }

    #[test]
    fn redis_cache_inventory_round_trips() {
        let Some(cache) = live_cache() else { return };
        let id = unique_id("inv");
        cache.set_inventory(&id, 12345);
        assert_eq!(cache.get_inventory(&id), Some(12345));
        cache.invalidate_inventory(&id);
        assert_eq!(cache.get_inventory(&id), None);
        cache.set_inventory(&id, -7);
        assert_eq!(cache.get_inventory(&id), Some(-7));
        cache.invalidate_inventory(&id);
    }

    #[test]
    fn redis_cache_publish_methods_are_reachable() {
        let Some(cache) = live_cache() else { return };
        let pid = unique_id("pub");
        cache.publish_inventory_change(&pid, "SKU", 9, Some("T1"));
        cache.publish_inventory_change(&pid, "SKU", 9, None);
        cache.publish_negative_stock_event(&pid, "SKU", "loc-1", -3, -3, Some("T1"));
        cache.publish_negative_stock_event(&pid, "SKU", "loc-1", -3, -3, None);
    }

    #[test]
    fn redis_cache_pubsub_invalidates_local_inventory() {
        let Some(cache) = live_cache() else { return };
        let target_id = unique_id("target");
        let recorder = Arc::new(MockCache::new());
        recorder.set_inventory(&target_id, 42);
        let recorder_dyn: Arc<dyn Cache> = recorder.clone();
        let tx = cache
            .start_inventory_pubsub(recorder_dyn, Some("T1".into()))
            .expect("RedisCache start_inventory_pubsub must return a shutdown sender");
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let _ = cache.publish_inventory_change(&target_id, "SKU", 41, Some("T2"));
            std::thread::sleep(Duration::from_millis(100));
            if recorder.get_inventory(&target_id).is_none() {
                break;
            }
        }
        assert_eq!(
            recorder.get_inventory(&target_id),
            None,
            "pub/sub did not invalidate the local inventory entry within 10s"
        );
        let _ = tx.send(());
    }
}
