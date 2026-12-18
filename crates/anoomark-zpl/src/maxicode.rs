// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! MaxiCode (ISO/IEC 16023) encoder for ZPL `^BD`, the 2D symbol on
//! parcel carrier labels.
//!
//! Supported: modes 2 and 3 (structured carrier message with a US numeric
//! or international alphanumeric postal code) and modes 4 and 6 (standard
//! symbol, standard error correction), using code sets A, B and E with
//! numeric compaction. Mode 5 (enhanced error correction) and code sets C
//! and D (Latin-1 letters) are reported as unsupported.
//!
//! Field data follows the public ZPL II Programming Guide (`^BD`): in
//! modes 2 and 3 the field starts with a high-priority message of class of
//! service (3 digits), country code (3 digits) and postal code (9 digits in
//! mode 2, 6 characters in mode 3), followed by the low-priority message,
//! which is encoded as given.
//!
//! The module placement table and the bit layout of the primary message
//! were taken from the Apache-2.0 licensed ZXing/rxing MaxiCode decoder
//! (see NOTICE), and every symbol in the test suite is decoded with rxing
//! to check the result. This file is under the Apache License 2.0 only.

use std::fmt;

/// MaxiCode grid: 33 rows of 30 modules; odd rows are offset half a module
/// to the right and use only their first 29 modules.
pub type Grid = [[bool; 30]; 33];

/// Why data cannot be encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MaxiError {
    /// Mode other than 2, 3, 4 or 6.
    UnsupportedMode(u8),
    /// Mode 2/3 field shorter than its high-priority message, or with
    /// non-digit class/country/postal characters.
    BadPrimary(String),
    /// A character outside code sets A, B and E.
    UnsupportedChar(char),
    /// Message longer than the symbol holds.
    TooLong {
        /// Codewords needed.
        needed: usize,
        /// Codewords available.
        capacity: usize,
    },
}

impl fmt::Display for MaxiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedMode(m) => write!(f, "MaxiCode mode {m} is not supported"),
            Self::BadPrimary(s) => write!(f, "bad MaxiCode high-priority message: {s}"),
            Self::UnsupportedChar(c) => write!(f, "character {c:?} is not in code sets A, B or E"),
            Self::TooLong { needed, capacity } => {
                write!(
                    f,
                    "message needs {needed} codewords, symbol holds {capacity}"
                )
            }
        }
    }
}

impl std::error::Error for MaxiError {}

// Code set values (ISO/IEC 16023 Table 3). A position holds the character
// for that codeword value, or '\0' where the value is a control function.
const SET_A: &[u8; 64] =
    b"\rABCDEFGHIJKLMNOPQRSTUVWXYZ\0\x1c\x1d\x1e\0 \0\"#$%&'()*+,-./0123456789:\0\0\0\0\0";
const SET_B: &[u8; 64] =
    b"`abcdefghijklmnopqrstuvwxyz\0\x1c\x1d\x1e\0{\0}~\x7f;<=>?[\\]^_ ,./:@!|\0\0\0\0\0\0\0\0\0";
const NS: u8 = 31;
const PAD: u8 = 33;
const SHIFT_OTHER: u8 = 59; // Shift B in set A, Shift A in set B
const SHIFT_E: u8 = 62;
const LATCH_OTHER: u8 = 63; // Latch B in set A, Latch A in set B

/// Set E value of a control character, if it has one.
fn set_e(c: u8) -> Option<u8> {
    match c {
        0..=26 => Some(c),
        0x1b => Some(30),
        0x1f => Some(35),
        _ => None,
    }
}

fn find(set: &[u8; 64], c: u8) -> Option<u8> {
    if c == 0 {
        return None;
    }
    set.iter().position(|&s| s == c).map(|p| p as u8)
}

