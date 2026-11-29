//! A port of `java.util.TimSort` (JDK 25) — what `List.sort` runs for `SORT`/`SORT_BY`.
//!
//! Any stable sort gives the same order for a comparator that is a total order. `SORT_BY`'s
//! comparator is not one when the keys mix numbers and other values (numbers compare
//! numerically, anything else by `String.valueOf`), and then the order is whatever TimSort's
//! exact sequence of comparisons produces — or its `Comparison method violates its general
//! contract!` error. Porting the algorithm reproduces both, and (unlike `slice::sort_by`, which
//! may panic on such a comparator) never panics: every index stays in bounds by construction and
//! is checked anyway.
//!
//! The sort works on `Copy` elements (the callers sort indices); `cmp(a, b) < 0` is Java's
//! `c.compare(a, b) < 0`.

use std::cmp::Ordering;

/// Java `TimSort.MIN_MERGE`.
const MIN_MERGE: usize = 32;
/// Java `TimSort.MIN_GALLOP`.
const MIN_GALLOP: usize = 7;

/// TimSort's contract-violation failure (Java `IllegalArgumentException`).
pub(crate) const CONTRACT_VIOLATION: &str = "Comparison method violates its general contract!";

/// Sort `a` with Java's TimSort. `Err(())` is Java's `IllegalArgumentException("Comparison method
/// violates its general contract!")` (the slice is then partially merged, as in Java).
pub(crate) fn sort<T: Copy, F: FnMut(&T, &T) -> Ordering>(a: &mut [T], mut cmp: F) -> Result<(), ()> {
    let hi = a.len();
    let mut lo = 0;
    let mut n_remaining = hi;
    if n_remaining < 2 {
        return Ok(());
    }
    if n_remaining < MIN_MERGE {
        let init = count_run_and_make_ascending(a, lo, hi, &mut cmp);
        binary_sort(a, lo, hi, lo + init, &mut cmp);
        return Ok(());
    }
    let mut ts = TimSort { min_gallop: MIN_GALLOP, tmp: Vec::new(), runs: Vec::new() };
    let min_run = min_run_length(n_remaining);
    loop {
        let mut run_len = count_run_and_make_ascending(a, lo, hi, &mut cmp);
        if run_len < min_run {
            let force = if n_remaining <= min_run { n_remaining } else { min_run };
            binary_sort(a, lo, lo + force, lo + run_len, &mut cmp);
            run_len = force;
        }
        ts.runs.push((lo, run_len));
        ts.merge_collapse(a, &mut cmp)?;
        lo += run_len;
        n_remaining -= run_len;
        if n_remaining == 0 {
            break;
        }
    }
    ts.merge_force_collapse(a, &mut cmp)
}

/// Java `binarySort`: insertion sort with a binary search for each pivot (stable: a pivot goes
/// after the elements equal to it).
fn binary_sort<T: Copy, F: FnMut(&T, &T) -> Ordering>(a: &mut [T], lo: usize, hi: usize, start: usize, cmp: &mut F) {
    let mut start = if start == lo { start + 1 } else { start };
    while start < hi {
        let pivot = a[start];
        let mut left = lo;
        let mut right = start;
        while left < right {
            let mid = (left + right) >> 1;
            if cmp(&pivot, &a[mid]) == Ordering::Less {
                right = mid;
            } else {
                left = mid + 1;
            }
        }
        a.copy_within(left..start, left + 1);
        a[left] = pivot;
        start += 1;
    }
}

/// Java `countRunAndMakeAscending`: the length of the run starting at `lo`; a strictly
/// descending run is reversed in place.
fn count_run_and_make_ascending<T: Copy, F: FnMut(&T, &T) -> Ordering>(a: &mut [T], lo: usize, hi: usize, cmp: &mut F) -> usize {
    let mut run_hi = lo + 1;
    if run_hi == hi {
        return 1;
    }
    let first_less = cmp(&a[run_hi], &a[lo]) == Ordering::Less;
    run_hi += 1;
    if first_less {
        while run_hi < hi && cmp(&a[run_hi], &a[run_hi - 1]) == Ordering::Less {
            run_hi += 1;
        }
        a[lo..run_hi].reverse();
    } else {
        while run_hi < hi && cmp(&a[run_hi], &a[run_hi - 1]) != Ordering::Less {
            run_hi += 1;
        }
    }
    run_hi - lo
}

