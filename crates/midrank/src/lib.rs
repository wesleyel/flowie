//! Concurrent-safe base-62 fractional indexing keys that sort in ASCII byte order.
//!
//! `midrank` generates compact string keys for user-ordered lists, trees, and
//! local-first / CRDT collections so that a new item can always be inserted
//! between any two neighbours without rewriting existing keys.
//!
//! # Quick start
//!
//! ```
//! let first = midrank::between(None, None);
//! let second = midrank::between(Some(&first), None);
//! let middle = midrank::between(Some(&first), Some(&second));
//!
//! assert!(midrank::is_valid(&middle));
//! assert!(first < middle && middle < second);
//! assert!(first.as_bytes() < middle.as_bytes() && middle.as_bytes() < second.as_bytes());
//! ```
//!
//! # Key format
//!
//! A key is ASCII over the base-62 alphabet `0-9A-Za-z`, in strict ASCII byte
//! order, so comparing keys as bytes (`[u8]::cmp`), as Rust `str`s (`str::cmp`),
//! and with SQLite's default `BINARY` collation all give the exact same order.
//! Every key consists of an *integer part* followed by an optional *fraction*:
//!
//! - The integer part's first character encodes both sign and length: `a`..`z`
//!   start non-negative integers of 2..27 characters (`a0`, `a1`, …, `az`,
//!   `b00`, …), while `Z`..`A` start negative integers of 2..27 characters
//!   (`Zz`, …, `Z0`, `Yzz`, …). Incrementing and decrementing the integer part
//!   is how keys are generated at either end of a list, so appending or
//!   prepending thousands of items keeps keys logarithmic in length.
//! - The fraction is any base-62 digit string that does not end in `0`, read as
//!   digits after a base-62 radix point. Inserting between two neighbours with
//!   adjacent integers takes the midpoint of their fractions.
//!
//! The smallest integer (`A` followed by 26 `0`s) cannot stand alone as a valid
//! key, guaranteeing that there is always room to insert before any valid key.
//!
//! # Invariants
//!
//! - [`between(a, b)`](between) and [`between_with(a, b, entropy)`](between_with)
//!   return a valid key `k` with `a < k < b` in byte order (`None` stands for
//!   the start or end of the list).
//! - Every generated key ends with a 4-digit jitter suffix (the final digit is
//!   always non-zero, giving `62^3 × 61 ≈ 14.5M` distinct
//!   outcomes per insertion slot), so two replicas inserting concurrently at
//!   the same position while offline almost always produce distinct keys while
//!   remaining strictly between `(a, b)`. The deterministic base midpoint is
//!   never a prefix of `b`, ensuring that appending the suffix can never push
//!   the key past `b`.
//! - Existing keys are immutable: no operation ever rewrites a neighbour's key.
//!
//! The algorithm builds on rocicorp's `fractional-indexing` (after Figma's
//! fractional indexing design), with two refinements: inserting before a key
//! that has a fraction decrements its integer part when possible instead of
//! reusing it, and every generated key appends the 4-digit non-zero-terminated
//! jitter suffix.

const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const BASE: usize = DIGITS.len();
const ZERO: u8 = b'0';
const LAST: u8 = b'z';
/// Random digits at the end of every generated key: 62^3 * 61 ≈ 14.5 million
/// ways for two concurrent inserts at one place to come out different.
const SUFFIX_LEN: usize = 4;
/// The integer that cannot stand alone as a key.
const SMALLEST_INTEGER: &[u8] = b"A00000000000000000000000000";

fn digit(c: u8) -> Option<usize> {
    match c {
        b'0'..=b'9' => Some((c - b'0') as usize),
        b'A'..=b'Z' => Some((c - b'A') as usize + 10),
        b'a'..=b'z' => Some((c - b'a') as usize + 36),
        _ => None,
    }
}

fn index(c: u8) -> usize {
    digit(c).expect("validated key")
}

/// Length of the integer part that starts with `head`.
fn integer_len(head: u8) -> Option<usize> {
    match head {
        b'a'..=b'z' => Some((head - b'a') as usize + 2),
        b'A'..=b'Z' => Some((b'Z' - head) as usize + 2),
        _ => None,
    }
}

