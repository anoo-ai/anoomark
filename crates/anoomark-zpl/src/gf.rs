// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC
// Decoder drafted by Google Gemini 4 Neon, encoder by Gemini 3.8 Flash (via Antigravity CLI);
// reviewed and tested by the maintainers. See docs/ai-provenance.md.

//! Decoder for ZPL `^GF` (Graphic Field) format `A` data.
//!
//! Supports standard ASCII hexadecimal, ZPL alternative data compression
//! (repeat counts `G`–`Y` / `g`–`z` and row markers `,`, `!`, `:`),
//! raw base64 (`:B64:`), and zlib-compressed base64 (`:Z64:`).

use std::fmt;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use miniz_oxide::inflate::{decompress_to_vec_zlib_with_limit, TINFLStatus};

/// Maximum permitted `total_bytes` (16 MiB) for untrusted input.
const MAX_TOTAL_BYTES: usize = 16 * 1024 * 1024;

/// A 1-bit bitmap, MSB first, 1 = black.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    /// Number of bytes per horizontal row.
    pub bytes_per_row: usize,
    /// Number of horizontal rows in the bitmap.
    pub rows: usize,
    /// Packed 1-bit pixel data, MSB first, with length `bytes_per_row * rows`.
    pub data: Vec<u8>,
}

/// Errors that can occur when decoding a ZPL `^GF` graphic field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GfError {
    /// `total_bytes` or `bytes_per_row` was zero.
    InvalidDimensions,
    /// `total_bytes` or `bytes_per_row` exceeded the 16 MiB safety limit.
    TooLarge {
        /// The maximum permitted byte count (16 MiB).
        limit: usize,
    },
    /// An unexpected character was encountered in ASCII hex data.
    InvalidCharacter(char),
    /// A repeat-count character was not followed by a hexadecimal digit.
    DanglingRepeatCount,
    /// Base64 decoding failed for a `:B64:` or `:Z64:` payload.
    InvalidBase64,
    /// Zlib decompression failed for a `:Z64:` payload.
    InvalidZlib,
    /// No longer returned: data beyond `total_bytes` is ignored. Kept so
    /// existing matches keep compiling.
    DecompressionLimitExceeded,
}

impl fmt::Display for GfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDimensions => {
                write!(f, "total_bytes and bytes_per_row must be non-zero")
            }
            Self::TooLarge { limit } => {
                write!(f, "graphic field exceeds maximum size of {limit} bytes")
            }
            Self::InvalidCharacter(ch) => {
                write!(f, "invalid character {ch:?} in graphic field data")
            }
            Self::DanglingRepeatCount => {
                write!(f, "repeat count was not followed by a hexadecimal digit")
            }
            Self::InvalidBase64 => write!(f, "invalid base64 data in graphic field"),
            Self::InvalidZlib => write!(f, "invalid zlib stream in graphic field"),
            Self::DecompressionLimitExceeded => {
                write!(f, "decompressed graphic field data exceeds total_bytes")
            }
        }
    }
}

impl std::error::Error for GfError {}

