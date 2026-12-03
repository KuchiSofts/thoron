// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Deflate (RFC 1951) as zlib writes it: the same matches (zlib's hash chains, lazy matching and its limits per
//! level) and the same blocks (its Huffman trees, its choice between stored, fixed and dynamic blocks, a block
//! ended after 16383 symbols), so the same input gives the bytes Python's zlib module gave for the tools these
//! programs replace (zlib 1.2.12 to 1.3.1; zlib-ng, which Python 3.14 on Windows uses, gives other bytes). Input
//! may come in pieces, as `compressobj().compress()` took it, and the result is the same as zlib's for the
//! same pieces. Levels 4 to 9 (zlib's "slow" deflate) are what the tools use: 6, zlib's default, and 9.

const W_BITS: usize = 15;
const W_SIZE: usize = 1 << W_BITS;
const W_MASK: usize = W_SIZE - 1;
const WINDOW_SIZE: usize = 2 * W_SIZE;
const HASH_BITS: u32 = 15; // memLevel 8 + 7
const HASH_SIZE: usize = 1 << HASH_BITS;
const HASH_MASK: u32 = HASH_SIZE as u32 - 1;
const HASH_SHIFT: u32 = HASH_BITS.div_ceil(3); // (15 + 3 - 1) / 3
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
const MIN_LOOKAHEAD: usize = MAX_MATCH + MIN_MATCH + 1;
const MAX_DIST: usize = W_SIZE - MIN_LOOKAHEAD;
const TOO_FAR: usize = 4096;
const LIT_BUFSIZE: usize = 1 << (8 + 6);
const SYM_END: usize = (LIT_BUFSIZE - 1) * 3;

const LITERALS: usize = 256;
const LENGTH_CODES: usize = 29;
const L_CODES: usize = LITERALS + 1 + LENGTH_CODES;
const D_CODES: usize = 30;
const BL_CODES: usize = 19;
const HEAP_SIZE: usize = 2 * L_CODES + 1;
const MAX_BITS: usize = 15;
const MAX_BL_BITS: usize = 7;
const END_BLOCK: usize = 256;
const REP_3_6: usize = 16;
const REPZ_3_10: usize = 17;
const REPZ_11_138: usize = 18;

const EXTRA_LBITS: [u8; LENGTH_CODES] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const EXTRA_DBITS: [u8; D_CODES] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13,
];
const EXTRA_BLBITS: [u8; BL_CODES] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 3, 7];
const BL_ORDER: [usize; BL_CODES] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// zlib's configuration per level: good length, lazy match, nice length, chain length.
const CONFIG: [(usize, usize, usize, usize); 10] = [
    (0, 0, 0, 0),
    (4, 4, 8, 4),
    (4, 5, 16, 8),
    (4, 6, 32, 32),
    (4, 4, 16, 16),
    (8, 16, 32, 32),
    (8, 16, 128, 128),
    (8, 32, 128, 256),
    (32, 128, 258, 1024),
    (32, 258, 258, 4096),
];

/// The fixed tables of deflate, made once as zlib's tr_static_init makes them.
struct Tables {
    base_length: [u8; LENGTH_CODES],
    length_code: [u8; 256],
    base_dist: [u16; D_CODES],
    dist_code: [u8; 512],
    static_ltree: [(u16, u16); L_CODES + 2],
    static_dtree: [(u16, u16); D_CODES],
}

fn reverse(code: u32, len: usize) -> u16 {
    let mut out = 0u32;
    let mut code = code;
    for _ in 0..len {
        out = (out << 1) | (code & 1);
        code >>= 1;
    }
    out as u16
}

/// Codes for the lengths in `lens` (zlib's gen_codes), as (code, length).
fn codes(lens: &[u16], counts: &[u16; MAX_BITS + 1]) -> Vec<u16> {
    let mut next = [0u16; MAX_BITS + 1];
    let mut code = 0u32;
    for bits in 1..=MAX_BITS {
        code = (code + counts[bits - 1] as u32) << 1;
        next[bits] = code as u16;
    }
    lens.iter()
        .map(|&len| {
            if len == 0 {
                return 0;
            }
            let c = next[len as usize];
            next[len as usize] += 1;
            reverse(c as u32, len as usize)
        })
        .collect()
}