/// Returns `true` if `key` is a well-formed rank key accepted as a bound by
/// [`between`], [`between_with`], and [`n_between`].
///
/// A valid key uses only ASCII base-62 characters (`0-9A-Za-z`), begins with a
/// valid integer header (`A`..=`Z` or `a`..=`z`), is at least as long as its
/// integer prefix, is not the reserved smallest integer (`A` followed by 26
/// `0`s), and has no trailing `0` in its fractional part.
///
/// # Examples
///
/// ```
/// assert!(midrank::is_valid("a0"));
/// assert!(midrank::is_valid("Zz"));
/// assert!(midrank::is_valid("a0V"));
///
/// assert!(!midrank::is_valid(""));
/// assert!(!midrank::is_valid("a00")); // fractional part cannot end in '0'
/// assert!(!midrank::is_valid("0a"));  // must start with an integer header letter
/// ```
pub fn is_valid(key: &str) -> bool {
    let key = key.as_bytes();
    let Some(len) = key.first().and_then(|&h| integer_len(h)) else { return false };
    key.len() >= len
        && key.iter().all(|&c| digit(c).is_some())
        && key != SMALLEST_INTEGER
        // A trailing `0` is fine in the integer part (`a0`), not in the fraction.
        && (key.len() == len || key.last() != Some(&ZERO))
}

/// Split a valid key into (integer part, fraction).
fn split(key: &[u8]) -> (&[u8], &[u8]) {
    key.split_at(integer_len(key[0]).expect("validated key"))
}

/// A fraction strictly between `a` and `b` (`None` = 1), neither of which
/// ends in `0`; the result does not either.
fn midpoint(a: &[u8], b: Option<&[u8]>) -> Vec<u8> {
    if let Some(b) = b {
        // Drop the common prefix, reading missing digits of `a` as 0.
        let n = b.iter().enumerate().take_while(|&(i, &d)| a.get(i).copied().unwrap_or(ZERO) == d).count();
        if n > 0 {
            let mut out = b[..n].to_vec();
            out.extend(midpoint(a.get(n..).unwrap_or(&[]), Some(&b[n..])));
            return out;
        }
    }
    let da = a.first().map_or(0, |&c| index(c));
    let db = b.map_or(BASE, |b| index(b[0]));
    if db - da > 1 {
        vec![DIGITS[(da + db).div_ceil(2)]]
    } else if let Some(b) = b.filter(|b| b.len() > 1) {
        // Consecutive first digits and `b` goes on: its first digit alone fits.
        vec![b[0]]
    } else {
        let mut out = vec![DIGITS[da]];
        out.extend(midpoint(a.get(1..).unwrap_or(&[]), None));
        out
    }
}

fn increment_integer_in_place(int: &mut Vec<u8>) -> bool {
    let head = int[0];
    if head == b'z' && int[1..].iter().all(|&d| d == LAST) {
        return false;
    }
    for d in int[1..].iter_mut().rev() {
        if *d == LAST {
            *d = ZERO;
        } else {
            *d = DIGITS[index(*d) + 1];
            return true;
        }
    }
    // Every digit carried: move to the next head (one digit longer for
    // positive integers, one shorter for negative ones).
    match head {
        b'z' => false,
        b'Z' => {
            int.clear();
            int.extend_from_slice(b"a0");
            true
        }
        _ => {
            let next_head = head + 1;
            int[0] = next_head;
            if next_head > b'a' {
                int.push(ZERO);
            } else {
                int.pop();
            }
            true
        }
    }
}

fn decrement_integer_in_place(int: &mut Vec<u8>) -> bool {
    let head = int[0];
    if head == b'A' && int[1..].iter().all(|&d| d == ZERO) {
        return false;
    }
    for d in int[1..].iter_mut().rev() {
        if *d == ZERO {
            *d = LAST;
        } else {
            *d = DIGITS[index(*d) - 1];
            return true;
        }
    }
    match head {
        b'A' => false,
        b'a' => {
            int.clear();
            int.push(b'Z');
            int.push(LAST);
            true
        }
        _ => {
            let prev_head = head - 1;
            int[0] = prev_head;
            if prev_head < b'Z' {
                int.push(LAST);
            } else {
                int.pop();
            }
            true
        }
    }
}

fn increment_integer(x: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(x.len() + 1 + SUFFIX_LEN);
    out.extend_from_slice(x);
    increment_integer_in_place(&mut out).then_some(out)
}

fn decrement_integer(x: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(x.len() + 1 + SUFFIX_LEN);
    out.extend_from_slice(x);
    decrement_integer_in_place(&mut out).then_some(out)
}