/// Decodes ZPL `^GF` format `A` graphic field data into a 1-bit [`Bitmap`].
///
/// The returned bitmap has `rows = ceil(total_bytes / bytes_per_row)` and
/// `data.len() == bytes_per_row * rows`. Missing trailing bytes are padded
/// with zeros, and extra data beyond `total_bytes` is ignored.
///
/// # Errors
///
/// Returns a [`GfError`] if:
/// - `total_bytes` or `bytes_per_row` is `0` ([`GfError::InvalidDimensions`]).
/// - `total_bytes` or `bytes_per_row` exceeds 16 MiB ([`GfError::TooLarge`]).
/// - ASCII hex data contains an unrecognized character ([`GfError::InvalidCharacter`])
///   or a repeat count not followed by a hex digit ([`GfError::DanglingRepeatCount`]).
/// - `:B64:` or `:Z64:` data contains invalid base64 ([`GfError::InvalidBase64`]).
/// - `:Z64:` data is not a valid zlib stream ([`GfError::InvalidZlib`]).
///   A stream longer than `total_bytes` is not an error: like extra ASCII
///   or `:B64:` data, the excess is ignored.
pub fn decode_graphic_field(
    total_bytes: usize,
    bytes_per_row: usize,
    data: &str,
) -> Result<Bitmap, GfError> {
    if total_bytes == 0 || bytes_per_row == 0 {
        return Err(GfError::InvalidDimensions);
    }
    if total_bytes > MAX_TOTAL_BYTES || bytes_per_row > MAX_TOTAL_BYTES {
        return Err(GfError::TooLarge {
            limit: MAX_TOTAL_BYTES,
        });
    }

    let rows = total_bytes.div_ceil(bytes_per_row);
    let bitmap_len = rows.checked_mul(bytes_per_row).ok_or(GfError::TooLarge {
        limit: MAX_TOTAL_BYTES,
    })?;
    let mut bitmap = vec![0u8; bitmap_len];

    let trimmed = data.trim_start();
    if let Some(rest) = trimmed.strip_prefix(":Z64:") {
        let cleaned = strip_crc_and_whitespace(rest);
        let compressed = STANDARD
            .decode(&cleaned)
            .map_err(|_| GfError::InvalidBase64)?;
        // Inflate at most total_bytes; anything beyond is ignored, as for
        // the other encodings (and bounds memory for a zlib bomb).
        let raw = match decompress_to_vec_zlib_with_limit(&compressed, total_bytes) {
            Ok(raw) => raw,
            Err(err) if err.status == TINFLStatus::HasMoreOutput => err.output,
            Err(_) => return Err(GfError::InvalidZlib),
        };
        let copy_len = raw.len().min(total_bytes);
        bitmap[..copy_len].copy_from_slice(&raw[..copy_len]);
    } else if let Some(rest) = trimmed.strip_prefix(":B64:") {
        let cleaned = strip_crc_and_whitespace(rest);
        let raw = STANDARD
            .decode(&cleaned)
            .map_err(|_| GfError::InvalidBase64)?;
        let copy_len = raw.len().min(total_bytes);
        bitmap[..copy_len].copy_from_slice(&raw[..copy_len]);
    } else {
        decode_ascii_hex(data, total_bytes, bytes_per_row, &mut bitmap)?;
    }

    Ok(Bitmap {
        bytes_per_row,
        rows,
        data: bitmap,
    })
}

fn strip_crc_and_whitespace(rest: &str) -> Vec<u8> {
    let payload = rest.split(':').next().unwrap_or("");
    payload
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect()
}

fn decode_ascii_hex(
    data: &str,
    total_bytes: usize,
    bytes_per_row: usize,
    bitmap: &mut [u8],
) -> Result<(), GfError> {
    let total_nibbles = total_bytes * 2;
    let row_nibbles = bytes_per_row * 2;
    let mut nibble_pos: usize = 0;
    let mut pending_count: usize = 0;

    for ch in data.chars() {
        if nibble_pos >= total_nibbles {
            break;
        }
        if ch.is_ascii_whitespace() {
            continue;
        }
        if let Some(hex) = hex_value(ch) {
            let count = if pending_count == 0 { 1 } else { pending_count };
            pending_count = 0;
            nibble_pos = write_repeated_nibble(bitmap, nibble_pos, total_nibbles, hex, count);
            continue;
        }
        if let Some(rep) = repeat_value(ch) {
            pending_count = pending_count.saturating_add(rep);
            continue;
        }
        match ch {
            ',' => {
                if pending_count > 0 {
                    return Err(GfError::DanglingRepeatCount);
                }
                let col_nibble = nibble_pos % row_nibbles;
                let fill_count = row_nibbles - col_nibble;
                nibble_pos = nibble_pos.saturating_add(fill_count).min(total_nibbles);
            }
            '!' => {
                if pending_count > 0 {
                    return Err(GfError::DanglingRepeatCount);
                }
                let col_nibble = nibble_pos % row_nibbles;
                let fill_count = row_nibbles - col_nibble;
                nibble_pos =
                    write_repeated_nibble(bitmap, nibble_pos, total_nibbles, 0x0F, fill_count);
            }
            ':' => {
                if pending_count > 0 {
                    return Err(GfError::DanglingRepeatCount);
                }
                let row = nibble_pos / row_nibbles;
                let col_nibble = nibble_pos % row_nibbles;
                let fill_count = row_nibbles - col_nibble;
                let to_write = fill_count.min(total_nibbles - nibble_pos);
                if row == 0 {
                    nibble_pos += to_write;
                } else if col_nibble == 0 && to_write.is_multiple_of(2) {
                    let byte_count = to_write / 2;
                    let cur_byte = nibble_pos / 2;
                    let prev_byte = cur_byte - bytes_per_row;
                    bitmap.copy_within(prev_byte..prev_byte + byte_count, cur_byte);
                    nibble_pos += to_write;
                } else {
                    let prev_row_start = (row - 1) * row_nibbles;
                    for offset in 0..to_write {
                        let src = read_nibble(bitmap, prev_row_start + col_nibble + offset);
                        write_nibble(bitmap, nibble_pos + offset, src);
                    }
                    nibble_pos += to_write;
                }
            }
            _ => return Err(GfError::InvalidCharacter(ch)),
        }
    }

    if pending_count > 0 && nibble_pos < total_nibbles {
        return Err(GfError::DanglingRepeatCount);
    }

    Ok(())
}