fn tables() -> &'static Tables {
    static TABLES: std::sync::OnceLock<Tables> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let mut t = Tables {
            base_length: [0; LENGTH_CODES],
            length_code: [0; 256],
            base_dist: [0; D_CODES],
            dist_code: [0; 512],
            static_ltree: [(0, 0); L_CODES + 2],
            static_dtree: [(0, 0); D_CODES],
        };
        let mut length = 0usize;
        let mut code = 0;
        while code < LENGTH_CODES - 1 {
            t.base_length[code] = length as u8;
            for _ in 0..(1 << EXTRA_LBITS[code]) {
                t.length_code[length] = code as u8;
                length += 1;
            }
            code += 1;
        }
        t.length_code[length - 1] = code as u8;
        let mut dist = 0usize;
        code = 0;
        while code < 16 {
            t.base_dist[code] = dist as u16;
            for _ in 0..(1 << EXTRA_DBITS[code]) {
                t.dist_code[dist] = code as u8;
                dist += 1;
            }
            code += 1;
        }
        dist >>= 7;
        while code < D_CODES {
            t.base_dist[code] = (dist << 7) as u16;
            for _ in 0..(1 << (EXTRA_DBITS[code] - 7)) {
                t.dist_code[256 + dist] = code as u8;
                dist += 1;
            }
            code += 1;
        }
        let mut lens = [0u16; L_CODES + 2];
        let mut counts = [0u16; MAX_BITS + 1];
        for (n, len) in lens.iter_mut().enumerate() {
            *len = match n {
                0..=143 => 8,
                144..=255 => 9,
                256..=279 => 7,
                _ => 8,
            };
            counts[*len as usize] += 1;
        }
        let made = codes(&lens, &counts);
        for n in 0..L_CODES + 2 {
            t.static_ltree[n] = (made[n], lens[n]);
        }
        for (n, entry) in t.static_dtree.iter_mut().enumerate() {
            *entry = (reverse(n as u32, 5), 5);
        }
        t
    })
}

fn d_code(t: &Tables, dist: usize) -> usize {
    if dist < 256 {
        t.dist_code[dist] as usize
    } else {
        t.dist_code[256 + (dist >> 7)] as usize
    }
}

/// One tree being built: frequency, father, length and code of each node (zlib's ct_data, its unions apart).
#[derive(Clone)]
struct Tree {
    freq: Vec<u16>,
    dad: Vec<u16>,
    len: Vec<u16>,
    code: Vec<u16>,
    max_code: i32,
}

impl Tree {
    fn new(size: usize) -> Tree {
        Tree {
            freq: vec![0; size],
            dad: vec![0; size],
            len: vec![0; size],
            code: vec![0; size],
            max_code: 0,
        }
    }
}

/// What a tree is built from: its fixed counterpart, its extra bits, its size and its longest code.
struct Kind {
    static_tree: Option<&'static [(u16, u16)]>,
    extra: &'static [u8],
    extra_base: usize,
    elems: usize,
    max_length: usize,
}

/// Bits written from the lowest up, as zlib's send_bits writes them.
struct Bits {
    out: Vec<u8>,
    buffer: u64,
    count: u32,
}

impl Bits {
    fn send(&mut self, value: u32, length: u32) {
        self.buffer |= (value as u64) << self.count;
        self.count += length;
        while self.count >= 8 {
            self.out.push(self.buffer as u8);
            self.buffer >>= 8;
            self.count -= 8;
        }
    }

    /// The bits left written out, the last byte filled with zeros (zlib's bi_windup).
    fn windup(&mut self) {
        if self.count > 0 {
            self.out.push(self.buffer as u8);
        }
        self.buffer = 0;
        self.count = 0;
    }
}

/// A deflate stream being made (zlib's deflate_state for a raw stream, `wbits=-15`, memLevel 8).
pub struct Deflater {
    good_match: usize,
    max_lazy_match: usize,
    nice_match: usize,
    max_chain_length: usize,
    window: Vec<u8>,
    prev: Vec<u16>,
    head: Vec<u16>,
    ins_h: u32,
    strstart: usize,
    block_start: i64,
    lookahead: usize,
    insert: usize,
    match_length: usize,
    prev_length: usize,
    match_available: bool,
    match_start: usize,
    prev_match: usize,
    input: Vec<u8>,
    input_at: usize,
    sym_buf: Vec<u8>,
    sym_next: usize,
    ltree: Tree,
    dtree: Tree,
    bltree: Tree,
    heap: Vec<usize>,
    heap_len: usize,
    heap_max: usize,
    depth: Vec<u8>,
    bl_count: [u16; MAX_BITS + 1],
    opt_len: i64,
    static_len: i64,
    bits: Bits,
    finished: bool,
}

impl Deflater {
    /// A stream at `level` (4 to 9; Python's default, -1, is 6).
    pub fn new(level: i32) -> Deflater {
        let level = if level < 0 { 6 } else { level.clamp(4, 9) as usize };
        let (good, lazy, nice, chain) = CONFIG[level];
        let mut d = Deflater {
            good_match: good,
            max_lazy_match: lazy,
            nice_match: nice,
            max_chain_length: chain,
            window: vec![0; WINDOW_SIZE + 2 * MAX_MATCH + 8],
            prev: vec![0; W_SIZE],
            head: vec![0; HASH_SIZE],
            ins_h: 0,
            strstart: 0,
            block_start: 0,
            lookahead: 0,
            insert: 0,
            match_length: MIN_MATCH - 1,
            prev_length: MIN_MATCH - 1,
            match_available: false,
            match_start: 0,
            prev_match: 0,
            input: Vec::new(),
            input_at: 0,
            sym_buf: vec![0; LIT_BUFSIZE * 3],
            sym_next: 0,
            ltree: Tree::new(HEAP_SIZE),
            dtree: Tree::new(2 * D_CODES + 1),
            bltree: Tree::new(2 * BL_CODES + 1),
            heap: vec![0; HEAP_SIZE],
            heap_len: 0,
            heap_max: 0,
            depth: vec![0; HEAP_SIZE],
            bl_count: [0; MAX_BITS + 1],
            opt_len: 0,
            static_len: 0,
            bits: Bits {
                out: Vec::new(),
                buffer: 0,
                count: 0,
            },
            finished: false,
        };
        d.init_block();
        d
    }