/// Encode text into secondary-message codewords (sets A, B, E; numeric
/// shift for runs of nine digits).
fn text_codewords(text: &str) -> Result<Vec<u8>, MaxiError> {
    let bytes: Vec<u8> = text
        .chars()
        .map(|c| {
            u8::try_from(u32::from(c))
                .ok()
                .filter(|b| *b < 0x80)
                .ok_or(MaxiError::UnsupportedChar(c))
        })
        .collect::<Result<_, _>>()?;
    let sets = [SET_A, SET_B];
    let mut cur = 0usize;
    let mut out = Vec::with_capacity(bytes.len() + 8);
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if i + 9 <= bytes.len() && bytes[i..i + 9].iter().all(u8::is_ascii_digit) {
            let v: u32 = std::str::from_utf8(&bytes[i..i + 9])
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            out.push(NS);
            for k in (0..5).rev() {
                out.push(((v >> (6 * k)) & 0x3f) as u8);
            }
            i += 9;
            continue;
        }
        if let Some(v) = find(sets[cur], c) {
            out.push(v);
        } else if let Some(v) = find(sets[1 - cur], c) {
            // Latch when the next character also needs the other set.
            let next_other = bytes
                .get(i + 1)
                .is_some_and(|&n| find(sets[cur], n).is_none() && find(sets[1 - cur], n).is_some());
            if next_other {
                out.push(LATCH_OTHER);
                cur = 1 - cur;
            } else {
                out.push(SHIFT_OTHER);
            }
            out.push(v);
        } else if let Some(v) = set_e(c) {
            out.push(SHIFT_E);
            out.push(v);
        } else {
            return Err(MaxiError::UnsupportedChar(char::from(c)));
        }
        i += 1;
    }
    Ok(out)
}

/// Set `value` into the bits listed (1-based, MSB first).
fn set_bits(cw: &mut [u8], positions: &[u8], value: u32) {
    let n = positions.len();
    for (i, &p) in positions.iter().enumerate() {
        if value >> (n - 1 - i) & 1 == 1 {
            let b = usize::from(p - 1);
            cw[b / 6] |= 1 << (5 - b % 6);
        }
    }
}

const COUNTRY_BITS: [u8; 10] = [53, 54, 43, 44, 45, 46, 47, 48, 37, 38];
const SERVICE_BITS: [u8; 10] = [55, 56, 57, 58, 59, 60, 49, 50, 51, 52];
const POST2_LEN_BITS: [u8; 6] = [39, 40, 41, 42, 31, 32];
const POST2_BITS: [u8; 30] = [
    33, 34, 35, 36, 25, 26, 27, 28, 29, 30, 19, 20, 21, 22, 23, 24, 13, 14, 15, 16, 17, 18, 7, 8,
    9, 10, 11, 12, 1, 2,
];
const POST3_BITS: [[u8; 6]; 6] = [
    [39, 40, 41, 42, 31, 32],
    [33, 34, 35, 36, 25, 26],
    [27, 28, 29, 30, 19, 20],
    [21, 22, 23, 24, 13, 14],
    [15, 16, 17, 18, 7, 8],
    [9, 10, 11, 12, 1, 2],
];

fn digits(s: &str, what: &str) -> Result<u32, MaxiError> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(MaxiError::BadPrimary(format!(
            "{what} must be digits, got {s:?}"
        )));
    }
    s.parse()
        .map_err(|_| MaxiError::BadPrimary(format!("{what} {s:?}")))
}

