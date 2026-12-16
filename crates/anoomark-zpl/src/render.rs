// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

use crate::{code128, parse, Command};

/// A primitive in printer dots, origin top-left.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// Filled black rectangle.
    Rect {
        /// Left.
        x: f64,
        /// Top.
        y: f64,
        /// Width.
        w: f64,
        /// Height.
        h: f64,
    },
    /// Text whose top-left is at (x, y) with cell height `h`.
    Text {
        /// Left.
        x: f64,
        /// Top.
        y: f64,
        /// Character height.
        h: f64,
        /// Character width (0 = proportional to height).
        w: f64,
        /// Text to draw.
        text: String,
    },
    /// Something we recognise but cannot draw faithfully yet.
    Placeholder {
        /// Left.
        x: f64,
        /// Top.
        y: f64,
        /// Width.
        w: f64,
        /// Height.
        h: f64,
        /// What it stands for.
        label: String,
    },
}

/// A diagnostic tied to a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    /// Byte offset of the command.
    pub offset: usize,
    /// Command mnemonic.
    pub command: String,
    /// Explanation.
    pub message: String,
}

/// A rendered label: size, shapes and diagnostics.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    /// Print resolution used for the preview.
    pub dpi: u32,
    /// Width in dots.
    pub width: f64,
    /// Height in dots.
    pub height: f64,
    /// Shapes in paint order.
    pub shapes: Vec<Shape>,
    /// Unsupported or suspicious commands.
    pub warnings: Vec<Warning>,
}

#[derive(Clone, Copy)]
enum Pending {
    None,
    Code128 { h: f64, hr: bool, above: bool },
    Qr { mag: f64 },
    DataMatrix { mag: f64 },
}

/// Commands that affect printing (speed, darkness, media) but not layout.
const NON_VISUAL: &[&str] = &[
    "XA", "XZ", "CI", "PQ", "PR", "MD", "MN", "MT", "MM", "PO", "PM", "JM", "FX", "CC", "CT", "JA",
    "JB", "JZ", "SD", "~SD", "PA", "MU",
];

/// Render the first label format (`^XA` … `^XZ`) in `zpl` at `dpi`.
///
/// Label size comes from `^PW`/`^LL`; when absent the preview defaults to a
/// 4×6 inch label, the most common shipping size.
pub fn render(zpl: &str, dpi: u32) -> Label {
    let dpi = dpi.max(100);
    let mut st = State {
        label: Label {
            dpi,
            width: 4.0 * f64::from(dpi),
            height: 6.0 * f64::from(dpi),
            shapes: Vec::new(),
            warnings: Vec::new(),
        },
        home: (0.0, 0.0),
        origin: (0.0, 0.0),
        baseline: false,
        font_h: 9.0,
        font_w: 0.0,
        default_h: 9.0,
        default_w: 0.0,
        module: 2.0,
        ratio: 3.0,
        bar_h: 10.0,
        hex: None,
        reverse: false,
        pending: Pending::None,
        data: None,
    };
    let mut started = false;
    for cmd in parse(zpl) {
        match cmd.name.as_str() {
            "XA" => started = true,
            "XZ" if started => break,
            _ => {}
        }
        st.apply(&cmd);
    }
    st.label
}

struct State {
    label: Label,
    home: (f64, f64),
    origin: (f64, f64),
    baseline: bool,
    font_h: f64,
    font_w: f64,
    default_h: f64,
    default_w: f64,
    module: f64,
    ratio: f64,
    bar_h: f64,
    hex: Option<char>,
    reverse: bool,
    pending: Pending,
    data: Option<String>,
}

impl State {
    fn warn(&mut self, cmd: &Command, message: impl Into<String>) {
        self.label.warnings.push(Warning {
            offset: cmd.offset,
            command: format!("{}{}", cmd.prefix, cmd.name),
            message: message.into(),
        });
    }

