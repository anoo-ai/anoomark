// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

use std::fmt::Write;

use crate::{Label, Shape};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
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
        let _ = writeln!(s, r##"<rect width="100%" height="100%" fill="#fff"/>"##);
        let _ = writeln!(s, r##"<g fill="#000">"##);
        for shape in &self.shapes {
            match shape {
                Shape::Rect { x, y, w, h } => {
                    let _ = writeln!(s, r#"<rect x="{x}" y="{y}" width="{w}" height="{h}"/>"#);
                }
                Shape::Text {
                    x,
                    y,
                    h,
                    w,
                    text,
                    rotation,
                } => {
                    // Font 0 is a condensed sans; approximate with a system sans.
                    let stretch = if *w > 0.0 {
                        format!(
                            r#" textLength="{}" lengthAdjust="spacingAndGlyphs""#,
                            w * 0.6 * text.chars().count() as f64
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
                        r#"<text xml:space="preserve"{turn} x="{tx}" y="{}" font-family="Arial Narrow, Roboto Condensed, Helvetica, sans-serif" font-weight="bold" font-size="{h}"{stretch}>{}</text>"#,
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
        s.push_str("</g>\n</svg>\n");
        s
    }
}