    /// `compress(data)`: the input taken (zlib's deflate with Z_NO_FLUSH), and what is ready of the output.
    pub fn compress(&mut self, data: &[u8]) -> Vec<u8> {
        if !data.is_empty() && !self.finished {
            self.input = data.to_vec();
            self.input_at = 0;
            self.slow(false);
            self.input.clear();
            self.input_at = 0;
        }
        std::mem::take(&mut self.bits.out)
    }

    /// `flush()`: the end of the stream (zlib's deflate with Z_FINISH) and the rest of the output.
    pub fn finish(&mut self) -> Vec<u8> {
        if !self.finished {
            self.slow(true);
            self.finished = true;
        }
        std::mem::take(&mut self.bits.out)
    }

    fn avail_in(&self) -> usize {
        self.input.len() - self.input_at
    }

    fn update_hash(&mut self, c: u8) {
        self.ins_h = ((self.ins_h << HASH_SHIFT) ^ c as u32) & HASH_MASK;
    }

    /// The string at `at` put into the hash chains; the chain's head before it is given back.
    fn insert_string(&mut self, at: usize) -> usize {
        self.update_hash(self.window[at + MIN_MATCH - 1]);
        let head = self.head[self.ins_h as usize];
        self.prev[at & W_MASK] = head;
        self.head[self.ins_h as usize] = at as u16;
        head as usize
    }

    fn slide_hash(&mut self) {
        for v in self.head.iter_mut().chain(self.prev.iter_mut()) {
            *v = if *v as usize >= W_SIZE { *v - W_SIZE as u16 } else { 0 };
        }
    }

    fn fill_window(&mut self) {
        loop {
            let mut more = WINDOW_SIZE - self.lookahead - self.strstart;
            if self.strstart >= W_SIZE + MAX_DIST {
                self.window.copy_within(W_SIZE..W_SIZE + W_SIZE - more, 0);
                self.match_start = self.match_start.wrapping_sub(W_SIZE);
                self.strstart -= W_SIZE;
                self.block_start -= W_SIZE as i64;
                if self.insert > self.strstart {
                    self.insert = self.strstart;
                }
                self.slide_hash();
                more += W_SIZE;
            }
            if self.avail_in() == 0 {
                break;
            }
            let n = more.min(self.avail_in());
            let at = self.strstart + self.lookahead;
            self.window[at..at + n].copy_from_slice(&self.input[self.input_at..self.input_at + n]);
            self.input_at += n;
            self.lookahead += n;
            if self.lookahead + self.insert >= MIN_MATCH {
                let mut s = self.strstart - self.insert;
                self.ins_h = self.window[s] as u32;
                self.update_hash(self.window[s + 1]);
                while self.insert > 0 {
                    self.update_hash(self.window[s + MIN_MATCH - 1]);
                    self.prev[s & W_MASK] = self.head[self.ins_h as usize];
                    self.head[self.ins_h as usize] = s as u16;
                    s += 1;
                    self.insert -= 1;
                    if self.lookahead + self.insert < MIN_MATCH {
                        break;
                    }
                }
            }
            if !(self.lookahead < MIN_LOOKAHEAD && self.avail_in() != 0) {
                break;
            }
        }
    }

    fn longest_match(&mut self, mut cur_match: usize) -> usize {
        let mut chain_length = self.max_chain_length;
        let scan = self.strstart;
        let mut best_len = self.prev_length;
        let mut nice_match = self.nice_match;
        let limit = self.strstart.saturating_sub(MAX_DIST);
        let strend = self.strstart + MAX_MATCH;
        let mut match_start = self.match_start;
        let w = &self.window;
        let mut scan_end1 = w[scan + best_len - 1];
        let mut scan_end = w[scan + best_len];
        if self.prev_length >= self.good_match {
            chain_length >>= 2;
        }
        if nice_match > self.lookahead {
            nice_match = self.lookahead;
        }
        loop {
            let m = cur_match;
            let skip = w[m + best_len] != scan_end
                || w[m + best_len - 1] != scan_end1
                || w[m] != w[scan]
                || w[m + 1] != w[scan + 1];
            if !skip {
                // scan[2] and match[2] are equal by the hash; compare from the fourth byte on, as zlib does
                let mut s = scan + 2;
                let mut t = m + 2;
                loop {
                    s += 1;
                    t += 1;
                    if w[s] != w[t] || s >= strend {
                        break;
                    }
                }
                let len = MAX_MATCH - (strend - s.min(strend));
                if len > best_len {
                    match_start = cur_match;
                    best_len = len;
                    if len >= nice_match {
                        break;
                    }
                    scan_end1 = w[scan + best_len - 1];
                    scan_end = w[scan + best_len];
                }
            }
            cur_match = self.prev[cur_match & W_MASK] as usize;
            if cur_match <= limit {
                break;
            }
            chain_length -= 1;
            if chain_length == 0 {
                break;
            }
        }
        self.match_start = match_start;
        best_len.min(self.lookahead)
    }