fn hex_value(ch: char) -> Option<u8> {
    match ch {
        '0'..='9' => Some(ch as u8 - b'0'),
        'A'..='F' => Some(ch as u8 - b'A' + 10),
        'a'..='f' => Some(ch as u8 - b'a' + 10),
        _ => None,
    }
}

fn repeat_value(ch: char) -> Option<usize> {
    match ch {
        'G'..='Y' => Some((ch as u8 - b'G' + 1) as usize),
        'g'..='z' => Some(((ch as u8 - b'g' + 1) as usize) * 20),
        _ => None,
    }
}

fn read_nibble(buf: &[u8], nibble_pos: usize) -> u8 {
    let byte = buf[nibble_pos / 2];
    if nibble_pos.is_multiple_of(2) {
        byte >> 4
    } else {
        byte & 0x0F
    }
}

fn write_nibble(buf: &mut [u8], nibble_pos: usize, nibble: u8) {
    let byte_idx = nibble_pos / 2;
    if nibble_pos.is_multiple_of(2) {
        buf[byte_idx] |= nibble << 4;
    } else {
        buf[byte_idx] |= nibble & 0x0F;
    }
}

fn write_repeated_nibble(
    buf: &mut [u8],
    mut nibble_pos: usize,
    total_nibbles: usize,
    nibble: u8,
    count: usize,
) -> usize {
    let to_write = count.min(total_nibbles - nibble_pos);
    if nibble == 0 {
        return nibble_pos + to_write;
    }

    let mut left = to_write;
    if left > 0 && !nibble_pos.is_multiple_of(2) {
        write_nibble(buf, nibble_pos, nibble);
        nibble_pos += 1;
        left -= 1;
    }

    let full_bytes = left / 2;
    if full_bytes > 0 {
        let byte_val = (nibble << 4) | nibble;
        let start = nibble_pos / 2;
        buf[start..start + full_bytes].fill(byte_val);
        nibble_pos += full_bytes * 2;
        left -= full_bytes * 2;
    }

    if left == 1 {
        write_nibble(buf, nibble_pos, nibble);
        nibble_pos += 1;
    }

    nibble_pos
}

// ---- Encoder: drafted by Google Gemini 3.8 Flash (via Antigravity CLI), reviewed and tested by the maintainers. ----

const HEX_DIGITS: &[u8; 16] = b"0123456789ABCDEF";

