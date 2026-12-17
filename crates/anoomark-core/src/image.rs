// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Pictures (logos) for labels: PNG in, a 1-bit printer bitmap out.

use anoomark_zpl::gf::Bitmap;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;

use crate::{Error, Result};

/// Largest PNG accepted, encoded and decoded. Logos are a few KiB.
const MAX_PNG_BYTES: usize = 4 * 1024 * 1024;
const MAX_SIDE: u32 = 4096;

fn err(msg: impl std::fmt::Display) -> Error {
    Error::Template(format!("image: {msg}"))
}

/// Decode a base64 PNG and scale it to `width_dots` wide (nearest
/// neighbour, aspect ratio kept). Pixels darker than `threshold` after
/// flattening onto white are black.
pub(crate) fn to_bitmap(png_base64: &str, width_dots: u32, threshold: u8) -> Result<Bitmap> {
    if png_base64.len() > MAX_PNG_BYTES * 4 / 3 + 4 {
        return Err(err("PNG is larger than 4 MiB"));
    }
    let bytes = STANDARD
        .decode(png_base64.trim())
        .map_err(|e| err(format!("bad base64: {e}")))?;
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    // Expand palettes and low bit depths, strip 16-bit, so every pixel is
    // 8-bit gray, gray+alpha, RGB or RGBA.
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(err)?;
    let info = reader.info();
    let (w, h) = (info.width, info.height);
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(err(format!("{w}x{h} pixels; at most {MAX_SIDE} per side")));
    }
    let mut buf = vec![
        0;
        reader
            .output_buffer_size()
            .ok_or_else(|| err("too large"))?
    ];
    let frame = reader.next_frame(&mut buf).map_err(err)?;
    let channels = frame.color_type.samples();
    let stride = frame.line_size;

    // Luma of a pixel flattened onto a white background.
    let luma = |x: u32, y: u32| -> u8 {
        let p = &buf[y as usize * stride + x as usize * channels..];
        let (v, a) = match channels {
            1 => (u32::from(p[0]), 255),
            2 => (u32::from(p[0]), u32::from(p[1])),
            3 => (
                (299 * u32::from(p[0]) + 587 * u32::from(p[1]) + 114 * u32::from(p[2])) / 1000,
                255,
            ),
            _ => (
                (299 * u32::from(p[0]) + 587 * u32::from(p[1]) + 114 * u32::from(p[2])) / 1000,
                u32::from(p[3]),
            ),
        };
        ((v * a + 255 * (255 - a)) / 255) as u8
    };

    let out_w = width_dots.clamp(1, MAX_SIDE);
    let out_h = ((u64::from(h) * u64::from(out_w) + u64::from(w) / 2) / u64::from(w)).max(1) as u32;
    if out_h > MAX_SIDE {
        return Err(err("scaled picture is taller than 4096 dots"));
    }
    let bytes_per_row = out_w.div_ceil(8) as usize;
    let mut data = vec![0u8; bytes_per_row * out_h as usize];
    for oy in 0..out_h {
        let sy = (u64::from(oy) * u64::from(h) / u64::from(out_h)) as u32;
        for ox in 0..out_w {
            let sx = (u64::from(ox) * u64::from(w) / u64::from(out_w)) as u32;
            if luma(sx, sy) < threshold {
                data[oy as usize * bytes_per_row + ox as usize / 8] |= 0x80 >> (ox % 8);
            }
        }
    }
    Ok(Bitmap {
        bytes_per_row,
        rows: out_h as usize,
        data,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Encode an 8-bit grayscale PNG for tests.
    pub(crate) fn gray_png(w: u32, h: u32, px: &[u8]) -> String {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Grayscale);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().unwrap();
            wr.write_image_data(px).unwrap();
        }
        STANDARD.encode(out)
    }

    #[test]
    fn thresholds_and_scales() {
        // 2x2: black, white / mid-gray, black.
        let png = gray_png(2, 2, &[0, 255, 100, 0]);
        let bm = to_bitmap(&png, 2, 128).unwrap();
        assert_eq!((bm.bytes_per_row, bm.rows), (1, 2));
        assert_eq!(bm.data, vec![0b1000_0000, 0b1100_0000]);
        // Scaled to 4 dots wide: each pixel becomes 2x2.
        let bm = to_bitmap(&png, 4, 50).unwrap();
        assert_eq!(bm.rows, 4);
        assert_eq!(
            bm.data,
            vec![0b1100_0000, 0b1100_0000, 0b0011_0000, 0b0011_0000]
        );
    }

    #[test]
    fn rejects_bad_input() {
        assert!(to_bitmap("not base64!", 10, 128).is_err());
        assert!(to_bitmap(&STANDARD.encode(b"not a png"), 10, 128).is_err());
    }
}