/// The deterministic part of a key between `a` and `b`: strictly between
/// them and never a prefix of `b`.
fn base_between(a: Option<&[u8]>, b: Option<&[u8]>) -> Vec<u8> {
    let mut key = match (a, b) {
        (None, None) => b"a0".to_vec(),
        (None, Some(b)) => {
            let (ib, fb) = split(b);
            if ib == SMALLEST_INTEGER {
                [ib, &midpoint(&[], Some(fb))].concat()
            } else {
                decrement_integer(ib).expect("not the smallest integer")
            }
        }
        (Some(a), None) => {
            let (ia, fa) = split(a);
            increment_integer(ia).unwrap_or_else(|| [ia, &midpoint(fa, None)].concat())
        }
        (Some(a), Some(b)) => {
            let (ia, fa) = split(a);
            let (ib, fb) = split(b);
            if ia == ib {
                [ia, &midpoint(fa, Some(fb))].concat()
            } else {
                match increment_integer(ia) {
                    Some(i) if i.as_slice() < ib => i,
                    _ => [ia, &midpoint(fa, None)].concat(),
                }
            }
        }
    };
    // Keep going while the key is a prefix of `b`, so anything appended
    // still sorts before `b`.
    if let Some(b) = b {
        while let Some(rest) = b.strip_prefix(key.as_slice()) {
            let more = midpoint(&[], Some(rest));
            key.extend(more);
        }
    }
    key
}

/// `key` plus `SUFFIX_LEN` digits taken from `entropy` (last one non-zero).
fn with_suffix(mut key: Vec<u8>, mut entropy: u64) -> String {
    key.reserve(SUFFIX_LEN);
    for i in 0..SUFFIX_LEN {
        let d = if i + 1 == SUFFIX_LEN { 1 + (entropy % (BASE as u64 - 1)) as usize } else { (entropy % BASE as u64) as usize };
        entropy /= BASE as u64;
        key.push(DIGITS[d]);
    }
    String::from_utf8(key).expect("ASCII")
}

/// Allocates a new key from `base` plus `SUFFIX_LEN` digits from `entropy` in one allocation.
fn with_suffix_slice(base: &[u8], mut entropy: u64) -> String {
    let mut key = Vec::with_capacity(base.len() + SUFFIX_LEN);
    key.extend_from_slice(base);
    for i in 0..SUFFIX_LEN {
        let d = if i + 1 == SUFFIX_LEN { 1 + (entropy % (BASE as u64 - 1)) as usize } else { (entropy % BASE as u64) as usize };
        entropy /= BASE as u64;
        key.push(DIGITS[d]);
    }
    String::from_utf8(key).expect("ASCII")
}

/// 62 random bits from a v4 UUID (builds wherever `uuid`'s random source does,
/// including `wasm32-unknown-unknown` via `js`).
fn entropy() -> u64 {
    (uuid::Uuid::new_v4().as_u128() as u64) & ((1 << 62) - 1)
}

/// Fast SplitMix64 PRNG seeded once per `n_between` batch from OS entropy.
struct BatchRng(u64);

impl BatchRng {
    fn seeded() -> Self {
        Self(entropy())
    }

    #[inline]
    fn next_entropy(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) & ((1 << 62) - 1)
    }
}

#[inline]
fn between_unchecked(a: Option<&str>, b: Option<&str>, entropy: u64) -> String {
    with_suffix(base_between(a.map(str::as_bytes), b.map(str::as_bytes)), entropy)
}

fn check(a: Option<&str>, b: Option<&str>) {
    for key in [a, b].into_iter().flatten() {
        assert!(is_valid(key), "invalid rank key {key:?}");
    }
    if let (Some(a), Some(b)) = (a, b) {
        assert!(a < b, "rank keys out of order: {a:?} >= {b:?}");
    }
}

/// Generates a new key strictly between `a` and `b`, with 4 base-62 digits of
/// random jitter appended to avoid concurrent insertion collisions.
///
/// Pass `None` for `a` to insert at the start of the list, `None` for `b` to
/// insert at the end, or `(None, None)` for the first item in an empty list.
///
/// # Panics
///
/// Panics if either bound is not valid ([`is_valid`]) or if `a >= b`.
///
/// # Examples
///
/// ```
/// let first = midrank::between(None, None);
/// let after = midrank::between(Some(&first), None);
/// let before = midrank::between(None, Some(&first));
/// let mid = midrank::between(Some(&first), Some(&after));
///
/// assert!(before < first && first < mid && mid < after);
/// ```
pub fn between(a: Option<&str>, b: Option<&str>) -> String {
    between_with(a, b, entropy())
}