/// Encodes a 1-bit [`Bitmap`] into the `data` portion of a ZPL `^GF` command
/// using Zebra's Alternative Data Compression Scheme.
///
/// Each horizontal row of the bitmap is encoded as uppercase ASCII hex nibbles:
/// - If a row is identical to the row immediately preceding it, it is encoded
///   as a single colon (`:`).
/// - Otherwise, trailing zero (`0`) digits are stripped and replaced with a comma
///   (`,`), or trailing one (`F`) digits are stripped and replaced with an
///   exclamation mark (`!`), whichever is shorter (with no marker if the row
///   ends neither way). A row that is entirely zero is encoded as `,`.
/// - Remaining digits are run-length encoded: a run of $n \ge 2$ identical
///   digits is written as repeat-count characters followed by the digit, where
///   the count is the sum of `g`..`z` (multiples of 20 from 20 to 400, largest
///   first, repeated as needed for n > 400) plus `G`..`Y` (1 to 19). Single
///   digits are written as-is.
/// - No newlines are emitted.
///
/// Decoding the returned string with [`decode_graphic_field`] produces a bitmap
/// identical to `bitmap`.
#[must_use]
pub fn encode_ascii_compressed(bitmap: &Bitmap) -> String {
    if bitmap.bytes_per_row == 0 || bitmap.rows == 0 || bitmap.data.is_empty() {
        return String::new();
    }

    let mut out = String::new();
    let mut prev_row: Option<&[u8]> = None;
    let mut nibbles = Vec::with_capacity(bitmap.bytes_per_row * 2);

    for row in bitmap
        .data
        .chunks_exact(bitmap.bytes_per_row)
        .take(bitmap.rows)
    {
        if let Some(prev) = prev_row {
            if row == prev {
                out.push(':');
                continue;
            }
        }
        prev_row = Some(row);

        nibbles.clear();
        for &byte in row {
            nibbles.push(byte >> 4);
            nibbles.push(byte & 0x0F);
        }

        let mut trailing_zeros = 0;
        while trailing_zeros < nibbles.len() && nibbles[nibbles.len() - 1 - trailing_zeros] == 0 {
            trailing_zeros += 1;
        }

        let mut trailing_fs = 0;
        while trailing_fs < nibbles.len() && nibbles[nibbles.len() - 1 - trailing_fs] == 0x0F {
            trailing_fs += 1;
        }

        let (remaining, marker) = if trailing_zeros > 0 {
            (&nibbles[..nibbles.len() - trailing_zeros], Some(','))
        } else if trailing_fs > 0 {
            (&nibbles[..nibbles.len() - trailing_fs], Some('!'))
        } else {
            (&nibbles[..], None)
        };

        let mut i = 0;
        while i < remaining.len() {
            let nibble = remaining[i];
            let mut run_len = 1;
            while i + run_len < remaining.len() && remaining[i + run_len] == nibble {
                run_len += 1;
            }
            push_rle_run(&mut out, nibble, run_len);
            i += run_len;
        }

        if let Some(m) = marker {
            out.push(m);
        }
    }

    out
}

/// Formats a 1-bit [`Bitmap`] as a complete ZPL `^GF` graphic field command.
///
/// The returned string has the format:
/// `^GFA,{total},{total},{bytes_per_row},{data}^FS`
/// where `{total}` is `bitmap.data.len()`, `{bytes_per_row}` is
/// `bitmap.bytes_per_row`, and `{data}` is the compressed payload produced by
/// [`encode_ascii_compressed`].
#[must_use]
pub fn gf_command(bitmap: &Bitmap) -> String {
    let total = bitmap.data.len();
    let data = encode_ascii_compressed(bitmap);
    format!("^GFA,{total},{total},{},{data}^FS", bitmap.bytes_per_row)
}

fn push_rle_run(out: &mut String, nibble: u8, mut count: usize) {
    if count == 0 {
        return;
    }
    if count == 1 {
        out.push(char::from(HEX_DIGITS[(nibble & 0x0F) as usize]));
        return;
    }

    while count >= 400 {
        out.push('z');
        count -= 400;
    }

    let mult = count / 20;
    if mult > 0 {
        let ch = char::from(b'g' + mult as u8 - 1);
        out.push(ch);
        count %= 20;
    }

    if count > 0 {
        let ch = char::from(b'G' + count as u8 - 1);
        out.push(ch);
    }

    out.push(char::from(HEX_DIGITS[(nibble & 0x0F) as usize]));
}

#[cfg(test)]
mod encoder_tests {
    use super::*;

    fn assert_round_trip(bm: &Bitmap) {
        let encoded = encode_ascii_compressed(bm);
        let decoded = decode_graphic_field(bm.data.len(), bm.bytes_per_row, &encoded)
            .expect("decoding encoded graphic field must succeed");
        assert_eq!(&decoded, bm);
    }

    #[test]
    fn round_trip_all_zero() {
        let bm = Bitmap {
            bytes_per_row: 4,
            rows: 8,
            data: vec![0x00; 32],
        };
        let encoded = encode_ascii_compressed(&bm);
        assert_eq!(encoded, ",:::::::");
        assert_round_trip(&bm);
    }

