// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! LZMA members of a ZIP archive read as Python's zipfile reads them: zipfile's own header (two version bytes and
//! the size of the properties), the properties (lc, lp, pb and the dictionary size), then a raw LZMA1 stream, read
//! as `lzma.LZMADecompressor(FORMAT_RAW, filters=[FILTER_LZMA1])` (liblzma) reads it: with or without the end
//! marker, a piece at a time, every symbol given out as soon as the input holds all of it, and the same refusals
//! (`_lzma.LZMAError: Corrupt input data`, `_lzma.LZMAError: Invalid or unsupported options`).

use crate::py::PyError;

const STATES: usize = 12;
const POS_STATES_MAX: usize = 16;
const IS_MATCH: usize = 0;
const IS_REP: usize = IS_MATCH + STATES * POS_STATES_MAX;
const IS_REP0: usize = IS_REP + STATES;
const IS_REP1: usize = IS_REP0 + STATES;
const IS_REP2: usize = IS_REP1 + STATES;
const IS_REP0_LONG: usize = IS_REP2 + STATES;
const DIST_SLOT: usize = IS_REP0_LONG + STATES * POS_STATES_MAX;
const DIST_SPECIAL: usize = DIST_SLOT + 4 * 64;
const ALIGN: usize = DIST_SPECIAL + 114;
const LEN_CODER: usize = 2 + 2 * POS_STATES_MAX * 8 + 256;
const MATCH_LEN: usize = ALIGN + 16;
const REP_LEN: usize = MATCH_LEN + LEN_CODER;
const LITERAL: usize = REP_LEN + LEN_CODER;

/// Why decoding stopped: the input ran out (the rest comes with the next piece) or the stream is damaged.
enum Stop {
    More,
    Bad,
}

type Step<T> = Result<T, Stop>;

fn corrupt() -> PyError {
    PyError::new("_lzma.LZMAError", "Corrupt input data")
}

fn bad_options() -> PyError {
    PyError::new("_lzma.LZMAError", "Invalid or unsupported options")
}

/// A raw LZMA1 decoder (liblzma's, with an unknown uncompressed size).
struct Lzma1 {
    lc: u32,
    lp: u32,
    pb: u32,
    /// The dictionary liblzma keeps: at least 4096 bytes, a multiple of 16.
    dict_size: u64,
    probs: Vec<u16>,
    state: usize,
    reps: [u32; 4],
    range: u32,
    code: u32,
    /// Bytes of the range coder's start still to read (the first must be 0).
    init_left: u32,
    input: Vec<u8>,
    in_pos: usize,
    /// The bytes given out so far that a match can still reach.
    hist: Vec<u8>,
    total: u64,
    /// The changes of a symbol not yet complete, undone when the input runs out in it.
    undo: Vec<(usize, u16)>,
    eof: bool,
}

impl Lzma1 {
    /// `lzma._decode_filter_properties(FILTER_LZMA1, props)` and the decoder it makes.
    fn new(props: &[u8]) -> Result<Lzma1, PyError> {
        if props.len() != 5 || props[0] > (4 * 5 + 4) * 9 + 8 {
            return Err(bad_options());
        }
        let byte = u32::from(props[0]);
        let pb = byte / (9 * 5);
        let lp = (byte - pb * 9 * 5) / 9;
        let lc = byte - pb * 9 * 5 - lp * 9;
        if lc + lp > 4 {
            return Err(bad_options());
        }
        let dict_size = u64::from(u32::from_le_bytes([props[1], props[2], props[3], props[4]])).max(4096);
        Ok(Lzma1 {
            lc,
            lp,
            pb,
            dict_size: (dict_size + 15) & !15,
            probs: vec![1024; LITERAL + (0x300 << (lc + lp))],
            state: 0,
            reps: [0; 4],
            range: 0xFFFF_FFFF,
            code: 0,
            init_left: 5,
            input: Vec::new(),
            in_pos: 0,
            hist: Vec::new(),
            total: 0,
            undo: Vec::new(),
            eof: false,
        })
    }

    fn decompress(&mut self, data: &[u8]) -> Result<Vec<u8>, PyError> {
        self.input.extend_from_slice(data);
        let mut out = Vec::new();
        let result = self.run(&mut out);
        self.input.drain(..self.in_pos);
        self.in_pos = 0;
        match result {
            Ok(()) | Err(Stop::More) => Ok(out),
            Err(Stop::Bad) => Err(corrupt()),
        }
    }