    fn tally_lit(&mut self, c: u8) -> bool {
        self.sym_buf[self.sym_next] = 0;
        self.sym_buf[self.sym_next + 1] = 0;
        self.sym_buf[self.sym_next + 2] = c;
        self.sym_next += 3;
        self.ltree.freq[c as usize] += 1;
        self.sym_next == SYM_END
    }

    fn tally_dist(&mut self, dist: usize, len: usize) -> bool {
        let t = tables();
        self.sym_buf[self.sym_next] = dist as u8;
        self.sym_buf[self.sym_next + 1] = (dist >> 8) as u8;
        self.sym_buf[self.sym_next + 2] = len as u8;
        self.sym_next += 3;
        self.ltree.freq[t.length_code[len] as usize + LITERALS + 1] += 1;
        self.dtree.freq[d_code(t, dist - 1)] += 1;
        self.sym_next == SYM_END
    }

    fn flush_block(&mut self, last: bool) {
        let stored = if self.block_start >= 0 {
            Some(self.block_start as usize)
        } else {
            None
        };
        let stored_len = (self.strstart as i64 - self.block_start) as usize;
        self.tr_flush_block(stored, stored_len, last);
        self.block_start = self.strstart as i64;
    }

    /// zlib's deflate_slow, for one call of deflate.
    fn slow(&mut self, finish: bool) {
        loop {
            if self.lookahead < MIN_LOOKAHEAD {
                self.fill_window();
                if self.lookahead < MIN_LOOKAHEAD && !finish {
                    return;
                }
                if self.lookahead == 0 {
                    break;
                }
            }
            let mut hash_head = 0;
            if self.lookahead >= MIN_MATCH {
                hash_head = self.insert_string(self.strstart);
            }
            self.prev_length = self.match_length;
            self.prev_match = self.match_start;
            self.match_length = MIN_MATCH - 1;
            if hash_head != 0 && self.prev_length < self.max_lazy_match && self.strstart - hash_head <= MAX_DIST {
                self.match_length = self.longest_match(hash_head);
                if self.match_length <= 5
                    && self.match_length == MIN_MATCH
                    && self.strstart.wrapping_sub(self.match_start) > TOO_FAR
                {
                    self.match_length = MIN_MATCH - 1;
                }
            }
            if self.prev_length >= MIN_MATCH && self.match_length <= self.prev_length {
                let max_insert = self.strstart + self.lookahead - MIN_MATCH;
                let flush = self.tally_dist(self.strstart - 1 - self.prev_match, self.prev_length - MIN_MATCH);
                self.lookahead -= self.prev_length - 1;
                self.prev_length -= 2;
                loop {
                    self.strstart += 1;
                    if self.strstart <= max_insert {
                        self.insert_string(self.strstart);
                    }
                    self.prev_length -= 1;
                    if self.prev_length == 0 {
                        break;
                    }
                }
                self.match_available = false;
                self.match_length = MIN_MATCH - 1;
                self.strstart += 1;
                if flush {
                    self.flush_block(false);
                }
            } else if self.match_available {
                let flush = self.tally_lit(self.window[self.strstart - 1]);
                if flush {
                    self.flush_block(false);
                }
                self.strstart += 1;
                self.lookahead -= 1;
            } else {
                self.match_available = true;
                self.strstart += 1;
                self.lookahead -= 1;
            }
        }
        if self.match_available {
            self.tally_lit(self.window[self.strstart - 1]);
            self.match_available = false;
        }
        self.insert = self.strstart.min(MIN_MATCH - 1);
        self.flush_block(true);
    }

    fn init_block(&mut self) {
        self.ltree.freq[..L_CODES].fill(0);
        self.dtree.freq[..D_CODES].fill(0);
        self.bltree.freq[..BL_CODES].fill(0);
        self.ltree.freq[END_BLOCK] = 1;
        self.opt_len = 0;
        self.static_len = 0;
        self.sym_next = 0;
    }

    fn smaller(tree: &Tree, depth: &[u8], n: usize, m: usize) -> bool {
        tree.freq[n] < tree.freq[m] || (tree.freq[n] == tree.freq[m] && depth[n] <= depth[m])
    }

    fn pqdownheap(&mut self, which: u8, mut k: usize) {
        let v = self.heap[k];
        let mut j = k << 1;
        while j <= self.heap_len {
            let tree = self.tree(which);
            if j < self.heap_len && Self::smaller(tree, &self.depth, self.heap[j + 1], self.heap[j]) {
                j += 1;
            }
            let tree = self.tree(which);
            if Self::smaller(tree, &self.depth, v, self.heap[j]) {
                break;
            }
            self.heap[k] = self.heap[j];
            k = j;
            j <<= 1;
        }
        self.heap[k] = v;
    }

