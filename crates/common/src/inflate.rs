// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Deflate data (RFC 1951) read as zlib 1.3.1 reads it (inflate.c and inftrees.c, the raw stream of `wbits=-15`),
//! for Python's `zlib.decompressobj(-15)` and `zlib.decompress(data, -15)`: the same checks at the same places, so
//! damaged data is refused exactly where Python's zlib refused it, in zlib's own words ("Error -3 while decompressing
//! data: invalid block type", "invalid stored block lengths", "invalid distance too far back", ...). A call stops
//! where zlib's stops too: when the input runs out, and when the output is full at the first step that has to write
//! (a code after the last byte that fits is still read, and refused if it is wrong), so `max_length`,
//! `unconsumed_tail` and `unused_data` come out as Python has them.

use std::sync::OnceLock;

const MAXBITS: usize = 15;
const WSIZE: usize = 1 << 15;
const FAST_BITS: u32 = 9;

/// The order the code length code lengths come in.
const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
const LBASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258,
];
const LEXT: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DBASE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
const DEXT: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13,
];

/// zlib's error, as Python's `zlib.error` says it: `Error -3 while decompressing data: invalid block type`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZlibError(pub String);

impl ZlibError {
    fn data(message: &str) -> ZlibError {
        ZlibError(format!("Error -3 while decompressing data: {message}"))
    }
}

impl std::fmt::Display for ZlibError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ZlibError {}

/// Which table inflate_table() is asked for: they differ in the incomplete sets they allow.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Codes,
    Lens,
    Dists,
}

/// A Huffman code as inflate_table() accepts it.
struct Code {
    count: [u16; MAXBITS + 1],
    /// The symbols by code length, then by value (the canonical order).
    symbol: Vec<u16>,
    /// A set of one code of one bit, or of none: zlib marks the one-bit code left over as invalid.
    incomplete: bool,
    /// For the first FAST_BITS bits of the stream: (length << 16) | symbol of the code they start, 0 for a longer
    /// code.
    fast: Vec<u32>,
}

enum Decoded {
    /// The code is longer than the bits there are.
    Need,
    Symbol(usize, u32),
    /// zlib's invalid code marker, of this many bits.
    Invalid(u32),
}

impl Code {
    /// inflate_table(): None for a set of lengths zlib refuses (over-subscribed, or incomplete where only one code
    /// of one bit may be missing, and for the code length code not even that).
    fn new(lens: &[u16], kind: Kind) -> Option<Code> {
        let mut count = [0u16; MAXBITS + 1];
        for len in lens {
            count[*len as usize] += 1;
        }
        let max = (1..=MAXBITS).rev().find(|len| count[*len] != 0).unwrap_or(0);
        if max == 0 {
            // no codes at all: every bit is an invalid code (zlib lets the decoding report it)
            return Some(Code {
                count,
                symbol: Vec::new(),
                incomplete: true,
                fast: Vec::new(),
            });
        }
        let mut left: i32 = 1;
        for len in count.iter().skip(1) {
            left <<= 1;
            left -= i32::from(*len);
            if left < 0 {
                return None;
            }
        }
        if left > 0 && (kind == Kind::Codes || max != 1) {
            return None;
        }
        let mut offs = [0usize; MAXBITS + 2];
        for len in 1..=MAXBITS {
            offs[len + 1] = offs[len] + count[len] as usize;
        }
        let mut symbol = vec![0u16; offs[MAXBITS + 1]];
        let mut next_code = [0u32; MAXBITS + 1];
        let mut code = 0u32;
        for len in 1..=MAXBITS {
            code = (code + u32::from(count[len - 1]) * u32::from(len > 1)) << 1;
            next_code[len] = code;
        }
        let mut fast = vec![0u32; 1 << FAST_BITS];
        for (sym, len) in lens.iter().enumerate() {
            let len = *len as usize;
            if len == 0 {
                continue;
            }
            symbol[offs[len]] = sym as u16;
            offs[len] += 1;
            let code = next_code[len];
            next_code[len] += 1;
            if len as u32 <= FAST_BITS {
                let reversed = code.reverse_bits() >> (32 - len);
                let mut at = reversed as usize;
                while at < fast.len() {
                    fast[at] = ((len as u32) << 16) | sym as u32;
                    at += 1 << len;
                }
            }
        }
        Some(Code {
            count,
            symbol,
            incomplete: left > 0,
            fast,
        })
    }

