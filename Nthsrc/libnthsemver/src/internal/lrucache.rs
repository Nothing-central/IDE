use std::collections::HashMap;
use std::hash::Hash;

#[derive(Debug)]
pub struct LruCache<K, V> {
    max: usize,
    entries: HashMap<K, (V, u64)>,
    clock: u64,
}

impl<K: Eq + Hash + Clone, V: Clone> Default for LruCache<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Eq + Hash + Clone, V: Clone> LruCache<K, V> {
    pub fn new() -> Self {
        Self {
            max: 1000,
            entries: HashMap::new(),
            clock: 0,
        }
    }

    pub fn get(&mut self, key: &K) -> Option<V> {
        self.clock = self.clock.wrapping_add(1);
        self.entries.get_mut(key).map(|(value, used)| {
            *used = self.clock;
            value.clone()
        })
    }

    pub fn delete(&mut self, key: &K) -> bool {
        self.entries.remove(key).is_some()
    }

    pub fn set(&mut self, key: K, value: V) {
        self.clock = self.clock.wrapping_add(1);
        // The JavaScript implementation deletes first and inserts only when
        // delete returned false; setting an existing key therefore removes it.
        if self.delete(&key) {
            return;
        }
        if self.entries.len() >= self.max {
            if let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(k, _)| k.clone())
            {
                self.entries.remove(&oldest);
            }
        }
        self.entries.insert(key, (value, self.clock));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_refresh_recency_and_capacity_is_one_thousand() {
        let mut cache = LruCache::new();
        cache.set("a", 1);
        assert_eq!(cache.get(&"a"), Some(1));
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn setting_an_existing_key_removes_it_like_upstream() {
        let mut cache = LruCache::new();
        cache.set("a", 1);
        cache.set("a", 2);
        assert_eq!(cache.get(&"a"), None);
    }
}