    fn tree(&self, which: u8) -> &Tree {
        match which {
            0 => &self.ltree,
            1 => &self.dtree,
            _ => &self.bltree,
        }
    }

    fn tree_mut(&mut self, which: u8) -> &mut Tree {
        match which {
            0 => &mut self.ltree,
            1 => &mut self.dtree,
            _ => &mut self.bltree,
        }
    }

    fn kind(which: u8) -> Kind {
        let t = tables();
        match which {
            0 => Kind {
                static_tree: Some(&t.static_ltree[..]),
                extra: &EXTRA_LBITS,
                extra_base: LITERALS + 1,
                elems: L_CODES,
                max_length: MAX_BITS,
            },
            1 => Kind {
                static_tree: Some(&t.static_dtree[..]),
                extra: &EXTRA_DBITS,
                extra_base: 0,
                elems: D_CODES,
                max_length: MAX_BITS,
            },
            _ => Kind {
                static_tree: None,
                extra: &EXTRA_BLBITS,
                extra_base: 0,
                elems: BL_CODES,
                max_length: MAX_BL_BITS,
            },
        }
    }

    fn gen_bitlen(&mut self, which: u8) {
        let kind = Self::kind(which);
        let max_code = self.tree(which).max_code;
        self.bl_count = [0; MAX_BITS + 1];
        let root = self.heap[self.heap_max];
        self.tree_mut(which).len[root] = 0;
        let mut overflow = 0i32;
        for h in self.heap_max + 1..HEAP_SIZE {
            let n = self.heap[h];
            let tree = self.tree(which);
            let mut bits = tree.len[tree.dad[n] as usize] as usize + 1;
            if bits > kind.max_length {
                bits = kind.max_length;
                overflow += 1;
            }
            self.tree_mut(which).len[n] = bits as u16;
            if n as i32 > max_code {
                continue;
            }
            self.bl_count[bits] += 1;
            let xbits = if n >= kind.extra_base {
                kind.extra[n - kind.extra_base] as usize
            } else {
                0
            };
            let f = self.tree(which).freq[n] as i64;
            self.opt_len += f * (bits + xbits) as i64;
            if let Some(stree) = kind.static_tree {
                self.static_len += f * (stree[n].1 as usize + xbits) as i64;
            }
        }
        if overflow == 0 {
            return;
        }
        loop {
            let mut bits = kind.max_length - 1;
            while self.bl_count[bits] == 0 {
                bits -= 1;
            }
            self.bl_count[bits] -= 1;
            self.bl_count[bits + 1] += 2;
            self.bl_count[kind.max_length] -= 1;
            overflow -= 2;
            if overflow <= 0 {
                break;
            }
        }
        let mut h = HEAP_SIZE;
        for bits in (1..=kind.max_length).rev() {
            let mut n = self.bl_count[bits];
            while n != 0 {
                h -= 1;
                let m = self.heap[h];
                if m as i32 > max_code {
                    continue;
                }
                let tree = self.tree_mut(which);
                if tree.len[m] as usize != bits {
                    let change = (bits as i64 - tree.len[m] as i64) * tree.freq[m] as i64;
                    tree.len[m] = bits as u16;
                    self.opt_len += change;
                }
                n -= 1;
            }
        }
    }

    fn build_tree(&mut self, which: u8) {
        let kind = Self::kind(which);
        let mut max_code: i32 = -1;
        self.heap_len = 0;
        self.heap_max = HEAP_SIZE;
        for n in 0..kind.elems {
            if self.tree(which).freq[n] != 0 {
                self.heap_len += 1;
                self.heap[self.heap_len] = n;
                max_code = n as i32;
                self.depth[n] = 0;
            } else {
                self.tree_mut(which).len[n] = 0;
            }
        }
        while self.heap_len < 2 {
            let node = if max_code < 2 {
                max_code += 1;
                max_code as usize
            } else {
                0
            };
            self.heap_len += 1;
            self.heap[self.heap_len] = node;
            self.tree_mut(which).freq[node] = 1;
            self.depth[node] = 0;
            self.opt_len -= 1;
            if let Some(stree) = kind.static_tree {
                self.static_len -= stree[node].1 as i64;
            }
        }
        self.tree_mut(which).max_code = max_code;
        for n in (1..=self.heap_len / 2).rev() {
            self.pqdownheap(which, n);
        }
        let mut node = kind.elems;
        loop {
            let n = self.heap[1];
            self.heap[1] = self.heap[self.heap_len];
            self.heap_len -= 1;
            self.pqdownheap(which, 1);
            let m = self.heap[1];
            self.heap_max -= 1;
            self.heap[self.heap_max] = n;
            self.heap_max -= 1;
            self.heap[self.heap_max] = m;
            let tree = self.tree_mut(which);
            tree.freq[node] = tree.freq[n].wrapping_add(tree.freq[m]);
            tree.dad[n] = node as u16;
            tree.dad[m] = node as u16;
            self.depth[node] = self.depth[n].max(self.depth[m]).wrapping_add(1);
            self.heap[1] = node;
            node += 1;
            self.pqdownheap(which, 1);
            if self.heap_len < 2 {
                break;
            }
        }
        self.heap_max -= 1;
        self.heap[self.heap_max] = self.heap[1];
        self.gen_bitlen(which);
        let max = max_code.max(-1);
        let tree = self.tree_mut(which);
        let lens: Vec<u16> = tree.len[..(max + 1) as usize].to_vec();
        let counts = self.bl_count;
        let made = codes(&lens, &counts);
        let tree = self.tree_mut(which);
        tree.code[..made.len()].copy_from_slice(&made);
    }

