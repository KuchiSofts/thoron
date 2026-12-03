// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! xz, the compression of Linux packages: the portable `.tar.xz`, and the `control.tar.xz` and `data.tar.xz` of
//! a `.deb`.
//!
//! Reading is this module's own decoder of the .xz format (version 1.2.1 of its specification) with the LZMA2
//! filter, the one liblzma and Python's `lzma` write. It reads as Python's `lzma` does: the first stream, then
//! the streams that follow while they are streams (other bytes after one end the data; the start of a stream
//! header cut short is an error); every check (CRC32, CRC64, SHA-256) and every size is verified, and the errors
//! carry Python's messages. Unlike Python, which ignores an error in a later stream, damage there is an error
//! too. The other filters (BCJ, Delta) and the older `.lzma` format are refused: nothing of Thoron's uses them.
//!
//! Writing goes through the system's own encoder, liblzma, which is what Python's `lzma` uses too: Windows' own
//! `tar.exe` (bsdtar, in System32 since Windows 10 1803) in its raw format, or `xz -T1` on Linux. For the same
//! preset they write the bytes `lzma.compress(data, preset=n)` writes (one block, CRC64), so an archive made by
//! the Rust tools is the one the Python tools made.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::deflate::crc32;
use crate::sha256::Sha256;

/// Why xz data could not be read.
#[derive(Debug)]
pub enum Error {
    /// Not xz.
    Format,
    /// Damaged: a check or a size that does not match, or data LZMA2 cannot have.
    Data,
    /// A filter or flag this decoder does not know.
    Options,
    /// The data ends inside a stream.
    Truncated,
    Io(io::Error),
}