/// Generates a new key strictly between `a` and `b` using caller-supplied
/// `entropy` to derive the 4-digit suffix deterministically.
///
/// This is the deterministic counterpart to [`between`]. Supplying the same
/// `(a, b, entropy)` always produces the exact same valid key, making it useful
/// for reproducible property tests, deterministic simulations, or callers that
/// manage their own random number generator.
///
/// # Panics
///
/// Panics if either bound is not valid ([`is_valid`]) or if `a >= b`.
///
/// # Examples
///
/// ```
/// let k1 = midrank::between_with(None, None, 42);
/// let k2 = midrank::between_with(None, None, 42);
/// assert_eq!(k1, k2);
/// assert!(midrank::is_valid(&k1));
///
/// let replica_a = midrank::between_with(Some("a0"), Some("a1"), 1);
/// let replica_b = midrank::between_with(Some("a0"), Some("a1"), 2);
/// assert_ne!(replica_a, replica_b);
/// assert!("a0" < replica_a.as_str() && replica_a.as_str() < "a1");
/// assert!("a0" < replica_b.as_str() && replica_b.as_str() < "a1");
/// ```
pub fn between_with(a: Option<&str>, b: Option<&str>, entropy: u64) -> String {
    check(a, b);
    with_suffix(base_between(a.map(str::as_bytes), b.map(str::as_bytes)), entropy)
}

/// Generates `n` new keys in strictly ascending order between `a` and `b`,
/// kept short and evenly spread for bulk pastes, imports, and initial loads.
///
/// Open-ended runs (`a == None` or `b == None`) step the integer prefix
/// sequentially, while bounded runs (`(Some(a), Some(b))`) bisect recursively
/// so keys stay balanced rather than growing linearly.
///
/// # Panics
///
/// Panics if either bound is not valid ([`is_valid`]) or if `a >= b`.
///
/// # Examples
///
/// ```
/// let initial = midrank::n_between(None, None, 3);
/// assert_eq!(initial.len(), 3);
/// assert!(initial[0] < initial[1] && initial[1] < initial[2]);
///
/// let inserted = midrank::n_between(Some(&initial[0]), Some(&initial[1]), 2);
/// assert!(initial[0] < inserted[0] && inserted[0] < inserted[1] && inserted[1] < initial[1]);
/// ```
pub fn n_between(a: Option<&str>, b: Option<&str>, n: usize) -> Vec<String> {
    check(a, b);
    let mut out = Vec::with_capacity(n);
    if n == 0 {
        return out;
    }
    let mut rng = BatchRng::seeded();
    fill(a, b, n, &mut rng, &mut out);
    out
}