    fn scan_tree(&mut self, which: u8) {
        let max_code = self.tree(which).max_code;
        let mut prevlen: i32 = -1;
        let mut nextlen = self.tree(which).len[0] as i32;
        let mut count = 0;
        let (mut max_count, mut min_count) = (7, 4);
        if nextlen == 0 {
            max_count = 138;
            min_count = 3;
        }
        self.tree_mut(which).len[(max_code + 1) as usize] = 0xffff;
        for n in 0..=max_code {
            let curlen = nextlen;
            nextlen = self.tree(which).len[(n + 1) as usize] as i32;
            count += 1;
            if count < max_count && curlen == nextlen {
                continue;
            } else if count < min_count {
                self.bltree.freq[curlen as usize] += count as u16;
            } else if curlen != 0 {
                if curlen != prevlen {
                    self.bltree.freq[curlen as usize] += 1;
                }
                self.bltree.freq[REP_3_6] += 1;
            } else if count <= 10 {
                self.bltree.freq[REPZ_3_10] += 1;
            } else {
                self.bltree.freq[REPZ_11_138] += 1;
            }
            count = 0;
            prevlen = curlen;
            if nextlen == 0 {
                max_count = 138;
                min_count = 3;
            } else if curlen == nextlen {
                max_count = 6;
                min_count = 3;
            } else {
                max_count = 7;
                min_count = 4;
            }
        }
    }

    fn send_code(&mut self, c: usize, which: u8) {
        let tree = self.tree(which);
        let (code, len) = (tree.code[c] as u32, tree.len[c] as u32);
        self.bits.send(code, len);
    }

    fn send_tree(&mut self, which: u8, max_code: i32) {
        let mut prevlen: i32 = -1;
        let mut nextlen = self.tree(which).len[0] as i32;
        let mut count = 0i32;
        let (mut max_count, mut min_count) = (7, 4);
        if nextlen == 0 {
            max_count = 138;
            min_count = 3;
        }
        for n in 0..=max_code {
            let curlen = nextlen;
            nextlen = self.tree(which).len[(n + 1) as usize] as i32;
            count += 1;
            if count < max_count && curlen == nextlen {
                continue;
            } else if count < min_count {
                while count != 0 {
                    self.send_code(curlen as usize, 2);
                    count -= 1;
                }
            } else if curlen != 0 {
                if curlen != prevlen {
                    self.send_code(curlen as usize, 2);
                    count -= 1;
                }
                self.send_code(REP_3_6, 2);
                self.bits.send((count - 3) as u32, 2);
            } else if count <= 10 {
                self.send_code(REPZ_3_10, 2);
                self.bits.send((count - 3) as u32, 3);
            } else {
                self.send_code(REPZ_11_138, 2);
                self.bits.send((count - 11) as u32, 7);
            }
            count = 0;
            prevlen = curlen;
            if nextlen == 0 {
                max_count = 138;
                min_count = 3;
            } else if curlen == nextlen {
                max_count = 6;
                min_count = 3;
            } else {
                max_count = 7;
                min_count = 4;
            }
        }
    }

    fn build_bl_tree(&mut self) -> usize {
        self.scan_tree(0);
        self.scan_tree(1);
        self.build_tree(2);
        let mut max_blindex = BL_CODES - 1;
        while max_blindex >= 3 {
            if self.bltree.len[BL_ORDER[max_blindex]] != 0 {
                break;
            }
            max_blindex -= 1;
        }
        self.opt_len += 3 * (max_blindex as i64 + 1) + 5 + 5 + 4;
        max_blindex
    }

    fn send_all_trees(&mut self, lcodes: usize, dcodes: usize, blcodes: usize) {
        self.bits.send((lcodes - 257) as u32, 5);
        self.bits.send((dcodes - 1) as u32, 5);
        self.bits.send((blcodes - 4) as u32, 4);
        for rank in 0..blcodes {
            let len = self.bltree.len[BL_ORDER[rank]] as u32;
            self.bits.send(len, 3);
        }
        self.send_tree(0, lcodes as i32 - 1);
        self.send_tree(1, dcodes as i32 - 1);
    }