impl fmt::Display for Error {
    /// Python's messages (`lzma.LZMAError`; `Truncated` as `lzma.decompress` says it).
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Format => f.write_str("Input format not supported by decoder"),
            Error::Data => f.write_str("Corrupt input data"),
            Error::Options => f.write_str("Invalid or unsupported options"),
            Error::Truncated => f.write_str(TRUNCATED_DATA),
            Error::Io(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

const TRUNCATED_DATA: &str = "Compressed data ended before the end-of-stream marker was reached";
/// What Python's `lzma.LZMAFile` says (an EOFError) where `lzma.decompress` says TRUNCATED_DATA.
pub const TRUNCATED_FILE: &str = "Compressed file ended before the end-of-stream marker was reached";

impl From<Error> for io::Error {
    /// For reads through `Decoder`: InvalidData with Python's message, UnexpectedEof with TRUNCATED_FILE.
    fn from(error: Error) -> io::Error {
        match error {
            Error::Io(error) => error,
            Error::Truncated => io::Error::new(io::ErrorKind::UnexpectedEof, TRUNCATED_FILE),
            other => io::Error::new(io::ErrorKind::InvalidData, other.to_string()),
        }
    }
}

/// `data` uncompressed, as Python's `lzma.decompress(data)` gives it.
pub fn decompress(data: &[u8]) -> Result<Vec<u8>, Error> {
    let mut decoder = Decoder::new(data);
    let mut out = Vec::new();
    while decoder.fill()? {
        let (first, second) = decoder.window.last(decoder.unread);
        out.extend_from_slice(first);
        out.extend_from_slice(second);
        decoder.unread = 0;
    }
    Ok(out)
}

// --- checks --------------------------------------------------------------------------------------------------

const fn crc_table64() -> [u64; 256] {
    let mut table = [0u64; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u64;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xc96c_5795_d787_0f42 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

static CRC64: [u64; 256] = crc_table64();

/// CRC-64 (ECMA-182, as xz computes it) of `data`, continuing from `crc` (0 to start).
pub fn crc64(crc: u64, data: &[u8]) -> u64 {
    let mut c = !crc;
    for &byte in data {
        c = CRC64[((c ^ u64::from(byte)) & 0xff) as usize] ^ (c >> 8);
    }
    !c
}

/// The check a stream keeps of each block's uncompressed data.
enum Check {
    None,
    Crc32(u32),
    Crc64(u64),
    Sha256(Box<Sha256>),
    /// An ID the format reserves (for checks not defined yet): its bytes are skipped, as liblzma skips them.
    Unknown(usize),
}

impl Check {
    fn new(id: u8) -> Check {
        match id {
            0 => Check::None,
            1 => Check::Crc32(0),
            4 => Check::Crc64(0),
            10 => Check::Sha256(Box::default()),
            other => Check::Unknown([0, 4, 4, 4, 8, 8, 8, 16, 16, 16, 32, 32, 32, 64, 64, 64][other as usize]),
        }
    }

    fn update(&mut self, data: &[u8]) {
        match self {
            Check::Crc32(crc) => *crc = crc32(data, *crc),
            Check::Crc64(crc) => *crc = crc64(*crc, data),
            Check::Sha256(hasher) => hasher.update(data),
            Check::None | Check::Unknown(_) => {}
        }
    }

    fn size(&self) -> usize {
        match self {
            Check::None => 0,
            Check::Crc32(_) => 4,
            Check::Crc64(_) => 8,
            Check::Sha256(_) => 32,
            Check::Unknown(size) => *size,
        }
    }

    /// Whether `stored` (the bytes after the block) is this check's value.
    fn matches(self, stored: &[u8]) -> bool {
        match self {
            Check::None | Check::Unknown(_) => true,
            Check::Crc32(crc) => stored == crc.to_le_bytes(),
            Check::Crc64(crc) => stored == crc.to_le_bytes(),
            Check::Sha256(hasher) => stored == hasher.finish(),
        }
    }
}

// --- LZMA ----------------------------------------------------------------------------------------------------

/// The uncompressed size of an LZMA2 chunk at most.
const CHUNK_MAX: usize = 1 << 21;
const STATES: usize = 12;
const POS_STATES: usize = 16;
const PROB_START: u16 = 1 << 10;

/// The range decoder of one LZMA chunk, all of whose bytes are in memory.
struct Range<'a> {
    data: &'a [u8],
    at: usize,
    range: u32,
    code: u32,
}

impl<'a> Range<'a> {
    fn new(data: &'a [u8]) -> Result<Range<'a>, Error> {
        if data.len() < 5 || data[0] != 0 {
            return Err(Error::Data);
        }
        Ok(Range {
            data,
            at: 5,
            range: u32::MAX,
            code: u32::from_be_bytes([data[1], data[2], data[3], data[4]]),
        })
    }

    /// Reading past the chunk gives zeros; `finished` then says the chunk was damaged.
    #[inline(always)]
    fn normalize(&mut self) {
        if self.range < 1 << 24 {
            self.range <<= 8;
            self.code = (self.code << 8) | u32::from(self.data.get(self.at).copied().unwrap_or(0));
            self.at += 1;
        }
    }

    /// Whether the chunk ended where the encoder ended it: every byte read, and nothing left in the code.
    fn finished(&mut self) -> bool {
        self.normalize();
        self.at == self.data.len() && self.code == 0
    }

    #[inline(always)]
    fn bit(&mut self, prob: &mut u16) -> usize {
        self.normalize();
        let bound = (self.range >> 11) * u32::from(*prob);
        if self.code < bound {
            self.range = bound;
            *prob += ((1 << 11) - *prob) >> 5;
            0
        } else {
            self.range -= bound;
            self.code -= bound;
            *prob -= *prob >> 5;
            1
        }
    }

    /// A symbol of a bit tree of `limit` leaves; the result is in limit..2*limit.
    #[inline(always)]
    fn tree(&mut self, probs: &mut [u16], limit: usize) -> usize {
        let mut symbol = 1;
        while symbol < limit {
            symbol = (symbol << 1) | self.bit(&mut probs[symbol]);
        }
        symbol
    }

    /// `bits` bits, lowest first, of the tree whose node `n` is `probs[base + n - 1]`.
    fn reverse(&mut self, probs: &mut [u16], base: usize, bits: u32) -> u32 {
        let mut symbol = 1;
        let mut out = 0;
        for i in 0..bits {
            let bit = self.bit(&mut probs[base + symbol - 1]);
            symbol = (symbol << 1) | bit;
            out |= (bit as u32) << i;
        }
        out
    }

    /// `bits` bits of even odds, highest first.
    fn direct(&mut self, bits: u32) -> u32 {
        let mut out = 0u32;
        for _ in 0..bits {
            self.normalize();
            self.range >>= 1;
            self.code = self.code.wrapping_sub(self.range);
            let mask = 0u32.wrapping_sub(self.code >> 31);
            self.code = self.code.wrapping_add(self.range & mask);
            out = (out << 1).wrapping_add(mask.wrapping_add(1));
        }
        out
    }
}

/// The decoded data: the dictionary that matches copy from, and the newest chunk's bytes, not read yet.
struct Window {
    buf: Vec<u8>,
    /// What `buf` grows to before it wraps: the dictionary plus a chunk.
    size: usize,
    pos: usize,
    /// Bytes a match may reach back to (at most the dictionary).
    full: usize,
    dict: usize,
    /// Bytes since the dictionary was reset: the position the literal and match contexts count with.
    total: u64,
}

impl Window {
    fn new() -> Window {
        Window {
            buf: Vec::new(),
            size: 0,
            pos: 0,
            full: 0,
            dict: 0,
            total: 0,
        }
    }

    /// A new dictionary of `dict` bytes (memory is taken as the data needs it, up to `dict` and a chunk).
    fn reset(&mut self, dict: usize) {
        self.dict = dict;
        self.size = dict.saturating_add(CHUNK_MAX);
        self.buf.clear();
        self.pos = 0;
        self.full = 0;
        self.total = 0;
    }

    fn make_room(&mut self) {
        if self.buf.len() < self.size {
            let grown = (self.buf.len() * 2).max(1 << 16).min(self.size);
            self.buf.resize(grown, 0);
        } else {
            self.pos = 0;
        }
    }

    /// The byte `distance + 1` bytes back.
    #[inline(always)]
    fn get(&self, distance: usize) -> u8 {
        let at = if self.pos > distance {
            self.pos - distance - 1
        } else {
            self.pos + self.buf.len() - distance - 1
        };
        self.buf[at]
    }

    #[inline(always)]
    fn put(&mut self, byte: u8) {
        if self.pos == self.buf.len() {
            self.make_room();
        }
        self.buf[self.pos] = byte;
        self.pos += 1;
        self.total += 1;
        if self.full < self.dict {
            self.full += 1;
        }
    }

    fn put_slice(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            if self.pos == self.buf.len() {
                self.make_room();
            }
            let n = data.len().min(self.buf.len() - self.pos);
            self.buf[self.pos..self.pos + n].copy_from_slice(&data[..n]);
            self.advance(n);
            data = &data[n..];
        }
    }

    fn advance(&mut self, n: usize) {
        self.pos += n;
        self.total += n as u64;
        self.full = (self.full + n).min(self.dict);
    }

    /// Copies `length` bytes from `distance + 1` bytes back (`distance` < `full`).
    fn repeat(&mut self, distance: usize, mut length: usize) {
        while length > 0 {
            if self.pos == self.buf.len() {
                self.make_room();
            }
            let from = if self.pos > distance {
                self.pos - distance - 1
            } else {
                self.pos + self.buf.len() - distance - 1
            };
            let n = length.min(self.buf.len() - self.pos).min(self.buf.len() - from);
            if from < self.pos && from + n > self.pos {
                // the copy reads what it writes: byte by byte, as LZ77 means it
                for i in 0..n {
                    self.buf[self.pos + i] = self.buf[from + i];
                }
            } else {
                self.buf.copy_within(from..from + n, self.pos);
            }
            self.advance(n);
            length -= n;
        }
    }

    /// The newest `n` bytes, in two pieces when they wrap around the end of `buf`.
    fn last(&self, n: usize) -> (&[u8], &[u8]) {
        if self.pos >= n {
            (&self.buf[self.pos - n..self.pos], &[])
        } else {
            let wrapped = n - self.pos;
            (&self.buf[self.buf.len() - wrapped..], &self.buf[..self.pos])
        }
    }
}

struct Lengths {
    choice: u16,
    choice2: u16,
    low: [[u16; 8]; POS_STATES],
    mid: [[u16; 8]; POS_STATES],
    high: [u16; 256],
}

impl Lengths {
    fn new() -> Lengths {
        Lengths {
            choice: PROB_START,
            choice2: PROB_START,
            low: [[PROB_START; 8]; POS_STATES],
            mid: [[PROB_START; 8]; POS_STATES],
            high: [PROB_START; 256],
        }
    }

    /// A match length, 2 to 273.
    fn decode(&mut self, rc: &mut Range, pos_state: usize) -> usize {
        if rc.bit(&mut self.choice) == 0 {
            2 + rc.tree(&mut self.low[pos_state], 8) - 8
        } else if rc.bit(&mut self.choice2) == 0 {
            2 + 8 + rc.tree(&mut self.mid[pos_state], 8) - 8
        } else {
            2 + 16 + rc.tree(&mut self.high, 256) - 256
        }
    }
}

/// The LZMA decoder's model: its properties, probabilities, state and the last four distances.
struct Lzma {
    lc: u32,
    lp: u32,
    pb: u32,
    literal: Vec<u16>,
    is_match: [u16; STATES * POS_STATES],
    is_rep: [u16; STATES],
    is_rep0: [u16; STATES],
    is_rep1: [u16; STATES],
    is_rep2: [u16; STATES],
    is_rep0_long: [u16; STATES * POS_STATES],
    dist_slot: [[u16; 64]; 4],
    dist_special: [u16; 114],
    dist_align: [u16; 16],
    match_len: Lengths,
    rep_len: Lengths,
    state: usize,
    reps: [u32; 4],
}

impl Lzma {
    fn new() -> Lzma {
        Lzma {
            lc: 0,
            lp: 0,
            pb: 0,
            literal: Vec::new(),
            is_match: [PROB_START; STATES * POS_STATES],
            is_rep: [PROB_START; STATES],
            is_rep0: [PROB_START; STATES],
            is_rep1: [PROB_START; STATES],
            is_rep2: [PROB_START; STATES],
            is_rep0_long: [PROB_START; STATES * POS_STATES],
            dist_slot: [[PROB_START; 64]; 4],
            dist_special: [PROB_START; 114],
            dist_align: [PROB_START; 16],
            match_len: Lengths::new(),
            rep_len: Lengths::new(),
            state: 0,
            reps: [0; 4],
        }
    }

    /// lc, lp and pb from an LZMA2 properties byte (lc + lp at most 4, as LZMA2 wants).
    fn set_properties(&mut self, byte: u8) -> Result<(), Error> {
        if byte >= 9 * 5 * 5 {
            return Err(Error::Data);
        }
        let (lc, lp, pb) = (u32::from(byte % 9), u32::from(byte / 9 % 5), u32::from(byte / 45));
        if lc + lp > 4 {
            return Err(Error::Data);
        }
        (self.lc, self.lp, self.pb) = (lc, lp, pb);
        Ok(())
    }

    /// Every probability back to even odds, the state and distances to their start (the properties stay).
    fn reset(&mut self) {
        self.literal.clear();
        self.literal.resize(0x300 << (self.lc + self.lp), PROB_START);
        self.is_match.fill(PROB_START);
        self.is_rep.fill(PROB_START);
        self.is_rep0.fill(PROB_START);
        self.is_rep1.fill(PROB_START);
        self.is_rep2.fill(PROB_START);
        self.is_rep0_long.fill(PROB_START);
        self.dist_slot = [[PROB_START; 64]; 4];
        self.dist_special.fill(PROB_START);
        self.dist_align.fill(PROB_START);
        self.match_len = Lengths::new();
        self.rep_len = Lengths::new();
        self.state = 0;
        self.reps = [0; 4];
    }

    /// One LZMA chunk: `data` (its compressed bytes) decoded into `window`, `size` bytes.
    fn decode(&mut self, window: &mut Window, data: &[u8], size: usize) -> Result<(), Error> {
        let mut rc = Range::new(data)?;
        let pb_mask = (1usize << self.pb) - 1;
        let lp_mask = (1usize << self.lp) - 1;
        let lc = self.lc;
        let end = window.total + size as u64;
        while window.total < end {
            let pos = window.total as usize;
            let pos_state = pos & pb_mask;
            let state = self.state;
            if rc.bit(&mut self.is_match[state * POS_STATES + pos_state]) == 0 {
                let previous = if window.full > 0 { usize::from(window.get(0)) } else { 0 };
                let base = 0x300 * (((pos & lp_mask) << lc) + (previous >> (8 - lc)));
                let probs = &mut self.literal[base..base + 0x300];
                let symbol = if state < 7 {
                    rc.tree(probs, 0x100)
                } else {
                    // a literal after a match: the byte at the match's distance guides the first bits
                    let distance = self.reps[0] as usize;
                    let mut match_byte = if distance < window.full {
                        usize::from(window.get(distance)) << 1
                    } else {
                        0
                    };
                    let mut offset = 0x100;
                    let mut symbol = 1;
                    while symbol < 0x100 {
                        let match_bit = match_byte & offset;
                        match_byte <<= 1;
                        if rc.bit(&mut probs[offset + match_bit + symbol]) == 1 {
                            symbol = (symbol << 1) | 1;
                            offset = match_bit;
                        } else {
                            symbol <<= 1;
                            offset &= !match_bit;
                        }
                    }
                    symbol
                };
                window.put(symbol as u8);
                self.state = match state {
                    0..=3 => 0,
                    4..=9 => state - 3,
                    _ => state - 6,
                };
                continue;
            }
            let length;
            if rc.bit(&mut self.is_rep[state]) == 0 {
                self.state = if state < 7 { 7 } else { 10 };
                length = self.match_len.decode(&mut rc, pos_state);
                let slot = rc.tree(&mut self.dist_slot[(length - 2).min(3)], 64) as u32 - 64;
                let distance = if slot < 4 {
                    slot
                } else {
                    let bits = (slot >> 1) - 1;
                    let base = (2 | (slot & 1)) << bits;
                    if slot < 14 {
                        base + rc.reverse(&mut self.dist_special, (base - slot) as usize, bits)
                    } else {
                        base + (rc.direct(bits - 4) << 4) + rc.reverse(&mut self.dist_align, 1, 4)
                    }
                };
                // u32::MAX is the end marker, which LZMA2 has no use for: like any distance too far, damage
                self.reps = [distance, self.reps[0], self.reps[1], self.reps[2]];
            } else {
                if rc.bit(&mut self.is_rep0[state]) == 0 {
                    if rc.bit(&mut self.is_rep0_long[state * POS_STATES + pos_state]) == 0 {
                        // one byte from the last distance
                        self.state = if state < 7 { 9 } else { 11 };
                        let distance = self.reps[0] as usize;
                        if distance >= window.full {
                            return Err(Error::Data);
                        }
                        window.put(window.get(distance));
                        continue;
                    }
                } else {
                    let distance;
                    if rc.bit(&mut self.is_rep1[state]) == 0 {
                        distance = self.reps[1];
                    } else {
                        if rc.bit(&mut self.is_rep2[state]) == 0 {
                            distance = self.reps[2];
                        } else {
                            distance = self.reps[3];
                            self.reps[3] = self.reps[2];
                        }
                        self.reps[2] = self.reps[1];
                    }
                    self.reps[1] = self.reps[0];
                    self.reps[0] = distance;
                }
                self.state = if state < 7 { 8 } else { 11 };
                length = self.rep_len.decode(&mut rc, pos_state);
            }
            let distance = self.reps[0] as usize;
            if distance >= window.full || length as u64 > end - window.total {
                return Err(Error::Data);
            }
            window.repeat(distance, length);
        }
        if !rc.finished() {
            return Err(Error::Data);
        }
        Ok(())
    }
}

// --- the .xz container ---------------------------------------------------------------------------------------

const HEADER_MAGIC: [u8; 6] = [0xfd, b'7', b'z', b'X', b'Z', 0];
const FOOTER_MAGIC: [u8; 2] = *b"YZ";
const LZMA2: u64 = 0x21;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    /// Before the first stream's header.
    First,
    /// After a stream: another one, or the end.
    Next,
    Block,
    Chunks,
    Done,
    Failed,
}

struct Block {
    header_size: u64,
    compressed: u64,
    uncompressed: u64,
    said_compressed: Option<u64>,
    said_uncompressed: Option<u64>,
    check: Check,
}

/// Reads xz data from `R` and gives it uncompressed, as Python's `lzma.open(path, "rb")` does.
pub struct Decoder<R: Read> {
    input: BufReader<R>,
    stage: Stage,
    flags: [u8; 2],
    lzma: Box<Lzma>,
    window: Window,
    need_dict_reset: bool,
    need_properties: bool,
    block: Option<Block>,
    /// (unpadded size, uncompressed size) of each block of the stream, for its index.
    records: Vec<(u64, u64)>,
    chunk: Vec<u8>,
    /// The newest bytes of `window` not read yet.
    unread: usize,
}

impl<R: Read> Decoder<R> {
    pub fn new(input: R) -> Decoder<R> {
        Decoder {
            input: BufReader::with_capacity(1 << 16, input),
            stage: Stage::First,
            flags: [0; 2],
            lzma: Box::new(Lzma::new()),
            window: Window::new(),
            need_dict_reset: true,
            need_properties: true,
            block: None,
            records: Vec::new(),
            chunk: Vec::new(),
            unread: 0,
        }
    }

    fn exact(&mut self, buf: &mut [u8]) -> Result<(), Error> {
        self.input.read_exact(buf).map_err(|error| match error.kind() {
            io::ErrorKind::UnexpectedEof => Error::Truncated,
            _ => Error::Io(error),
        })
    }

    fn byte(&mut self) -> Result<u8, Error> {
        let mut one = [0u8];
        self.exact(&mut one)?;
        Ok(one[0])
    }

    /// Up to `buf.len()` bytes: fewer only at the end of the input.
    fn some(&mut self, buf: &mut [u8]) -> Result<usize, Error> {
        let mut got = 0;
        while got < buf.len() {
            match self.input.read(&mut buf[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(Error::Io(error)),
            }
        }
        Ok(got)
    }

    /// Decodes until there are new bytes to read (true) or the data ends (false).
    fn fill(&mut self) -> Result<bool, Error> {
        let result = self.fill_inner();
        if result.is_err() {
            self.stage = Stage::Failed;
        }
        result
    }

    fn fill_inner(&mut self) -> Result<bool, Error> {
        loop {
            match self.stage {
                Stage::First | Stage::Next => {
                    if !self.stream_header()? {
                        self.stage = Stage::Done;
                        return Ok(false);
                    }
                    self.stage = Stage::Block;
                }
                Stage::Block => self.block_header()?,
                Stage::Chunks => {
                    if self.chunk()? {
                        return Ok(true);
                    }
                }
                Stage::Done => return Ok(false),
                Stage::Failed => return Err(Error::Data),
            }
        }
    }

    /// Reads a stream header. After the first stream, 12 bytes that are not a good header end the data (false):
    /// Python ignores liblzma's error on them. Fewer bytes that start as a header does (0xFD) are a stream cut
    /// short, as in Python (liblzma waits for all 12 before it judges them). Unlike Python, which ignores an
    /// error anywhere in a later stream (`lzma.decompress` hands all the rest to one call), damage after a good
    /// header is an error here: a damaged package is not passed as good.
    fn stream_header(&mut self) -> Result<bool, Error> {
        let first = self.stage == Stage::First;
        let mut header = [0u8; 12];
        let got = self.some(&mut header)?;
        let magic = header[..got.min(6)] == HEADER_MAGIC[..got.min(6)];
        if !first {
            if (1..12).contains(&got) && header[0] == HEADER_MAGIC[0] {
                return Err(Error::Truncated);
            }
            let good = got == 12
                && magic
                && crc32(&header[6..8], 0).to_le_bytes() == header[8..12]
                && header[6] == 0
                && header[7] & 0xf0 == 0;
            if good {
                self.flags = [header[6], header[7]];
            }
            return Ok(good);
        }
        if !magic {
            return Err(Error::Format);
        }
        if got < 12 {
            return Err(Error::Truncated);
        }
        if crc32(&header[6..8], 0).to_le_bytes() != header[8..12] {
            return Err(Error::Data);
        }
        if header[6] != 0 || header[7] & 0xf0 != 0 {
            return Err(Error::Options);
        }
        self.flags = [header[6], header[7]];
        Ok(true)
    }

    /// A block header (a new block), or the index and footer that end the stream.
    fn block_header(&mut self) -> Result<(), Error> {
        let size_byte = self.byte()?;
        if size_byte == 0 {
            return self.index();
        }
        let size = (usize::from(size_byte) + 1) * 4;
        let mut header = vec![0u8; size];
        header[0] = size_byte;
        self.exact(&mut header[1..])?;
        if crc32(&header[..size - 4], 0).to_le_bytes() != header[size - 4..] {
            return Err(Error::Data);
        }
        let flags = header[1];
        if flags & 0x3c != 0 {
            return Err(Error::Options);
        }
        let mut fields = &header[2..size - 4];
        let said_compressed = if flags & 0x40 != 0 {
            Some(varint(&mut fields)?)
        } else {
            None
        };
        let said_uncompressed = if flags & 0x80 != 0 {
            Some(varint(&mut fields)?)
        } else {
            None
        };
        let filters = (flags & 3) + 1;
        let mut dict = 0;
        for index in 0..filters {
            let id = varint(&mut fields)?;
            let size = varint(&mut fields)? as usize;
            if fields.len() < size {
                return Err(Error::Data);
            }
            let (properties, rest) = fields.split_at(size);
            fields = rest;
            // LZMA2 alone: the other filters (BCJ, Delta) go before it, and Thoron's files have none
            if id != LZMA2 || index + 1 != filters || size != 1 || properties[0] > 40 {
                return Err(Error::Options);
            }
            dict = match properties[0] {
                40 => u32::MAX as usize,
                byte => (2 | (byte as usize & 1)) << (byte / 2 + 11),
            };
        }
        if fields.iter().any(|&byte| byte != 0) {
            return Err(Error::Options);
        }
        self.window.reset(dict);
        self.need_dict_reset = true;
        self.need_properties = true;
        self.block = Some(Block {
            header_size: size as u64,
            compressed: 0,
            uncompressed: 0,
            said_compressed,
            said_uncompressed,
            check: Check::new(self.flags[1]),
        });
        self.stage = Stage::Chunks;
        Ok(())
    }

    /// The next LZMA2 chunk of the block: true when it gave bytes, false when the block ended.
    fn chunk(&mut self) -> Result<bool, Error> {
        let control = self.byte()?;
        if control == 0 {
            self.end_block()?;
            return Ok(false);
        }
        if control >= 0xe0 || control == 0x01 {
            self.need_properties = true;
            self.need_dict_reset = false;
            let dict = self.window.dict;
            self.window.reset(dict);
        } else if self.need_dict_reset {
            return Err(Error::Data);
        }
        let (size, read) = if control >= 0x80 {
            let mut sizes = [0u8; 4];
            self.exact(&mut sizes)?;
            let size =
                ((usize::from(control) & 0x1f) << 16) + usize::from(u16::from_be_bytes([sizes[0], sizes[1]])) + 1;
            let packed = usize::from(u16::from_be_bytes([sizes[2], sizes[3]])) + 1;
            let mut read = 5;
            if control >= 0xc0 {
                let properties = self.byte()?;
                read += 1;
                self.lzma.set_properties(properties)?;
                self.need_properties = false;
                self.lzma.reset();
            } else if self.need_properties {
                return Err(Error::Data);
            } else if control >= 0xa0 {
                self.lzma.reset();
            }
            let mut chunk = std::mem::take(&mut self.chunk);
            chunk.resize(packed, 0);
            let result = self
                .exact(&mut chunk)
                .and_then(|()| self.lzma.decode(&mut self.window, &chunk, size));
            self.chunk = chunk;
            result?;
            (size, read + packed)
        } else {
            if control > 2 {
                return Err(Error::Data);
            }
            let mut sizes = [0u8; 2];
            self.exact(&mut sizes)?;
            let size = usize::from(u16::from_be_bytes(sizes)) + 1;
            let mut chunk = std::mem::take(&mut self.chunk);
            chunk.resize(size, 0);
            let result = self.exact(&mut chunk);
            if result.is_ok() {
                self.window.put_slice(&chunk);
            }
            self.chunk = chunk;
            result?;
            (size, 3 + size)
        };
        let block = self.block.as_mut().expect("a block is open");
        let (first, second) = self.window.last(size);
        block.check.update(first);
        block.check.update(second);
        block.compressed += read as u64;
        block.uncompressed += size as u64;
        if block.said_uncompressed.is_some_and(|said| block.uncompressed > said)
            || block.said_compressed.is_some_and(|said| block.compressed > said)
        {
            return Err(Error::Data);
        }
        self.unread = size;
        Ok(true)
    }

    fn end_block(&mut self) -> Result<(), Error> {
        let mut block = self.block.take().expect("a block is open");
        block.compressed += 1;
        if block.said_compressed.is_some_and(|said| said != block.compressed)
            || block.said_uncompressed.is_some_and(|said| said != block.uncompressed)
        {
            return Err(Error::Data);
        }
        let mut padding = (block.header_size + block.compressed) % 4;
        while padding != 0 && padding < 4 {
            if self.byte()? != 0 {
                return Err(Error::Data);
            }
            padding += 1;
        }
        let check_size = block.check.size();
        let mut stored = vec![0u8; check_size];
        self.exact(&mut stored)?;
        if !block.check.matches(&stored) {
            return Err(Error::Data);
        }
        self.records.push((
            block.header_size + block.compressed + check_size as u64,
            block.uncompressed,
        ));
        self.stage = Stage::Block;
        Ok(())
    }

    /// The stream's index (its indicator byte read already) and footer: both must agree with the blocks read.
    fn index(&mut self) -> Result<(), Error> {
        let mut bytes = vec![0u8];
        let count = self.index_varint(&mut bytes)?;
        if count != self.records.len() as u64 {
            return Err(Error::Data);
        }
        for i in 0..self.records.len() {
            let unpadded = self.index_varint(&mut bytes)?;
            let uncompressed = self.index_varint(&mut bytes)?;
            if (unpadded, uncompressed) != self.records[i] {
                return Err(Error::Data);
            }
        }
        while bytes.len() % 4 != 0 {
            let byte = self.byte()?;
            if byte != 0 {
                return Err(Error::Data);
            }
            bytes.push(byte);
        }
        let mut stored = [0u8; 4];
        self.exact(&mut stored)?;
        if crc32(&bytes, 0).to_le_bytes() != stored {
            return Err(Error::Data);
        }
        let mut footer = [0u8; 12];
        self.exact(&mut footer)?;
        let backward = u64::from(u32::from_le_bytes([footer[4], footer[5], footer[6], footer[7]]));
        if crc32(&footer[4..10], 0).to_le_bytes() != footer[..4]
            || footer[10..] != FOOTER_MAGIC
            || footer[8..10] != self.flags
            || (backward + 1) * 4 != bytes.len() as u64 + 4
        {
            return Err(Error::Data);
        }
        self.records.clear();
        self.stage = Stage::Next;
        Ok(())
    }

    fn index_varint(&mut self, bytes: &mut Vec<u8>) -> Result<u64, Error> {
        let mut value = 0u64;
        for i in 0..9 {
            let byte = self.byte()?;
            bytes.push(byte);
            value |= u64::from(byte & 0x7f) << (7 * i);
            if byte & 0x80 == 0 {
                if byte == 0 && i > 0 {
                    return Err(Error::Data);
                }
                return Ok(value);
            }
        }
        Err(Error::Data)
    }
}

/// A variable-length integer of the format (7 bits a byte, the lowest first, at most 9 bytes, no zero bytes on
/// the end) from the front of `data`.
fn varint(data: &mut &[u8]) -> Result<u64, Error> {
    let mut value = 0u64;
    for i in 0..9 {
        let (&byte, rest) = data.split_first().ok_or(Error::Data)?;
        *data = rest;
        value |= u64::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            if byte == 0 && i > 0 {
                return Err(Error::Data);
            }
            return Ok(value);
        }
    }
    Err(Error::Data)
}

impl<R: Read> Read for Decoder<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.unread == 0 && !self.fill()? {
            return Ok(0);
        }
        let (first, second) = self.window.last(self.unread);
        let from_first = first.len().min(out.len());
        out[..from_first].copy_from_slice(&first[..from_first]);
        let from_second = second.len().min(out.len() - from_first);
        out[from_first..from_first + from_second].copy_from_slice(&second[..from_second]);
        let n = from_first + from_second;
        self.unread -= n;
        Ok(n)
    }
}