fn fill(a: Option<&str>, b: Option<&str>, n: usize, rng: &mut BatchRng, out: &mut Vec<String>) {
    match n {
        0 => {}
        1 => out.push(between_unchecked(a, b, rng.next_entropy())),
        _ if b.is_none() => {
            let mut int = Vec::with_capacity(27);
            let mut remaining = n;
            match a {
                None => {
                    int.extend_from_slice(b"a0");
                    out.push(with_suffix_slice(&int, rng.next_entropy()));
                    remaining -= 1;
                }
                Some(a_str) => {
                    int.extend_from_slice(split(a_str.as_bytes()).0);
                }
            }
            for i in 0..remaining {
                if increment_integer_in_place(&mut int) {
                    out.push(with_suffix_slice(&int, rng.next_entropy()));
                } else {
                    for _ in i..remaining {
                        let key = between_unchecked(out.last().map(String::as_str).or(a), None, rng.next_entropy());
                        out.push(key);
                    }
                    break;
                }
            }
        }
        _ if a.is_none() => {
            let start = out.len();
            let b_str = b.expect("b is Some");
            let ib = split(b_str.as_bytes()).0;
            let mut int = Vec::with_capacity(27);
            int.extend_from_slice(ib);
            for i in 0..n {
                if decrement_integer_in_place(&mut int) {
                    out.push(with_suffix_slice(&int, rng.next_entropy()));
                } else {
                    for _ in i..n {
                        let key = between_unchecked(None, out.last().map(String::as_str).or(b), rng.next_entropy());
                        out.push(key);
                    }
                    break;
                }
            }
            out[start..].reverse();
        }
        _ => {
            let mid = n / 2;
            let c = between_unchecked(a, b, rng.next_entropy());
            fill(a, Some(&c), mid, rng, out);
            let pos = out.len();
            out.push(String::new());
            fill(Some(&c), b, n - mid - 1, rng, out);
            out[pos] = c;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// xorshift64*: a seeded generator, so failures replay.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    fn assert_sorted(keys: &[String]) {
        for w in keys.windows(2) {
            assert!(w[0] < w[1], "{:?} !< {:?}", w[0], w[1]);
            assert!(w[0].as_bytes() < w[1].as_bytes());
        }
    }

    #[test]
    fn validity() {
        for key in ["a0", "a0V", "Zz", "b00", "a1x", "A000000000000000000000000001"] {
            assert!(is_valid(key), "{key}");
        }
        for key in ["", "a", "a00", "a1x0", "-a0", "a0!", "A00000000000000000000000000", "0a"] {
            assert!(!is_valid(key), "{key}");
        }
    }

    #[test]
    fn integer_steps() {
        assert_eq!(increment_integer(b"a0").unwrap(), b"a1");
        assert_eq!(increment_integer(b"az").unwrap(), b"b00");
        assert_eq!(increment_integer(b"Zz").unwrap(), b"a0");
        assert_eq!(increment_integer(b"Yzz").unwrap(), b"Z0");
        assert_eq!(decrement_integer(b"a0").unwrap(), b"Zz");
        assert_eq!(decrement_integer(b"b00").unwrap(), b"az");
        assert_eq!(decrement_integer(b"Z0").unwrap(), b"Yzz");
        assert_eq!(decrement_integer(SMALLEST_INTEGER), None);
        assert_eq!(increment_integer(b"zzzzzzzzzzzzzzzzzzzzzzzzzzz"), None);
    }

    #[test]
    fn simple_cases() {
        let first = between(None, None);
        assert!(first.starts_with("a0") && first.len() == 2 + SUFFIX_LEN);
        let after = between(Some(&first), None);
        assert!(after.starts_with("a1"));
        let before = between(None, Some(&first));
        assert!(before.starts_with("Zz"));
        let mid = between(Some(&first), Some(&after));
        assert_sorted(&[before, first, mid, after]);
    }

    #[test]
    fn between_with_is_deterministic_and_handles_extreme_bounds() {
        let zero = between_with(None, None, 0);
        assert_eq!(zero, "a00001");
        assert_eq!(between_with(None, None, 0), zero);
        assert!(is_valid(&zero));

        let max_entropy = between_with(None, None, u64::MAX);
        assert!(is_valid(&max_entropy));
        assert_eq!(between_with(None, None, u64::MAX), max_entropy);

        let near_min = "A000000000000000000000000001";
        let before_near_min = between_with(None, Some(near_min), 99);
        assert!(is_valid(&before_near_min));
        assert!(before_near_min.as_str() < near_min);

        let max_int = "zzzzzzzzzzzzzzzzzzzzzzzzzzz";
        let after_max_int = between_with(Some(max_int), None, 99);
        assert!(is_valid(&after_max_int));
        assert!(max_int < after_max_int.as_str());
    }

    /// The deterministic part is never a prefix of `b`, even when `b` is the
    /// deterministic part of an earlier key plus a suffix.
    #[test]
    fn suffix_never_passes_the_upper_bound() {
        for (a, b) in [(None, "a0V"), (Some("a0"), "a01"), (Some("a0x"), "a1y"), (Some("a0"), "a0101"), (Some("a0V"), "a0W1")] {
            for entropy in [0, u64::MAX >> 2, 12345] {
                let k = between_with(a, Some(b), entropy);
                assert!(is_valid(&k), "{k}");
                assert!(a.is_none_or(|a| a < k.as_str()) && k.as_str() < b, "{a:?} {k} {b}");
            }
        }
    }

    /// Property: random inserts anywhere keep every key valid, unique and in
    /// order (bytes and `str` agree).
    #[test]
    fn random_inserts_stay_ordered() {
        for seed in 1..=20u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut keys: Vec<String> = Vec::new();
            for _ in 0..500 {
                let i = rng.below(keys.len() + 1);
                let a = i.checked_sub(1).map(|j| keys[j].as_str());
                let b = keys.get(i).map(String::as_str);
                let key = between_with(a, b, rng.next());
                assert!(is_valid(&key), "{key}");
                keys.insert(i, key);
            }
            assert_sorted(&keys);
            let mut sorted = keys.clone();
            sorted.sort_by(|x, y| x.as_bytes().cmp(y.as_bytes()));
            sorted.dedup();
            assert_eq!(sorted, keys);
        }
    }

    #[test]
    fn appending_and_prepending_stay_short() {
        let mut last = between(None, None);
        let mut longest = 0;
        for _ in 0..10_000 {
            let key = between(Some(&last), None);
            assert!(key > last);
            longest = longest.max(key.len());
            last = key;
        }
        // `a0`..`az`, `b00`..`bzz`, then `c000`…: four integer characters.
        assert!(longest <= 4 + SUFFIX_LEN, "append grew to {longest}");

        let mut first = between(None, None);
        let mut longest = 0;
        for _ in 0..1_000 {
            let key = between(None, Some(&first));
            assert!(key < first);
            longest = longest.max(key.len());
            first = key;
        }
        // `Zz`..`Z0`, then `Yzz`…: three integer characters.
        assert!(longest <= 3 + SUFFIX_LEN, "prepend grew to {longest}");
    }

    /// The worst case: typing a list in the middle, one key after another
    /// before a fixed neighbour (or each before the last, after a fixed one).
    /// Every insert halves the gap, about one character per 4–5 inserts once
    /// the random suffixes are counted (measured: ~250 and ~210 characters
    /// after 1,000). Pastes and imports use `n_between` instead.
    #[test]
    fn inserting_next_to_the_previous_key_grows_linearly_but_slowly() {
        let a = between(None, None);
        let b = between(Some(&a), None);
        let mut last = a.clone();
        for _ in 0..1_000 {
            let key = between(Some(&last), Some(&b));
            assert!(last < key && key < b);
            last = key;
        }
        assert!(last.len() <= 320, "insert-after grew to {}", last.len());
        let mut first = b.clone();
        for _ in 0..1_000 {
            let key = between(Some(&a), Some(&first));
            assert!(a < key && key < first);
            first = key;
        }
        assert!(first.len() <= 280, "insert-before grew to {}", first.len());
    }

    #[test]
    fn n_between_is_short_and_ordered() {
        let keys = n_between(None, None, 10_000);
        assert_eq!(keys.len(), 10_000);
        assert_sorted(&keys);
        assert!(keys.iter().all(|k| k.len() <= 4 + SUFFIX_LEN));

        let a = between(None, None);
        let b = between(Some(&a), None);
        let keys = n_between(Some(&a), Some(&b), 1_000);
        assert_sorted(&keys);
        assert!(a < keys[0] && keys[999] < b);
        let longest = keys.iter().map(String::len).max().unwrap();
        assert!(longest <= 16, "bisected keys grew to {longest}");

        let keys = n_between(None, Some(&a), 1_000);
        assert_sorted(&keys);
        assert!(keys[999] < a);
        assert!(n_between(Some(&a), Some(&b), 0).is_empty());
    }

    /// Two replicas insert at the same place while offline: same neighbours,
    /// different keys, both still between the neighbours.
    #[test]
    fn concurrent_inserts_differ() {
        let a = between(None, None);
        let b = between(Some(&a), None);
        for (lo, hi) in [(None, None), (Some(a.as_str()), None), (None, Some(a.as_str())), (Some(a.as_str()), Some(b.as_str()))] {
            let mine = between_with(lo, hi, 1);
            let theirs = between_with(lo, hi, 2);
            assert_ne!(mine, theirs);
            for k in [&mine, &theirs] {
                assert!(lo.is_none_or(|lo| lo < k.as_str()) && hi.is_none_or(|hi| k.as_str() < hi));
            }
            // With real randomness too (collision odds 1 in 62^3 * 61 per pair).
            let keys: std::collections::HashSet<String> = (0..100).map(|_| between(lo, hi)).collect();
            assert!(keys.len() >= 99);
        }
    }

    #[test]
    #[should_panic(expected = "out of order")]
    fn rejects_reversed_bounds() {
        let a = between(None, None);
        let b = between(Some(&a), None);
        between(Some(&b), Some(&a));
    }

    #[test]
    #[should_panic(expected = "out of order")]
    fn rejects_equal_bounds() {
        between_with(Some("a0"), Some("a0"), 1);
    }

    #[test]
    #[should_panic(expected = "invalid rank key")]
    fn rejects_invalid_lower_bound() {
        between_with(Some("a00"), None, 1);
    }

    #[test]
    #[should_panic(expected = "invalid rank key")]
    fn rejects_invalid_upper_bound() {
        n_between(None, Some("0a"), 0);
    }
}
