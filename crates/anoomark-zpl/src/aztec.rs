// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Aztec Code (ISO/IEC 24778) encoder for ZPL `^BO`, used on parcel labels
//! by Nordic and European carriers.
//!
//! The character sets and mode switches follow ISO/IEC 24778. Text is
//! encoded with a simple greedy choice of modes (upper, lower, mixed,
//! punctuation, digit) and binary shift for bytes no mode holds; any valid
//! encoding reads the same, though a printer may pick a smaller symbol for
//! some data. Bit stuffing, Reed-Solomon check words, the mode message and
//! the module layout (layers, reference grid, bullseye) follow the
//! structure of the Apache-2.0 licensed ZXing/rxing Aztec encoder (see
//! NOTICE), and every symbol in the test suite is decoded with rxing. This
//! file is under the Apache License 2.0 only.

use std::fmt;

/// Why data cannot be encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AztecError {
    /// The data does not fit the requested or the largest symbol.
    TooLong,
    /// There is no data: a symbol needs at least one data word.
    Empty,
    /// The size parameter is not a ZPL `^BO` size (0, 1–99, 101–104,
    /// 201–232).
    BadSize(u16),
}

impl fmt::Display for AztecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AztecError::TooLong => write!(f, "data too long for the Aztec symbol"),
            AztecError::Empty => write!(f, "no data for the Aztec symbol"),
            AztecError::BadSize(s) => write!(f, "unsupported Aztec size {s}"),
        }
    }
}

impl std::error::Error for AztecError {}

/// An encoded symbol: `size` × `size` modules, row-major, `true` = dark.
#[derive(Debug, Clone)]
pub struct Symbol {
    /// Modules per side.
    pub size: usize,
    /// Dark modules, `modules[y * size + x]`.
    pub modules: Vec<bool>,
    /// Compact (no reference grid) or full-range symbol.
    pub compact: bool,
    /// Data layers.
    pub layers: usize,
}

impl Symbol {
    /// Whether the module at column `x`, row `y` is dark.
    #[must_use]
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.size + x]
    }
}

// ---------------------------------------------------------------- bits

#[derive(Default, Clone)]
struct Bits(Vec<bool>);

impl Bits {
    fn push(&mut self, value: u32, n: usize) {
        for i in (0..n).rev() {
            self.0.push(value >> i & 1 == 1);
        }
    }
    fn len(&self) -> usize {
        self.0.len()
    }
    fn get(&self, i: usize) -> bool {
        self.0.get(i).copied().unwrap_or(false)
    }
}

// ------------------------------------------------------ high-level text

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Upper,
    Lower,
    Mixed,
    Punct,
    Digit,
}

fn upper(c: u8) -> Option<u32> {
    match c {
        b' ' => Some(1),
        b'A'..=b'Z' => Some(u32::from(c - b'A') + 2),
        _ => None,
    }
}

fn lower(c: u8) -> Option<u32> {
    match c {
        b' ' => Some(1),
        b'a'..=b'z' => Some(u32::from(c - b'a') + 2),
        _ => None,
    }
}

fn mixed(c: u8) -> Option<u32> {
    match c {
        b' ' => Some(1),
        1..=13 => Some(u32::from(c) + 1),
        27..=31 => Some(u32::from(c) - 12),
        b'@' => Some(20),
        b'\\' => Some(21),
        b'^' => Some(22),
        b'_' => Some(23),
        b'`' => Some(24),
        b'|' => Some(25),
        b'~' => Some(26),
        127 => Some(27),
        _ => None,
    }
}

fn punct(c: u8) -> Option<u32> {
    const P: &[u8] = b"!\"#$%&'()*+,-./:;<=>?[]{}";
    match c {
        b'\r' => Some(1),
        _ => P.iter().position(|p| *p == c).map(|i| i as u32 + 6),
    }
}

fn digit(c: u8) -> Option<u32> {
    match c {
        b' ' => Some(1),
        b'0'..=b'9' => Some(u32::from(c - b'0') + 2),
        b',' => Some(12),
        b'.' => Some(13),
        _ => None,
    }
}

fn code(mode: Mode, c: u8) -> Option<u32> {
    match mode {
        Mode::Upper => upper(c),
        Mode::Lower => lower(c),
        Mode::Mixed => mixed(c),
        Mode::Punct => punct(c),
        Mode::Digit => digit(c),
    }
}

fn width(mode: Mode) -> usize {
    if mode == Mode::Digit {
        4
    } else {
        5
    }
}

