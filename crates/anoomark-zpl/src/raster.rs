// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Rasterise a rendered label to a 1-bit image, the way a thermal printer
//! lays dots: a dot is black when its centre is inside a shape.
//!
//! Text is not rasterised (the preview has no printer fonts); everything
//! else is: bars, boxes, graphics, ellipses, polygons, white and reversed
//! fields. That makes the raster suitable for checking barcodes with a
//! scanner library and for pixel comparisons of layouts.

use crate::{Label, Paint, Shape};

/// A 1-bit image, row-major, `true` = black.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raster {
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// Pixels, `width * height`, row-major.
    pub pixels: Vec<bool>,
}

impl Raster {
    /// Is the pixel at (x, y) black? Out of range is white.
    pub fn get(&self, x: usize, y: usize) -> bool {
        x < self.width && y < self.height && self.pixels[y * self.width + x]
    }

    /// 8-bit grey levels (0 black, 255 white) with a white border of
    /// `margin` pixels, as image decoders expect.
    pub fn to_luma(&self, margin: usize) -> (Vec<u8>, usize, usize) {
        let (w, h) = (self.width + 2 * margin, self.height + 2 * margin);
        let mut out = vec![255u8; w * h];
        for y in 0..self.height {
            for x in 0..self.width {
                if self.pixels[y * self.width + x] {
                    out[(y + margin) * w + x + margin] = 0;
                }
            }
        }
        (out, w, h)
    }
}

/// Largest raster produced (64 Mpixel), so untrusted sizes stay bounded.
const MAX_PIXELS: f64 = 64.0 * 1024.0 * 1024.0;

impl Label {
    /// Rasterise at `scale` pixels per printer dot (1.0 = printer
    /// resolution). Text is skipped; see the module docs.
    pub fn rasterize(&self, scale: f64) -> Raster {
        let mut scale = scale.clamp(0.1, 16.0);
        let area = self.width.max(1.0) * self.height.max(1.0) * scale * scale;
        if area > MAX_PIXELS {
            scale *= (MAX_PIXELS / area).sqrt();
        }
        let width = (self.width.max(1.0) * scale).round() as usize;
        let height = (self.height.max(1.0) * scale).round() as usize;
        let mut r = Raster {
            width,
            height,
            pixels: vec![false; width * height],
        };
        for s in &self.shapes {
            paint(&mut r, s, scale, None);
        }
        r
    }
}

fn paint(r: &mut Raster, s: &Shape, k: f64, mode: Option<Paint>) {
    let set = |r: &mut Raster, x: usize, y: usize| {
        let p = &mut r.pixels[y * r.width + x];
        *p = match mode {
            None => true,
            Some(Paint::White) => false,
            Some(Paint::Reverse) => !*p,
        };
    };
    // Pixel index range whose centres fall in [a, b) (in dots).
    let span = |a: f64, b: f64, n: usize| -> (usize, usize) {
        let lo = (a * k - 0.5).ceil().max(0.0);
        let hi = (b * k - 0.5).ceil().max(0.0);
        ((lo as usize).min(n), (hi as usize).min(n))
    };
    match s {
        Shape::Rect { x, y, w, h } => {
            let (x0, x1) = span(*x, x + w, r.width);
            let (y0, y1) = span(*y, y + h, r.height);
            for py in y0..y1 {
                for px in x0..x1 {
                    set(r, px, py);
                }
            }
        }
        Shape::Ellipse { x, y, w, h, t } => {
            let (rx, ry) = (w / 2.0, h / 2.0);
            let (cx, cy) = (x + rx, y + ry);
            let (ix, iy) = (rx - t, ry - t);
            let (x0, x1) = span(*x, x + w, r.width);
            let (y0, y1) = span(*y, y + h, r.height);
            for py in y0..y1 {
                for px in x0..x1 {
                    let (dx, dy) = ((px as f64 + 0.5) / k - cx, (py as f64 + 0.5) / k - cy);
                    let outer = (dx / rx).powi(2) + (dy / ry).powi(2) <= 1.0;
                    let inner = ix > 0.0 && iy > 0.0 && (dx / ix).powi(2) + (dy / iy).powi(2) < 1.0;
                    if outer && !inner {
                        set(r, px, py);
                    }
                }
            }
        }
        Shape::Polygon { rings } => {
            let pts = || rings.iter().flatten();
            let (minx, miny) =
                pts().fold((f64::MAX, f64::MAX), |a, p| (a.0.min(p.0), a.1.min(p.1)));
            let (maxx, maxy) =
                pts().fold((f64::MIN, f64::MIN), |a, p| (a.0.max(p.0), a.1.max(p.1)));
            if minx > maxx {
                return;
            }
            let (x0, x1) = span(minx, maxx, r.width);
            let (y0, y1) = span(miny, maxy, r.height);
            for py in y0..y1 {
                let fy = (py as f64 + 0.5) / k;
                // Even-odd crossings of this scanline.
                let mut xs: Vec<f64> = Vec::new();
                for ring in rings {
                    let n = ring.len();
                    for i in 0..n {
                        let (a, b) = (ring[i], ring[(i + 1) % n]);
                        if (a.1 <= fy) != (b.1 <= fy) {
                            xs.push(a.0 + (fy - a.1) / (b.1 - a.1) * (b.0 - a.0));
                        }
                    }
                }
                xs.sort_by(f64::total_cmp);
                for px in x0..x1 {
                    let fx = (px as f64 + 0.5) / k;
                    if xs.iter().filter(|&&c| c < fx).count() % 2 == 1 {
                        set(r, px, py);
                    }
                }
            }
        }
        Shape::Paint { paint: p, shape } => paint(r, shape, k, Some(*p)),
        Shape::Text { .. } | Shape::Placeholder { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use crate::render;

    #[test]
    fn boxes_and_reverse() {
        // Black box, then a reversed box overlapping half of it.
        let l = render(
            "^XA^PW40^LL20^FO0,0^GB20,20,20^FS^FO10,0^FR^GB20,20,20^FS^XZ",
            203,
        );
        let r = l.rasterize(1.0);
        assert!(r.get(5, 5), "black only");
        assert!(!r.get(15, 5), "black reversed to white");
        assert!(r.get(25, 5), "white reversed to black");
        assert!(!r.get(35, 5));
    }

    #[test]
    fn circle_ring_and_white() {
        let l = render(
            "^XA^PW60^LL60^FO0,0^GC50,5^FS^FO20,20^GB10,10,10,W^FS^XZ",
            203,
        );
        let r = l.rasterize(1.0);
        assert!(r.get(25, 2), "ring top");
        assert!(!r.get(25, 15), "ring hole");
        assert!(!r.get(2, 2), "outside corner");
    }
}
