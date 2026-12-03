// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `list.sort()` as CPython 3.12 sorts (Objects/listobject.c: Tim Peters' timsort, runs merged in powersort's
//! order): the same comparisons in the same order, so equal items keep their order and items that compare neither
//! less nor greater (a NaN among floats) end where Python puts them. Only `<` is asked, as Python asks it.

const MIN_GALLOP: usize = 7;

#[derive(Clone, Copy)]
struct Run {
    base: usize,
    len: usize,
    power: u32,
}

struct Merge<'a, T, F> {
    v: &'a mut [T],
    lt: F,
    min_gallop: usize,
    pending: Vec<Run>,
}

/// Sorts `v` in place as Python's `list.sort()` does, `lt(a, b)` standing for `a < b`.
pub fn sort<T: Clone, F: FnMut(&T, &T) -> bool>(v: &mut [T], lt: F) {
    let n = v.len();
    if n < 2 {
        return;
    }
    let mut ms = Merge {
        v,
        lt,
        min_gallop: MIN_GALLOP,
        pending: Vec::new(),
    };
    let minrun = compute_minrun(n);
    let mut lo = 0;
    let mut remaining = n;
    while remaining > 0 {
        let (mut run, descending) = ms.count_run(lo, lo + remaining);
        if descending {
            ms.v[lo..lo + run].reverse();
        }
        if run < minrun {
            let force = remaining.min(minrun);
            ms.binarysort(lo, lo + force, lo + run);
            run = force;
        }
        ms.found_new_run(run, n);
        ms.pending.push(Run {
            base: lo,
            len: run,
            power: 0,
        });
        lo += run;
        remaining -= run;
    }
    ms.force_collapse();
}

/// `list.sort(reverse=True)`: the list turned round, sorted and turned round again, as Python does it, so equal
/// items keep their order.
pub fn sort_reverse<T: Clone, F: FnMut(&T, &T) -> bool>(v: &mut [T], lt: F) {
    v.reverse();
    sort(v, lt);
    v.reverse();
}

/// `list.sort(key=key, reverse=reverse)`: each item's key made once, in order, and only the keys compared
/// (`lt(a, b)` for `a < b`), the items moved with them.
pub fn sort_by_key<T: Clone, K: Clone>(
    v: &mut [T],
    key: impl FnMut(&T) -> K,
    mut lt: impl FnMut(&K, &K) -> bool,
    reverse: bool,
) {
    let mut keyed: Vec<(K, usize)> = v.iter().map(key).zip(0..).collect();
    if reverse {
        sort_reverse(&mut keyed, |a, b| lt(&a.0, &b.0));
    } else {
        sort(&mut keyed, |a, b| lt(&a.0, &b.0));
    }
    let ordered: Vec<T> = keyed.iter().map(|(_, i)| v[*i].clone()).collect();
    v.clone_from_slice(&ordered);
}

/// The shortest run worth merging: n itself below 64, else between 32 and 64 so that n / minrun is a power of two
/// or a little below one.
fn compute_minrun(mut n: usize) -> usize {
    let mut r = 0;
    while n >= 64 {
        r |= n & 1;
        n >>= 1;
    }
    n + r
}

/// The depth of the node between the runs [s1, s1 + n1) and [s1 + n1, s1 + n1 + n2) in a list of n.
fn powerloop(s1: usize, n1: usize, n2: usize, n: usize) -> u32 {
    let mut result = 0;
    let mut a = 2 * s1 + n1;
    let mut b = a + n1 + n2;
    loop {
        result += 1;
        if a >= n {
            a -= n;
            b -= n;
        } else if b >= n {
            break;
        }
        a <<= 1;
        b <<= 1;
    }
    result
}

/// Where `key` goes in the sorted `a`, before every item equal to it; `hint` is where the search starts.
fn gallop_left<T, F: FnMut(&T, &T) -> bool>(lt: &mut F, key: &T, a: &[T], hint: usize) -> usize {
    let n = a.len() as isize;
    let hint = hint as isize;
    let mut lastofs: isize = 0;
    let mut ofs: isize = 1;
    if lt(&a[hint as usize], key) {
        let maxofs = n - hint;
        while ofs < maxofs {
            if lt(&a[(hint + ofs) as usize], key) {
                lastofs = ofs;
                ofs = (ofs << 1) + 1;
            } else {
                break;
            }
        }
        ofs = ofs.min(maxofs);
        lastofs += hint;
        ofs += hint;
    } else {
        let maxofs = hint + 1;
        while ofs < maxofs {
            if lt(&a[(hint - ofs) as usize], key) {
                break;
            }
            lastofs = ofs;
            ofs = (ofs << 1) + 1;
        }
        ofs = ofs.min(maxofs);
        let k = lastofs;
        lastofs = hint - ofs;
        ofs = hint - k;
    }
    lastofs += 1;
    while lastofs < ofs {
        let m = lastofs + ((ofs - lastofs) >> 1);
        if lt(&a[m as usize], key) {
            lastofs = m + 1;
        } else {
            ofs = m;
        }
    }
    ofs as usize
}

