// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! bzip2 streams read as Python's `bz2.BZ2Decompressor` reads them (libbzip2 1.0.8): one stream, its blocks given
//! out as soon as each is complete, the input taken a piece at a time, and the same refusals: a damaged stream is
//! `OSError: Invalid data stream`, at the bit where libbzip2 finds it. Randomised blocks (written by bzip2 0.9.0)
//! are read too. Nothing here recurses or trusts a length from the stream beyond the block size it allows.

use crate::py::PyError;

/// bzip2's table for randomised blocks (`BZ2_rNums`, libbzip2's randtable.c).
#[rustfmt::skip]
const R_NUMS: [u16; 512] = [
    619, 720, 127, 481, 931, 816, 813, 233, 566, 247, 985, 724, 205, 454, 863, 491,
    741, 242, 949, 214, 733, 859, 335, 708, 621, 574, 73, 654, 730, 472, 419, 436,
    278, 496, 867, 210, 399, 680, 480, 51, 878, 465, 811, 169, 869, 675, 611, 697,
    867, 561, 862, 687, 507, 283, 482, 129, 807, 591, 733, 623, 150, 238, 59, 379,
    684, 877, 625, 169, 643, 105, 170, 607, 520, 932, 727, 476, 693, 425, 174, 647,
    73, 122, 335, 530, 442, 853, 695, 249, 445, 515, 909, 545, 703, 919, 874, 474,
    882, 500, 594, 612, 641, 801, 220, 162, 819, 984, 589, 513, 495, 799, 161, 604,
    958, 533, 221, 400, 386, 867, 600, 782, 382, 596, 414, 171, 516, 375, 682, 485,
    911, 276, 98, 553, 163, 354, 666, 933, 424, 341, 533, 870, 227, 730, 475, 186,
    263, 647, 537, 686, 600, 224, 469, 68, 770, 919, 190, 373, 294, 822, 808, 206,
    184, 943, 795, 384, 383, 461, 404, 758, 839, 887, 715, 67, 618, 276, 204, 918,
    873, 777, 604, 560, 951, 160, 578, 722, 79, 804, 96, 409, 713, 940, 652, 934,
    970, 447, 318, 353, 859, 672, 112, 785, 645, 863, 803, 350, 139, 93, 354, 99,
    820, 908, 609, 772, 154, 274, 580, 184, 79, 626, 630, 742, 653, 282, 762, 623,
    680, 81, 927, 626, 789, 125, 411, 521, 938, 300, 821, 78, 343, 175, 128, 250,
    170, 774, 972, 275, 999, 639, 495, 78, 352, 126, 857, 956, 358, 619, 580, 124,
    737, 594, 701, 612, 669, 112, 134, 694, 363, 992, 809, 743, 168, 974, 944, 375,
    748, 52, 600, 747, 642, 182, 862, 81, 344, 805, 988, 739, 511, 655, 814, 334,
    249, 515, 897, 955, 664, 981, 649, 113, 974, 459, 893, 228, 433, 837, 553, 268,
    926, 240, 102, 654, 459, 51, 686, 754, 806, 760, 493, 403, 415, 394, 687, 700,
    946, 670, 656, 610, 738, 392, 760, 799, 887, 653, 978, 321, 576, 617, 626, 502,
    894, 679, 243, 440, 680, 879, 194, 572, 640, 724, 926, 56, 204, 700, 707, 151,
    457, 449, 797, 195, 791, 558, 945, 679, 297, 59, 87, 824, 713, 663, 412, 693,
    342, 606, 134, 108, 571, 364, 631, 212, 174, 643, 304, 329, 343, 97, 430, 751,
    497, 314, 983, 374, 822, 928, 140, 206, 73, 263, 980, 736, 876, 478, 430, 305,
    170, 514, 364, 692, 829, 82, 855, 953, 676, 246, 369, 970, 294, 750, 807, 827,
    150, 790, 288, 923, 804, 378, 215, 828, 592, 281, 565, 555, 710, 82, 896, 831,
    547, 261, 524, 462, 293, 465, 502, 56, 661, 821, 976, 991, 658, 869, 905, 758,
    745, 193, 768, 550, 608, 933, 378, 286, 215, 979, 792, 961, 61, 688, 793, 644,
    986, 403, 106, 366, 905, 644, 372, 567, 466, 434, 645, 210, 389, 550, 919, 135,
    780, 773, 635, 389, 707, 100, 626, 958, 165, 504, 920, 176, 193, 713, 857, 265,
    203, 50, 668, 108, 645, 990, 626, 197, 510, 357, 358, 850, 858, 364, 936, 638,
];