/// Codes that latch from one mode to another (ISO/IEC 24778 Table 3).
fn latch(from: Mode, to: Mode) -> &'static [(usize, u32)] {
    use Mode::*;
    match (from, to) {
        (Upper, Lower) => &[(5, 28)],
        (Upper, Mixed) => &[(5, 29)],
        (Upper, Digit) => &[(5, 30)],
        (Upper, Punct) => &[(5, 29), (5, 30)],
        (Lower, Upper) => &[(5, 29), (5, 29)],
        (Lower, Mixed) => &[(5, 29)],
        (Lower, Digit) => &[(5, 30)],
        (Lower, Punct) => &[(5, 29), (5, 30)],
        (Mixed, Upper) => &[(5, 29)],
        (Mixed, Lower) => &[(5, 28)],
        (Mixed, Punct) => &[(5, 30)],
        (Mixed, Digit) => &[(5, 29), (5, 30)],
        (Digit, Upper) => &[(4, 14)],
        (Digit, Lower) => &[(4, 14), (5, 28)],
        (Digit, Mixed) => &[(4, 14), (5, 29)],
        (Digit, Punct) => &[(4, 14), (5, 29), (5, 30)],
        (Punct, Upper) => &[(5, 31)],
        (Punct, Lower) => &[(5, 31), (5, 28)],
        (Punct, Mixed) => &[(5, 31), (5, 29)],
        (Punct, Digit) => &[(5, 31), (5, 30)],
        _ => &[],
    }
}

/// The mode a character is best latched to (digits to digit mode, letters
/// to their case, the rest to mixed or punctuation).
fn home(c: u8) -> Option<Mode> {
    if c.is_ascii_digit() {
        Some(Mode::Digit)
    } else if upper(c).is_some() {
        Some(Mode::Upper)
    } else if lower(c).is_some() {
        Some(Mode::Lower)
    } else if mixed(c).is_some() {
        Some(Mode::Mixed)
    } else if punct(c).is_some() {
        Some(Mode::Punct)
    } else {
        None
    }
}

/// Encodes bytes as an Aztec bit stream, starting in upper mode.
fn high_level(data: &[u8]) -> Bits {
    let mut bits = Bits::default();
    let mut mode = Mode::Upper;
    let mut i = 0;
    while i < data.len() {
        let c = data[i];
        if let Some(v) = code(mode, c) {
            bits.push(v, width(mode));
            i += 1;
            continue;
        }
        let next = data.get(i + 1).copied();
        // One punctuation character: shift (P/S is code 0 in every mode
        // except punctuation itself).
        if let Some(v) = punct(c) {
            if mode != Mode::Punct && next.and_then(punct).is_none() {
                bits.push(0, width(mode));
                bits.push(v, 5);
                i += 1;
                continue;
            }
        }
        // One capital in lower-case text: upper shift.
        if mode == Mode::Lower {
            if let Some(v) = upper(c) {
                if next.is_none_or(|n| upper(n).is_none() || n == b' ') {
                    bits.push(28, 5);
                    bits.push(v, 5);
                    i += 1;
                    continue;
                }
            }
        }
        match home(c) {
            Some(target) => {
                for (n, v) in latch(mode, target) {
                    bits.push(*v, *n);
                }
                mode = target;
            }
            None => {
                // Binary shift: from digit or punctuation mode go to upper first.
                if matches!(mode, Mode::Digit | Mode::Punct) {
                    for (n, v) in latch(mode, Mode::Upper) {
                        bits.push(*v, *n);
                    }
                    mode = Mode::Upper;
                }
                let end = (i..data.len())
                    .find(|&j| home(data[j]).is_some())
                    .unwrap_or(data.len());
                let mut start = i;
                while start < end {
                    let n = (end - start).min(2078);
                    bits.push(31, 5);
                    if n <= 31 {
                        bits.push(n as u32, 5);
                    } else {
                        bits.push(0, 5);
                        bits.push((n - 31) as u32, 11);
                    }
                    for b in &data[start..start + n] {
                        bits.push(u32::from(*b), 8);
                    }
                    start += n;
                }
                i = end;
            }
        }
    }
    bits
}

// ----------------------------------------------------- Reed-Solomon

struct Gf {
    exp: Vec<u32>,
    log: Vec<u32>,
    size: u32,
}

impl Gf {
    fn new(poly: u32, size: u32) -> Gf {
        let mut exp = vec![0; size as usize * 2];
        let mut log = vec![0; size as usize];
        let mut x = 1u32;
        for (i, e) in exp.iter_mut().enumerate().take(size as usize - 1) {
            *e = x;
            log[x as usize] = i as u32;
            x <<= 1;
            if x >= size {
                x ^= poly;
            }
        }
        for i in size as usize - 1..exp.len() {
            exp[i] = exp[i - (size as usize - 1)];
        }
        Gf { exp, log, size }
    }
    fn mul(&self, a: u32, b: u32) -> u32 {
        if a == 0 || b == 0 {
            0
        } else {
            self.exp[(self.log[a as usize] + self.log[b as usize]) as usize]
        }
    }
    /// Check words for `data` (generator roots α^1 … α^n).
    fn check_words(&self, data: &[u32], n: usize) -> Vec<u32> {
        let mut g = vec![1u32];
        for i in 1..=n {
            let root = self.exp[i % (self.size as usize - 1)];
            let mut next = vec![0u32; g.len() + 1];
            for (j, c) in g.iter().enumerate() {
                next[j] ^= c;
                next[j + 1] ^= self.mul(*c, root);
            }
            g = next;
        }
        let mut rem = vec![0u32; n];
        for d in data {
            let f = d ^ rem[0];
            rem.remove(0);
            rem.push(0);
            for (j, r) in rem.iter_mut().enumerate() {
                *r ^= self.mul(f, g[j + 1]);
            }
        }
        rem
    }
}