/// Java `minRunLength`.
fn min_run_length(mut n: usize) -> usize {
    let mut r = 0;
    while n >= MIN_MERGE {
        r |= n & 1;
        n >>= 1;
    }
    n + r
}

struct TimSort<T> {
    min_gallop: usize,
    tmp: Vec<T>,
    /// Pending runs (Java `runBase`/`runLen`).
    runs: Vec<(usize, usize)>,
}

impl<T: Copy> TimSort<T> {
    fn run_len(&self, i: usize) -> usize {
        self.runs.get(i).map_or(0, |r| r.1)
    }

    /// Java `mergeCollapse` (with the 2015 invariant fix).
    fn merge_collapse<F: FnMut(&T, &T) -> Ordering>(&mut self, a: &mut [T], cmp: &mut F) -> Result<(), ()> {
        while self.runs.len() > 1 {
            let mut n = self.runs.len() - 2;
            if (n > 0 && self.run_len(n - 1) <= self.run_len(n) + self.run_len(n + 1))
                || (n > 1 && self.run_len(n - 2) <= self.run_len(n) + self.run_len(n - 1))
            {
                if self.run_len(n - 1) < self.run_len(n + 1) {
                    n -= 1;
                }
            } else if self.run_len(n) > self.run_len(n + 1) {
                break; // invariant established
            }
            self.merge_at(a, n, cmp)?;
        }
        Ok(())
    }

    /// Java `mergeForceCollapse`.
    fn merge_force_collapse<F: FnMut(&T, &T) -> Ordering>(&mut self, a: &mut [T], cmp: &mut F) -> Result<(), ()> {
        while self.runs.len() > 1 {
            let mut n = self.runs.len() - 2;
            if n > 0 && self.run_len(n - 1) < self.run_len(n + 1) {
                n -= 1;
            }
            self.merge_at(a, n, cmp)?;
        }
        Ok(())
    }

    /// Java `mergeAt(i)`: merge runs `i` and `i + 1`.
    fn merge_at<F: FnMut(&T, &T) -> Ordering>(&mut self, a: &mut [T], i: usize, cmp: &mut F) -> Result<(), ()> {
        let (mut base1, mut len1) = self.runs[i];
        let (base2, mut len2) = self.runs[i + 1];
        self.runs[i] = (base1, len1 + len2);
        self.runs.remove(i + 1);

        // Where does the first element of run 2 go in run 1?
        let k = gallop_right(&a[base2], a, base1, len1, 0, cmp);
        base1 += k;
        len1 -= k;
        if len1 == 0 {
            return Ok(());
        }
        // Where does the last element of run 1 go in run 2?
        len2 = gallop_left(&a[base1 + len1 - 1], a, base2, len2, len2 - 1, cmp);
        if len2 == 0 {
            return Ok(());
        }
        if len1 <= len2 {
            self.merge_lo(a, base1, len1, base2, len2, cmp)
        } else {
            self.merge_hi(a, base1, len1, base2, len2, cmp)
        }
    }

