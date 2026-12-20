// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{Duration, Instant};
use std::{hash::Hash, num::NonZeroUsize};
struct MemoryEntry<V> {
    inserted_at: Instant,
    ttl: Duration,
    value: V,
}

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

    pub fn is_empty(&self) -> bool {
        self.inner.lock().is_empty()
    }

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