const MAX_GROUPS: usize = 6;
const MAX_ALPHA: usize = 258;
const MAX_CODE_LEN: usize = 23;
const MAX_SELECTORS: usize = 18002;
const GROUP_SIZE: u32 = 50;

/// The bzip2 CRC (MSB first, polynomial 0x04C11DB7).
const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u32) << 24;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x8000_0000 != 0 {
                (c << 1) ^ 0x04C1_1DB7
            } else {
                c << 1
            };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

/// Why reading stopped: the input ran out (the rest comes with the next piece) or the stream is damaged.
enum Stop {
    More,
    Bad,
}

type Step<T> = Result<T, Stop>;

/// The input's bits, most significant first.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn bits(&mut self, n: u32) -> Step<u32> {
        if self.pos + n as usize > self.data.len() * 8 {
            return Err(Stop::More);
        }
        let mut value = 0u32;
        for _ in 0..n {
            let byte = self.data[self.pos >> 3];
            value = (value << 1) | u32::from((byte >> (7 - (self.pos & 7))) & 1);
            self.pos += 1;
        }
        Ok(value)
    }

    fn bit(&mut self) -> Step<bool> {
        Ok(self.bits(1)? == 1)
    }
}

/// One group's Huffman decoding table (libbzip2's limit, base and minimum length).
#[derive(Clone, Copy)]
struct Table {
    limit: [i32; MAX_CODE_LEN],
    base: [i32; MAX_CODE_LEN],
    min_len: u32,
}

/// A block whose symbols are being read: its header and tables, and what its symbols made so far.
struct Partial {
    stored_crc: u32,
    randomised: bool,
    orig_ptr: usize,
    n_in_use: usize,
    selectors: Vec<u8>,
    tables: [Table; MAX_GROUPS],
    unzftab: [i64; 256],
    mtf: [u8; 256],
    tt: Vec<u32>,
    group_no: isize,
    group_pos: u32,
    group: usize,
    /// Inside a run of RUNA and RUNB: what it counts so far, and the weight of the next one.
    run: Option<(i64, i64)>,
}

/// A block read whole, given out as Python's output buffer allows; its CRC is checked when all of it is out.
struct Pending {
    data: Vec<u8>,
    given: usize,
    bad: bool,
    crc: u32,
}

/// The sizes of the blocks of Python's output buffer (`_BlocksOutputBuffer`, Include/internal/
/// pycore_blocks_output_buffer.h): it grows by the next one each time it is full.
const OUTPUT_BLOCKS: [usize; 17] = [
    32 << 10,
    64 << 10,
    256 << 10,
    1 << 20,
    4 << 20,
    8 << 20,
    16 << 20,
    16 << 20,
    32 << 20,
    32 << 20,
    32 << 20,
    32 << 20,
    64 << 20,
    64 << 20,
    128 << 20,
    128 << 20,
    256 << 20,
];

/// `bz2.BZ2Decompressor()`.
pub struct Bz2Decompressor {
    input: Vec<u8>,
    /// The first bit of `input` not read yet (a block is read again from its start when its rest comes later).
    bit: usize,
    /// The block size (1 to 9), 0 before the stream header is read.
    level: u32,
    combined: u32,
    /// What libbzip2 keeps from block to block in its state: the symbol orders and the symbol map.
    perm: [[i32; MAX_ALPHA]; MAX_GROUPS],
    seq_to_unseq: [u8; 256],
    /// The block whose symbols are being read, and the block being given out.
    partial: Option<Box<Partial>>,
    pending: Option<Pending>,
    /// `eof`: the stream ended (what follows it is not read).
    pub eof: bool,
}

