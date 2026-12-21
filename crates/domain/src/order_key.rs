//! Fractional order keys (copied from Idid's `habits-sync`, ADR 0004 there):
//! strings over a base-62 alphabet whose byte order is the display order. A
//! key can usually be generated between any two others, so a reorder writes
//! one register. Equal keys (two devices inserting at the same spot while
//! offline) are tie-broken by id for display, and when [`plan_move`] meets a
//! tie or a key that grew too long it re-keys only the smallest run of rows
//! around the insertion point that makes room (review M1 #3: a re-key
//! rewrites composite `day`/`home`/`stash` registers, and every row it
//! touches could revert a concurrent move of that row).
//!
//! Contract (ADR 0002): keys imported from the fork (`fractional-indexing-
//! jittered`, same alphabet, e.g. `a0`, `a0Xk9`) must be accepted as bounds
//! and as stored values, including keys that end in `'0'`; generated keys
//! keep Idid's rules. Where no key fits between two bounds, `key_between`
//! returns `None` and `plan_move` re-keys.
//!
//! Why generated keys never end in `'0'`: `'0'` is the smallest digit, so no
//! string sorts strictly between `k` and `k + "0…0"`. A generated key always
//! leaves room before it; a fork key such as `V0` may not (nothing fits
//! between `V` and `V0`), and [`key_between`] then returns `None`.

/// An order key: compare as plain strings; ties are broken by id.
pub type OrderKey = String;

const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// Longest key accepted or generated. Keys grow by about one digit per six
/// insertions at the same spot; past this, [`plan_move`] rebalances.
pub const MAX_KEY_LEN: usize = 128;

fn digit_value(c: u8) -> usize {
    DIGITS
        .iter()
        .position(|&d| d == c)
        .expect("validated key contains only base-62 digits")
}

/// A key that may be stored and used as a bound: non-empty, base-62 only, at
/// most [`MAX_KEY_LEN`]. Fork keys ending in `'0'` (`a0`) are valid.
pub fn is_valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= MAX_KEY_LEN && key.bytes().all(|b| DIGITS.contains(&b))
}

/// A key this module could have generated: valid and not ending in `'0'`
/// (every key [`key_between`] and [`spread_keys`] return is canonical).
pub fn is_canonical_key(key: &str) -> bool {
    is_valid_key(key) && !key.ends_with('0')
}

/// A canonical key strictly between `before` and `after` (`None` = open
/// end). `None` if a bound is not a valid key, if `before >= after`, if no
/// key fits (`after` is `before` followed only by `'0'`s, e.g. `V`/`V0`), or
/// if the result would exceed [`MAX_KEY_LEN`]; callers then use
/// [`plan_move`]'s rebalance.
pub fn key_between(before: Option<&str>, after: Option<&str>) -> Option<String> {
    if before.is_some_and(|k| !is_valid_key(k)) || after.is_some_and(|k| !is_valid_key(k)) {
        return None;
    }
    let a = before.unwrap_or("");
    if let Some(b) = after {
        if a >= b {
            return None;
        }
        // `b` = `a` + zeros: nothing sorts strictly between them.
        if b.strip_prefix(a)
            .is_some_and(|rest| rest.bytes().all(|c| c == b'0'))
        {
            return None;
        }
    }
    let key = midpoint(a.as_bytes(), after.map(str::as_bytes));
    (key.len() <= MAX_KEY_LEN).then_some(key)
}

/// Precondition (checked by `key_between`): `a < b` as strings and `b` is not
/// `a` followed only by zeros, so the stripped `b` below is never empty.
fn midpoint(a: &[u8], b: Option<&[u8]>) -> String {
    if let Some(b) = b {
        // Shared prefix (with `a` padded by '0') is copied through.
        let n = b
            .iter()
            .enumerate()
            .take_while(|&(i, &c)| a.get(i).copied().unwrap_or(b'0') == c)
            .count();
        if n > 0 {
            let rest = midpoint(a.get(n..).unwrap_or(&[]), Some(&b[n..]));
            return String::from_utf8(b[..n].to_vec()).expect("ascii") + &rest;
        }
    }
    let da = a.first().map_or(0, |&c| digit_value(c));
    let db = b.map_or(DIGITS.len(), |b| digit_value(b[0]));
    if db - da > 1 {
        return (DIGITS[(da + db) / 2] as char).to_string();
    }
    match b {
        // Consecutive digits and `b` is longer: `b`'s first digit alone fits.
        Some(b) if b.len() > 1 => (b[0] as char).to_string(),
        _ => {
            let rest = midpoint(a.get(1..).unwrap_or(&[]), None);
            (DIGITS[da] as char).to_string() + &rest
        }
    }
}