fn field(word: usize) -> Gf {
    match word {
        4 => Gf::new(0x13, 16),
        6 => Gf::new(0x43, 64),
        8 => Gf::new(0x12d, 256),
        10 => Gf::new(0x409, 1024),
        _ => Gf::new(0x1069, 4096),
    }
}

/// `bits` (whole words) followed by check words to fill `total_bits`,
/// with the remainder bits as leading zeros.
fn with_check_words(bits: &Bits, total_bits: usize, word: usize) -> Bits {
    let data: Vec<u32> = (0..bits.len() / word)
        .map(|w| (0..word).fold(0, |a, j| a << 1 | u32::from(bits.get(w * word + j))))
        .collect();
    let total = total_bits / word;
    let check = field(word).check_words(&data, total - data.len());
    let mut out = Bits::default();
    out.push(0, total_bits % word);
    for w in data.iter().chain(&check) {
        out.push(*w, word);
    }
    out
}

/// Bit stuffing: no word may be all zeros or all ones.
fn stuff(bits: &Bits, word: usize) -> Bits {
    let mut out = Bits::default();
    let mask = (1u32 << word) - 2;
    let n = bits.len() as isize;
    let mut i: isize = 0;
    while i < n {
        let mut w = 0u32;
        for j in 0..word {
            let k = i + j as isize;
            if k >= n || bits.get(k as usize) {
                w |= 1 << (word - 1 - j);
            }
        }
        if w & mask == mask {
            out.push(w & mask, word);
            i -= 1;
        } else if w & mask == 0 {
            out.push(w | 1, word);
            i -= 1;
        } else {
            out.push(w, word);
        }
        i += word as isize;
    }
    out
}

fn word_size(layers: usize) -> usize {
    match layers {
        0..=2 => 6,
        3..=8 => 8,
        9..=22 => 10,
        _ => 12,
    }
}

fn total_bits(layers: usize, compact: bool) -> usize {
    ((if compact { 88 } else { 112 }) + 16 * layers) * layers
}

