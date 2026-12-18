// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

use std::fmt::Write;

use crate::{Label, Paint, Shape};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Write one shape; `attr` is extra paint attributes (empty for black).
fn shape(s: &mut String, sh: &Shape, attr: &str) {
    match sh {
        Shape::Rect { x, y, w, h } => {
            let _ = writeln!(
                s,
                r#"<rect x="{x}" y="{y}" width="{w}" height="{h}"{attr}/>"#
            );
        }
        Shape::Ellipse { x, y, w, h, t } => {
            let (rx, ry) = (w / 2.0, h / 2.0);
            let (cx, cy) = (x + rx, y + ry);
            if *t * 2.0 >= w.min(*h) {
                let _ = writeln!(
                    s,
                    r#"<ellipse cx="{cx}" cy="{cy}" rx="{rx}" ry="{ry}"{attr}/>"#
                );
            } else {
                // A ring: outer ellipse minus inner, filled even-odd.
                let (ix, iy) = (rx - t, ry - t);
                let _ = writeln!(
                    s,
                    r#"<path fill-rule="evenodd" d="M{} {cy}a{rx} {ry} 0 1 0 {} 0a{rx} {ry} 0 1 0 {} 0zM{} {cy}a{ix} {iy} 0 1 0 {} 0a{ix} {iy} 0 1 0 {} 0z"{attr}/>"#,
                    cx - rx,
                    2.0 * rx,
                    -2.0 * rx,
                    cx - ix,
                    2.0 * ix,
                    -2.0 * ix
                );
            }
        }
        Shape::Polygon { rings } => {
            let mut d = String::new();
            for ring in rings {
                for (i, (px, py)) in ring.iter().enumerate() {
                    let _ = write!(d, "{}{px:.2} {py:.2}", if i == 0 { "M" } else { "L" });
                }
                d.push('z');
            }
            if !d.is_empty() {
                let _ = writeln!(s, r#"<path fill-rule="evenodd" d="{d}"{attr}/>"#);
            }
        }
        Shape::Paint {
            paint,
            shape: inner,
        } => {
            let attr = match paint {
                Paint::White => r##" fill="#fff""##,
                // White drawn with "difference" blending inverts what is
                // under it: exactly ZPL field reverse on a white label.
                Paint::Reverse => r##" fill="#fff" style="mix-blend-mode:difference""##,
            };
            shape(s, inner, attr);
        }
        Shape::Text {
            x,
            y,
            h,
            w,
            text,
            mono,
            rotation,
        } => {
            // Trailing spaces draw nothing; leaving them out keeps the
            // glyphs from being stretched over blank room.
            let text = text.trim_end();
            // Font 0 is a condensed sans; approximate with a system sans,
            // stretched to the width the layout gives each character.
            let stretch = if *w > 0.0 && !text.is_empty() {
                format!(
                    r#" textLength="{}" lengthAdjust="spacingAndGlyphs""#,
                    crate::render::text_width(*h, *w, *mono, text)
                )
            } else {
                String::new()
            };
            // Rotated text is drawn at the local origin, then turned.
            let (tx, ty, turn) = if *rotation == 0 {
                (*x, *y, String::new())
            } else {
                (
                    0.0,
                    0.0,
                    format!(r#" transform="translate({x} {y}) rotate({rotation})""#),
                )
            };
            let _ = writeln!(
                s,
                r#"<text xml:space="preserve"{turn} x="{tx}" y="{}" font-family="Arial Narrow, Roboto Condensed, Helvetica, sans-serif" font-weight="bold" font-size="{h}"{stretch}{attr}>{}</text>"#,
                ty + h * 0.85,
                esc(text)
            );
        }
        Shape::Placeholder { x, y, w, h, label } => {
            let _ = writeln!(
                s,
                r##"<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="#eee" stroke="#c00" stroke-dasharray="4 3"/><text x="{}" y="{}" font-family="sans-serif" font-size="{}" fill="#c00">{}</text>"##,
                x + 3.0,
                y + 14.0,
                12.0,
                esc(label)
            );
        }
    }
}

impl Label {
    /// Render to a standalone SVG document. One SVG unit = one printer dot;
    /// the physical size is set in inches so it prints true to scale.
    pub fn to_svg(&self) -> String {
        let dpi = f64::from(self.dpi);
        let mut s = String::new();
        let _ = writeln!(
            s,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{:.3}in" height="{:.3}in" viewBox="0 0 {} {}" shape-rendering="crispEdges">"#,
            self.width / dpi,
            self.height / dpi,
            self.width,
            self.height
        );
        // The white label is inside the isolated group, so reversed fields
        // blend with it and with nothing outside the preview.
        let _ = writeln!(s, r##"<g style="isolation:isolate">"##);
        let _ = writeln!(s, r##"<rect width="100%" height="100%" fill="#fff"/>"##);
        let _ = writeln!(s, r##"<g fill="#000">"##);
        for sh in &self.shapes {
            shape(&mut s, sh, "");
        }
        s.push_str("</g>\n</g>\n</svg>\n");
        s
    }
}