    #[test]
    fn round_trip_all_0xff() {
        let bm = Bitmap {
            bytes_per_row: 4,
            rows: 8,
            data: vec![0xFF; 32],
        };
        let encoded = encode_ascii_compressed(&bm);
        assert_eq!(encoded, "!:::::::");
        assert_round_trip(&bm);
    }

    #[test]
    fn round_trip_checkerboard() {
        let bytes_per_row = 8;
        let rows = 8;
        let mut data = Vec::with_capacity(bytes_per_row * rows);
        for r in 0..rows {
            for c in 0..bytes_per_row {
                data.push(if (r + c) % 2 == 0 { 0xAA } else { 0x55 });
            }
        }
        let bm = Bitmap {
            bytes_per_row,
            rows,
            data,
        };
        assert_round_trip(&bm);
    }

    #[test]
    fn round_trip_repeated_rows() {
        let bytes_per_row = 4;
        let row_a = vec![0x12, 0x34, 0x56, 0x78];
        let row_b = vec![0xDE, 0xAD, 0xBE, 0xEF];
        let row_c = vec![0x00, 0x00, 0x00, 0x01];

        let mut data = Vec::new();
        data.extend_from_slice(&row_a);
        data.extend_from_slice(&row_a);
        data.extend_from_slice(&row_b);
        data.extend_from_slice(&row_b);
        data.extend_from_slice(&row_b);
        data.extend_from_slice(&row_c);
        data.extend_from_slice(&row_a);

        let bm = Bitmap {
            bytes_per_row,
            rows: 7,
            data,
        };
        assert_round_trip(&bm);
    }

    #[test]
    fn round_trip_fifty_byte_wide_identical() {
        let bytes_per_row = 50;
        let rows = 3;
        let bm = Bitmap {
            bytes_per_row,
            rows,
            data: vec![0xAA; bytes_per_row * rows],
        };
        let encoded = encode_ascii_compressed(&bm);
        // 50 bytes = 100 nibbles of 'A', 100 = 5 * 20 -> 'k' ('g'-range)
        assert_eq!(encoded, "kA::");
        assert_round_trip(&bm);
    }

    #[test]
    fn round_trip_pseudo_random_lcg() {
        let bytes_per_row = 32;
        let rows = 64;
        let mut state: u64 = 0x1234_5678_9ABC_DEF0;
        let mut data = vec![0u8; bytes_per_row * rows];
        for byte in &mut data {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            *byte = (state >> 33) as u8;
        }
        let bm = Bitmap {
            bytes_per_row,
            rows,
            data,
        };
        assert_round_trip(&bm);
    }

    #[test]
    fn test_gf_command_format() {
        let bm = Bitmap {
            bytes_per_row: 2,
            rows: 2,
            data: vec![0x00, 0x00, 0x00, 0x00],
        };
        let cmd = gf_command(&bm);
        assert_eq!(cmd, "^GFA,4,4,2,,:^FS");
    }

    #[test]
    fn round_trip_large_run() {
        // 250 bytes = 500 nibbles: 400 ('z') + 100 ('k') of '3'
        let bytes_per_row = 250;
        let rows = 1;
        let bm = Bitmap {
            bytes_per_row,
            rows,
            data: vec![0x33; bytes_per_row * rows],
        };
        let encoded = encode_ascii_compressed(&bm);
        assert_eq!(encoded, "zk3");
        assert_round_trip(&bm);
    }

    #[test]
    fn round_trip_trailing_f() {
        let bm = Bitmap {
            bytes_per_row: 4,
            rows: 2,
            data: vec![0x12, 0x34, 0xFF, 0xFF, 0x12, 0x34, 0xFF, 0xFF],
        };
        let encoded = encode_ascii_compressed(&bm);
        assert_eq!(encoded, "1234!:");
        assert_round_trip(&bm);
    }
}

#[cfg(test)]
mod tests {
    use miniz_oxide::deflate::compress_to_vec_zlib;

    use super::*;