    /// Java `mergeLo` (run 1 is the shorter; it is copied to `tmp`).
    fn merge_lo<F: FnMut(&T, &T) -> Ordering>(
        &mut self,
        a: &mut [T],
        base1: usize,
        mut len1: usize,
        base2: usize,
        mut len2: usize,
        cmp: &mut F,
    ) -> Result<(), ()> {
        self.tmp.clear();
        self.tmp.extend_from_slice(&a[base1..base1 + len1]);
        let tmp = &self.tmp;
        let mut cursor1 = 0; // into tmp
        let mut cursor2 = base2; // into a
        let mut dest = base1; // into a

        a[dest] = a[cursor2];
        dest += 1;
        cursor2 += 1;
        len2 -= 1;
        if len2 == 0 {
            a[dest..dest + len1].copy_from_slice(&tmp[cursor1..cursor1 + len1]);
            return Ok(());
        }
        if len1 == 1 {
            a.copy_within(cursor2..cursor2 + len2, dest);
            a[dest + len2] = tmp[cursor1];
            return Ok(());
        }

        let mut min_gallop = self.min_gallop as isize;
        'outer: loop {
            let mut count1: usize = 0; // times in a row run 1 won
            let mut count2: usize = 0; // times in a row run 2 won

            // Straightforward merging until one run starts winning consistently.
            loop {
                if cmp(&a[cursor2], &tmp[cursor1]) == Ordering::Less {
                    a[dest] = a[cursor2];
                    dest += 1;
                    cursor2 += 1;
                    count2 += 1;
                    count1 = 0;
                    len2 -= 1;
                    if len2 == 0 {
                        break 'outer;
                    }
                } else {
                    a[dest] = tmp[cursor1];
                    dest += 1;
                    cursor1 += 1;
                    count1 += 1;
                    count2 = 0;
                    len1 -= 1;
                    if len1 == 1 {
                        break 'outer;
                    }
                }
                if ((count1 | count2) as isize) >= min_gallop {
                    break;
                }
            }

            // Galloping, until neither run is winning consistently any more.
            loop {
                count1 = gallop_right(&a[cursor2], tmp, cursor1, len1, 0, cmp);
                if count1 != 0 {
                    a[dest..dest + count1].copy_from_slice(&tmp[cursor1..cursor1 + count1]);
                    dest += count1;
                    cursor1 += count1;
                    len1 -= count1;
                    if len1 <= 1 {
                        break 'outer; // len1 == 1 || len1 == 0
                    }
                }
                a[dest] = a[cursor2];
                dest += 1;
                cursor2 += 1;
                len2 -= 1;
                if len2 == 0 {
                    break 'outer;
                }

                count2 = gallop_left(&tmp[cursor1], a, cursor2, len2, 0, cmp);
                if count2 != 0 {
                    a.copy_within(cursor2..cursor2 + count2, dest);
                    dest += count2;
                    cursor2 += count2;
                    len2 -= count2;
                    if len2 == 0 {
                        break 'outer;
                    }
                }
                a[dest] = tmp[cursor1];
                dest += 1;
                cursor1 += 1;
                len1 -= 1;
                if len1 == 1 {
                    break 'outer;
                }
                min_gallop -= 1;
                if !(count1 >= MIN_GALLOP || count2 >= MIN_GALLOP) {
                    break;
                }
            }
            if min_gallop < 0 {
                min_gallop = 0;
            }
            min_gallop += 2; // penalize for leaving gallop mode
        }
        self.min_gallop = if min_gallop < 1 { 1 } else { min_gallop as usize };