    /// The code at the start of `hold` (its low `bits` bits are the stream's next bits, the rest are zero).
    fn decode(&self, hold: u64, bits: u32) -> Decoded {
        if self.incomplete {
            if bits == 0 {
                return Decoded::Need;
            }
            if hold & 1 == 0 && self.count[1] == 1 {
                return Decoded::Symbol(self.symbol[0] as usize, 1);
            }
            return Decoded::Invalid(1);
        }
        let entry = self.fast[(hold & ((1 << FAST_BITS) - 1)) as usize];
        if entry != 0 {
            let len = entry >> 16;
            return if len <= bits {
                Decoded::Symbol((entry & 0xffff) as usize, len)
            } else {
                Decoded::Need
            };
        }
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..=MAXBITS as u32 {
            if len > bits {
                return Decoded::Need;
            }
            code |= ((hold >> (len - 1)) & 1) as i32;
            let count = i32::from(self.count[len as usize]);
            if code - count < first {
                return Decoded::Symbol(self.symbol[(index + code - first) as usize] as usize, len);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Decoded::Invalid(MAXBITS as u32)
    }
}

/// The fixed codes of a block of type 1: literals and lengths 0 to 287 (286 and 287 are invalid codes), distances 0
/// to 31 (30 and 31 invalid).
fn fixed() -> &'static (Code, Code) {
    static FIXED: OnceLock<(Code, Code)> = OnceLock::new();
    FIXED.get_or_init(|| {
        let mut lens = [0u16; 288];
        for (sym, len) in lens.iter_mut().enumerate() {
            *len = match sym {
                0..=143 => 8,
                144..=255 => 9,
                256..=279 => 7,
                _ => 8,
            };
        }
        let lencode = Code::new(&lens, Kind::Lens).expect("the fixed literal code");
        let distcode = Code::new(&[5u16; 32], Kind::Dists).expect("the fixed distance code");
        (lencode, distcode)
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Type,
    Stored,
    Copy,
    Table,
    LenLens,
    CodeLens,
    Len,
    LenExt,
    Dist,
    DistExt,
    Match,
    Lit,
    Done,
    Bad,
}

/// What a call of inflate() ended with (zlib's Z_OK and Z_BUF_ERROR are the same to Python).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ret {
    Ok,
    StreamEnd,
    DataError,
}

/// zlib's inflate state for a raw stream with a window of 32 KiB.
struct Inflate {
    mode: Mode,
    last: bool,
    hold: u64,
    bits: u32,
    length: usize,
    offset: usize,
    extra: u32,
    nlen: usize,
    ndist: usize,
    ncode: usize,
    have: usize,
    lens: [u16; 320],
    codecode: Option<Code>,
    dynamic: Option<(Code, Code)>,
    window: Vec<u8>,
    total: u64,
    msg: &'static str,
}

impl Inflate {
    fn new() -> Inflate {
        Inflate {
            mode: Mode::Type,
            last: false,
            hold: 0,
            bits: 0,
            length: 0,
            offset: 0,
            extra: 0,
            nlen: 0,
            ndist: 0,
            ncode: 0,
            have: 0,
            lens: [0; 320],
            codecode: None,
            dynamic: None,
            window: vec![0; WSIZE],
            total: 0,
            msg: "",
        }
    }

    fn codes(&self) -> &(Code, Code) {
        self.dynamic.as_ref().unwrap_or_else(|| fixed())
    }

    fn put(&mut self, out: &mut Vec<u8>, byte: u8) {
        out.push(byte);
        self.window[self.total as usize & (WSIZE - 1)] = byte;
        self.total += 1;
    }

    fn take(&mut self, n: u32) -> usize {
        let value = (self.hold & ((1u64 << n) - 1)) as usize;
        self.hold >>= n;
        self.bits -= n;
        value
    }

    fn bad(&mut self, msg: &'static str) {
        self.msg = msg;
        self.mode = Mode::Bad;
    }

    /// One call of zlib's inflate(): reads `input` from `*next`, adds at most `room` bytes to `out`.
    fn run(&mut self, input: &[u8], next: &mut usize, out: &mut Vec<u8>, room: usize) -> Ret {
        let mut left = room;
        // NEEDBITS(n): leave when the input runs out first
        macro_rules! need {
            ($n:expr) => {
                while self.bits < $n {
                    if *next == input.len() {
                        return Ret::Ok;
                    }
                    self.hold |= u64::from(input[*next]) << self.bits;
                    *next += 1;
                    self.bits += 8;
                }
            };
        }
        // PULLBYTE()
        macro_rules! pull {
            () => {{
                if *next == input.len() {
                    return Ret::Ok;
                }
                self.hold |= u64::from(input[*next]) << self.bits;
                *next += 1;
                self.bits += 8;
            }};
        }
        loop {
            match self.mode {
                Mode::Type => {
                    if self.last {
                        // BYTEBITS(), then the end (a raw stream has no check value)
                        self.take(self.bits & 7);
                        self.mode = Mode::Done;
                        continue;
                    }
                    need!(3);
                    self.last = self.take(1) == 1;
                    match self.take(2) {
                        0 => self.mode = Mode::Stored,
                        1 => {
                            self.dynamic = None;
                            self.mode = Mode::Len;
                        }
                        2 => self.mode = Mode::Table,
                        _ => self.bad("invalid block type"),
                    }
                }
                Mode::Stored => {
                    self.take(self.bits & 7);
                    need!(32);
                    if self.hold & 0xffff != (self.hold >> 16) ^ 0xffff {
                        self.bad("invalid stored block lengths");
                        continue;
                    }
                    self.length = (self.hold & 0xffff) as usize;
                    self.hold = 0;
                    self.bits = 0;
                    self.mode = Mode::Copy;
                }
                Mode::Copy => {
                    if self.length == 0 {
                        self.mode = Mode::Type;
                        continue;
                    }
                    let copy = self.length.min(input.len() - *next).min(left);
                    if copy == 0 {
                        return Ret::Ok;
                    }
                    for i in 0..copy {
                        self.put(out, input[*next + i]);
                    }
                    *next += copy;
                    left -= copy;
                    self.length -= copy;
                }
                Mode::Table => {
                    need!(14);
                    self.nlen = self.take(5) + 257;
                    self.ndist = self.take(5) + 1;
                    self.ncode = self.take(4) + 4;
                    if self.nlen > 286 || self.ndist > 30 {
                        self.bad("too many length or distance symbols");
                        continue;
                    }
                    self.have = 0;
                    self.mode = Mode::LenLens;
                }
                Mode::LenLens => {
                    while self.have < self.ncode {
                        need!(3);
                        self.lens[ORDER[self.have]] = self.take(3) as u16;
                        self.have += 1;
                    }
                    while self.have < 19 {
                        self.lens[ORDER[self.have]] = 0;
                        self.have += 1;
                    }
                    match Code::new(&self.lens[..19], Kind::Codes) {
                        Some(code) => self.codecode = Some(code),
                        None => {
                            self.bad("invalid code lengths set");
                            continue;
                        }
                    }
                    self.have = 0;
                    self.mode = Mode::CodeLens;
                }
                Mode::CodeLens => {
                    let total = self.nlen + self.ndist;
                    while self.have < total {
                        let (val, len) = loop {
                            let code = self.codecode.as_ref().expect("the code length code");
                            match code.decode(self.hold, self.bits) {
                                Decoded::Symbol(val, len) => break (val, len),
                                // the table of no codes: zlib reads its marker as a length of 0 of one bit
                                Decoded::Invalid(len) => break (0, len),
                                Decoded::Need => pull!(),
                            }
                        };
                        if val < 16 {
                            self.take(len);
                            self.lens[self.have] = val as u16;
                            self.have += 1;
                            continue;
                        }
                        let (copy, repeated) = match val {
                            16 => {
                                need!(len + 2);
                                self.take(len);
                                if self.have == 0 {
                                    break;
                                }
                                (3 + self.take(2), self.lens[self.have - 1])
                            }
                            17 => {
                                need!(len + 3);
                                self.take(len);
                                (3 + self.take(3), 0)
                            }
                            _ => {
                                need!(len + 7);
                                self.take(len);
                                (11 + self.take(7), 0)
                            }
                        };
                        if self.have + copy > total {
                            self.have = usize::MAX;
                            break;
                        }
                        for _ in 0..copy {
                            self.lens[self.have] = repeated;
                            self.have += 1;
                        }
                    }
                    if self.have != total {
                        self.bad("invalid bit length repeat");
                        continue;
                    }
                    if self.lens[256] == 0 {
                        self.bad("invalid code -- missing end-of-block");
                        continue;
                    }
                    let Some(lencode) = Code::new(&self.lens[..self.nlen], Kind::Lens) else {
                        self.bad("invalid literal/lengths set");
                        continue;
                    };
                    let Some(distcode) = Code::new(&self.lens[self.nlen..total], Kind::Dists) else {
                        self.bad("invalid distances set");
                        continue;
                    };
                    self.dynamic = Some((lencode, distcode));
                    self.mode = Mode::Len;
                }
                Mode::Len => {
                    let decoded = loop {
                        match self.codes().0.decode(self.hold, self.bits) {
                            Decoded::Need => pull!(),
                            found => break found,
                        }
                    };
                    let sym = match decoded {
                        Decoded::Symbol(sym, len) => {
                            self.take(len);
                            sym
                        }
                        Decoded::Invalid(len) => {
                            self.take(len);
                            usize::MAX
                        }
                        Decoded::Need => continue,
                    };
                    match sym {
                        0..=255 => {
                            self.length = sym;
                            self.mode = Mode::Lit;
                        }
                        256 => self.mode = Mode::Type,
                        257..=285 => {
                            self.length = LBASE[sym - 257];
                            self.extra = LEXT[sym - 257];
                            self.mode = Mode::LenExt;
                        }
                        _ => self.bad("invalid literal/length code"),
                    }
                }
                Mode::LenExt => {
                    if self.extra > 0 {
                        need!(self.extra);
                        self.length += self.take(self.extra);
                    }
                    self.mode = Mode::Dist;
                }
                Mode::Dist => {
                    let decoded = loop {
                        match self.codes().1.decode(self.hold, self.bits) {
                            Decoded::Need => pull!(),
                            found => break found,
                        }
                    };
                    let sym = match decoded {
                        Decoded::Symbol(sym, len) => {
                            self.take(len);
                            sym
                        }
                        Decoded::Invalid(len) => {
                            self.take(len);
                            usize::MAX
                        }
                        Decoded::Need => continue,
                    };
                    if sym >= 30 {
                        self.bad("invalid distance code");
                        continue;
                    }
                    self.offset = DBASE[sym];
                    self.extra = DEXT[sym];
                    self.mode = Mode::DistExt;
                }
                Mode::DistExt => {
                    if self.extra > 0 {
                        need!(self.extra);
                        self.offset += self.take(self.extra);
                    }
                    self.mode = Mode::Match;
                }
                Mode::Match => {
                    if left == 0 {
                        return Ret::Ok;
                    }
                    if self.offset as u64 > self.total {
                        self.bad("invalid distance too far back");
                        continue;
                    }
                    let copy = self.length.min(left);
                    for _ in 0..copy {
                        let byte = self.window[(self.total as usize).wrapping_sub(self.offset) & (WSIZE - 1)];
                        self.put(out, byte);
                    }
                    left -= copy;
                    self.length -= copy;
                    if self.length == 0 {
                        self.mode = Mode::Len;
                    }
                }
                Mode::Lit => {
                    if left == 0 {
                        return Ret::Ok;
                    }
                    self.put(out, self.length as u8);
                    left -= 1;
                    self.mode = Mode::Len;
                }
                Mode::Done => return Ret::StreamEnd,
                Mode::Bad => return Ret::DataError,
            }
        }
    }
}

/// `zlib.decompressobj(wbits=-15)` as Python 3.12 has it: a raw deflate stream given in pieces.
pub struct Decompress {
    state: Box<Inflate>,
    /// The end of the stream was read.
    pub eof: bool,
    /// What came after the end of the stream.
    pub unused_data: Vec<u8>,
    /// What `max_length` kept from being read.
    pub unconsumed_tail: Vec<u8>,
}

impl Default for Decompress {
    fn default() -> Decompress {
        Decompress::new()
    }
}

impl Decompress {
    pub fn new() -> Decompress {
        Decompress {
            state: Box::new(Inflate::new()),
            eof: false,
            unused_data: Vec::new(),
            unconsumed_tail: Vec::new(),
        }
    }

    /// save_unconsumed_input(): what is left of `data` after a call. After the end of the stream it goes to
    /// `unused_data`, and (as in CPython) to `unconsumed_tail` as well when that held something before.
    fn save(&mut self, data: &[u8], next: usize, ret: Ret) {
        let mut avail = data.len() - next;
        if ret == Ret::StreamEnd && avail > 0 {
            self.unused_data.extend_from_slice(&data[next..]);
            avail = 0;
        }
        if avail > 0 || !self.unconsumed_tail.is_empty() {
            self.unconsumed_tail = data[next..].to_vec();
        }
        if ret == Ret::StreamEnd {
            self.eof = true;
        }
    }

    /// `decompress(data, max_length)`: at most `max_length` bytes (0: no limit), what is not read kept in
    /// `unconsumed_tail`; zlib's error where the data is damaged.
    pub fn decompress(&mut self, data: &[u8], max_length: usize) -> Result<Vec<u8>, ZlibError> {
        match self.decompress_keeping(data, max_length) {
            (out, None) => Ok(out),
            (_, Some(error)) => Err(error),
        }
    }

    /// [`Decompress::decompress`], with what was read before zlib's error (Python drops it; a reader that gave
    /// its data in pieces had given some of it).
    pub fn decompress_keeping(&mut self, data: &[u8], max_length: usize) -> (Vec<u8>, Option<ZlibError>) {
        let room = if max_length == 0 { usize::MAX } else { max_length };
        let mut out = Vec::new();
        let mut next = 0;
        let ret = self.state.run(data, &mut next, &mut out, room);
        self.save(data, next, ret);
        let error = (ret == Ret::DataError).then(|| ZlibError::data(self.state.msg));
        (out, error)
    }

    /// `flush()`: `unconsumed_tail` read with no limit. Python's flush() raises none of zlib's errors: what was
    /// read before one is given.
    pub fn flush(&mut self) -> Vec<u8> {
        let data = self.unconsumed_tail.clone();
        let mut out = Vec::new();
        let mut next = 0;
        let ret = self.state.run(&data, &mut next, &mut out, usize::MAX);
        self.save(&data, next, ret);
        out
    }
}

/// `zlib.decompress(data, wbits=-15)`: a whole raw deflate stream (what follows its end is passed over).
pub fn decompress(data: &[u8]) -> Result<Vec<u8>, ZlibError> {
    let mut state = Inflate::new();
    let mut out = Vec::new();
    let mut next = 0;
    match state.run(data, &mut next, &mut out, usize::MAX) {
        Ret::StreamEnd => Ok(out),
        Ret::DataError => Err(ZlibError::data(state.msg)),
        Ret::Ok => Err(ZlibError(
            "Error -5 while decompressing data: incomplete or truncated stream".into(),
        )),
    }
}
