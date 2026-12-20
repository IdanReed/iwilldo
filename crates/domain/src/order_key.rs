//! Fractional order keys (copied from Idid's `habits-sync`, ADR 0004 there):
//! strings over a base-62 alphabet whose byte order is the display order. A
//! key can usually be generated between any two others, so a reorder writes
//! one register. Equal keys (two devices inserting at the same spot while
//! offline) are tie-broken by id for display, and [`plan_move`] re-keys the
//! whole list when it meets a tie or a key that grew too long.
//!
//! Contract (ADR 0002): keys imported from the fork (`fractional-indexing-
//! jittered`, same alphabet, e.g. `a0`, `a0Xk9`) must be accepted as bounds
//! and as stored values, including keys that end in `'0'`; generated keys
//! keep Idid's rules. Where no key fits between two bounds, `key_between`
//! returns `None` and `plan_move` re-keys.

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

/// Non-empty, base-62 only, not ending in `'0'`, at most [`MAX_KEY_LEN`].
pub fn is_valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_KEY_LEN
        && key.bytes().all(|b| DIGITS.contains(&b))
        && !key.ends_with('0')
}

/// A key strictly between `before` and `after` (`None` = open end). `None`
/// if a bound is not a valid key, if `before >= after`, or if the result
/// would exceed [`MAX_KEY_LEN`]; callers then use [`plan_move`]'s rebalance.
pub fn key_between(before: Option<&str>, after: Option<&str>) -> Option<String> {
    if before.is_some_and(|k| !is_valid_key(k)) || after.is_some_and(|k| !is_valid_key(k)) {
        return None;
    }
    let a = before.unwrap_or("");
    if after.is_some_and(|b| a >= b) {
        return None;
    }
    let key = midpoint(a.as_bytes(), after.map(str::as_bytes));
    (key.len() <= MAX_KEY_LEN).then_some(key)
}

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

/// `n` valid, strictly increasing keys spread evenly over the key space.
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

/// Order-key writes that put `moved` at index `to` of `ordered` (current
/// display order as `(uuid, order_key)`, i.e. sorted by key then uuid; `to`
/// indexes the list without `moved`). `moved` may be absent from `ordered`
/// (a new habit). Usually one write; when the neighbours tie or keys are
/// exhausted, every habit is re-keyed.
pub fn plan_move(ordered: &[(String, String)], moved: &str, to: usize) -> Vec<(String, String)> {
    let mut rest: Vec<&str> = Vec::with_capacity(ordered.len() + 1);
    let mut keys: Vec<&str> = Vec::with_capacity(ordered.len());
    for (uuid, key) in ordered.iter().filter(|(uuid, _)| uuid != moved) {
        rest.push(uuid);
        keys.push(key);
    }
    let to = to.min(rest.len());
    let prev = to.checked_sub(1).map(|i| keys[i]);
    let next = keys.get(to).copied();
    // Ties elsewhere in the list don't matter: a key strictly between the
    // two neighbours sorts after everything up to `prev` and before the rest.
    if let Some(key) = key_between(prev, next) {
        return vec![(moved.to_owned(), key)];
    }
    rest.insert(to, moved);
    rest.iter()
        .zip(spread_keys(rest.len()))
        .map(|(uuid, key)| ((*uuid).to_owned(), key))
        .collect()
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
        assert!(is_valid_key(&k), "{k:?}");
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
            assert!(lo < k && k < hi && is_valid_key(&k));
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
        for bad in ["", "a b", "V0", "é", &"z".repeat(MAX_KEY_LEN + 1)] {
            assert_eq!(key_between(Some(bad), None), None, "{bad:?}");
            assert_eq!(key_between(None, Some(bad)), None, "{bad:?}");
        }
    }

    #[test]
    fn spread_is_valid_and_increasing() {
        for n in [0, 1, 2, 61, 62, 63, 500, 4000] {
            let keys = spread_keys(n);
            assert_eq!(keys.len(), n);
            assert!(keys.iter().all(|k| is_valid_key(k)));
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
        // Two offline devices each created their first habit with key "V".
        let ordered = owned(&[("a", "V"), ("b", "V")]);
        let writes = plan_move(&ordered, "c", 1);
        assert_eq!(writes.len(), 3);
        assert_eq!(apply(&ordered, &writes), ["a", "c", "b"]);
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
}