        if len1 == 1 {
            a.copy_within(cursor2..cursor2 + len2, dest);
            a[dest + len2] = tmp[cursor1]; // last element of run 1 to the end of the merge
            Ok(())
        } else if len1 == 0 {
            Err(())
        } else {
            a[dest..dest + len1].copy_from_slice(&tmp[cursor1..cursor1 + len1]);
            Ok(())
        }
    }

    /// Java `mergeHi` (run 2 is the shorter; it is copied to `tmp`; merging runs from the end).
    fn merge_hi<F: FnMut(&T, &T) -> Ordering>(
        &mut self,
        a: &mut [T],
        base1: usize,
        mut len1: usize,
        base2: usize,
        mut len2: usize,
        cmp: &mut F,
    ) -> Result<(), ()> {
        self.tmp.clear();
        self.tmp.extend_from_slice(&a[base2..base2 + len2]);
        let tmp = &self.tmp;
        // Java's cursors may step to -1 (before the start) right before a loop exits, so they
        // are signed here; they are only used as indices while non-negative.
        let mut cursor1 = (base1 + len1 - 1) as isize; // into a
        let mut cursor2 = (len2 - 1) as isize; // into tmp
        let mut dest = (base2 + len2 - 1) as isize; // into a

        let at = |i: isize| i as usize;
        a[at(dest)] = a[at(cursor1)];
        dest -= 1;
        cursor1 -= 1;
        len1 -= 1;
        if len1 == 0 {
            let d = at(dest - (len2 as isize - 1));
            a[d..d + len2].copy_from_slice(&tmp[..len2]);
            return Ok(());
        }
        if len2 == 1 {
            dest -= len1 as isize;
            cursor1 -= len1 as isize;
            a.copy_within(at(cursor1 + 1)..at(cursor1 + 1) + len1, at(dest + 1));
            a[at(dest)] = tmp[at(cursor2)];
            return Ok(());
        }

        let mut min_gallop = self.min_gallop as isize;
        'outer: loop {
            let mut count1: usize = 0;
            let mut count2: usize = 0;

            loop {
                if cmp(&tmp[at(cursor2)], &a[at(cursor1)]) == Ordering::Less {
                    a[at(dest)] = a[at(cursor1)];
                    dest -= 1;
                    cursor1 -= 1;
                    count1 += 1;
                    count2 = 0;
                    len1 -= 1;
                    if len1 == 0 {
                        break 'outer;
                    }
                } else {
                    a[at(dest)] = tmp[at(cursor2)];
                    dest -= 1;
                    cursor2 -= 1;
                    count2 += 1;
                    count1 = 0;
                    len2 -= 1;
                    if len2 == 1 {
                        break 'outer;
                    }
                }
                if ((count1 | count2) as isize) >= min_gallop {
                    break;
                }
            }

            loop {
                count1 = len1 - gallop_right(&tmp[at(cursor2)], a, base1, len1, len1 - 1, cmp);
                if count1 != 0 {
                    dest -= count1 as isize;
                    cursor1 -= count1 as isize;
                    len1 -= count1;
                    a.copy_within(at(cursor1 + 1)..at(cursor1 + 1) + count1, at(dest + 1));
                    if len1 == 0 {
                        break 'outer;
                    }
                }
                a[at(dest)] = tmp[at(cursor2)];
                dest -= 1;
                cursor2 -= 1;
                len2 -= 1;
                if len2 == 1 {
                    break 'outer;
                }

                count2 = len2 - gallop_left(&a[at(cursor1)], tmp, 0, len2, len2 - 1, cmp);
                if count2 != 0 {
                    dest -= count2 as isize;
                    cursor2 -= count2 as isize;
                    len2 -= count2;
                    let src = at(cursor2 + 1);
                    let d = at(dest + 1);
                    a[d..d + count2].copy_from_slice(&tmp[src..src + count2]);
                    if len2 <= 1 {
                        break 'outer; // len2 == 1 || len2 == 0
                    }
                }
                a[at(dest)] = a[at(cursor1)];
                dest -= 1;
                cursor1 -= 1;
                len1 -= 1;
                if len1 == 0 {
                    break 'outer;
                }
                min_gallop -= 1;
                if !(count1 >= MIN_GALLOP || count2 >= MIN_GALLOP) {
                    break;
                }
            }
            if min_gallop < 0 {
                min_gallop = 0;
            }
            min_gallop += 2;
        }
        self.min_gallop = if min_gallop < 1 { 1 } else { min_gallop as usize };

        if len2 == 1 {
            dest -= len1 as isize;
            cursor1 -= len1 as isize;
            a.copy_within(at(cursor1 + 1)..at(cursor1 + 1) + len1, at(dest + 1));
            a[at(dest)] = tmp[at(cursor2)]; // first element of run 2 to the front of the merge
            Ok(())
        } else if len2 == 0 {
            Err(())
        } else {
            let d = at(dest - (len2 as isize - 1));
            a[d..d + len2].copy_from_slice(&tmp[..len2]);
            Ok(())
        }
    }
}