    #[test]
    fn dimension_validation() {
        assert_eq!(
            decode_graphic_field(0, 4, ""),
            Err(GfError::InvalidDimensions)
        );
        assert_eq!(
            decode_graphic_field(4, 0, ""),
            Err(GfError::InvalidDimensions)
        );
        assert_eq!(
            decode_graphic_field(MAX_TOTAL_BYTES + 1, 1, ""),
            Err(GfError::TooLarge {
                limit: MAX_TOTAL_BYTES
            })
        );
        assert_eq!(
            decode_graphic_field(1, MAX_TOTAL_BYTES + 1, ""),
            Err(GfError::TooLarge {
                limit: MAX_TOTAL_BYTES
            })
        );
    }

    #[test]
    fn basic_hex_case_insensitive_and_whitespace() {
        let bmp = decode_graphic_field(4, 2, " \r\n 0a B1 \t c2\nD3 ").unwrap();
        assert_eq!(bmp.bytes_per_row, 2);
        assert_eq!(bmp.rows, 2);
        assert_eq!(bmp.data, vec![0x0A, 0xB1, 0xC2, 0xD3]);
    }

    #[test]
    fn ceiling_rows_and_padding() {
        let bmp = decode_graphic_field(5, 3, "0102030405").unwrap();
        assert_eq!(bmp.bytes_per_row, 3);
        assert_eq!(bmp.rows, 2);
        assert_eq!(bmp.data.len(), 6);
        assert_eq!(bmp.data, vec![0x01, 0x02, 0x03, 0x04, 0x05, 0x00]);
    }

    #[test]
    fn short_data_pads_with_zero_including_odd_nibble() {
        let bmp = decode_graphic_field(4, 2, "A").unwrap();
        assert_eq!(bmp.data, vec![0xA0, 0x00, 0x00, 0x00]);

        let empty = decode_graphic_field(3, 3, "   \r\n ").unwrap();
        assert_eq!(empty.data, vec![0x00, 0x00, 0x00]);
    }

    #[test]
    fn extra_data_beyond_total_bytes_is_ignored() {
        let bmp = decode_graphic_field(2, 2, "AABBCCDD@@@H").unwrap();
        assert_eq!(bmp.data, vec![0xAA, 0xBB]);
    }

    #[test]
    fn repeat_counts_single_and_combined() {
        // G = 1, H = 2, Y = 19, g = 20, z = 400
        let bmp = decode_graphic_field(2, 2, "G1H2G3").unwrap();
        assert_eq!(bmp.data, vec![0x12, 0x23]);

        // gH = 22 nibbles of F = 11 bytes of 0xFF
        let bmp = decode_graphic_field(11, 11, "gHF").unwrap();
        assert_eq!(bmp.data, vec![0xFF; 11]);

        // zY = 419 nibbles of A (209 bytes of 0xAA + 0xA0)
        let bmp = decode_graphic_field(210, 10, "zYA").unwrap();
        let mut expected = vec![0xAA; 209];
        expected.push(0xA0);
        assert_eq!(bmp.data, expected);
    }

    #[test]
    fn repeat_count_wrapping_rows_and_odd_start() {
        // Start at nibble 1 with 5 nibbles of 0xF, then 2 nibbles of 0x0
        let bmp = decode_graphic_field(4, 2, "1KFK0").unwrap();
        assert_eq!(bmp.data, vec![0x1F, 0xFF, 0xFF, 0x00]);
    }

    #[test]
    fn comma_and_bang_row_markers() {
        // 4 bytes per row (8 nibbles), 4 rows = 16 bytes
        // Row 0: "A," -> 0xA0, 0x00, 0x00, 0x00
        // Row 1: "!"  -> 0xFF, 0xFF, 0xFF, 0xFF
        // Row 2: "123!" -> 0x12, 0x3F, 0xFF, 0xFF
        // Row 3: ","  -> 0x00, 0x00, 0x00, 0x00
        let bmp = decode_graphic_field(16, 4, "A,!123!,").unwrap();
        assert_eq!(
            bmp.data,
            vec![
                0xA0, 0x00, 0x00, 0x00, //
                0xFF, 0xFF, 0xFF, 0xFF, //
                0x12, 0x3F, 0xFF, 0xFF, //
                0x00, 0x00, 0x00, 0x00, //
            ]
        );
    }