/// Where `key` goes in the sorted `a`, after every item equal to it; `hint` is where the search starts.
fn gallop_right<T, F: FnMut(&T, &T) -> bool>(lt: &mut F, key: &T, a: &[T], hint: usize) -> usize {
    let n = a.len() as isize;
    let hint = hint as isize;
    let mut lastofs: isize = 0;
    let mut ofs: isize = 1;
    if lt(key, &a[hint as usize]) {
        let maxofs = hint + 1;
        while ofs < maxofs {
            if lt(key, &a[(hint - ofs) as usize]) {
                lastofs = ofs;
                ofs = (ofs << 1) + 1;
            } else {
                break;
            }
        }
        ofs = ofs.min(maxofs);
        let k = lastofs;
        lastofs = hint - ofs;
        ofs = hint - k;
    } else {
        let maxofs = n - hint;
        while ofs < maxofs {
            if lt(key, &a[(hint + ofs) as usize]) {
                break;
            }
            lastofs = ofs;
            ofs = (ofs << 1) + 1;
        }
        ofs = ofs.min(maxofs);
        lastofs += hint;
        ofs += hint;
    }
    lastofs += 1;
    while lastofs < ofs {
        let m = lastofs + ((ofs - lastofs) >> 1);
        if lt(key, &a[m as usize]) {
            ofs = m;
        } else {
            lastofs = m + 1;
        }
    }
    ofs as usize
}

/// How a merge ended: normally, or with one item of the run held aside left to place.
enum End {
    Done,
    LastOfA,
    FirstOfB,
}