// --- writing, through the system's encoder ------------------------------------------------------------------

static TEMPORARY: AtomicU64 = AtomicU64::new(0);

fn temporary_name() -> String {
    format!(
        ".thoron-xz-{}-{}",
        std::process::id(),
        TEMPORARY.fetch_add(1, Ordering::Relaxed)
    )
}

/// Writes an .xz file as Python's `lzma.open(path, "wb", preset=n)` does. What is written goes to a temporary
/// file beside `path`; `finish` compresses it into `path` and removes it (dropped unfinished, it is removed).
pub struct Writer {
    file: Option<BufWriter<File>>,
    folder: PathBuf,
    plain: String,
    packed: String,
    target: PathBuf,
    preset: u32,
}

impl Writer {
    pub fn create(path: &Path, preset: u32) -> io::Result<Writer> {
        check_preset(preset)?;
        let folder = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let name = temporary_name();
        let file = File::create(folder.join(format!("{name}.tar")))?;
        Ok(Writer {
            file: Some(BufWriter::with_capacity(1 << 20, file)),
            folder,
            plain: format!("{name}.tar"),
            packed: format!("{name}.xz"),
            target: path.to_path_buf(),
            preset,
        })
    }

    pub fn finish(mut self) -> io::Result<()> {
        let file = self.file.take().expect("finish is called once");
        drop(file.into_inner().map_err(|error| error.into_error())?);
        encode(&self.folder, &self.plain, &self.packed, self.preset)?;
        fs::rename(self.folder.join(&self.packed), &self.target)
    }
}