impl Default for Bz2Decompressor {
    fn default() -> Self {
        Self::new()
    }
}

fn invalid() -> PyError {
    PyError::new("OSError", "Invalid data stream")
}

impl Bz2Decompressor {
    pub fn new() -> Bz2Decompressor {
        Bz2Decompressor {
            input: Vec::new(),
            bit: 0,
            level: 0,
            combined: 0,
            perm: [[0; MAX_ALPHA]; MAX_GROUPS],
            seq_to_unseq: [0; 256],
            partial: None,
            pending: None,
            eof: false,
        }
    }

    /// `decompress(data)`: what Python's `_bz2` gives for this piece. libbzip2 gives a block out once all of it is
    /// read, into Python's output buffer (32 KiB, then larger blocks); when the input is used up while that buffer
    /// is full, the rest of the block (and its CRC check) waits for the next call, as it does in Python.
    pub fn decompress(&mut self, data: &[u8]) -> Result<Vec<u8>, PyError> {
        if self.eof {
            return Err(PyError::new("EOFError", "End of stream already reached"));
        }
        self.input.extend_from_slice(data);
        let input = std::mem::take(&mut self.input);
        let mut out = Vec::new();
        let mut blocks = 0;
        let mut cap = OUTPUT_BLOCKS[0];
        let result = loop {
            match self.step(&input, &mut out, cap) {
                Err(Stop::Bad) => break Err(invalid()),
                Ok(true) => {
                    self.eof = true;
                    break Ok(());
                }
                // the input is used up (libbzip2 has read every byte it was given)
                Err(Stop::More) => break Ok(()),
                Ok(false) if self.bit.div_ceil(8) >= input.len() => break Ok(()),
                Ok(false) => {
                    blocks += 1;
                    cap += OUTPUT_BLOCKS[blocks.min(OUTPUT_BLOCKS.len() - 1)];
                }
            }
        };
        self.input = input;
        let done = self.bit / 8;
        if done > 0 {
            self.input.drain(..done);
            self.bit -= done * 8;
        }
        result.map(|()| out)
    }

    /// One call of BZ2_bzDecompress with room for `cap` bytes in `out`: the rest of the block being given out, then
    /// the next blocks. Ok(true) at the end of the stream, Ok(false) when the room is full.
    fn step(&mut self, input: &[u8], out: &mut Vec<u8>, cap: usize) -> Step<bool> {
        loop {
            if let Some(pending) = &mut self.pending {
                let n = (cap - out.len()).min(pending.data.len() - pending.given);
                out.extend_from_slice(&pending.data[pending.given..pending.given + n]);
                pending.given += n;
                if pending.given < pending.data.len() {
                    return Ok(false);
                }
                if pending.bad {
                    return Err(Stop::Bad);
                }
                self.combined = self.combined.rotate_left(1) ^ pending.crc;
                self.pending = None;
            }
            if self.level == 0 {
                let mut bits = Bits {
                    data: input,
                    pos: self.bit,
                };
                for want in *b"BZh" {
                    if bits.bits(8)? != u32::from(want) {
                        return Err(Stop::Bad);
                    }
                }
                let level = bits.bits(8)?;
                if !(u32::from(b'1')..=u32::from(b'9')).contains(&level) {
                    return Err(Stop::Bad);
                }
                self.level = level - u32::from(b'0');
                self.bit = bits.pos;
            }
            if self.partial.is_none() {
                let mut bits = Bits {
                    data: input,
                    pos: self.bit,
                };
                let header = self.block_header(&mut bits)?;
                self.bit = bits.pos;
                match header {
                    Some(partial) => self.partial = Some(Box::new(partial)),
                    None => return Ok(true),
                }
            }
            self.pending = Some(self.symbols(input)?);
        }
    }

