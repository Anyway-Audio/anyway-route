// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The identity a send is given once: its uid and its session id. Both are made by chance, from
//! the operating system's seed (through the standard library's hasher keys), and then stored;
//! nothing here is meant to be hard to guess, only unlikely to be met twice.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A number that is different on every call and on every run.
pub fn random_u64() -> u64 {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let n = CALLS.fetch_add(1, Ordering::Relaxed);
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    RandomState::new().hash_one((n, t))
}

/// 32 lowercase hexadecimal digits.
pub fn new_uid() -> String {
    uid_from(&mut random_u64)
}

/// A session id in 1 to u32::MAX that is not in `taken`.
pub fn new_session_id(taken: &[u64]) -> u64 {
    session_id_from(&mut || random_u64() as u32, taken)
}

pub(crate) fn uid_from(random: &mut dyn FnMut() -> u64) -> String {
    format!("{:016x}{:016x}", random(), random())
}

/// Counts on from what `random` gives, so it ends: `taken` holds fewer than u32::MAX numbers.
pub(crate) fn session_id_from(random: &mut dyn FnMut() -> u32, taken: &[u64]) -> u64 {
    let mut id = u64::from(random());
    loop {
        if id == 0 || id > u64::from(u32::MAX) {
            id = 1;
        }
        if !taken.contains(&id) {
            return id;
        }
        id += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_uid_is_32_lowercase_hex_digits_and_differs_each_time() {
        let a = new_uid();
        let b = new_uid();
        for u in [&a, &b] {
            assert_eq!(u.len(), 32);
            assert!(
                u.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')),
                "{u}"
            );
        }
        assert_ne!(a, b);
    }

    #[test]
    fn a_uid_pads_with_zeros() {
        assert_eq!(
            uid_from(&mut || 0xab),
            format!("{:016x}{:016x}", 0xab, 0xab)
        );
    }

    #[test]
    fn a_session_id_is_in_range_and_not_taken() {
        for _ in 0..1000 {
            let id = new_session_id(&[]);
            assert!((1..=u64::from(u32::MAX)).contains(&id));
        }
        assert_eq!(session_id_from(&mut || 5, &[5, 6]), 7);
        assert_eq!(session_id_from(&mut || 0, &[]), 1);
        assert_eq!(session_id_from(&mut || u32::MAX, &[u64::from(u32::MAX)]), 1);
        let taken: Vec<u64> = (1..=50).collect();
        assert!(!taken.contains(&new_session_id(&taken)));
    }
}