    fn apply(&mut self, cmd: &Command) {
        let n = |i: usize| cmd.num(i);
        match cmd.name.as_str() {
            "PW" => self.label.width = n(0).unwrap_or(self.label.width),
            "LL" => self.label.height = n(0).unwrap_or(self.label.height),
            "LH" => self.home = (n(0).unwrap_or(0.0), n(1).unwrap_or(0.0)),
            "FO" | "FT" => {
                self.origin = (
                    n(0).unwrap_or(0.0) + self.home.0,
                    n(1).unwrap_or(0.0) + self.home.1,
                );
                self.baseline = cmd.name == "FT";
            }
            "CF" => {
                let a = cmd.args();
                if let Some(h) = n(1) {
                    self.default_h = h;
                    self.default_w = n(2).unwrap_or(0.0);
                }
                if a.first().is_some_and(|f| !f.is_empty() && *f != "0") {
                    self.warn(cmd, "only scalable font 0 is approximated in previews");
                }
                self.font_h = self.default_h;
                self.font_w = self.default_w;
            }
            "A" => {
                // ^A<font><orientation>,h,w
                self.font_h = n(1).unwrap_or(self.default_h);
                self.font_w = n(2).unwrap_or(0.0);
                let orient = cmd.params.chars().nth(1).unwrap_or('N');
                if !matches!(orient, 'N' | ',') {
                    self.warn(cmd, "rotated text is not rendered in previews yet");
                }
            }
            "BY" => {
                self.module = n(0).unwrap_or(self.module).clamp(1.0, 10.0);
                self.ratio = n(1).unwrap_or(self.ratio);
                self.bar_h = n(2).unwrap_or(self.bar_h);
            }
            "BC" => {
                let a = cmd.args();
                if a.first().is_some_and(|o| !o.is_empty() && *o != "N") {
                    self.warn(cmd, "rotated barcodes are drawn unrotated in previews");
                }
                self.pending = Pending::Code128 {
                    h: n(1).unwrap_or(self.bar_h),
                    hr: a.get(2).is_none_or(|v| *v != "N"),
                    above: a.get(3).is_some_and(|v| *v == "Y"),
                };
                if a.get(5).is_some_and(|m| !m.is_empty() && *m != "N") {
                    self.warn(cmd, "only Code 128 mode N (automatic subsets) is previewed");
                }
            }
            "BQ" => {
                self.pending = Pending::Qr {
                    mag: n(2).unwrap_or(2.0),
                }
            }
            "BX" => {
                self.pending = Pending::DataMatrix {
                    mag: n(1).unwrap_or(self.module),
                }
            }
            "FH" => self.hex = Some(cmd.params.chars().next().unwrap_or('_')),
            "FR" => self.reverse = true,
            "FD" | "FV" => self.data = Some(self.decode(&cmd.params)),
            "GB" => {
                let t = n(2).unwrap_or(1.0).max(1.0);
                let w = n(0).unwrap_or(t).max(t);
                let h = n(1).unwrap_or(t).max(t);
                self.draw_box(w, h, t);
                if n(4).is_some_and(|r| r > 0.0) {
                    self.warn(cmd, "rounded corners are drawn square in previews");
                }
            }
            "FS" => self.finish_field(cmd),
            name if NON_VISUAL.contains(&name) => {}
            "FB" | "TB" => self.warn(cmd, "text blocks are previewed as a single line"),
            "GF" | "XG" | "IM" => {
                self.warn(cmd, "stored and downloaded graphics are not previewed yet")
            }
            _ => self.warn(cmd, "command not supported by the previewer yet"),
        }
    }

