// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{Duration, Instant};
use std::{hash::Hash, num::NonZeroUsize};
struct MemoryEntry<V> {
    inserted_at: Instant,
    ttl: Duration,
    value: V,
}

/// Thread-safe in-memory LRU cache where each entry expires after its TTL.
/// Expired entries are removed when accessed via `get` or `remove`.
pub struct MemoryCache<K, V> {
    inner: parking_lot::Mutex<lru::LruCache<K, MemoryEntry<V>>>,
}

impl<K: Hash + Eq, V> MemoryCache<K, V> {
    pub fn new(capacity: NonZeroUsize) -> Self {
        Self {
            inner: parking_lot::Mutex::new(lru::LruCache::new(capacity)),
        }
    }

    pub fn get<Q>(&self, key: &Q) -> Option<V>
    where
        K: std::borrow::Borrow<Q>,
        Q: Hash + Eq + ?Sized,
        V: Clone,
    {
        let mut cache = self.inner.lock();
        if let Some(entry) = cache.get(key) {
            if entry.inserted_at.elapsed() < entry.ttl {
                return Some(entry.value.clone());
            }
            cache.pop(key);
        }
        None
    }

    /// If `ttl` is zero, any existing entry for `key` is removed and nothing is cached.
    pub fn insert(&self, key: K, value: V, ttl: Duration) {
        let mut cache = self.inner.lock();
        if ttl.is_zero() {
            cache.pop(&key);
            return;
        }
        cache.put(
            key,
            MemoryEntry {
                inserted_at: Instant::now(),
                ttl,
                value,
            },
        );
    }

    /// If the removed entry has expired, return None
    pub fn remove<Q>(&self, key: &Q) -> Option<V>
    where
        K: std::borrow::Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.inner
            .lock()
            .pop(key)
            .filter(|entry| entry.inserted_at.elapsed() < entry.ttl)
            .map(|entry| entry.value)
    }

    pub fn clear(&self) {
        self.inner.lock().clear();
    }

    /// Returns `true` if no entries are stored (expired entries still count until accessed).
    pub fn is_empty(&self) -> bool {
        self.inner.lock().is_empty()
    }

    /// Returns the number of stored entries (expired entries still count until accessed).
    pub fn len(&self) -> usize {
        self.inner.lock().len()
    }
}

impl<K: Hash + Eq, V> std::fmt::Debug for MemoryCache<K, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let len = self.inner.lock().len();
        f.debug_struct("MemoryCache")
            .field("len", &len)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(n: usize) -> NonZeroUsize {
        NonZeroUsize::new(n).expect("test capacity must be non-zero")
    }

    #[test]
    fn test_memory_cache_insert_get_borrow_and_debug() {
        let cache: MemoryCache<String, String> = MemoryCache::new(cap(4));
        assert!(cache.is_empty());
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.get("missing"), None);

        cache.insert("k1".to_string(), "v1".to_string(), Duration::from_secs(60));
        assert!(!cache.is_empty());
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.get("k1"), Some("v1".to_string()));

        // Overwriting an existing key updates its value without growing length.
        cache.insert("k1".to_string(), "v2".to_string(), Duration::from_secs(60));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.get("k1"), Some("v2".to_string()));

        let debug_str = format!("{cache:?}");
        assert!(debug_str.contains("MemoryCache"));
        assert!(debug_str.contains("len: 1"));
    }

    #[test]
    fn test_memory_cache_zero_ttl_does_not_cache_and_evicts_existing() {
        let cache: MemoryCache<String, u32> = MemoryCache::new(cap(4));
        cache.insert("k1".to_string(), 42, Duration::from_secs(60));
        assert_eq!(cache.get("k1"), Some(42));

        // Inserting with Duration::ZERO removes the previous entry and stores nothing.
        cache.insert("k1".to_string(), 99, Duration::ZERO);
        assert_eq!(cache.get("k1"), None);
        assert!(cache.is_empty());

        cache.insert("k2".to_string(), 7, Duration::ZERO);
        assert_eq!(cache.get("k2"), None);
        assert!(cache.is_empty());
    }

    #[test]
    fn test_memory_cache_expired_entry_get_and_remove() {
        let cache: MemoryCache<String, String> = MemoryCache::new(cap(4));
        let ttl = Duration::from_millis(5);
        let inserted_at = Instant::now()
            .checked_sub(Duration::from_millis(20))
            .unwrap_or_else(Instant::now);

        {
            let mut inner = cache.inner.lock();
            inner.put(
                "expired_get".to_string(),
                MemoryEntry {
                    inserted_at,
                    ttl,
                    value: "old1".to_string(),
                },
            );
            inner.put(
                "expired_remove".to_string(),
                MemoryEntry {
                    inserted_at,
                    ttl,
                    value: "old2".to_string(),
                },
            );
        }

        // Wait until the entries are guaranteed to be expired even if `checked_sub` fell back.
        while inserted_at.elapsed() < ttl {
            std::thread::sleep(Duration::from_millis(1));
        }

        // Expired entries still count toward len/is_empty until accessed.
        assert!(!cache.is_empty());
        assert_eq!(cache.len(), 2);

        // `get` returns None and removes the expired entry.
        assert_eq!(cache.get("expired_get"), None);
        assert_eq!(cache.len(), 1);

        // `remove` returns None for an expired entry and removes it.
        assert_eq!(cache.remove("expired_remove"), None);
        assert!(cache.is_empty());
    }

    #[test]
    fn test_memory_cache_lru_eviction_and_recency_refresh() {
        let cache: MemoryCache<String, u32> = MemoryCache::new(cap(2));
        let ttl = Duration::from_secs(60);

        cache.insert("a".to_string(), 1, ttl);
        cache.insert("b".to_string(), 2, ttl);

        // Touching "a" makes "b" the least recently used entry.
        assert_eq!(cache.get("a"), Some(1));

        cache.insert("c".to_string(), 3, ttl);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get("b"), None);
        assert_eq!(cache.get("a"), Some(1));
        assert_eq!(cache.get("c"), Some(3));
    }

    #[test]
    fn test_memory_cache_remove_and_clear() {
        let cache: MemoryCache<String, u32> = MemoryCache::new(cap(4));
        let ttl = Duration::from_secs(60);

        cache.insert("a".to_string(), 1, ttl);
        cache.insert("b".to_string(), 2, ttl);

        assert_eq!(cache.remove("a"), Some(1));
        assert_eq!(cache.remove("a"), None);
        assert_eq!(cache.len(), 1);

        cache.clear();
        assert!(cache.is_empty());
        assert_eq!(cache.get("b"), None);
    }
}