    /// A block's header and tables, read whole (read again from the start when the input runs out in them); None at
    /// the end of the stream (its CRC checked).
    fn block_header(&mut self, bits: &mut Bits) -> Step<Option<Partial>> {
        let first = bits.bits(8)?;
        if first == 0x17 {
            for want in [0x72, 0x45, 0x38, 0x50, 0x90] {
                if bits.bits(8)? != want {
                    return Err(Stop::Bad);
                }
            }
            if bits.bits(32)? != self.combined {
                return Err(Stop::Bad);
            }
            return Ok(None);
        }
        if first != 0x31 {
            return Err(Stop::Bad);
        }
        for want in [0x41, 0x59, 0x26, 0x53, 0x59] {
            if bits.bits(8)? != want {
                return Err(Stop::Bad);
            }
        }
        let stored_crc = bits.bits(32)?;
        let randomised = bits.bit()?;
        let orig_ptr = bits.bits(24)? as usize;
        if orig_ptr > 10 + 100_000 * self.level as usize {
            return Err(Stop::Bad);
        }

        // the symbols in use
        let mut in_use16 = [false; 16];
        for used in in_use16.iter_mut() {
            *used = bits.bit()?;
        }
        let mut n_in_use = 0usize;
        for (i, used) in in_use16.iter().enumerate() {
            if *used {
                for j in 0..16 {
                    if bits.bit()? {
                        self.seq_to_unseq[n_in_use] = (i * 16 + j) as u8;
                        n_in_use += 1;
                    }
                }
            }
        }
        if n_in_use == 0 {
            return Err(Stop::Bad);
        }
        let alpha_size = n_in_use + 2;

        // the selectors
        let n_groups = bits.bits(3)? as usize;
        if !(2..=MAX_GROUPS).contains(&n_groups) {
            return Err(Stop::Bad);
        }
        let n_selectors = bits.bits(15)? as usize;
        if n_selectors < 1 {
            return Err(Stop::Bad);
        }
        let mut selector_mtf = Vec::with_capacity(n_selectors.min(MAX_SELECTORS));
        for i in 0..n_selectors {
            let mut j = 0;
            while bits.bit()? {
                j += 1;
                if j >= n_groups {
                    return Err(Stop::Bad);
                }
            }
            // more selectors than any block uses are read and left out, as libbzip2 1.0.8 does
            if i < MAX_SELECTORS {
                selector_mtf.push(j as u8);
            }
        }
        let mut pos: Vec<u8> = (0..n_groups as u8).collect();
        let selectors: Vec<u8> = selector_mtf
            .iter()
            .map(|&v| {
                let v = usize::from(v);
                let tmp = pos[v];
                pos.copy_within(0..v, 1);
                pos[0] = tmp;
                tmp
            })
            .collect();

        // the code lengths of each group, and their decoding tables
        let mut tables = [Table {
            limit: [0; MAX_CODE_LEN],
            base: [0; MAX_CODE_LEN],
            min_len: 0,
        }; MAX_GROUPS];
        for (t, table) in tables.iter_mut().enumerate().take(n_groups) {
            let mut lengths = [0u8; MAX_ALPHA];
            let mut curr = bits.bits(5)? as i32;
            for length in lengths.iter_mut().take(alpha_size) {
                loop {
                    if !(1..=20).contains(&curr) {
                        return Err(Stop::Bad);
                    }
                    if !bits.bit()? {
                        break;
                    }
                    if bits.bit()? {
                        curr -= 1;
                    } else {
                        curr += 1;
                    }
                }
                *length = curr as u8;
            }
            *table = make_table(&lengths[..alpha_size], &mut self.perm[t]);
        }

        Ok(Some(Partial {
            stored_crc,
            randomised,
            orig_ptr,
            n_in_use,
            selectors,
            tables,
            unzftab: [0; 256],
            mtf: std::array::from_fn(|i| i as u8),
            tt: Vec::new(),
            group_no: -1,
            group_pos: 0,
            group: 0,
            run: None,
        }))
    }