    fn decode(&self, raw: &str) -> String {
        let Some(ind) = self.hex else {
            return raw.to_string();
        };
        let mut bytes = Vec::with_capacity(raw.len());
        let mut it = raw.char_indices().peekable();
        while let Some((i, c)) = it.next() {
            if c == ind {
                if let Some(h) = raw.get(i + 1..i + 3) {
                    if let Ok(b) = u8::from_str_radix(h, 16) {
                        bytes.push(b);
                        it.next();
                        it.next();
                        continue;
                    }
                }
            }
            let mut buf = [0; 4];
            bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        self.label.shapes.push(Shape::Rect { x, y, w, h });
    }

    fn draw_box(&mut self, w: f64, h: f64, t: f64) {
        let (x, y) = self.origin;
        if t * 2.0 >= w || t * 2.0 >= h {
            self.rect(x, y, w, h);
        } else {
            self.rect(x, y, w, t);
            self.rect(x, y + h - t, w, t);
            self.rect(x, y + t, t, h - 2.0 * t);
            self.rect(x + w - t, y + t, t, h - 2.0 * t);
        }
    }

    fn finish_field(&mut self, cmd: &Command) {
        let data = self.data.take();
        let pending = std::mem::replace(&mut self.pending, Pending::None);
        let (x, mut y) = self.origin;
        if self.reverse {
            self.warn(cmd, "field reverse (^FR) is not previewed");
        }
        match (pending, data) {
            (_, None) => {}
            (Pending::None, Some(text)) => {
                if self.baseline {
                    y -= self.font_h;
                }
                self.label.shapes.push(Shape::Text {
                    x,
                    y,
                    h: self.font_h,
                    w: self.font_w,
                    text,
                });
            }
            (Pending::Code128 { h, hr, above }, Some(text)) => {
                if self.baseline {
                    y -= h;
                }
                match code128::encode(&text) {
                    Ok(widths) => {
                        let mut cx = x;
                        for (i, wm) in widths.iter().enumerate() {
                            let w = f64::from(*wm) * self.module;
                            if i % 2 == 0 {
                                self.rect(cx, y, w, h);
                            }
                            cx += w;
                        }
                        if hr {
                            let th = (self.module * 9.0).max(10.0);
                            let ty = if above { y - th - 2.0 } else { y + h + 2.0 };
                            let cw = th * 0.55;
                            let tx = x + ((cx - x) - cw * text.len() as f64).max(0.0) / 2.0;
                            self.label.shapes.push(Shape::Text {
                                x: tx,
                                y: ty,
                                h: th,
                                w: 0.0,
                                text,
                            });
                        }
                    }
                    Err(e) => self.warn(cmd, format!("cannot encode Code 128 data: {e:?}")),
                }
            }
            (Pending::Qr { mag }, Some(text)) => self.qr(cmd, x, y, mag.clamp(1.0, 10.0), &text),
            (Pending::DataMatrix { mag }, Some(text)) => {
                let side = mag * 18.0;
                self.label.shapes.push(Shape::Placeholder {
                    x,
                    y,
                    w: side,
                    h: side,
                    label: format!("DataMatrix: {text}"),
                });
                self.warn(
                    cmd,
                    "Data Matrix is shown as a placeholder (renderer on the roadmap)",
                );
            }
        }
        self.hex = None;
        self.reverse = false;
        self.font_h = self.default_h;
        self.font_w = self.default_w;
    }

    fn qr(&mut self, cmd: &Command, x: f64, y: f64, mag: f64, field: &str) {
        use qrcode::{EcLevel, QrCode};
        // Field data is "<ec><mode>,<data>", e.g. "QA,https://…".
        let (level, payload) = match field.split_once(',') {
            Some((hdr, rest)) if hdr.len() == 2 => (hdr.chars().next().unwrap_or('Q'), rest),
            _ => ('Q', field),
        };
        let ec = match level {
            'H' => EcLevel::H,
            'M' => EcLevel::M,
            'L' => EcLevel::L,
            _ => EcLevel::Q,
        };
        match QrCode::with_error_correction_level(payload.as_bytes(), ec) {
            Ok(code) => {
                let n = code.width();
                for (i, c) in code.to_colors().iter().enumerate() {
                    if *c == qrcode::Color::Dark {
                        let (cx, cy) = ((i % n) as f64, (i / n) as f64);
                        self.rect(x + cx * mag, y + cy * mag, mag, mag);
                    }
                }
            }
            Err(e) => self.warn(cmd, format!("cannot encode QR data: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_size_and_box() {
        let l = render("^XA^PW400^LL200^FO10,10^GB100,50,3^FS^XZ", 203);
        assert_eq!((l.width, l.height), (400.0, 200.0));
        assert_eq!(l.shapes.len(), 4);
        assert!(l.warnings.is_empty());
    }

    #[test]
    fn hex_escaped_field() {
        let l = render("^XA^FO0,0^A0N,20,20^FH_^FDa_5Eb^FS^XZ", 203);
        assert!(matches!(&l.shapes[0], Shape::Text { text, .. } if text == "a^b"));
    }

    #[test]
    fn label_home_offsets_fields() {
        let l = render("^XA^LH5,7^FO10,10^GB4,4,4^FS^XZ", 203);
        assert_eq!(
            l.shapes[0],
            Shape::Rect {
                x: 15.0,
                y: 17.0,
                w: 4.0,
                h: 4.0
            }
        );
    }

    #[test]
    fn barcodes_draw() {
        let l = render(
            "^XA^BY2^FO0,0^BCN,50,Y,N,N^FD12345678^FS^FO0,100^BQN,2,3^FDQA,hello^FS^XZ",
            203,
        );
        let rects = l
            .shapes
            .iter()
            .filter(|s| matches!(s, Shape::Rect { .. }))
            .count();
        assert!(rects > 50, "{rects}");
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
    }

    #[test]
    fn unknown_commands_warn() {
        let l = render("^XA^ZZ1^XZ", 203);
        assert_eq!(l.warnings.len(), 1);
        assert_eq!(l.warnings[0].command, "^ZZ");
    }
}