/// Encode a ZPL `^BD` field in `mode` into a module grid.
pub fn encode(mode: u8, field: &str) -> Result<Grid, MaxiError> {
    // 10 primary data codewords + 84 secondary data codewords.
    let mut data = [0u8; 94];
    match mode {
        2 | 3 => {
            let plen = if mode == 2 { 9 } else { 6 };
            let hpm: String = field.chars().take(6 + plen).collect();
            if !hpm.is_ascii() {
                return Err(MaxiError::BadPrimary(
                    "high-priority message must be ASCII".into(),
                ));
            }
            if hpm.len() < 6 + plen {
                return Err(MaxiError::BadPrimary(format!(
                    "mode {mode} needs class (3), country (3) and postal code ({plen})"
                )));
            }
            let service = digits(&hpm[0..3], "class of service")?;
            let country = digits(&hpm[3..6], "country code")?;
            let postal = &hpm[6..];
            let rest: String = field.chars().skip(6 + plen).collect();
            data[0] = mode;
            set_bits(&mut data, &COUNTRY_BITS, country);
            set_bits(&mut data, &SERVICE_BITS, service);
            if mode == 2 {
                // US ZIP+4; "0000" for no extension still counts 9 digits.
                let z = digits(postal, "postal code")?;
                set_bits(&mut data, &POST2_BITS, z);
                set_bits(&mut data, &POST2_LEN_BITS, 9);
            } else {
                for (i, c) in postal.bytes().enumerate() {
                    let c = c.to_ascii_uppercase();
                    let v = find(SET_A, c).filter(|v| *v < 59).ok_or_else(|| {
                        MaxiError::BadPrimary(format!(
                            "postal code {postal:?} must be A-Z, 0-9 or space"
                        ))
                    })?;
                    set_bits(&mut data, &POST3_BITS[i], u32::from(v));
                }
            }
            let cws = text_codewords(&rest)?;
            if cws.len() > 84 {
                return Err(MaxiError::TooLong {
                    needed: cws.len(),
                    capacity: 84,
                });
            }
            data[10..10 + cws.len()].copy_from_slice(&cws);
            data[10 + cws.len()..].fill(PAD);
        }
        4 | 6 => {
            let cws = text_codewords(field)?;
            if cws.len() > 93 {
                return Err(MaxiError::TooLong {
                    needed: cws.len(),
                    capacity: 93,
                });
            }
            data[0] = mode;
            data[1..1 + cws.len()].copy_from_slice(&cws);
            data[1 + cws.len()..].fill(PAD);
        }
        m => return Err(MaxiError::UnsupportedMode(m)),
    }
    // Primary: 10 data + 10 EC. Secondary: 84 data + 40 EC, interleaved
    // as two RS blocks over the even and odd codewords.
    let mut cw = [0u8; 144];
    cw[..10].copy_from_slice(&data[..10]);
    cw[10..20].copy_from_slice(&rs_ec(&data[..10], 10));
    let sec = &data[10..94];
    cw[20..104].copy_from_slice(sec);
    for parity in 0..2 {
        let block: Vec<u8> = sec.iter().skip(parity).step_by(2).copied().collect();
        for (k, e) in rs_ec(&block, 20).into_iter().enumerate() {
            cw[104 + parity + 2 * k] = e;
        }
    }
    let mut grid = [[false; 30]; 33];
    for (y, row) in BITNR.iter().enumerate() {
        for (x, &bit) in row.iter().enumerate() {
            grid[y][x] = match bit {
                -2 => true,
                b if b >= 0 => {
                    let b = b as usize;
                    cw[b / 6] >> (5 - b % 6) & 1 == 1
                }
                _ => false,
            };
        }
    }
    Ok(grid)
}

/// GF(64) with primitive polynomial x^6 + x + 1, as MaxiCode uses.
struct Gf {
    exp: [u8; 126],
    log: [u8; 64],
}

impl Gf {
    fn new() -> Self {
        let mut exp = [0u8; 126];
        let mut log = [0u8; 64];
        let mut x: u8 = 1;
        for i in 0..63 {
            exp[i] = x;
            exp[i + 63] = x;
            log[x as usize] = i as u8;
            x <<= 1;
            if x & 0x40 != 0 {
                x ^= 0x43;
            }
        }
        Self { exp, log }
    }

    fn mul(&self, a: u8, b: u8) -> u8 {
        if a == 0 || b == 0 {
            0
        } else {
            self.exp[self.log[a as usize] as usize + self.log[b as usize] as usize]
        }
    }
}

/// Reed-Solomon check codewords (generator roots a^1..a^n).
fn rs_ec(data: &[u8], n: usize) -> Vec<u8> {
    let gf = Gf::new();
    // Generator polynomial, highest degree first, leading 1 implied.
    let mut g = vec![1u8];
    for i in 1..=n {
        let root = gf.exp[i % 63];
        let mut next = vec![0u8; g.len() + 1];
        for (j, &c) in g.iter().enumerate() {
            next[j] ^= c;
            next[j + 1] ^= gf.mul(c, root);
        }
        g = next;
    }
    let mut rem = vec![0u8; n];
    for &d in data {
        let f = d ^ rem[0];
        rem.rotate_left(1);
        rem[n - 1] = 0;
        for k in 0..n {
            rem[k] ^= gf.mul(g[k + 1], f);
        }
    }
    rem
}