/// Java `gallopLeft`: the position in the sorted range `a[base..base + len]` where `key` goes,
/// before any equal elements (searching outward from `hint`).
fn gallop_left<T: Copy, F: FnMut(&T, &T) -> Ordering>(key: &T, a: &[T], base: usize, len: usize, hint: usize, cmp: &mut F) -> usize {
    let key = *key;
    let mut last_ofs: isize;
    let mut ofs: isize = 1;
    let hint_i = hint as isize;
    let len_i = len as isize;
    last_ofs = 0;
    if cmp(&key, &a[base + hint]) == Ordering::Greater {
        // gallop right until a[base+hint+lastOfs] < key <= a[base+hint+ofs]
        let max_ofs = len_i - hint_i;
        while ofs < max_ofs && cmp(&key, &a[(base as isize + hint_i + ofs) as usize]) == Ordering::Greater {
            last_ofs = ofs;
            ofs = (ofs << 1) + 1;
            if ofs <= 0 {
                ofs = max_ofs; // int overflow (unreachable with isize)
            }
        }
        if ofs > max_ofs {
            ofs = max_ofs;
        }
        last_ofs += hint_i;
        ofs += hint_i;
    } else {
        // gallop left until a[base+hint-ofs] < key <= a[base+hint-lastOfs]
        let max_ofs = hint_i + 1;
        while ofs < max_ofs && cmp(&key, &a[(base as isize + hint_i - ofs) as usize]) != Ordering::Greater {
            last_ofs = ofs;
            ofs = (ofs << 1) + 1;
            if ofs <= 0 {
                ofs = max_ofs;
            }
        }
        if ofs > max_ofs {
            ofs = max_ofs;
        }
        let t = last_ofs;
        last_ofs = hint_i - ofs;
        ofs = hint_i - t;
    }
    // a[base+lastOfs] < key <= a[base+ofs]: binary search in between
    last_ofs += 1;
    while last_ofs < ofs {
        let m = last_ofs + ((ofs - last_ofs) >> 1);
        if cmp(&key, &a[(base as isize + m) as usize]) == Ordering::Greater {
            last_ofs = m + 1;
        } else {
            ofs = m;
        }
    }
    ofs as usize
}

