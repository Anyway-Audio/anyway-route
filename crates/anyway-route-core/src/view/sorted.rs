// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Small ordered maps and sets kept as sorted lists, for the views' own bookkeeping. They keep
//! `BTreeMap`'s and `BTreeSet`'s rules (ordered by key; a key inserted again keeps the first key
//! and takes the later value; a set keeps the first of two equal entries), with far less code for
//! each key type, for the page's WebAssembly module. The views' public types stay `BTreeMap`.
//!
//! Inserts and removals are O(n) (a search, then a shift). That is fine for page-sized sets (a
//! few hundred entries) and was chosen for the smaller code, not for speed.

use std::borrow::Borrow;

/// An ordered map as a list sorted by key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SortedMap<K, V>(Vec<(K, V)>);

impl<K, V> Default for SortedMap<K, V> {
    fn default() -> Self {
        SortedMap(Vec::new())
    }
}

impl<K: Ord, V> SortedMap<K, V> {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn find<Q: Ord + ?Sized>(&self, k: &Q) -> Result<usize, usize>
    where
        K: Borrow<Q>,
    {
        self.0.binary_search_by(|(x, _)| x.borrow().cmp(k))
    }

    pub(crate) fn get<Q: Ord + ?Sized>(&self, k: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.find(k).ok().map(|i| &self.0[i].1)
    }

    pub(crate) fn contains_key<Q: Ord + ?Sized>(&self, k: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.find(k).is_ok()
    }

    /// As `BTreeMap::insert`: the value it had, if any (its key is kept).
    pub(crate) fn insert(&mut self, k: K, v: V) -> Option<V> {
        match self.find(&k) {
            Ok(i) => Some(std::mem::replace(&mut self.0[i].1, v)),
            Err(i) => {
                self.0.insert(i, (k, v));
                None
            }
        }
    }

    /// As `entry(k).or_insert_with(make)`.
    pub(crate) fn or_insert_with(&mut self, k: K, make: impl FnOnce() -> V) -> &mut V {
        let i = match self.find(&k) {
            Ok(i) => i,
            Err(i) => {
                self.0.insert(i, (k, make()));
                i
            }
        };
        &mut self.0[i].1
    }

    /// As `entry(k).or_insert(v)`.
    pub(crate) fn or_insert(&mut self, k: K, v: V) -> &mut V {
        self.or_insert_with(k, || v)
    }

    pub(crate) fn into_iter(self) -> impl Iterator<Item = (K, V)> {
        self.0.into_iter()
    }

    pub(crate) fn into_values(self) -> impl Iterator<Item = V> {
        self.0.into_iter().map(|(_, v)| v)
    }
}

impl<K: Ord, V: Default> SortedMap<K, V> {
    /// As `entry(k).or_default()`.
    pub(crate) fn or_default(&mut self, k: K) -> &mut V {
        self.or_insert_with(k, V::default)
    }
}

impl<K: Ord, V> Extend<(K, V)> for SortedMap<K, V> {
    fn extend<I: IntoIterator<Item = (K, V)>>(&mut self, it: I) {
        for (k, v) in it {
            self.insert(k, v);
        }
    }
}

/// An ordered set as a sorted list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SortedSet<K>(SortedMap<K, ()>);

impl<K> Default for SortedSet<K> {
    fn default() -> Self {
        SortedSet(SortedMap::default())
    }
}

impl<K: Ord> SortedSet<K> {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// As `BTreeSet::insert`: whether it was not there (the first of two equal entries is kept).
    pub(crate) fn insert(&mut self, k: K) -> bool {
        match self.0.find(&k) {
            Ok(_) => false,
            Err(i) => {
                self.0 .0.insert(i, (k, ()));
                true
            }
        }
    }

    pub(crate) fn contains<Q: Ord + ?Sized>(&self, k: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.0.contains_key(k)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &K> {
        self.0 .0.iter().map(|(k, _)| k)
    }
}

impl<K: Ord> Extend<K> for SortedSet<K> {
    fn extend<I: IntoIterator<Item = K>>(&mut self, it: I) {
        for k in it {
            self.insert(k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SortedMap, SortedSet};
    use std::collections::{BTreeMap, BTreeSet};

    /// A key that compares by its first part only, to see which of two equal keys is kept.
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct K(u8, &'static str);
    impl PartialOrd for K {
        fn partial_cmp(&self, o: &K) -> Option<std::cmp::Ordering> {
            Some(self.cmp(o))
        }
    }
    impl Ord for K {
        fn cmp(&self, o: &K) -> std::cmp::Ordering {
            self.0.cmp(&o.0)
        }
    }

    #[test]
    fn a_sorted_map_keeps_btreemaps_rules() {
        let items = [
            (K(3, "a"), 1),
            (K(1, "b"), 2),
            (K(3, "c"), 3),
            (K(2, "d"), 4),
        ];
        let mut b = BTreeMap::new();
        let mut s = SortedMap::new();
        for (k, v) in items.clone() {
            assert_eq!(s.insert(k.clone(), v), b.insert(k, v));
        }
        let b: Vec<_> = b.into_iter().map(|(k, v)| (k.1, v)).collect();
        assert_eq!(s.0.iter().map(|(k, v)| (k.1, *v)).collect::<Vec<_>>(), b);
        assert_eq!(b, [("b", 2), ("d", 4), ("a", 3)]);
        assert_eq!(s.get(&K(3, "")), Some(&3));
        assert!(s.contains_key(&K(1, "")) && !s.contains_key(&K(9, "")));
        assert_eq!(*s.or_insert(K(3, "e"), 9), 3);
        assert_eq!(*s.or_insert(K(0, "f"), 9), 9);
        let mut n: SortedMap<&str, u32> = SortedMap::new();
        *n.or_default("x") += 1;
        *n.or_default("x") += 1;
        assert_eq!(n.get("x"), Some(&2));
        let mut e = SortedMap::new();
        e.extend([(2, "a"), (1, "b"), (2, "c")]);
        assert_eq!(e.into_values().collect::<Vec<_>>(), ["b", "c"]);
    }

    #[test]
    fn a_sorted_set_keeps_btreesets_rules() {
        let items = [K(3, "a"), K(1, "b"), K(3, "c"), K(2, "d")];
        let mut b = BTreeSet::new();
        let mut s = SortedSet::new();
        for k in items {
            assert_eq!(s.insert(k.clone()), b.insert(k));
        }
        let b: Vec<_> = b.iter().map(|k| k.1).collect();
        assert_eq!(s.iter().map(|k| k.1).collect::<Vec<_>>(), b);
        assert_eq!(b, ["b", "d", "a"]);
        assert!(s.contains(&K(2, "")) && !s.contains(&K(4, "")));
        let mut t: SortedSet<String> = SortedSet::new();
        t.extend(["b".to_string(), "a".to_string(), "b".to_string()]);
        assert!(t.contains("a") && t.iter().count() == 2);
    }
}