impl<T: Clone, F: FnMut(&T, &T) -> bool> Merge<'_, T, F> {
    /// The run at `lo`: ascending (`a[i] <= a[i + 1]`) or strictly descending, and which.
    fn count_run(&mut self, lo: usize, hi: usize) -> (usize, bool) {
        let mut i = lo + 1;
        if i == hi {
            return (1, false);
        }
        let mut n = 2;
        if (self.lt)(&self.v[i], &self.v[i - 1]) {
            i += 1;
            while i < hi && (self.lt)(&self.v[i], &self.v[i - 1]) {
                i += 1;
                n += 1;
            }
            (n, true)
        } else {
            i += 1;
            while i < hi && !(self.lt)(&self.v[i], &self.v[i - 1]) {
                i += 1;
                n += 1;
            }
            (n, false)
        }
    }

    /// Binary insertion of [start, hi) into the sorted [lo, start).
    fn binarysort(&mut self, lo: usize, hi: usize, mut start: usize) {
        if lo == start {
            start += 1;
        }
        while start < hi {
            let pivot = self.v[start].clone();
            let (mut l, mut r) = (lo, start);
            loop {
                let p = l + ((r - l) >> 1);
                if (self.lt)(&pivot, &self.v[p]) {
                    r = p;
                } else {
                    l = p + 1;
                }
                if l >= r {
                    break;
                }
            }
            self.v[l..=start].rotate_right(1);
            start += 1;
        }
    }

    /// A run of `n2` follows the last pending one: merge the pending runs deeper than their node with it.
    fn found_new_run(&mut self, n2: usize, listlen: usize) {
        let Some(last) = self.pending.last().copied() else {
            return;
        };
        let power = powerloop(last.base, last.len, n2, listlen);
        while self.pending.len() > 1 && self.pending[self.pending.len() - 2].power > power {
            self.merge_at(self.pending.len() - 2);
        }
        if let Some(last) = self.pending.last_mut() {
            last.power = power;
        }
    }

    fn force_collapse(&mut self) {
        while self.pending.len() > 1 {
            let mut n = self.pending.len() - 2;
            if n > 0 && self.pending[n - 1].len < self.pending[n + 1].len {
                n -= 1;
            }
            self.merge_at(n);
        }
    }

    /// Merges the pending runs i and i + 1.
    fn merge_at(&mut self, i: usize) {
        let (mut pa, mut na) = (self.pending[i].base, self.pending[i].len);
        let (pb, mut nb) = (self.pending[i + 1].base, self.pending[i + 1].len);
        self.pending[i].len = na + nb;
        if i + 3 == self.pending.len() {
            self.pending[i + 1] = self.pending[i + 2];
        }
        self.pending.pop();

        // where b starts in a: what comes before is in place already
        let key = self.v[pb].clone();
        let k = gallop_right(&mut self.lt, &key, &self.v[pa..pa + na], 0);
        pa += k;
        na -= k;
        if na == 0 {
            return;
        }
        // where a ends in b: what comes after is in place already
        let key = self.v[pa + na - 1].clone();
        nb = gallop_left(&mut self.lt, &key, &self.v[pb..pb + nb], nb - 1);
        if nb == 0 {
            return;
        }
        if na <= nb {
            self.merge_lo(pa, na, pb, nb);
        } else {
            self.merge_hi(pa, na, pb, nb);
        }
    }

    /// Merges a = [pa, pa + na) and b = [pb, pb + nb) (b right after a, na <= nb), a held aside.
    fn merge_lo(&mut self, pa: usize, mut na: usize, pb: usize, mut nb: usize) {
        let a: Vec<T> = self.v[pa..pa + na].to_vec();
        let (mut dest, mut ia, mut ib) = (pa, 0, pb);
        self.v[dest] = self.v[ib].clone();
        dest += 1;
        ib += 1;
        nb -= 1;
        let end = 'merge: {
            if nb == 0 {
                break 'merge End::Done;
            }
            if na == 1 {
                break 'merge End::LastOfA;
            }
            let mut min_gallop = self.min_gallop;
            loop {
                let (mut acount, mut bcount) = (0, 0);
                loop {
                    if (self.lt)(&self.v[ib], &a[ia]) {
                        self.v[dest] = self.v[ib].clone();
                        dest += 1;
                        ib += 1;
                        bcount += 1;
                        acount = 0;
                        nb -= 1;
                        if nb == 0 {
                            break 'merge End::Done;
                        }
                        if bcount >= min_gallop {
                            break;
                        }
                    } else {
                        self.v[dest] = a[ia].clone();
                        dest += 1;
                        ia += 1;
                        acount += 1;
                        bcount = 0;
                        na -= 1;
                        if na == 1 {
                            break 'merge End::LastOfA;
                        }
                        if acount >= min_gallop {
                            break;
                        }
                    }
                }
                min_gallop += 1;
                loop {
                    min_gallop -= usize::from(min_gallop > 1);
                    self.min_gallop = min_gallop;
                    let key = self.v[ib].clone();
                    let k = gallop_right(&mut self.lt, &key, &a[ia..ia + na], 0);
                    acount = k;
                    if k > 0 {
                        self.v[dest..dest + k].clone_from_slice(&a[ia..ia + k]);
                        dest += k;
                        ia += k;
                        na -= k;
                        if na == 1 {
                            break 'merge End::LastOfA;
                        }
                        // impossible with a consistent `<`, which cannot be assumed
                        if na == 0 {
                            break 'merge End::Done;
                        }
                    }
                    self.v[dest] = self.v[ib].clone();
                    dest += 1;
                    ib += 1;
                    nb -= 1;
                    if nb == 0 {
                        break 'merge End::Done;
                    }
                    let key = a[ia].clone();
                    let k = gallop_left(&mut self.lt, &key, &self.v[ib..ib + nb], 0);
                    bcount = k;
                    if k > 0 {
                        for j in 0..k {
                            self.v[dest + j] = self.v[ib + j].clone();
                        }
                        dest += k;
                        ib += k;
                        nb -= k;
                        if nb == 0 {
                            break 'merge End::Done;
                        }
                    }
                    self.v[dest] = a[ia].clone();
                    dest += 1;
                    ia += 1;
                    na -= 1;
                    if na == 1 {
                        break 'merge End::LastOfA;
                    }
                    if acount < MIN_GALLOP && bcount < MIN_GALLOP {
                        break;
                    }
                }
                min_gallop += 1;
                self.min_gallop = min_gallop;
            }
        };
        match end {
            End::LastOfA => {
                // the last item of a belongs after what is left of b
                for j in 0..nb {
                    self.v[dest + j] = self.v[ib + j].clone();
                }
                self.v[dest + nb] = a[ia].clone();
            }
            _ => self.v[dest..dest + na].clone_from_slice(&a[ia..ia + na]),
        }
    }

    /// Merges a = [pa, pa + na) and b = [pb, pb + nb) (b right after a, na > nb) from the top, b held aside.
    fn merge_hi(&mut self, pa: usize, mut na: usize, pb: usize, mut nb: usize) {
        let b: Vec<T> = self.v[pb..pb + nb].to_vec();
        // positions may step one below 0 when a is used up at the start of the list
        let mut dest = (pb + nb - 1) as isize;
        let mut ia = (pa + na - 1) as isize;
        let mut ib = nb as isize - 1;
        let at = |i: isize| i as usize;
        self.v[at(dest)] = self.v[at(ia)].clone();
        dest -= 1;
        ia -= 1;
        na -= 1;
        let end = 'merge: {
            if na == 0 {
                break 'merge End::Done;
            }
            if nb == 1 {
                break 'merge End::FirstOfB;
            }
            let mut min_gallop = self.min_gallop;
            loop {
                let (mut acount, mut bcount) = (0, 0);
                loop {
                    if (self.lt)(&b[at(ib)], &self.v[at(ia)]) {
                        self.v[at(dest)] = self.v[at(ia)].clone();
                        dest -= 1;
                        ia -= 1;
                        acount += 1;
                        bcount = 0;
                        na -= 1;
                        if na == 0 {
                            break 'merge End::Done;
                        }
                        if acount >= min_gallop {
                            break;
                        }
                    } else {
                        self.v[at(dest)] = b[at(ib)].clone();
                        dest -= 1;
                        ib -= 1;
                        bcount += 1;
                        acount = 0;
                        nb -= 1;
                        if nb == 1 {
                            break 'merge End::FirstOfB;
                        }
                        if bcount >= min_gallop {
                            break;
                        }
                    }
                }
                min_gallop += 1;
                loop {
                    min_gallop -= usize::from(min_gallop > 1);
                    self.min_gallop = min_gallop;
                    let key = b[at(ib)].clone();
                    let k = na - gallop_right(&mut self.lt, &key, &self.v[pa..pa + na], na - 1);
                    acount = k;
                    if k > 0 {
                        dest -= k as isize;
                        ia -= k as isize;
                        for j in (1..=k).rev() {
                            self.v[at(dest) + j] = self.v[at(ia + j as isize)].clone();
                        }
                        na -= k;
                        if na == 0 {
                            break 'merge End::Done;
                        }
                    }
                    self.v[at(dest)] = b[at(ib)].clone();
                    dest -= 1;
                    ib -= 1;
                    nb -= 1;
                    if nb == 1 {
                        break 'merge End::FirstOfB;
                    }
                    let key = self.v[at(ia)].clone();
                    let k = nb - gallop_left(&mut self.lt, &key, &b[..nb], nb - 1);
                    bcount = k;
                    if k > 0 {
                        dest -= k as isize;
                        ib -= k as isize;
                        let (to, from) = (at(dest + 1), at(ib + 1));
                        self.v[to..to + k].clone_from_slice(&b[from..from + k]);
                        nb -= k;
                        if nb == 1 {
                            break 'merge End::FirstOfB;
                        }
                        // impossible with a consistent `<`, which cannot be assumed
                        if nb == 0 {
                            break 'merge End::Done;
                        }
                    }
                    self.v[at(dest)] = self.v[at(ia)].clone();
                    dest -= 1;
                    ia -= 1;
                    na -= 1;
                    if na == 0 {
                        break 'merge End::Done;
                    }
                    if acount < MIN_GALLOP && bcount < MIN_GALLOP {
                        break;
                    }
                }
                min_gallop += 1;
                self.min_gallop = min_gallop;
            }
        };
        match end {
            End::FirstOfB => {
                // the first item of b belongs before what is left of a
                for j in 0..na {
                    self.v[at(dest) - j] = self.v[at(ia) - j].clone();
                }
                dest -= na as isize;
                self.v[at(dest)] = b[at(ib)].clone();
            }
            _ => {
                if nb > 0 {
                    let to = at(dest + 1) - nb;
                    self.v[to..to + nb].clone_from_slice(&b[..nb]);
                }
            }
        }
    }
}