    #[test]
    fn colon_repeat_previous_row() {
        // Row 0: ":" -> all zeros (first row)
        // Row 1: "1234" -> 0x12, 0x34
        // Row 2: ":" -> repeats row 1 -> 0x12, 0x34
        // Row 3: "A:" -> nibble 0 is 0xA, remaining nibbles copied from row 2 (2, 3, 4) -> 0xA2, 0x34
        let bmp = decode_graphic_field(8, 2, ":1234:A:").unwrap();
        assert_eq!(
            bmp.data,
            vec![0x00, 0x00, 0x12, 0x34, 0x12, 0x34, 0xA2, 0x34]
        );
    }

    #[test]
    fn invalid_characters_and_dangling_repeat() {
        assert_eq!(
            decode_graphic_field(2, 2, "Z0"),
            Err(GfError::InvalidCharacter('Z'))
        );
        assert_eq!(
            decode_graphic_field(2, 2, "0@"),
            Err(GfError::InvalidCharacter('@'))
        );
        assert_eq!(
            decode_graphic_field(2, 2, "00H"),
            Err(GfError::DanglingRepeatCount)
        );
        assert_eq!(
            decode_graphic_field(2, 2, "H,"),
            Err(GfError::DanglingRepeatCount)
        );
        assert_eq!(
            decode_graphic_field(2, 2, "H!"),
            Err(GfError::DanglingRepeatCount)
        );
        assert_eq!(
            decode_graphic_field(2, 2, "H:"),
            Err(GfError::DanglingRepeatCount)
        );
    }

    #[test]
    fn b64_decoding_with_whitespace_padding_and_truncation() {
        let raw = vec![0xDE, 0xAD, 0xBE, 0xEF];
        let encoded = STANDARD.encode(&raw);
        let payload = format!(" \n:B64:{}\r\n{}:1A2B\n", &encoded[..4], &encoded[4..]);

        let bmp = decode_graphic_field(4, 2, &payload).unwrap();
        assert_eq!(bmp.data, raw);

        // Short payload pads with zero
        let padded = decode_graphic_field(6, 2, &payload).unwrap();
        assert_eq!(padded.data, vec![0xDE, 0xAD, 0xBE, 0xEF, 0x00, 0x00]);

        // Extra bytes beyond total_bytes are ignored
        let truncated = decode_graphic_field(2, 2, &payload).unwrap();
        assert_eq!(truncated.data, vec![0xDE, 0xAD]);

        // Invalid base64
        assert_eq!(
            decode_graphic_field(4, 2, ":B64:!!!invalid!!!:0000"),
            Err(GfError::InvalidBase64)
        );
    }

    #[test]
    fn z64_decoding_and_zip_bomb_protection() {
        let raw = vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66];
        let compressed = compress_to_vec_zlib(&raw, 6);
        let encoded = STANDARD.encode(&compressed);
        let payload = format!(":Z64:{encoded}:FFFF");

        let bmp = decode_graphic_field(6, 3, &payload).unwrap();
        assert_eq!(bmp.rows, 2);
        assert_eq!(bmp.data, raw);

        // Short decompressed output pads with zero
        let padded = decode_graphic_field(9, 3, &payload).unwrap();
        assert_eq!(
            padded.data,
            vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x00, 0x00, 0x00]
        );

        // Zip bomb: inflation stops at total_bytes (extra data is ignored).
        let bomb_raw = vec![0u8; 64 * 1024];
        let bomb_compressed = compress_to_vec_zlib(&bomb_raw, 6);
        let bomb_payload = format!(":Z64:{}:0000", STANDARD.encode(&bomb_compressed));
        assert_eq!(
            decode_graphic_field(16, 4, &bomb_payload).unwrap().data,
            vec![0; 16]
        );

        // Corrupt zlib stream
        let bad_zlib = format!(":Z64:{}:0000", STANDARD.encode(b"not a zlib stream"));
        assert_eq!(
            decode_graphic_field(16, 4, &bad_zlib),
            Err(GfError::InvalidZlib)
        );

        // Invalid base64 in Z64
        assert_eq!(
            decode_graphic_field(16, 4, ":Z64:@@invalid@@:0000"),
            Err(GfError::InvalidBase64)
        );
    }

    #[test]
    fn error_display_messages_are_non_empty() {
        let errors = [
            GfError::InvalidDimensions,
            GfError::TooLarge {
                limit: MAX_TOTAL_BYTES,
            },
            GfError::InvalidCharacter('?'),
            GfError::DanglingRepeatCount,
            GfError::InvalidBase64,
            GfError::InvalidZlib,
            GfError::DecompressionLimitExceeded,
        ];
        for err in errors {
            assert!(!err.to_string().is_empty());
        }
    }
}