impl Write for Writer {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.file.as_mut().expect("not finished").write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.as_mut().expect("not finished").flush()
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.file = None;
        let _ = fs::remove_file(self.folder.join(&self.plain));
        let _ = fs::remove_file(self.folder.join(&self.packed));
    }
}

/// `data` compressed, the bytes Python's `lzma.compress(data, preset=preset)` gives.
pub fn compress(data: &[u8], preset: u32) -> io::Result<Vec<u8>> {
    check_preset(preset)?;
    let folder = std::env::temp_dir().join(temporary_name());
    fs::create_dir(&folder)?;
    let result = fs::write(folder.join("data.tar"), data)
        .and_then(|()| encode(&folder, "data.tar", "data.xz", preset))
        .and_then(|()| fs::read(folder.join("data.xz")));
    let _ = fs::remove_dir_all(&folder);
    result
}

fn check_preset(preset: u32) -> io::Result<()> {
    if preset > 9 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid compression preset: {preset}"),
        ));
    }
    Ok(())
}

/// Compresses `folder/plain` into `folder/packed` with the system's liblzma. The names are this module's own
/// (ASCII: Windows' tar.exe reads its arguments in the ANSI code page); the folder may be named in any letters.
fn encode(folder: &Path, plain: &str, packed: &str, preset: u32) -> io::Result<()> {
    let program = encoder()?;
    let mut command = Command::new(&program);
    command.current_dir(folder).stdin(Stdio::null()).stderr(Stdio::piped());
    if cfg!(windows) {
        let level = format!("xz:compression-level={preset}");
        command.args(["-c", "--format", "raw", "-J", "--options", &level, "-f", packed, plain]);
        command.stdout(Stdio::null());
    } else {
        command.args([
            "-z",
            "-c",
            "-T1",
            &format!("-{preset}"),
            "--format=xz",
            "--check=crc64",
            "--",
            plain,
        ]);
        command.stdout(File::create(folder.join(packed))?);
    }
    let done = command.output()?;
    if !done.status.success() {
        let _ = fs::remove_file(folder.join(packed));
        let said = String::from_utf8_lossy(&done.stderr);
        return Err(io::Error::other(format!(
            "{} could not compress ({}): {}",
            program.display(),
            done.status,
            said.trim()
        )));
    }
    Ok(())
}

#[cfg(windows)]
fn encoder() -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
    }
    let mut buffer = [0u16; 260];
    // SAFETY: the buffer is writable for the length given.
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if length == 0 || length >= buffer.len() {
        return Err(io::Error::last_os_error());
    }
    // System32's own tar.exe: never one found on PATH or in the current folder
    let tar = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length])).join("tar.exe");
    if !tar.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} is missing (Windows 10 1803 and later have it)", tar.display()),
        ));
    }
    Ok(tar)
}

#[cfg(not(windows))]
fn encoder() -> io::Result<PathBuf> {
    ["/usr/bin/xz", "/bin/xz"]
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "xz is not installed (the xz-utils package)"))
}

#[cfg(test)]
mod tests;