    fn run(&mut self, out: &mut Vec<u8>) -> Step<()> {
        while self.init_left > 0 {
            let Some(&byte) = self.input.get(self.in_pos) else {
                return Err(Stop::More);
            };
            if self.init_left == 5 && byte != 0 {
                return Err(Stop::Bad);
            }
            self.code = (self.code << 8) | u32::from(byte);
            self.in_pos += 1;
            self.init_left -= 1;
        }
        while !self.eof {
            let saved = (self.state, self.reps, self.range, self.code, self.in_pos);
            let mut bytes = Vec::new();
            match self.symbol(&mut bytes) {
                Ok(end) => {
                    self.undo.clear();
                    if end {
                        self.eof = true;
                        return Ok(());
                    }
                    for byte in bytes {
                        self.put(byte);
                        out.push(byte);
                    }
                }
                Err(Stop::More) => {
                    while let Some((i, value)) = self.undo.pop() {
                        self.probs[i] = value;
                    }
                    (self.state, self.reps, self.range, self.code, self.in_pos) = saved;
                    return Err(Stop::More);
                }
                Err(Stop::Bad) => return Err(Stop::Bad),
            }
        }
        Ok(())
    }

    fn put(&mut self, byte: u8) {
        self.hist.push(byte);
        self.total += 1;
        let keep = usize::try_from(self.dict_size).unwrap_or(usize::MAX);
        if self.hist.len() > keep.saturating_add(1 << 20) {
            let drop = self.hist.len() - keep;
            self.hist.drain(..drop);
        }
    }

    /// Bytes the dictionary holds (liblzma's `dict.full`).
    fn full(&self) -> u64 {
        self.total.min(self.dict_size)
    }

    /// The byte `distance` back from the end of what is given out and what the symbol made so far.
    fn back(&self, made: &[u8], distance: u32) -> u8 {
        let distance = distance as usize;
        if distance < made.len() {
            made[made.len() - 1 - distance]
        } else {
            self.hist[self.hist.len() - 1 - (distance - made.len())]
        }
    }

    fn normalize(&mut self) -> Step<()> {
        if self.range < 1 << 24 {
            let Some(&byte) = self.input.get(self.in_pos) else {
                return Err(Stop::More);
            };
            self.in_pos += 1;
            self.range <<= 8;
            self.code = (self.code << 8) | u32::from(byte);
        }
        Ok(())
    }

    fn bit(&mut self, i: usize) -> Step<u32> {
        self.normalize()?;
        let p = u32::from(self.probs[i]);
        let bound = (self.range >> 11) * p;
        self.undo.push((i, self.probs[i]));
        if self.code < bound {
            self.range = bound;
            self.probs[i] = (p + ((2048 - p) >> 5)) as u16;
            Ok(0)
        } else {
            self.range -= bound;
            self.code -= bound;
            self.probs[i] = (p - (p >> 5)) as u16;
            Ok(1)
        }
    }

    fn tree(&mut self, base: usize, bits: u32) -> Step<u32> {
        let mut m = 1;
        for _ in 0..bits {
            m = (m << 1) | self.bit(base + m as usize)?;
        }
        Ok(m - (1 << bits))
    }

    fn reverse(&mut self, base: usize, bits: u32) -> Step<u32> {
        let (mut m, mut symbol) = (1u32, 0u32);
        for i in 0..bits {
            let b = self.bit(base + m as usize)?;
            m = (m << 1) | b;
            symbol |= b << i;
        }
        Ok(symbol)
    }

    fn direct(&mut self, bits: u32) -> Step<u32> {
        let mut value = 0u32;
        for _ in 0..bits {
            self.normalize()?;
            self.range >>= 1;
            let bit = u32::from(self.code >= self.range);
            if bit == 1 {
                self.code -= self.range;
            }
            value = (value << 1) | bit;
        }
        Ok(value)
    }

    fn length(&mut self, base: usize, pos_state: usize) -> Step<u32> {
        if self.bit(base)? == 0 {
            return Ok(2 + self.tree(base + 2 + pos_state * 8, 3)?);
        }
        if self.bit(base + 1)? == 0 {
            return Ok(2 + 8 + self.tree(base + 2 + POS_STATES_MAX * 8 + pos_state * 8, 3)?);
        }
        Ok(2 + 16 + self.tree(base + 2 + 2 * POS_STATES_MAX * 8, 8)?)
    }