/// Independent test vectors written by the maintainers (not by the drafting model).
#[cfg(test)]
mod maintainer_tests {
    use super::*;

    fn d(total: usize, per_row: usize, s: &str) -> Vec<u8> {
        decode_graphic_field(total, per_row, s).unwrap().data
    }

    #[test]
    fn plain_hex() {
        assert_eq!(d(4, 2, "FFFF0000"), vec![0xFF, 0xFF, 0, 0]);
        assert_eq!(d(2, 2, "ab\r\ncd"), vec![0xAB, 0xCD]);
    }

    #[test]
    fn repeat_counts() {
        assert_eq!(d(2, 2, "IF0"), vec![0xFF, 0xF0]);
        assert_eq!(d(10, 10, "gF"), vec![0xFF; 10]);
        let mut v = vec![0xFF; 10];
        v.push(0xF0);
        assert_eq!(d(11, 11, "gGF0"), v);
    }

    #[test]
    fn row_markers() {
        assert_eq!(d(2, 2, "F,"), vec![0xF0, 0]);
        assert_eq!(d(2, 2, "0!"), vec![0x0F, 0xFF]);
        assert_eq!(d(6, 2, "ABCD::"), vec![0xAB, 0xCD, 0xAB, 0xCD, 0xAB, 0xCD]);
        assert_eq!(d(4, 2, ",FFFF"), vec![0, 0, 0xFF, 0xFF]);
        assert_eq!(d(4, 2, ":FFFF"), vec![0, 0, 0xFF, 0xFF]);
    }

    #[test]
    fn padding_and_overflow() {
        assert_eq!(d(4, 2, "FF"), vec![0xFF, 0, 0, 0]);
        assert_eq!(d(2, 2, "FFFFFFFF"), vec![0xFF, 0xFF]);
    }

    #[test]
    fn base64_payloads() {
        // zlib/base64 of FF 00 AA 55 0F F0, generated with Node's zlib.
        let want = vec![0xFF, 0, 0xAA, 0x55, 0x0F, 0xF0];
        assert_eq!(d(6, 2, ":Z64:eJz7z7AqlP8DAAq1Av4=:1234"), want);
        assert_eq!(d(6, 2, ":B64:/wCqVQ/w:ABCD"), want);
    }

    #[test]
    fn zip_bomb_is_bounded() {
        // 1 MiB of zeros compressed to ~1 KiB, declared as 16 bytes.
        if let Ok(m) = decode_graphic_field(16, 2, ":Z64:eJztwTEBAAAAwqD1T20IX6AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAD4DAPAAAQ==:0000") {
            assert_eq!(m.data.len(), 16);
        }
    }

    fn round_trip(bpr: usize, data: Vec<u8>) -> String {
        let bm = Bitmap {
            bytes_per_row: bpr,
            rows: data.len() / bpr,
            data,
        };
        let s = encode_ascii_compressed(&bm);
        assert_eq!(
            decode_graphic_field(bm.data.len(), bpr, &s).unwrap(),
            bm,
            "{s}"
        );
        s
    }

    #[test]
    fn encoder_round_trips() {
        assert_eq!(round_trip(2, vec![0, 0]), ",");
        assert_eq!(round_trip(2, vec![0xFF, 0xFF]), "!");
        assert_eq!(round_trip(2, vec![0xAB, 0xCD, 0xAB, 0xCD]), "ABCD:");
        assert_eq!(round_trip(3, vec![0x11, 0x10, 0x00]), "I1,");
        assert!(round_trip(300, vec![0x55; 300]).len() < 10);
        let mut x: u32 = 7;
        let mut v = Vec::new();
        for _ in 0..4000 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            v.push(if x >> 28 > 10 { (x >> 16) as u8 } else { 0 });
        }
        round_trip(40, v);
    }
}