    /// The block's symbols from where they stopped, one whole symbol at a time (libbzip2 keeps its place the same
    /// way), then the block itself once its last symbol is read.
    fn symbols(&mut self, input: &[u8]) -> Step<Pending> {
        let part = self.partial.as_mut().expect("a block being read");
        let eob = (part.n_in_use + 1) as i32;
        let nblock_max = 100_000 * self.level as usize;
        loop {
            let mut bits = Bits {
                data: input,
                pos: self.bit,
            };
            // one symbol (GET_MTF_VAL), kept only when all of it is there
            let (mut group_no, mut group_pos, mut group) = (part.group_no, part.group_pos, part.group);
            if group_pos == 0 {
                group_no += 1;
                if group_no as usize >= part.selectors.len() {
                    return Err(Stop::Bad);
                }
                group_pos = GROUP_SIZE;
                group = usize::from(part.selectors[group_no as usize]);
            }
            group_pos -= 1;
            let table = &part.tables[group];
            let mut zn = table.min_len;
            let mut zvec = bits.bits(zn)? as i32;
            loop {
                if zn > 20 {
                    return Err(Stop::Bad);
                }
                if zvec <= table.limit[zn as usize] {
                    break;
                }
                zn += 1;
                zvec = (zvec << 1) | i32::from(bits.bit()?);
            }
            let index = zvec - table.base[zn as usize];
            if !(0..MAX_ALPHA as i32).contains(&index) {
                return Err(Stop::Bad);
            }
            let next = self.perm[group][index as usize];
            (part.group_no, part.group_pos, part.group) = (group_no, group_pos, group);
            self.bit = bits.pos;

            // a run of RUNA and RUNB ends at the first other symbol
            if let Some((mut es, n)) = part.run {
                if next == 0 || next == 1 {
                    if n >= 2 * 1024 * 1024 {
                        return Err(Stop::Bad);
                    }
                    es += if next == 0 { n } else { 2 * n };
                    part.run = Some((es, n * 2));
                    continue;
                }
                part.run = None;
                es += 1;
                let uc = self.seq_to_unseq[usize::from(part.mtf[0])];
                part.unzftab[usize::from(uc)] += es;
                while es > 0 {
                    if part.tt.len() >= nblock_max {
                        return Err(Stop::Bad);
                    }
                    part.tt.push(u32::from(uc));
                    es -= 1;
                }
            }
            if next == eob {
                break;
            }
            if next == 0 || next == 1 {
                part.run = Some((-1 + if next == 0 { 1 } else { 2 }, 2));
                continue;
            }
            if part.tt.len() >= nblock_max {
                return Err(Stop::Bad);
            }
            // a symbol past the ones in use can only come from a damaged table (libbzip2 reads past its list)
            let nn = usize::try_from(next - 1).map_err(|_| Stop::Bad)?;
            if nn >= 256 {
                return Err(Stop::Bad);
            }
            let uc = part.mtf[nn];
            part.mtf.copy_within(0..nn, 1);
            part.mtf[0] = uc;
            let byte = self.seq_to_unseq[usize::from(uc)];
            part.unzftab[usize::from(byte)] += 1;
            part.tt.push(u32::from(byte));
        }
        let mut part = self.partial.take().expect("a block being read");
        let nblock = part.tt.len();
        if part.orig_ptr >= nblock {
            return Err(Stop::Bad);
        }

        // the inverse Burrows-Wheeler transform
        let mut cftab = [0usize; 257];
        for i in 1..=256 {
            cftab[i] = cftab[i - 1] + part.unzftab[i - 1] as usize;
        }
        let tt = &mut part.tt;
        for i in 0..nblock {
            let uc = (tt[i] & 0xff) as usize;
            tt[cftab[uc]] |= (i as u32) << 8;
            cftab[uc] += 1;
        }
        let (data, corrupt) = un_rle(tt, part.orig_ptr, part.randomised);
        let mut crc = 0xFFFF_FFFFu32;
        for &byte in &data {
            crc = (crc << 8) ^ CRC_TABLE[((crc >> 24) as u8 ^ byte) as usize];
        }
        Ok(Pending {
            data,
            given: 0,
            bad: corrupt || !crc != part.stored_crc,
            crc: !crc,
        })
    }
}