    fn compress_block(&mut self, fixed: bool) {
        let t = tables();
        let mut sx = 0;
        while sx < self.sym_next {
            let mut dist = self.sym_buf[sx] as usize | (self.sym_buf[sx + 1] as usize) << 8;
            let lc = self.sym_buf[sx + 2] as usize;
            sx += 3;
            if dist == 0 {
                self.send_l(fixed, lc);
            } else {
                let code = t.length_code[lc] as usize;
                self.send_l(fixed, code + LITERALS + 1);
                let extra = EXTRA_LBITS[code] as u32;
                if extra != 0 {
                    self.bits.send((lc - t.base_length[code] as usize) as u32, extra);
                }
                dist -= 1;
                let code = d_code(t, dist);
                self.send_d(fixed, code);
                let extra = EXTRA_DBITS[code] as u32;
                if extra != 0 {
                    self.bits.send((dist - t.base_dist[code] as usize) as u32, extra);
                }
            }
        }
        self.send_l(fixed, END_BLOCK);
    }

    fn send_l(&mut self, fixed: bool, c: usize) {
        if fixed {
            let (code, len) = tables().static_ltree[c];
            self.bits.send(code as u32, len as u32);
        } else {
            self.send_code(c, 0);
        }
    }

    fn send_d(&mut self, fixed: bool, c: usize) {
        if fixed {
            let (code, len) = tables().static_dtree[c];
            self.bits.send(code as u32, len as u32);
        } else {
            self.send_code(c, 1);
        }
    }

    fn tr_flush_block(&mut self, buf: Option<usize>, stored_len: usize, last: bool) {
        self.build_tree(0);
        self.build_tree(1);
        let max_blindex = self.build_bl_tree();
        let mut opt_lenb = ((self.opt_len + 3 + 7) >> 3) as u64;
        let static_lenb = ((self.static_len + 3 + 7) >> 3) as u64;
        if static_lenb <= opt_lenb {
            opt_lenb = static_lenb;
        }
        let last_bit = last as u32;
        match buf {
            Some(at) if stored_len as u64 + 4 <= opt_lenb => {
                self.bits.send(last_bit, 3);
                self.bits.windup();
                self.bits.out.extend((stored_len as u16).to_le_bytes());
                self.bits.out.extend((!(stored_len as u16)).to_le_bytes());
                let data = self.window[at..at + stored_len].to_vec();
                self.bits.out.extend(data);
            }
            _ if static_lenb == opt_lenb => {
                self.bits.send((1 << 1) + last_bit, 3);
                self.compress_block(true);
            }
            _ => {
                self.bits.send((2 << 1) + last_bit, 3);
                let (l, d) = (self.ltree.max_code, self.dtree.max_code);
                self.send_all_trees((l + 1) as usize, (d + 1) as usize, max_blindex + 1);
                self.compress_block(false);
            }
        }
        self.init_block();
        if last {
            self.bits.windup();
        }
    }
}

/// `zlib.compress(data, level, wbits=-15)`: a raw deflate stream in one piece.
pub fn compress(data: &[u8], level: i32) -> Vec<u8> {
    let mut d = Deflater::new(level);
    let mut out = d.compress(data);
    out.extend(d.finish());
    out
}

/// The CRC-32 of zip, gzip and xz (zlib's `crc32(data, start)`).
pub fn crc32(data: &[u8], start: u32) -> u32 {
    let mut hasher = crc32fast::Hasher::new_with_initial(start);
    hasher.update(data);
    hasher.finalize()
}