/// `n` canonical, strictly increasing keys spread evenly over the key space.
pub fn spread_keys(n: usize) -> Vec<String> {
    let base = DIGITS.len() as u128;
    let mut width = 1u32;
    while base.pow(width) < n as u128 + 1 {
        width += 1;
    }
    let slots = base.pow(width);
    (1..=n as u128)
        .map(|i| {
            let mut v = i * slots / (n as u128 + 1);
            let mut digits = vec![b'0'; width as usize];
            for d in digits.iter_mut().rev() {
                *d = DIGITS[(v % base) as usize];
                v /= base;
            }
            let key = String::from_utf8(digits).expect("ascii");
            key.trim_end_matches('0').to_owned()
        })
        .collect()
}

/// `n` canonical, strictly increasing keys strictly between `before` and
/// `after` (bisection), or `None` if they don't fit (see [`key_between`]).
pub fn keys_between(before: Option<&str>, after: Option<&str>, n: usize) -> Option<Vec<String>> {
    if n == 0 {
        return Some(Vec::new());
    }
    let mid = key_between(before, after)?;
    let left = keys_between(before, Some(&mid), (n - 1) / 2)?;
    let right = keys_between(Some(&mid), after, n - 1 - (n - 1) / 2)?;
    let mut keys = left;
    keys.push(mid);
    keys.extend(right);
    Some(keys)
}

/// Order-key writes that put `moved` at index `to` of `ordered` (current
/// display order as `(uuid, order_key)`, i.e. sorted by key then uuid; `to`
/// indexes the list without `moved`). `moved` may be absent from `ordered`
/// (a new row). Usually one write; when the neighbours tie or keys are
/// exhausted, the smallest run of rows around `to` that makes room is
/// re-keyed with it (see [`plan_move_by`]).
pub fn plan_move(ordered: &[(String, String)], moved: &str, to: usize) -> Vec<(String, String)> {
    let ordered: Vec<(String, &str)> = ordered
        .iter()
        .map(|(uuid, key)| (uuid.clone(), key.as_str()))
        .collect();
    plan_move_by(&ordered, &moved.to_owned(), to)
}