/// libbzip2's hbCreateDecodeTables; `perm` keeps what is past this table's symbols, as libbzip2's state does.
fn make_table(lengths: &[u8], perm: &mut [i32; MAX_ALPHA]) -> Table {
    let min_len = u32::from(*lengths.iter().min().expect("symbols"));
    let max_len = u32::from(*lengths.iter().max().expect("symbols"));
    let mut pp = 0;
    for i in min_len..=max_len {
        for (j, &length) in lengths.iter().enumerate() {
            if u32::from(length) == i {
                perm[pp] = j as i32;
                pp += 1;
            }
        }
    }
    let mut base = [0i32; MAX_CODE_LEN];
    for &length in lengths {
        base[usize::from(length) + 1] += 1;
    }
    for i in 1..MAX_CODE_LEN {
        base[i] += base[i - 1];
    }
    let mut limit = [0i32; MAX_CODE_LEN];
    let mut vec = 0i32;
    for i in min_len as usize..=max_len as usize {
        vec += base[i + 1] - base[i];
        limit[i] = vec - 1;
        vec <<= 1;
    }
    for i in min_len as usize + 1..=max_len as usize {
        base[i] = ((limit[i - 1] + 1) << 1) - base[i];
    }
    Table { limit, base, min_len }
}

/// The bytes of a block from its transform (`tt`, as libbzip2 leaves it): the runs of four equal bytes and a count
/// undone, randomised blocks unmasked; true where libbzip2 finds the block damaged (after what it gave out).
fn un_rle(tt: &[u32], orig_ptr: usize, randomised: bool) -> (Vec<u8>, bool) {
    let nblock = tt.len();
    let mut t_pos = (tt[orig_ptr] >> 8) as usize;
    let (mut r_n_to_go, mut r_t_pos) = (0u16, 0usize);
    let mut get = || -> Option<u8> {
        let next = *tt.get(t_pos)?;
        let mut byte = (next & 0xff) as u8;
        t_pos = (next >> 8) as usize;
        if randomised {
            if r_n_to_go == 0 {
                r_n_to_go = R_NUMS[r_t_pos];
                r_t_pos = (r_t_pos + 1) % 512;
            }
            r_n_to_go -= 1;
            byte ^= u8::from(r_n_to_go == 1);
        }
        Some(byte)
    };
    let mut out = Vec::with_capacity(nblock);
    match un_rle_into(&mut out, &mut get, nblock) {
        Some(()) => (out, false),
        None => (out, true),
    }
}

/// libbzip2's unRLE_obuf_to_output loop; None where the block is damaged.
fn un_rle_into(out: &mut Vec<u8>, get: &mut impl FnMut() -> Option<u8>, nblock: usize) -> Option<()> {
    let end = nblock + 1;
    let mut k0 = get()?;
    let mut used = 1usize;
    let (mut out_len, mut out_ch) = (0usize, 0u8);
    loop {
        out.extend(std::iter::repeat_n(out_ch, out_len));
        if used == end {
            return Some(());
        }
        if used > end {
            return None;
        }
        out_len = 1;
        out_ch = k0;
        let mut k1 = get()?;
        used += 1;
        if used == end {
            continue;
        }
        if k1 != k0 {
            k0 = k1;
            continue;
        }
        out_len = 2;
        k1 = get()?;
        used += 1;
        if used == end {
            continue;
        }
        if k1 != k0 {
            k0 = k1;
            continue;
        }
        out_len = 3;
        k1 = get()?;
        used += 1;
        if used == end {
            continue;
        }
        if k1 != k0 {
            k0 = k1;
            continue;
        }
        k1 = get()?;
        used += 1;
        out_len = usize::from(k1) + 4;
        k0 = get()?;
        used += 1;
    }
}