/// `gzip.compress(data, mtime=0)` (level 9, Python's default): zlib's own gzip header, whose system byte says the
/// system zlib was built for (Windows 10, macOS 19, Unix 3).
pub fn gzip(data: &[u8]) -> Vec<u8> {
    let system: u8 = if cfg!(windows) {
        10
    } else if cfg!(target_os = "macos") {
        19
    } else {
        3
    };
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 2, system];
    out.extend(compress(data, 9));
    out.extend(crc32(data, 0).to_le_bytes());
    out.extend((data.len() as u32).to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha256;

    /// The inputs the digests below were made from with Python 3.12's zlib 1.3.1 (`compressobj(level, DEFLATED,
    /// -15)`, fed 1 MiB at a time): a xorshift generator of words, runs, copies and noise.
    fn generated(seed: u32, n: usize, mode: &str) -> Vec<u8> {
        let mut x = seed;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        let words: [&[u8]; 8] = [
            b"thoron",
            b"chromium",
            b"the ",
            b"package",
            b"\x00\x01\x02",
            b"release ",
            b"zip",
            b"deflate\n",
        ];
        let mut out: Vec<u8> = Vec::new();
        while out.len() < n {
            let r = next();
            match mode {
                "random" => out.extend(r.to_le_bytes()),
                "text" => {
                    out.extend(words[r as usize % 8]);
                    if r % 3 == 0 {
                        out.push((r >> 8 & 0x7f) as u8);
                    }
                }
                "zeros" => out.extend([0u8; 4096]),
                _ => match r % 4 {
                    0 => out.extend(r.to_le_bytes()),
                    1 => out.extend(words[(r >> 4) as usize % 8]),
                    2 => out.extend(std::iter::repeat_n((r >> 9 & 0xff) as u8, ((r >> 17) % 40) as usize)),
                    _ if out.is_empty() => out.push(b'x'),
                    _ => {
                        let back = ((r >> 3) % 30000 + 1) as usize;
                        let from = out.len().saturating_sub(back);
                        let take = ((r >> 20) % 300) as usize;
                        let piece: Vec<u8> = out[from..].iter().take(take).copied().collect();
                        out.extend(piece);
                    }
                },
            }
        }
        out.truncate(n);
        out
    }

    fn chunked(data: &[u8], level: i32) -> Vec<u8> {
        let mut d = Deflater::new(level);
        let mut out = Vec::new();
        for chunk in data.chunks(1 << 20) {
            out.extend(d.compress(chunk));
        }
        out.extend(d.finish());
        out
    }

    #[test]
    fn test_the_same_bytes_as_pythons_zlib() {
        let cases: [(&str, Vec<u8>, &str, &str, &str); 7] = [
            (
                "empty",
                Vec::new(),
                "e3b0c44298fc1c14",
                "9b4fb24edd6d1d8830e272398263cdbf",
                "9b4fb24edd6d1d8830e272398263cdbf",
            ),
            (
                "hello",
                b"hello".to_vec(),
                "2cf24dba5fb0a30e",
                "9c050feb4ff382803b4dd786f57d6b67",
                "9c050feb4ff382803b4dd786f57d6b67",
            ),
            (
                "text",
                generated(1, 100_000, "text"),
                "8ff8e59495ad6fdb",
                "a7dee416af7fc17aab2b1cb58c2b764b",
                "e78edf840f293d0c3a9fadbb06681da1",
            ),
            (
                "random",
                generated(2, 300_000, "random"),
                "b8b0e40410dbee9b",
                "39d2597fafca3d2a10cba4faaf1bc59b",
                "39d2597fafca3d2a10cba4faaf1bc59b",
            ),
            (
                "mixed",
                generated(3, 2_500_000, "mixed"),
                "bb81dec8bf68e16e",
                "d776fd92ef24cb506367441b693008bc",
                "f8fea5f3a99aa11e124d7bca3d3fff0d",
            ),
            (
                "zeros",
                generated(4, 200_000, "zeros"),
                "4cbbd9be0cba6858",
                "7e71aecd0f79b0b42ce3e91f9c84f017",
                "7e71aecd0f79b0b42ce3e91f9c84f017",
            ),
            (
                "mixed_small",
                generated(5, 70_000, "mixed"),
                "e30bc163edb7fb0e",
                "0d90a3d1645f1a10d3ce2d21cbf09cdc",
                "499dde05ebc1c657b153499f9c60acaf",
            ),
        ];
        for (name, data, input, six, nine) in cases {
            assert_eq!(&sha256::hex(&sha256::digest(&data))[..16], input, "{name}: the input");
            assert_eq!(
                &sha256::hex(&sha256::digest(&chunked(&data, 6)))[..32],
                six,
                "{name} at level 6"
            );
            assert_eq!(
                &sha256::hex(&sha256::digest(&chunked(&data, 9)))[..32],
                nine,
                "{name} at level 9"
            );
            let mut back = Vec::new();
            std::io::Read::read_to_end(
                &mut flate2::read::DeflateDecoder::new(&chunked(&data, 6)[..]),
                &mut back,
            )
            .unwrap();
            assert!(back == data, "{name}: inflates to itself");
        }
    }

    #[test]
    fn crc32_as_zip_s() {
        // from key-ceremony's copy
        assert_eq!(crc32(b"123456789", 0), 0xCBF43926);
        assert_eq!(crc32(b"", 0), 0);
    }

    #[test]
    fn crc32_continues_from_a_start() {
        // the copies in audit and xz took a start too (in either order of arguments); thoron-release's is this one
        assert_eq!(crc32(b"56789", crc32(b"1234", 0)), 0xCBF43926);
        let data: Vec<u8> = (0..100_000u32).map(|n| (n * 31 % 251) as u8).collect();
        assert_eq!(crc32(&data[60_000..], crc32(&data[..60_000], 0)), crc32(&data, 0));
    }

    #[test]
    fn test_gzip_as_python_writes_it() {
        let data = b"Package: a\n".repeat(50);
        let made = gzip(&data);
        let want = "1f8b0800000000000200".to_string() + "0b484cce4e4c4fb55248e40a18658e32b133016a7d3b0d26020000";
        let mut said: Vec<char> = want.chars().collect();
        // the system byte is zlib's own: 0a on Windows (where the digest was made), 03 on Unix
        let system = format!("{:02x}", made[9]);
        said.splice(18..20, system.chars());
        assert_eq!(
            made.iter().map(|b| format!("{b:02x}")).collect::<String>(),
            said.into_iter().collect::<String>()
        );
        assert_eq!(
            made[9],
            if cfg!(windows) {
                10
            } else if cfg!(target_os = "macos") {
                19
            } else {
                3
            }
        );
    }
}
