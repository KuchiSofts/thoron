// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Python's `random.Random`: the Mersenne Twister with Python's seeding and its ways of drawing numbers, so a
//! fuzzer's seed gives the same input as it gave in the Python fuzzer.

const N: usize = 624;
const M: usize = 397;

pub struct Random {
    mt: [u32; N],
    index: usize,
}

impl Random {
    /// `random.Random(seed)`: seeded from the seed's absolute value, 32 bits at a time.
    pub fn new(seed: i64) -> Random {
        let n = seed.unsigned_abs();
        let key: Vec<u32> = if n >> 32 == 0 {
            vec![n as u32]
        } else {
            vec![n as u32, (n >> 32) as u32]
        };
        let mut r = Random { mt: [0; N], index: N };
        r.init_by_array(&key);
        r
    }

    fn init_genrand(&mut self, s: u32) {
        self.mt[0] = s;
        for i in 1..N {
            let prev = self.mt[i - 1];
            self.mt[i] = 1_812_433_253u32
                .wrapping_mul(prev ^ (prev >> 30))
                .wrapping_add(i as u32);
        }
        self.index = N;
    }

    fn init_by_array(&mut self, key: &[u32]) {
        self.init_genrand(19_650_218);
        let (mut i, mut j) = (1usize, 0usize);
        for _ in 0..N.max(key.len()) {
            let prev = self.mt[i - 1];
            self.mt[i] = (self.mt[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1_664_525))
                .wrapping_add(key[j])
                .wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= N {
                self.mt[0] = self.mt[N - 1];
                i = 1;
            }
            if j >= key.len() {
                j = 0;
            }
        }
        for _ in 0..N - 1 {
            let prev = self.mt[i - 1];
            self.mt[i] = (self.mt[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1_566_083_941)).wrapping_sub(i as u32);
            i += 1;
            if i >= N {
                self.mt[0] = self.mt[N - 1];
                i = 1;
            }
        }
        self.mt[0] = 0x8000_0000;
    }

    fn next_u32(&mut self) -> u32 {
        const UPPER: u32 = 0x8000_0000;
        const LOWER: u32 = 0x7fff_ffff;
        let mag = |y: u32| if y & 1 == 0 { 0 } else { 0x9908_b0df };
        if self.index >= N {
            for k in 0..N {
                let y = (self.mt[k] & UPPER) | (self.mt[(k + 1) % N] & LOWER);
                self.mt[k] = self.mt[(k + M) % N] ^ (y >> 1) ^ mag(y);
            }
            self.index = 0;
        }
        let mut y = self.mt[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    /// `getrandbits(k)` for k up to 64.
    fn bits(&mut self, k: u32) -> u64 {
        if k == 0 {
            return 0;
        }
        if k <= 32 {
            return (self.next_u32() >> (32 - k)) as u64;
        }
        let low = self.next_u32() as u64;
        let high = (self.next_u32() >> (64 - k)) as u64;
        low | (high << 32)
    }

    /// `_randbelow(n)`: 0 <= r < n (0 when n is 0, where Python would raise).
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        let k = usize::BITS - n.leading_zeros();
        loop {
            let r = self.bits(k) as usize;
            if r < n {
                return r;
            }
        }
    }

    /// `randrange(n)`.
    pub fn randrange(&mut self, n: usize) -> usize {
        self.below(n)
    }

    /// `randrange(start, stop)`.
    pub fn randrange_from(&mut self, start: usize, stop: usize) -> usize {
        start + self.below(stop.saturating_sub(start))
    }

    /// `randint(a, b)`: a <= r <= b.
    pub fn randint(&mut self, a: usize, b: usize) -> usize {
        a + self.below(b + 1 - a)
    }

    /// `choice(items)` (items is never empty where the tools use it).
    pub fn choice<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    /// `random()`: 0 <= r < 1 with 53 random bits.
    pub fn random(&mut self) -> f64 {
        let a = (self.next_u32() >> 5) as f64;
        let b = (self.next_u32() >> 6) as f64;
        (a * 67_108_864.0 + b) * (1.0 / 9_007_199_254_740_992.0)
    }

    /// `randbytes(n)`: `getrandbits(8 * n)` written little-endian.
    pub fn randbytes(&mut self, n: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(n + 4);
        let mut left = 8 * n as u32;
        while left > 0 {
            let mut word = self.next_u32();
            if left < 32 {
                word >>= 32 - left;
            }
            out.extend_from_slice(&word.to_le_bytes());
            left = left.saturating_sub(32);
        }
        out.truncate(n);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::Random;

    #[test]
    fn python_s_random_numbers() {
        // random.Random(12345): [randrange(10) x5], random(), randbytes(7), randint(1, 64), choice('abcdef')
        let mut r = Random::new(12345);
        let five: Vec<usize> = (0..5).map(|_| r.randrange(10)).collect();
        assert_eq!(five, [6, 0, 4, 5, 3]);
        assert_eq!(r.random(), 0.27024484102434043);
        assert_eq!(r.randbytes(7), [0x50, 0xaa, 0xac, 0x6f, 0x5f, 0x64, 0x29]);
        assert_eq!(r.randint(1, 64), 48);
        assert_eq!(*r.choice(&['a', 'b', 'c', 'd', 'e', 'f']), 'a');
        assert_eq!(Random::new(-7).randrange(1000), 331);
        assert_eq!(Random::new(0).randrange(1000), 864);
        assert_eq!(Random::new((1 << 40) + 3).randrange(1000), 225);
    }
}