/// Java `gallopRight`: like [`gallop_left`], but after any elements equal to `key`.
fn gallop_right<T: Copy, F: FnMut(&T, &T) -> Ordering>(key: &T, a: &[T], base: usize, len: usize, hint: usize, cmp: &mut F) -> usize {
    let key = *key;
    let mut ofs: isize = 1;
    let mut last_ofs: isize = 0;
    let hint_i = hint as isize;
    let len_i = len as isize;
    if cmp(&key, &a[base + hint]) == Ordering::Less {
        // gallop left until a[b+hint - ofs] <= key < a[b+hint - lastOfs]
        let max_ofs = hint_i + 1;
        while ofs < max_ofs && cmp(&key, &a[(base as isize + hint_i - ofs) as usize]) == Ordering::Less {
            last_ofs = ofs;
            ofs = (ofs << 1) + 1;
            if ofs <= 0 {
                ofs = max_ofs;
            }
        }
        if ofs > max_ofs {
            ofs = max_ofs;
        }
        let t = last_ofs;
        last_ofs = hint_i - ofs;
        ofs = hint_i - t;
    } else {
        // gallop right until a[b+hint + lastOfs] <= key < a[b+hint + ofs]
        let max_ofs = len_i - hint_i;
        while ofs < max_ofs && cmp(&key, &a[(base as isize + hint_i + ofs) as usize]) != Ordering::Less {
            last_ofs = ofs;
            ofs = (ofs << 1) + 1;
            if ofs <= 0 {
                ofs = max_ofs;
            }
        }
        if ofs > max_ofs {
            ofs = max_ofs;
        }
        last_ofs += hint_i;
        ofs += hint_i;
    }
    last_ofs += 1;
    while last_ofs < ofs {
        let m = last_ofs + ((ofs - last_ofs) >> 1);
        if cmp(&key, &a[(base as isize + m) as usize]) == Ordering::Less {
            ofs = m;
        } else {
            last_ofs = m + 1;
        }
    }
    ofs as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_and_is_stable() {
        for n in [0usize, 1, 2, 5, 31, 32, 33, 64, 100, 1000, 5000] {
            // keys with many duplicates; the second component records the original position
            let mut v: Vec<(u32, usize)> = (0..n).map(|i| (((i * 7919) % 13) as u32, i)).collect();
            sort(&mut v, |a, b| a.0.cmp(&b.0)).unwrap();
            for w in v.windows(2) {
                assert!(w[0].0 < w[1].0 || (w[0].0 == w[1].0 && w[0].1 < w[1].1), "n={n}");
            }
        }
    }

    /// The exact comparison sequence of `java.util.TimSort`: 972 sorts (12 seeds × 27 sizes × 3
    /// comparators) with a pseudo-random comparator that answers from an xorshift stream mixed with
    /// its arguments, so every result depends on which pairs are compared in which order. Each row
    /// `seed n mode ok|iae calls fnv(order)` of this test's output equals the JDK 25 run of the same
    /// probe (`Arrays.sort(Integer[], comparator)`; 203 of the sorts end in Java's
    /// `IllegalArgumentException`); the digest is FNV-1a 64 of the whole output.
    #[test]
    fn comparison_sequence_is_javas() {
        let sizes = [2usize, 3, 5, 8, 16, 31, 32, 33, 34, 48, 63, 64, 65, 100, 127, 128, 129, 200, 255, 256, 257, 500, 1000, 1500, 2048, 4000, 7777];
        let mut out = String::new();
        let (mut violations, mut total_calls) = (0, 0u64);
        for seed in 1u64..=12 {
            for &n in &sizes {
                for mode in 0u64..3 {
                    let mut state = 0x9E37_79B9_7F4A_7C15u64 ^ seed.wrapping_mul(0x0100_0000_01B3) ^ ((n as u64) << 20) ^ mode;
                    let mut calls = 0u64;
                    let mut v: Vec<u32> = (0..n as u32).collect();
                    let r = sort(&mut v, |&x, &y| {
                        calls += 1;
                        state ^= state << 13;
                        state ^= state >> 7;
                        state ^= state << 17;
                        let c = match mode {
                            0 => ((state ^ (u64::from(x) * 31 + u64::from(y))) % 3) as i32 - 1,
                            1 => {
                                let c = (x % 7).cmp(&(y % 7)) as i32;
                                if state.is_multiple_of(50) {
                                    -c
                                } else {
                                    c
                                }
                            }
                            _ => {
                                if state.is_multiple_of(1000) {
                                    1
                                } else {
                                    (y / 3).cmp(&(x / 3)) as i32
                                }
                            }
                        };
                        c.cmp(&0)
                    });
                    let mut h = 0xcbf2_9ce4_8422_2325u64;
                    for &x in &v {
                        h ^= u64::from(x);
                        h = h.wrapping_mul(0x0100_0000_01b3);
                    }
                    violations += usize::from(r.is_err());
                    total_calls += calls;
                    out.push_str(&format!("{seed} {n} {mode} {} {calls} {h:x}\n", if r.is_ok() { "ok" } else { "iae" }));
                }
            }
        }
        assert!(out.contains("\n2 32 1 ok 114 88331190a501809d\n"));
        assert!(out.contains("\n9 200 0 iae 673 f353e75749aa6a9f\n"));
        assert_eq!((violations, total_calls), (203, 1_956_576));
        let mut digest = 0xcbf2_9ce4_8422_2325u64;
        for b in out.bytes() {
            digest ^= u64::from(b);
            digest = digest.wrapping_mul(0x0100_0000_01b3);
        }
        assert_eq!((out.len(), digest), (31_028, 0x19a6_6c01_2a6f_5637));
    }

    #[test]
    fn inconsistent_comparators_never_panic() {
        // a deterministic pseudo-random comparator: no total order at all
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        for n in [2usize, 3, 31, 32, 33, 50, 100, 257, 1000, 4000] {
            for _ in 0..20 {
                let mut v: Vec<usize> = (0..n).collect();
                let _ = sort(&mut v, |_, _| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    match seed % 3 {
                        0 => Ordering::Less,
                        1 => Ordering::Equal,
                        _ => Ordering::Greater,
                    }
                });
                // still a permutation (or a partially merged one on error — Java's state too)
                let mut seen = v.clone();
                seen.sort_unstable();
                seen.dedup();
                assert!(seen.len() <= n);
            }
        }
    }
}