/// Encodes `data`. `size` is the ZPL `^BO` error control and size
/// parameter: 0 (23% error correction), 1–99 (that percentage), 101–104
/// (compact symbol with 1–4 layers) or 201–232 (full-range symbol with
/// 1–32 layers).
///
/// # Errors
///
/// [`AztecError`] when the size is not supported, there is no data or
/// the data does not fit.
pub fn encode(data: &[u8], size: u16) -> Result<Symbol, AztecError> {
    let bits = high_level(data);
    if data.is_empty() {
        // The mode message counts data words from one.
        return Err(AztecError::Empty);
    }
    let (compact, layers, stuffed) = match size {
        0..=99 => {
            let percent = if size == 0 { 23 } else { usize::from(size) };
            let ecc = bits.len() * percent / 100 + 11;
            let need = bits.len() + ecc;
            let mut found = None;
            for i in 0..=32 {
                let compact = i <= 3;
                let layers = if compact { i + 1 } else { i };
                let total = total_bits(layers, compact);
                if need > total {
                    continue;
                }
                let word = word_size(layers);
                let stuffed = stuff(&bits, word);
                let usable = total - total % word;
                if compact && stuffed.len() > word * 64 {
                    continue;
                }
                if stuffed.len() + ecc <= usable {
                    found = Some((compact, layers, stuffed));
                    break;
                }
            }
            found.ok_or(AztecError::TooLong)?
        }
        101..=104 | 201..=232 => {
            let compact = size < 200;
            let layers = usize::from(size % 100);
            let word = word_size(layers);
            let stuffed = stuff(&bits, word);
            let total = total_bits(layers, compact);
            let max_words = if compact { 64 } else { 2048 };
            // Keep at least three check words.
            if stuffed.len() + 3 * word > total - total % word || stuffed.len() > word * max_words {
                return Err(AztecError::TooLong);
            }
            (compact, layers, stuffed)
        }
        _ => return Err(AztecError::BadSize(size)),
    };
    let word = word_size(layers);
    let message = with_check_words(&stuffed, total_bits(layers, compact), word);
    let data_words = stuffed.len() / word;

    // Mode message: layers and data words, with GF(16) check words.
    let mut mode = Bits::default();
    if compact {
        mode.push(layers as u32 - 1, 2);
        mode.push(data_words as u32 - 1, 6);
        mode = with_check_words(&mode, 28, 4);
    } else {
        mode.push(layers as u32 - 1, 5);
        mode.push(data_words as u32 - 1, 11);
        mode = with_check_words(&mode, 40, 4);
    }

    let base = (if compact { 11 } else { 14 }) + layers * 4;
    let mut map = vec![0usize; base];
    let size = if compact {
        for (i, m) in map.iter_mut().enumerate() {
            *m = i;
        }
        base
    } else {
        let size = base + 1 + 2 * ((base / 2 - 1) / 15);
        let (orig, center) = (base / 2, size / 2);
        for i in 0..orig {
            let off = i + i / 15;
            map[orig - i - 1] = center - off - 1;
            map[orig + i] = center + off + 1;
        }
        size
    };
    let mut m = vec![false; size * size];
    let mut set = |x: usize, y: usize| m[y * size + x] = true;

    let mut row_offset = 0;
    for i in 0..layers {
        let row = (layers - i) * 4 + if compact { 9 } else { 12 };
        for j in 0..row {
            let col = j * 2;
            for k in 0..2 {
                if message.get(row_offset + col + k) {
                    set(map[i * 2 + k], map[i * 2 + j]);
                }
                if message.get(row_offset + row * 2 + col + k) {
                    set(map[i * 2 + j], map[base - 1 - i * 2 - k]);
                }
                if message.get(row_offset + row * 4 + col + k) {
                    set(map[base - 1 - i * 2 - k], map[base - 1 - i * 2 - j]);
                }
                if message.get(row_offset + row * 6 + col + k) {
                    set(map[base - 1 - i * 2 - j], map[i * 2 + k]);
                }
            }
        }
        row_offset += row * 8;
    }

    let center = size / 2;
    if compact {
        for i in 0..7 {
            let o = center - 3 + i;
            if mode.get(i) {
                set(o, center - 5);
            }
            if mode.get(i + 7) {
                set(center + 5, o);
            }
            if mode.get(20 - i) {
                set(o, center + 5);
            }
            if mode.get(27 - i) {
                set(center - 5, o);
            }
        }
    } else {
        for i in 0..10 {
            let o = center - 5 + i + i / 5;
            if mode.get(i) {
                set(o, center - 7);
            }
            if mode.get(i + 10) {
                set(center + 7, o);
            }
            if mode.get(29 - i) {
                set(o, center + 7);
            }
            if mode.get(39 - i) {
                set(center - 7, o);
            }
        }
        // Reference grid.
        let mut i = 0;
        let mut j = 0;
        while i < base / 2 - 1 {
            let mut k = (size / 2) & 1;
            while k < size {
                set(center - j, k);
                set(center + j, k);
                set(k, center - j);
                set(k, center + j);
                k += 2;
            }
            i += 15;
            j += 16;
        }
    }

    // Bullseye and orientation marks.
    let eye = if compact { 5 } else { 7 };
    for i in (0..eye).step_by(2) {
        for j in center - i..=center + i {
            set(j, center - i);
            set(j, center + i);
            set(center - i, j);
            set(center + i, j);
        }
    }
    set(center - eye, center - eye);
    set(center - eye + 1, center - eye);
    set(center - eye, center - eye + 1);
    set(center + eye, center - eye);
    set(center + eye, center - eye + 1);
    set(center + eye, center + eye - 1);

    Ok(Symbol {
        size,
        modules: m,
        compact,
        layers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_data_is_an_error_not_a_panic() {
        // Found by fuzzing zpl_import: the mode message stores the data
        // word count minus one.
        for size in [0, 50, 101, 104, 201, 232] {
            assert!(
                matches!(encode(b"", size), Err(AztecError::Empty)),
                "{size}"
            );
        }
    }

    #[test]
    fn stuffing_breaks_runs() {
        let mut b = Bits::default();
        b.push(0b111111, 6);
        let s = stuff(&b, 6);
        // 11111 then 0, then the carried 1 padded with ones -> 11111 0.
        assert_eq!(s.len(), 12);
        assert!(!s.get(5));
    }

    #[test]
    fn sizes() {
        let s = encode(b"HELLO", 0).unwrap();
        assert!(s.compact);
        assert_eq!(s.size, 15);
        let s = encode(b"HELLO", 219).unwrap();
        assert!(!s.compact);
        assert_eq!(s.layers, 19);
        assert_eq!(encode(b"x", 150).unwrap_err(), AztecError::BadSize(150));
    }
}
