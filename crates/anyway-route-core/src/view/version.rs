// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Which of two versions is the older one, by Semantic Versioning's order (its section 11):
//! `0.1.0-beta.9` before `0.1.0-beta.10` before `0.1.0`.

use std::cmp::Ordering;

/// `a` against `b`; `None` when either is no version (`major.minor.patch`, then `-` and
/// identifiers, then `+` and a build, which has no say).
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    let ((a, a_pre), (b, b_pre)) = (parts(a)?, parts(b)?);
    Some(a.cmp(&b).then_with(|| {
        match (a_pre, b_pre) {
            ("", "") => Ordering::Equal,
            // A release comes after its pre-releases.
            ("", _) => Ordering::Greater,
            (_, "") => Ordering::Less,
            (a, b) => a
                .split('.')
                .map(identifier)
                .cmp(b.split('.').map(identifier)),
        }
    }))
}

/// The three numbers, and what follows the `-`.
fn parts(v: &str) -> Option<([u32; 3], &str)> {
    let v = v.split('+').next()?;
    let (numbers, pre) = v.split_once('-').unwrap_or((v, ""));
    let mut numbers = numbers.split('.').map(|n| n.parse().ok());
    let three = [numbers.next()??, numbers.next()??, numbers.next()??];
    numbers.next().is_none().then_some((three, pre))
}

/// Numbers in their order, and before words; words in ASCII's order.
fn identifier(i: &str) -> (bool, u32, &str) {
    match i.parse() {
        Ok(n) => (false, n, ""),
        Err(_) => (true, 0, i),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_stand_in_the_order_of_semantic_versioning() {
        let order = [
            "0.1.0-alpha.5",
            "0.1.0-beta",
            "0.1.0-beta.2",
            "0.1.0-beta.9",
            "0.1.0-beta.10",
            "0.1.0-beta.x",
            "0.1.0-rc.1",
            "0.1.0",
            "0.1.1-beta.1",
            "0.2.0",
            "0.10.0",
            "1.0.0",
        ];
        for (i, a) in order.iter().enumerate() {
            for (j, b) in order.iter().enumerate() {
                assert_eq!(compare(a, b), Some(i.cmp(&j)), "{a} {b}");
            }
        }
        assert_eq!(compare("1.0.0+a", "1.0.0+b"), Some(Ordering::Equal));
    }

    #[test]
    fn what_is_no_version_is_not_compared() {
        for v in [
            "",
            "1",
            "1.0",
            "1.0.0.0",
            "1.x.0",
            "v1.0.0",
            "4294967296.0.0",
        ] {
            assert_eq!(compare(v, "1.0.0"), None, "{v}");
            assert_eq!(compare("1.0.0", v), None, "{v}");
        }
    }
}