    /// One symbol: its bytes into `made`; true for the end marker.
    fn symbol(&mut self, made: &mut Vec<u8>) -> Step<bool> {
        let pos_state = (self.total & ((1 << self.pb) - 1)) as usize;
        let state = self.state;
        if self.bit(IS_MATCH + state * POS_STATES_MAX + pos_state)? == 0 {
            let prev = self.hist.last().map_or(0, |&b| u32::from(b));
            let lit_state = (((self.total as u32) & ((1 << self.lp) - 1)) << self.lc) + (prev >> (8 - self.lc));
            let base = LITERAL + 0x300 * lit_state as usize;
            let byte = if state < 7 {
                self.tree(base, 8)?
            } else {
                let mut match_byte = u32::from(self.back(made, self.reps[0]));
                let (mut symbol, mut offset) = (1u32, 0x100u32);
                while symbol < 0x100 {
                    match_byte <<= 1;
                    let match_bit = match_byte & offset;
                    if self.bit(base + (offset + match_bit + symbol) as usize)? == 0 {
                        symbol <<= 1;
                        offset &= !match_bit;
                    } else {
                        symbol = (symbol << 1) | 1;
                        offset &= match_bit;
                    }
                }
                symbol - 0x100
            };
            made.push(byte as u8);
            self.state = match state {
                0..=3 => 0,
                4..=9 => state - 3,
                _ => state - 6,
            };
            return Ok(false);
        }
        let len;
        if self.bit(IS_REP + state)? == 0 {
            self.state = if state < 7 { 7 } else { 10 };
            self.reps = [self.reps[0], self.reps[0], self.reps[1], self.reps[2]];
            len = self.length(MATCH_LEN, pos_state)?;
            let dist_state = (len - 2).min(3) as usize;
            let slot = self.tree(DIST_SLOT + dist_state * 64, 6)?;
            let rep0 = if slot < 4 {
                slot
            } else {
                let limit = (slot >> 1) - 1;
                let base = (2 | (slot & 1)) << limit;
                if slot < 14 {
                    base + self.reverse(DIST_SPECIAL + base as usize - slot as usize - 1, limit)?
                } else {
                    let direct = self.direct(limit - 4)?;
                    let rep0 = base.wrapping_add(direct << 4).wrapping_add(self.reverse(ALIGN, 4)?);
                    if rep0 == u32::MAX {
                        // the end marker; liblzma reads the coder's next byte too, and the coder must end on 0
                        self.normalize()?;
                        if self.code != 0 {
                            return Err(Stop::Bad);
                        }
                        return Ok(true);
                    }
                    rep0
                }
            };
            self.reps[0] = rep0;
            if u64::from(rep0) >= self.full() + made.len() as u64 {
                return Err(Stop::Bad);
            }
        } else {
            if self.full() == 0 {
                return Err(Stop::Bad);
            }
            if self.bit(IS_REP0 + state)? == 0 {
                if self.bit(IS_REP0_LONG + state * POS_STATES_MAX + pos_state)? == 0 {
                    self.state = if state < 7 { 9 } else { 11 };
                    let byte = self.back(made, self.reps[0]);
                    made.push(byte);
                    return Ok(false);
                }
            } else if self.bit(IS_REP1 + state)? == 0 {
                self.reps.swap(0, 1);
            } else if self.bit(IS_REP2 + state)? == 0 {
                self.reps = [self.reps[2], self.reps[0], self.reps[1], self.reps[3]];
            } else {
                self.reps = [self.reps[3], self.reps[0], self.reps[1], self.reps[2]];
            }
            self.state = if state < 7 { 8 } else { 11 };
            len = self.length(REP_LEN, pos_state)?;
        }
        for _ in 0..len {
            let byte = self.back(made, self.reps[0]);
            made.push(byte);
        }
        Ok(false)
    }
}

/// zipfile's `LZMADecompressor`: its header first, then the raw stream.
pub struct ZipLzma {
    header: Vec<u8>,
    decoder: Option<Lzma1>,
    /// `eof`: the end marker was read.
    pub eof: bool,
}

impl Default for ZipLzma {
    fn default() -> Self {
        Self::new()
    }
}

impl ZipLzma {
    pub fn new() -> ZipLzma {
        ZipLzma {
            header: Vec::new(),
            decoder: None,
            eof: false,
        }
    }

    /// `decompress(data)`.
    pub fn decompress(&mut self, data: &[u8]) -> Result<Vec<u8>, PyError> {
        let mut data = data.to_vec();
        if self.decoder.is_none() {
            self.header.extend_from_slice(&data);
            if self.header.len() <= 4 {
                return Ok(Vec::new());
            }
            let size = usize::from(u16::from_le_bytes([self.header[2], self.header[3]]));
            if self.header.len() <= 4 + size {
                return Ok(Vec::new());
            }
            self.decoder = Some(Lzma1::new(&self.header[4..4 + size])?);
            data = self.header.split_off(4 + size);
            self.header.clear();
        }
        let decoder = self.decoder.as_mut().expect("a decoder");
        if decoder.eof {
            return Err(PyError::new("EOFError", "Already at end of stream"));
        }
        let out = decoder.decompress(&data)?;
        self.eof = decoder.eof;
        Ok(out)
    }
}