/// [`plan_move`] over any id type: `ordered` is the list in display order
/// (sorted by key, then id), `to` indexes it without `moved`.
///
/// When no key fits between the neighbours at `to` (they tie, or one is the
/// other plus `'0'`s, or the keys are exhausted), the rows `rest[lo..hi]`
/// around `to` (`lo <= to <= hi`) are re-keyed together with `moved`, for
/// the smallest `hi - lo` whose outer neighbours leave room for them all
/// (ties between sizes: the run reaching furthest towards the list's start).
/// Every other row keeps its key, so a re-key never rewrites the position
/// of a row that didn't need a new one. Only the whole list as the run
/// (both ends open) falls back to evenly spread keys.
pub fn plan_move_by<I: Clone + PartialEq>(
    ordered: &[(I, &str)],
    moved: &I,
    to: usize,
) -> Vec<(I, String)> {
    let mut rest: Vec<&I> = Vec::with_capacity(ordered.len() + 1);
    let mut keys: Vec<&str> = Vec::with_capacity(ordered.len());
    for (id, key) in ordered.iter().filter(|(id, _)| id != moved) {
        rest.push(id);
        keys.push(key);
    }
    let n = rest.len();
    let to = to.min(n);
    let prev = to.checked_sub(1).map(|i| keys[i]);
    let next = keys.get(to).copied();
    // Ties elsewhere in the list don't matter: a key strictly between the
    // two neighbours sorts after everything up to `prev` and before the rest.
    if let Some(key) = key_between(prev, next) {
        return vec![(moved.clone(), key)];
    }
    for size in 1..=n {
        for lo in to.saturating_sub(size)..=to.min(n - size) {
            let hi = lo + size;
            let before = lo.checked_sub(1).map(|i| keys[i]);
            let after = keys.get(hi).copied();
            let fresh = if before.is_none() && after.is_none() {
                Some(spread_keys(size + 1))
            } else {
                keys_between(before, after, size + 1)
            };
            let Some(fresh) = fresh else {
                continue;
            };
            let mut run: Vec<&I> = rest[lo..hi].to_vec();
            run.insert(to - lo, moved);
            return run
                .into_iter()
                .zip(fresh)
                .map(|(id, key)| (id.clone(), key))
                .collect();
        }
    }
    unreachable!("the whole list as the run always has room")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(a: Option<&str>, b: Option<&str>) -> String {
        let k = key_between(a, b).expect("key exists");
        if let Some(a) = a {
            assert!(a < k.as_str(), "{a:?} < {k:?}");
        }
        if let Some(b) = b {
            assert!(k.as_str() < b, "{k:?} < {b:?}");
        }
        assert!(is_canonical_key(&k), "{k:?}");
        k
    }

    #[test]
    fn open_ends() {
        assert_eq!(check(None, None), "V");
        check(Some("V"), None);
        check(None, Some("V"));
    }

    #[test]
    fn append_and_prepend_many() {
        let mut last = check(None, None);
        for _ in 0..500 {
            last = check(Some(&last), None);
        }
        let mut first = check(None, None);
        for _ in 0..500 {
            first = check(None, Some(&first));
        }
    }

    #[test]
    fn repeated_bisection_until_exhausted() {
        let lo = check(None, None);
        let mut hi = check(Some(&lo), None);
        let mut steps = 0;
        while let Some(k) = key_between(Some(&lo), Some(&hi)) {
            assert!(lo < k && k < hi && is_canonical_key(&k));
            hi = k;
            steps += 1;
        }
        assert!(steps > 500, "{steps}");
        assert!(hi.len() >= MAX_KEY_LEN - 1);
    }

    #[test]
    fn adjacent_digits() {
        check(Some("1"), Some("2"));
        check(Some("1z"), Some("2"));
        check(Some("1"), Some("11"));
        check(Some("z"), None);
        check(None, Some("01"));
    }

    #[test]
    fn rejects_bad_bounds() {
        assert_eq!(key_between(Some("V"), Some("V")), None);
        assert_eq!(key_between(Some("k"), Some("V")), None);
        // "V0" moved to `fork_keys_are_bounds`: the contract (module doc, ADR
        // 0002) accepts fork keys ending in '0' as bounds.
        for bad in ["", "a b", "é", &"z".repeat(MAX_KEY_LEN + 1)] {
            assert_eq!(key_between(Some(bad), None), None, "{bad:?}");
            assert_eq!(key_between(None, Some(bad)), None, "{bad:?}");
        }
    }

    #[test]
    fn spread_is_valid_and_increasing() {
        for n in [0, 1, 2, 61, 62, 63, 500, 4000] {
            let keys = spread_keys(n);
            assert_eq!(keys.len(), n);
            assert!(keys.iter().all(|k| is_canonical_key(k)));
            assert!(keys.windows(2).all(|w| w[0] < w[1]));
        }
    }

    fn owned(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(u, k)| ((*u).to_owned(), (*k).to_owned()))
            .collect()
    }

    fn apply(ordered: &[(String, String)], writes: &[(String, String)]) -> Vec<String> {
        let mut all: Vec<(String, String)> = ordered.to_vec();
        for (uuid, key) in writes {
            match all.iter_mut().find(|(u, _)| u == uuid) {
                Some(e) => e.1 = key.clone(),
                None => all.push((uuid.clone(), key.clone())),
            }
        }
        all.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
        all.into_iter().map(|(u, _)| u).collect()
    }

    #[test]
    fn move_between_tied_neighbours_rebalances() {
        // Two offline devices each created their first row with key "V".
        let ordered = owned(&[("a", "V"), ("b", "V")]);
        let writes = plan_move(&ordered, "c", 1);
        // One side of the tie needs a new key; the other keeps "V".
        assert_eq!(writes.len(), 2, "{writes:?}");
        assert!(writes.iter().any(|(id, _)| id == "c"));
        assert_eq!(apply(&ordered, &writes), ["a", "c", "b"]);
    }

    #[test]
    fn a_re_key_stops_at_the_tied_run() {
        // Rows far from the tie keep their keys.
        let ordered = owned(&[
            ("a", "1"),
            ("b", "5"),
            ("p", "V"),
            ("q", "V"),
            ("r", "V"),
            ("y", "k"),
            ("z", "x"),
        ]);
        for to in [3, 4] {
            let writes = plan_move(&ordered, "m", to);
            let touched: Vec<&str> = writes.iter().map(|(id, _)| id.as_str()).collect();
            for far in ["a", "b", "y", "z"] {
                assert!(!touched.contains(&far), "{to}: {touched:?}");
            }
            assert!(writes.len() <= 3, "{to}: {writes:?}");
        }
        // Prepending before a "0" (no key below it) re-keys only that row.
        let ordered = owned(&[("a", "0"), ("b", "V"), ("c", "k")]);
        let writes = plan_move(&ordered, "m", 0);
        assert_eq!(writes.len(), 2, "{writes:?}");
        assert_eq!(apply(&ordered, &writes), ["m", "a", "b", "c"]);
    }

    #[test]
    fn move_is_single_write_normally() {
        let ordered = owned(&[("a", "1"), ("b", "V"), ("c", "k")]);
        let writes = plan_move(&ordered, "a", 2);
        assert_eq!(writes.len(), 1);
        assert_eq!(apply(&ordered, &writes), ["b", "c", "a"]);
        assert_eq!(
            apply(&ordered, &plan_move(&ordered, "c", 0)),
            ["c", "a", "b"]
        );
        assert_eq!(
            apply(&ordered, &plan_move(&ordered, "new", 3)),
            ["a", "b", "c", "new"]
        );
    }

    #[test]
    fn move_next_to_a_tie_rebalances() {
        // Inserting before a tied pair must not land between its members' keys.
        let ordered = owned(&[("a", "1"), ("b", "V"), ("c", "V")]);
        let order = apply(&ordered, &plan_move(&ordered, "x", 2));
        assert_eq!(order, ["a", "b", "x", "c"]);
    }

    #[test]
    fn move_with_invalid_neighbour_rebalances() {
        let ordered = owned(&[("a", "bad key"), ("b", "V")]);
        assert_eq!(
            apply(&ordered, &plan_move(&ordered, "x", 1)),
            ["a", "x", "b"]
        );
    }

    #[test]
    fn fork_keys_are_bounds() {
        // `fractional-indexing-jittered` keys: an integer part ("a0") plus an
        // optional jittered fraction, possibly ending in '0'.
        for key in ["a0", "a0Xk9", "Zz", "a1", "V0", "a00", "a0V0"] {
            assert!(is_valid_key(key), "{key:?}");
            check(Some(key), None);
            check(None, Some(key));
        }
        assert!(!is_canonical_key("a0"));
        check(Some("a0"), Some("a1"));
        check(Some("a0"), Some("a0Xk9"));
        check(Some("Zz"), Some("a0"));
        check(Some("a0V0"), Some("a0V1"));
        check(Some("V"), Some("V01"));
        check(None, Some("01"));
        // Nothing sorts strictly between `k` and `k` + zeros.
        assert_eq!(key_between(Some("V"), Some("V0")), None);
        assert_eq!(key_between(Some("a"), Some("a000")), None);
        assert_eq!(key_between(None, Some("0")), None);
        assert_eq!(key_between(None, Some("000")), None);
        // So `plan_move` re-keys there instead.
        let ordered = owned(&[("a", "V"), ("b", "V0")]);
        assert_eq!(
            apply(&ordered, &plan_move(&ordered, "x", 1)),
            ["a", "x", "b"]
        );
    }

    #[test]
    fn keys_between_spreads_n_keys() {
        for (a, b) in [(None, None), (Some("V"), Some("W")), (Some("a0"), None)] {
            for n in [0, 1, 2, 3, 7, 64] {
                let keys = keys_between(a, b, n).expect("room");
                assert_eq!(keys.len(), n);
                assert!(keys.iter().all(|k| is_canonical_key(k)));
                assert!(keys.windows(2).all(|w| w[0] < w[1]));
                if let (Some(a), Some(first)) = (a, keys.first()) {
                    assert!(a < first.as_str());
                }
                if let (Some(b), Some(last)) = (b, keys.last()) {
                    assert!(last.as_str() < b);
                }
            }
        }
        assert_eq!(keys_between(Some("V"), Some("V0"), 2), None);
    }

    /// SplitMix64: a tiny deterministic generator for the property tests
    /// (the domain crate has no proptest dependency).
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }

        /// A random valid key: mostly short, sometimes fork-shaped (trailing
        /// zeros), from a small alphabet so ties and prefixes are common.
        fn key(&mut self) -> String {
            let alphabet = b"01VWaz";
            let len = 1 + self.below(4);
            (0..len)
                .map(|_| alphabet[self.below(alphabet.len())] as char)
                .collect()
        }
    }

    #[test]
    fn prop_key_between_is_strictly_between() {
        let mut rng = Rng(1);
        for _ in 0..20_000 {
            let a = (rng.below(4) > 0).then(|| rng.key());
            let b = (rng.below(4) > 0).then(|| rng.key());
            match key_between(a.as_deref(), b.as_deref()) {
                Some(k) => {
                    assert!(is_canonical_key(&k), "{a:?} {b:?} -> {k:?}");
                    assert!(a.as_deref().is_none_or(|a| a < k.as_str()), "{a:?} < {k:?}");
                    assert!(b.as_deref().is_none_or(|b| k.as_str() < b), "{k:?} < {b:?}");
                }
                None => {
                    // Only when there is no room: unordered bounds, or `b` =
                    // `a` + zeros.
                    let (a, b) = (a.unwrap_or_default(), b.expect("open end has room"));
                    assert!(
                        a >= b
                            || b.strip_prefix(a.as_str())
                                .is_some_and(|r| r.bytes().all(|c| c == b'0')),
                        "{a:?} {b:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn prop_plan_move_puts_the_item_at_the_index() {
        let mut rng = Rng(2);
        for _ in 0..5_000 {
            let n = rng.below(8);
            let mut ordered: Vec<(String, String)> =
                (0..n).map(|i| (format!("i{i}"), rng.key())).collect();
            ordered.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
            // Move an existing item or insert a new one.
            let moved = if n > 0 && rng.below(2) == 0 {
                ordered[rng.below(n)].0.clone()
            } else {
                "new".to_owned()
            };
            let rest: Vec<String> = ordered
                .iter()
                .map(|(u, _)| u.clone())
                .filter(|u| *u != moved)
                .collect();
            let to = rng.below(rest.len() + 1);
            let writes = plan_move(&ordered, &moved, to);
            assert!(!writes.is_empty());
            assert!(writes.iter().all(|(_, k)| is_canonical_key(k)));
            let mut expected = rest.clone();
            expected.insert(to, moved.clone());
            assert_eq!(
                apply(&ordered, &writes),
                expected,
                "{ordered:?} {moved} {to}"
            );
            // One write unless the neighbours leave no room; otherwise the
            // other rows written are one run of the list around `to`, and
            // no shorter run there had room (review M1 #3).
            let rest_keys: Vec<&str> = ordered
                .iter()
                .filter(|(u, _)| *u != moved)
                .map(|(_, k)| k.as_str())
                .collect();
            let written: Vec<usize> = rest
                .iter()
                .enumerate()
                .filter(|(_, u)| writes.iter().any(|(w, _)| w == *u))
                .map(|(i, _)| i)
                .collect();
            let (lo, hi) = match (written.first(), written.last()) {
                (Some(&lo), Some(&hi)) => (lo, hi + 1),
                _ => (to, to),
            };
            assert_eq!(
                written,
                (lo..hi).collect::<Vec<_>>(),
                "{ordered:?} {moved} {to}"
            );
            assert!(lo <= to && to <= hi, "{ordered:?} {moved} {to}");
            for size in 0..hi - lo {
                for l in to.saturating_sub(size)..=to.min(rest.len() - size) {
                    let before = l.checked_sub(1).map(|i| rest_keys[i]);
                    let after = rest_keys.get(l + size).copied();
                    assert!(
                        keys_between(before, after, size + 1).is_none(),
                        "{ordered:?} {moved} {to}: {l}..{} had room",
                        l + size
                    );
                }
            }
        }
    }
}
