// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Label preview as a PNG image, text included, so an AI assistant can
//! look at what it built and compare it with a photo of the real label.

use std::sync::OnceLock;

use resvg::tiny_skia::{Color, Pixmap, Transform};
use resvg::usvg::{self, fontdb, FontdbResolver};

/// Largest image produced, in pixels (about 4 Mpixel), so a large label
/// stays a reasonable size for a model's context.
const MAX_PIXELS: f32 = 4.0 * 1024.0 * 1024.0;

fn fonts() -> &'static FontdbResolver {
    static FONTS: OnceLock<FontdbResolver> = OnceLock::new();
    FONTS.get_or_init(|| {
        FontdbResolver::new(|| {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            // Printer fonts are narrow sans faces; use the closest one here.
            let has = |name: &str| {
                db.faces()
                    .any(|f| f.families.iter().any(|(n, _)| n == name))
            };
            let sans = [
                "Arial",
                "Liberation Sans",
                "Helvetica",
                "DejaVu Sans",
                "Noto Sans",
            ]
            .into_iter()
            .find(|n| has(n))
            .map(str::to_owned);
            if let Some(s) = sans {
                db.set_sans_serif_family(s);
            }
            db
        })
    })
}

/// Whether any font is installed; without one, text is left out of the PNG.
pub fn have_fonts() -> bool {
    static ANY: OnceLock<bool> = OnceLock::new();
    *ANY.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        !db.is_empty()
    })
}

/// Render a label's SVG preview to PNG at `scale` pixels per printer dot,
/// on white. `dots` is the label size in printer dots.
pub fn svg_to_png(svg: &str, dots: (f64, f64), scale: f32) -> Result<Vec<u8>, String> {
    let opt = usvg::Options::default();
    let resolvers = usvg::Resolvers {
        font: fonts(),
        ..usvg::Resolvers::default()
    };
    let tree = usvg::Tree::from_str(svg, &opt, &resolvers).map_err(|e| e.to_string())?;
    let (dw, dh) = (dots.0.max(1.0) as f32, dots.1.max(1.0) as f32);
    let mut k = scale.clamp(0.1, 4.0);
    let area = dw * dh * k * k;
    if area > MAX_PIXELS {
        k *= (MAX_PIXELS / area).sqrt();
    }
    let w = (dw * k).round().max(1.0) as u32;
    let h = (dh * k).round().max(1.0) as u32;
    let mut pixmap = Pixmap::new(w, h).ok_or("label is too large to draw")?;
    pixmap.fill(Color::WHITE);
    // The SVG's own size is in millimetres; map it onto the pixel grid.
    let size = tree.size();
    let t = Transform::from_scale(w as f32 / size.width(), h as f32 / size.height());
    resvg::render(&tree, t, &mut pixmap.as_mut());
    pixmap.encode_png().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_a_label_with_its_text() {
        let label = anoomark_zpl::render(
            "^XA^PW406^LL203^FO20,20^A0N,40,40^FDBIN A-01^FS^FO20,80^BCN,60,N^FD12345^FS^XZ",
            203,
        );
        let png = svg_to_png(&label.to_svg(), (label.width, label.height), 1.0).unwrap();
        assert_eq!(&png[1..4], b"PNG");
        // Width and height from the IHDR chunk.
        let w = u32::from_be_bytes(png[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(png[20..24].try_into().unwrap());
        assert_eq!((w, h), (406, 203));
        if have_fonts() {
            let img = Pixmap::decode_png(&png).unwrap();
            // Some dark pixels in the text's line, above the barcode.
            let dark = (20..400)
                .flat_map(|x| (25..58).map(move |y| (x, y)))
                .filter(|&(x, y)| img.pixel(x, y).is_some_and(|p| p.red() < 128))
                .count();
            assert!(dark > 200, "text is drawn: {dark} dark pixels");
        }
    }
}