// Module placement: codeword bit (6 per codeword, MSB first) for each
// module; -2 = dark orientation module, -1 = light orientation module,
// -3 = no data (bullseye area and the unused last module of odd rows).
// From ZXing/rxing (Apache-2.0), see NOTICE.
#[rustfmt::skip]
const BITNR: [[i16; 30]; 33] = [
    [121, 120, 127, 126, 133, 132, 139, 138, 145, 144, 151, 150, 157, 156, 163, 162, 169, 168, 175, 174, 181, 180, 187, 186, 193, 192, 199, 198, -2, -2],
    [123, 122, 129, 128, 135, 134, 141, 140, 147, 146, 153, 152, 159, 158, 165, 164, 171, 170, 177, 176, 183, 182, 189, 188, 195, 194, 201, 200, 816, -3],
    [125, 124, 131, 130, 137, 136, 143, 142, 149, 148, 155, 154, 161, 160, 167, 166, 173, 172, 179, 178, 185, 184, 191, 190, 197, 196, 203, 202, 818, 817],
    [283, 282, 277, 276, 271, 270, 265, 264, 259, 258, 253, 252, 247, 246, 241, 240, 235, 234, 229, 228, 223, 222, 217, 216, 211, 210, 205, 204, 819, -3],
    [285, 284, 279, 278, 273, 272, 267, 266, 261, 260, 255, 254, 249, 248, 243, 242, 237, 236, 231, 230, 225, 224, 219, 218, 213, 212, 207, 206, 821, 820],
    [287, 286, 281, 280, 275, 274, 269, 268, 263, 262, 257, 256, 251, 250, 245, 244, 239, 238, 233, 232, 227, 226, 221, 220, 215, 214, 209, 208, 822, -3],
    [289, 288, 295, 294, 301, 300, 307, 306, 313, 312, 319, 318, 325, 324, 331, 330, 337, 336, 343, 342, 349, 348, 355, 354, 361, 360, 367, 366, 824, 823],
    [291, 290, 297, 296, 303, 302, 309, 308, 315, 314, 321, 320, 327, 326, 333, 332, 339, 338, 345, 344, 351, 350, 357, 356, 363, 362, 369, 368, 825, -3],
    [293, 292, 299, 298, 305, 304, 311, 310, 317, 316, 323, 322, 329, 328, 335, 334, 341, 340, 347, 346, 353, 352, 359, 358, 365, 364, 371, 370, 827, 826],
    [409, 408, 403, 402, 397, 396, 391, 390, 79, 78, -2, -2, 13, 12, 37, 36, 2, -1, 44, 43, 109, 108, 385, 384, 379, 378, 373, 372, 828, -3],
    [411, 410, 405, 404, 399, 398, 393, 392, 81, 80, 40, -2, 15, 14, 39, 38, 3, -1, -1, 45, 111, 110, 387, 386, 381, 380, 375, 374, 830, 829],
    [413, 412, 407, 406, 401, 400, 395, 394, 83, 82, 41, -3, -3, -3, -3, -3, 5, 4, 47, 46, 113, 112, 389, 388, 383, 382, 377, 376, 831, -3],
    [415, 414, 421, 420, 427, 426, 103, 102, 55, 54, 16, -3, -3, -3, -3, -3, -3, -3, 20, 19, 85, 84, 433, 432, 439, 438, 445, 444, 833, 832],
    [417, 416, 423, 422, 429, 428, 105, 104, 57, 56, -3, -3, -3, -3, -3, -3, -3, -3, 22, 21, 87, 86, 435, 434, 441, 440, 447, 446, 834, -3],
    [419, 418, 425, 424, 431, 430, 107, 106, 59, 58, -3, -3, -3, -3, -3, -3, -3, -3, -3, 23, 89, 88, 437, 436, 443, 442, 449, 448, 836, 835],
    [481, 480, 475, 474, 469, 468, 48, -2, 30, -3, -3, -3, -3, -3, -3, -3, -3, -3, -3, 0, 53, 52, 463, 462, 457, 456, 451, 450, 837, -3],
    [483, 482, 477, 476, 471, 470, 49, -1, -2, -3, -3, -3, -3, -3, -3, -3, -3, -3, -3, -3, -2, -1, 465, 464, 459, 458, 453, 452, 839, 838],
    [485, 484, 479, 478, 473, 472, 51, 50, 31, -3, -3, -3, -3, -3, -3, -3, -3, -3, -3, 1, -2, 42, 467, 466, 461, 460, 455, 454, 840, -3],
    [487, 486, 493, 492, 499, 498, 97, 96, 61, 60, -3, -3, -3, -3, -3, -3, -3, -3, -3, 26, 91, 90, 505, 504, 511, 510, 517, 516, 842, 841],
    [489, 488, 495, 494, 501, 500, 99, 98, 63, 62, -3, -3, -3, -3, -3, -3, -3, -3, 28, 27, 93, 92, 507, 506, 513, 512, 519, 518, 843, -3],
    [491, 490, 497, 496, 503, 502, 101, 100, 65, 64, 17, -3, -3, -3, -3, -3, -3, -3, 18, 29, 95, 94, 509, 508, 515, 514, 521, 520, 845, 844],
    [559, 558, 553, 552, 547, 546, 541, 540, 73, 72, 32, -3, -3, -3, -3, -3, -3, 10, 67, 66, 115, 114, 535, 534, 529, 528, 523, 522, 846, -3],
    [561, 560, 555, 554, 549, 548, 543, 542, 75, 74, -2, -1, 7, 6, 35, 34, 11, -2, 69, 68, 117, 116, 537, 536, 531, 530, 525, 524, 848, 847],
    [563, 562, 557, 556, 551, 550, 545, 544, 77, 76, -2, 33, 9, 8, 25, 24, -1, -2, 71, 70, 119, 118, 539, 538, 533, 532, 527, 526, 849, -3],
    [565, 564, 571, 570, 577, 576, 583, 582, 589, 588, 595, 594, 601, 600, 607, 606, 613, 612, 619, 618, 625, 624, 631, 630, 637, 636, 643, 642, 851, 850],
    [567, 566, 573, 572, 579, 578, 585, 584, 591, 590, 597, 596, 603, 602, 609, 608, 615, 614, 621, 620, 627, 626, 633, 632, 639, 638, 645, 644, 852, -3],
    [569, 568, 575, 574, 581, 580, 587, 586, 593, 592, 599, 598, 605, 604, 611, 610, 617, 616, 623, 622, 629, 628, 635, 634, 641, 640, 647, 646, 854, 853],
    [727, 726, 721, 720, 715, 714, 709, 708, 703, 702, 697, 696, 691, 690, 685, 684, 679, 678, 673, 672, 667, 666, 661, 660, 655, 654, 649, 648, 855, -3],
    [729, 728, 723, 722, 717, 716, 711, 710, 705, 704, 699, 698, 693, 692, 687, 686, 681, 680, 675, 674, 669, 668, 663, 662, 657, 656, 651, 650, 857, 856],
    [731, 730, 725, 724, 719, 718, 713, 712, 707, 706, 701, 700, 695, 694, 689, 688, 683, 682, 677, 676, 671, 670, 665, 664, 659, 658, 653, 652, 858, -3],
    [733, 732, 739, 738, 745, 744, 751, 750, 757, 756, 763, 762, 769, 768, 775, 774, 781, 780, 787, 786, 793, 792, 799, 798, 805, 804, 811, 810, 860, 859],
    [735, 734, 741, 740, 747, 746, 753, 752, 759, 758, 765, 764, 771, 770, 777, 776, 783, 782, 789, 788, 795, 794, 801, 800, 807, 806, 813, 812, 861, -3],
    [737, 736, 743, 742, 749, 748, 755, 754, 761, 760, 767, 766, 773, 772, 779, 778, 785, 784, 791, 790, 797, 796, 803, 802, 809, 808, 815, 814, 863, 862],
];
