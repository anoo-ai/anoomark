// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

use crate::{code128, ean, gf, parse, Command};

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
        /// Clockwise rotation in degrees (0, 90, 180 or 270). For rotated
        /// text, (x, y) is where the unrotated top-left corner ends up.
        rotation: u16,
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
    Code128 {
        h: f64,
        hr: bool,
        above: bool,
        gs1: bool,
    },
    Qr {
        mag: f64,
    },
    /// EAN-13 (`^BE`), UPC-A (`^BU`) or EAN-8 (`^B8`).
    Ean {
        kind: u8,
        h: f64,
        hr: bool,
    },
    DataMatrix {
        mag: f64,
        esc: char,
    },
}

/// Field orientation: N (normal), R (90° clockwise), I (180°), B (270°).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Orient {
    N,
    R,
    I,
    B,
}

impl Orient {
    fn parse(c: Option<char>) -> Option<Self> {
        match c.map(|c| c.to_ascii_uppercase()) {
            Some('N') => Some(Self::N),
            Some('R') => Some(Self::R),
            Some('I') => Some(Self::I),
            Some('B') => Some(Self::B),
            _ => None,
        }
    }

    fn degrees(self) -> u16 {
        match self {
            Self::N => 0,
            Self::R => 90,
            Self::I => 180,
            Self::B => 270,
        }
    }
}

/// Most rectangles a preview draws; beyond this it stops with a warning.
const MAX_SHAPES: usize = 500_000;
/// Largest `^GF` graphic drawn in a preview (16 Mpixel; a whole 4×6 in
/// label at 600 dpi is about 1.1 MiB).
const MAX_PREVIEW_GRAPHIC: usize = 2 * 1024 * 1024;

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
        truncated: false,
        default_orient: Orient::N,
        orient: Orient::N,
        block: None,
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
    truncated: bool,
    default_orient: Orient,
    orient: Orient,
    block: Option<Block>,
}

/// A `^FB` field block: text wrapped to a width over at most `lines` lines.
#[derive(Clone, Copy)]
struct Block {
    width: f64,
    lines: usize,
    spacing: f64,
    align: char,
}

/// The forced lines of `^FB` data: `\&` breaks a line and `\\` is a backslash.
fn block_lines(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match (c, it.peek()) {
            ('\\', Some('&')) => {
                it.next();
                out.push(String::new());
            }
            ('\\', Some('\\')) => {
                it.next();
                out.last_mut().expect("never empty").push('\\');
            }
            _ => out.last_mut().expect("never empty").push(c),
        }
    }
    out
}

/// Split `text` into at most `max` lines no wider than `width` dots, the way
/// a `^FB` field wraps: at spaces, breaking words that do not fit, with
/// `\&` as a forced line break. Returns the lines and whether text was cut.
fn wrap(text: &str, width: f64, cw: f64, max: usize) -> (Vec<String>, bool) {
    let per_line = if width > 0.0 && cw > 0.0 {
        ((width / cw).floor() as usize).max(1)
    } else {
        usize::MAX
    };
    let mut lines: Vec<String> = Vec::new();
    for para in block_lines(text) {
        let mut cur = String::new();
        for word in para.split(' ').filter(|w| !w.is_empty()) {
            let mut word: Vec<char> = word.chars().collect();
            loop {
                let used = cur.chars().count();
                let need = if used == 0 {
                    word.len()
                } else {
                    used + 1 + word.len()
                };
                if need <= per_line {
                    if used > 0 {
                        cur.push(' ');
                    }
                    cur.extend(word.iter());
                    break;
                }
                if used > 0 {
                    lines.push(std::mem::take(&mut cur));
                    continue;
                }
                // A word longer than a whole line: break it.
                let rest = word.split_off(per_line.min(word.len()));
                lines.push(word.into_iter().collect());
                word = rest;
                if word.is_empty() {
                    break;
                }
            }
        }
        lines.push(cur);
    }
    let max = max.max(1);
    let cut = lines.len() > max;
    lines.truncate(max);
    (lines, cut)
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
                self.orient =
                    Orient::parse(cmd.params.chars().nth(1)).unwrap_or(self.default_orient);
            }
            "BY" => {
                self.module = n(0).unwrap_or(self.module).clamp(1.0, 10.0);
                self.ratio = n(1).unwrap_or(self.ratio);
                self.bar_h = n(2).unwrap_or(self.bar_h);
            }
            "BC" => {
                let a = cmd.args();
                self.set_orient(a.first());
                self.pending = Pending::Code128 {
                    h: n(1).unwrap_or(self.bar_h),
                    hr: a.get(2).is_none_or(|v| *v != "N"),
                    above: a.get(3).is_some_and(|v| *v == "Y"),
                    gs1: a.get(5).is_some_and(|m| *m == "D"),
                };
                if a.get(5)
                    .is_some_and(|m| !matches!(*m, "" | "N" | "A" | "D"))
                {
                    self.warn(cmd, "Code 128 mode U is previewed as automatic");
                }
            }
            "BE" | "BU" | "B8" => {
                let a = cmd.args();
                self.set_orient(a.first());
                self.pending = Pending::Ean {
                    kind: cmd.name.as_bytes()[1],
                    h: n(1).unwrap_or(self.bar_h),
                    hr: a.get(2).is_none_or(|v| *v != "N"),
                };
            }
            "BQ" => {
                self.pending = Pending::Qr {
                    mag: n(2).unwrap_or(2.0),
                }
            }
            "BX" => {
                let a = cmd.args();
                self.set_orient(a.first());
                if a.get(2).is_some_and(|q| !q.is_empty() && *q != "200") {
                    self.warn(cmd, "only Data Matrix ECC 200 is previewed");
                }
                self.pending = Pending::DataMatrix {
                    mag: n(1).unwrap_or(self.module).max(1.0),
                    esc: a.get(6).and_then(|e| e.chars().next()).unwrap_or('~'),
                }
            }
            "FW" => {
                if let Some(o) = Orient::parse(cmd.params.chars().next()) {
                    self.default_orient = o;
                    self.orient = o;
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
            "FB" => {
                let a = cmd.args();
                self.block = Some(Block {
                    width: n(0).unwrap_or(0.0).max(0.0),
                    lines: n(1).unwrap_or(1.0).clamp(1.0, 9999.0) as usize,
                    spacing: n(2).unwrap_or(0.0),
                    align: a
                        .get(3)
                        .and_then(|v| v.chars().next())
                        .unwrap_or('L')
                        .to_ascii_uppercase(),
                });
                if n(4).is_some_and(|i| i != 0.0) {
                    self.warn(cmd, "hanging indent is not previewed");
                }
            }
            "TB" => self.warn(cmd, "text blocks are previewed as a single line"),
            "GF" => self.graphic_field(cmd),
            "XG" | "IM" => self.warn(cmd, "stored graphics are not previewed yet"),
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
                    if let Some(b) = h
                        .bytes()
                        .all(|c| c.is_ascii_hexdigit())
                        .then(|| u8::from_str_radix(h, 16).ok())
                        .flatten()
                    {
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
        // Untrusted ZPL must not make the preview unbounded.
        if self.label.shapes.len() < MAX_SHAPES {
            self.label.shapes.push(Shape::Rect { x, y, w, h });
        } else if !self.truncated {
            self.truncated = true;
            self.label.warnings.push(Warning {
                offset: 0,
                command: "preview".into(),
                message: format!("preview stopped after {MAX_SHAPES} shapes"),
            });
        }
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
        let start = self.label.shapes.len();
        let orient = std::mem::replace(&mut self.orient, self.default_orient);
        // Draw unrotated, then turn the field's shapes about its origin.
        let (x, mut y) = self.origin;
        let baseline = self.baseline && orient == Orient::N;
        if self.baseline && orient != Orient::N && data.is_some() {
            self.warn(cmd, "rotated ^FT fields are positioned approximately");
        }
        if self.reverse {
            self.warn(cmd, "field reverse (^FR) is not previewed");
        }
        match (pending, data) {
            (_, None) => {}
            (Pending::None, Some(text)) => match self.block {
                None => {
                    if baseline {
                        y -= self.font_h;
                    }
                    self.label.shapes.push(Shape::Text {
                        x,
                        y,
                        h: self.font_h,
                        w: self.font_w,
                        text,
                        rotation: 0,
                    });
                }
                Some(b) => {
                    let cw = char_width(self.font_h, self.font_w);
                    let (lines, cut) = wrap(&text, b.width, cw, b.lines);
                    if cut {
                        self.warn(
                            cmd,
                            format!(
                                "text needs more than {} lines; the printer overprints the last line",
                                b.lines
                            ),
                        );
                    }
                    let step = self.font_h + b.spacing;
                    if baseline {
                        // ^FT puts the baseline of the block's last line at y.
                        y -= step * (b.lines as f64 - 1.0) + self.font_h;
                    }
                    for (i, line) in lines.into_iter().enumerate() {
                        let lw = cw * line.chars().count() as f64;
                        let dx = match b.align {
                            'C' => ((b.width - lw) / 2.0).max(0.0),
                            'R' => (b.width - lw).max(0.0),
                            _ => 0.0,
                        };
                        self.label.shapes.push(Shape::Text {
                            x: x + dx,
                            y: y + step * i as f64,
                            h: self.font_h,
                            w: self.font_w,
                            text: line,
                            rotation: 0,
                        });
                    }
                }
            },
            (Pending::Code128 { h, hr, above, gs1 }, Some(field)) => {
                if baseline {
                    y -= h;
                }
                // Mode D: bracketed GS1 data, printed with brackets. Other
                // modes: ">8" is FNC1 and subset codes are dropped.
                let encoded = if gs1 {
                    code128::from_gs1_parens(&field)
                } else {
                    let (input, problems) = code128::from_zpl_invocations(&field);
                    for p in problems {
                        self.warn(cmd, p);
                    }
                    let text = input
                        .iter()
                        .filter_map(|i| match i {
                            code128::Input::Byte(b) => Some(char::from(*b)),
                            code128::Input::Fnc1 => None,
                        })
                        .collect();
                    Ok((input, text))
                };
                match encoded.and_then(|(input, text)| {
                    code128::encode_input_widths(&input).map(|w| (w, text))
                }) {
                    Ok((widths, text)) => {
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
                                rotation: 0,
                            });
                        }
                    }
                    Err(e) => self.warn(cmd, format!("cannot encode Code 128 data: {e:?}")),
                }
            }
            (Pending::Ean { kind, h, hr }, Some(text)) => {
                if baseline {
                    y -= h;
                }
                self.ean(cmd, x, y, kind, h, hr, &text)
            }
            (Pending::Qr { mag }, Some(text)) => self.qr(cmd, x, y, mag.clamp(1.0, 10.0), &text),
            (Pending::DataMatrix { mag, esc }, Some(text)) => {
                self.data_matrix(cmd, x, y, mag.clamp(1.0, 40.0), esc, &text)
            }
        }
        if orient != Orient::N {
            rotate_shapes(&mut self.label.shapes[start..], self.origin, orient);
        }
        self.hex = None;
        self.reverse = false;
        self.block = None;
        self.font_h = self.default_h;
        self.font_w = self.default_w;
    }

    fn set_orient(&mut self, arg: Option<&&str>) {
        self.orient =
            Orient::parse(arg.and_then(|o| o.chars().next())).unwrap_or(self.default_orient);
    }

    /// Draw a 1-bit bitmap at (x, y), one rectangle per horizontal run.
    fn bitmap(
        &mut self,
        x: f64,
        y: f64,
        module: f64,
        width: usize,
        rows: usize,
        dark: impl Fn(usize, usize) -> bool,
    ) {
        for r in 0..rows {
            let mut c = 0;
            while c < width {
                if !dark(c, r) {
                    c += 1;
                    continue;
                }
                let run = (c..width).take_while(|&i| dark(i, r)).count();
                self.rect(
                    x + c as f64 * module,
                    y + r as f64 * module,
                    run as f64 * module,
                    module,
                );
                c += run;
            }
        }
    }

    /// ^GFa,b,c,d,data — a graphic (logo) stored inline in the label.
    fn graphic_field(&mut self, cmd: &Command) {
        let mut parts = cmd.params.splitn(5, ',');
        let format = parts.next().unwrap_or("A").trim();
        let _binary_bytes = parts.next();
        let total: Option<usize> = parts.next().and_then(|v| v.trim().parse().ok());
        let per_row: Option<usize> = parts.next().and_then(|v| v.trim().parse().ok());
        let data = parts.next().unwrap_or("");
        if !(format.is_empty() || format.eq_ignore_ascii_case("A")) {
            self.warn(cmd, "only ASCII (format A) graphic fields are previewed");
            return;
        }
        let (Some(total), Some(per_row)) = (total, per_row) else {
            self.warn(cmd, "graphic field is missing its byte counts");
            return;
        };
        match gf::decode_graphic_field(total, per_row, data) {
            Ok(bm) if bm.data.len() > MAX_PREVIEW_GRAPHIC => {
                let (x, y) = self.origin;
                self.label.shapes.push(Shape::Placeholder {
                    x,
                    y,
                    w: (bm.bytes_per_row * 8) as f64,
                    h: bm.rows as f64,
                    label: "graphic too large to preview".into(),
                });
                self.warn(cmd, "graphic larger than 2 MiB is shown as a placeholder");
            }
            Ok(bm) => {
                let (x, y) = self.origin;
                let width = bm.bytes_per_row * 8;
                self.bitmap(x, y, 1.0, width, bm.rows, |c, r| {
                    bm.data[r * bm.bytes_per_row + c / 8] & (0x80 >> (c % 8)) != 0
                });
            }
            Err(e) => self.warn(cmd, format!("cannot decode graphic field: {e}")),
        }
    }

    fn data_matrix(&mut self, cmd: &Command, x: f64, y: f64, mag: f64, esc: char, field: &str) {
        use datamatrix::{DataMatrixBuilder, SymbolList};
        let (gs1, bytes, problems) = dm_escapes(field, esc);
        for p in problems {
            self.warn(cmd, p);
        }
        let built = DataMatrixBuilder::new()
            .with_symbol_list(SymbolList::default().enforce_square())
            .with_fnc1_start(gs1)
            .encode(&bytes);
        match built {
            Ok(dm) => {
                let bm = dm.bitmap();
                let width = bm.width();
                let bits = bm.bits();
                self.bitmap(x, y, mag, width, bm.height(), |c, r| bits[r * width + c]);
            }
            Err(e) => self.warn(cmd, format!("cannot encode Data Matrix data: {e:?}")),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn ean(&mut self, cmd: &Command, x: f64, y: f64, kind: u8, h: f64, hr: bool, text: &str) {
        let digits: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let result = match kind {
            b'E' => ean::ean13(&digits),
            b'U' => ean::upc_a(&digits),
            _ => ean::ean8(&digits),
        };
        let sym = match result {
            Ok(s) => s,
            Err(e) => return self.warn(cmd, format!("cannot encode EAN/UPC data: {e}")),
        };
        // Guard bars extend below the data bars, where the digits go.
        let m = self.module;
        let ext = 5.0 * m;
        let mut i = 0;
        while i < sym.modules.len() {
            if !sym.modules[i] {
                i += 1;
                continue;
            }
            let g = sym.guard[i];
            let run = sym.modules[i..]
                .iter()
                .zip(&sym.guard[i..])
                .take_while(|(b, gg)| **b && **gg == g)
                .count();
            let bar_h = if g && hr { h + ext } else { h };
            self.rect(x + i as f64 * m, y, run as f64 * m, bar_h);
            i += run;
        }
        if hr {
            let th = (m * 9.0).max(10.0);
            let width = sym.modules.len() as f64 * m;
            let cw = th * 0.55;
            let tx = x + (width - cw * sym.digits.len() as f64).max(0.0) / 2.0;
            self.label.shapes.push(Shape::Text {
                x: tx,
                y: y + h + ext + 2.0,
                h: th,
                w: 0.0,
                text: sym.digits,
                rotation: 0,
            });
        }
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

/// Interpret ^BX quality-200 escape sequences: `<esc>1` is FNC1 (GS1
/// mode when it leads the data, a GS separator elsewhere), `<esc>dNNN` a
/// byte in decimal, `<esc><esc>` a literal escape character.
fn dm_escapes(field: &str, esc: char) -> (bool, Vec<u8>, Vec<String>) {
    let mut out = Vec::with_capacity(field.len());
    let mut problems = Vec::new();
    let mut gs1 = false;
    let mut it = field.chars().peekable();
    let mut buf = [0; 4];
    while let Some(c) = it.next() {
        if c != esc {
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match it.next() {
            Some('1') if out.is_empty() && !gs1 => gs1 = true,
            // Later FNC1s: the datamatrix crate cannot place FNC1 after the
            // first codeword, so the preview uses GS (ASCII 29), which GS1
            // readers return the same way. The printer gets real FNC1s.
            Some('1') => out.push(0x1D),
            Some(e) if e == esc => out.extend_from_slice(e.encode_utf8(&mut buf).as_bytes()),
            Some('d') | Some('D') => {
                let digits: String = (0..3)
                    .filter_map(|_| it.next_if(char::is_ascii_digit))
                    .collect();
                match digits.parse::<u16>() {
                    Ok(v) if digits.len() == 3 && v <= 255 => out.push(v as u8),
                    _ => problems.push(format!("bad Data Matrix escape {esc}d{digits}")),
                }
            }
            other => problems.push(format!(
                "Data Matrix escape {esc}{} is not previewed",
                other.map(String::from).unwrap_or_default()
            )),
        }
    }
    (gs1, out, problems)
}

/// Rotate shapes drawn unrotated at `origin` so the field's bounding box
/// keeps its top-left corner at `origin`, as ZPL places rotated fields.
fn rotate_shapes(shapes: &mut [Shape], origin: (f64, f64), o: Orient) {
    let (ox, oy) = origin;
    // Bounding box of the unrotated field, relative to the origin.
    let (mut bw, mut bh) = (0.0f64, 0.0f64);
    for s in shapes.iter() {
        let (x, y, w, h) = extent(s);
        bw = bw.max(x + w - ox);
        bh = bh.max(y + h - oy);
    }
    let map = |x: f64, y: f64, w: f64, h: f64| -> (f64, f64, f64, f64) {
        let (lx, ly) = (x - ox, y - oy);
        let (nx, ny, nw, nh) = match o {
            Orient::N => (lx, ly, w, h),
            Orient::R => (bh - ly - h, lx, h, w),
            Orient::I => (bw - lx - w, bh - ly - h, w, h),
            Orient::B => (ly, bw - lx - w, h, w),
        };
        (nx + ox, ny + oy, nw, nh)
    };
    for s in shapes.iter_mut() {
        match s {
            Shape::Rect { x, y, w, h } | Shape::Placeholder { x, y, w, h, .. } => {
                (*x, *y, *w, *h) = map(*x, *y, *w, *h);
            }
            Shape::Text { x, y, rotation, .. } => {
                // The unrotated top-left corner, carried through the turn.
                let (lx, ly) = (*x - ox, *y - oy);
                let (ax, ay) = match o {
                    Orient::N => (lx, ly),
                    Orient::R => (bh - ly, lx),
                    Orient::I => (bw - lx, bh - ly),
                    Orient::B => (ly, bw - lx),
                };
                (*x, *y) = (ax + ox, ay + oy);
                *rotation = o.degrees();
            }
        }
    }
}

/// Approximate unrotated extent (x, y, w, h) of a shape.
fn extent(s: &Shape) -> (f64, f64, f64, f64) {
    match s {
        Shape::Rect { x, y, w, h } | Shape::Placeholder { x, y, w, h, .. } => (*x, *y, *w, *h),
        Shape::Text {
            x, y, h, w, text, ..
        } => (*x, *y, char_width(*h, *w) * text.chars().count() as f64, *h),
    }
}

/// Approximate advance of one character of scalable font 0.
fn char_width(h: f64, w: f64) -> f64 {
    if w > 0.0 {
        w * 0.6
    } else {
        h * 0.55
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(l: &Label) -> Vec<(f64, f64, String)> {
        l.shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Text { x, y, text, .. } => Some((*x, *y, text.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn field_block_wraps_text() {
        // Font 20 high/wide: about 12 dots a character, so 10 a line.
        let l = render(
            "^XA^FO10,10^A0N,20,20^FB120,3,5^FDHello brave new world^FS^XZ",
            203,
        );
        assert_eq!(
            texts(&l),
            vec![
                (10.0, 10.0, "Hello".into()),
                (10.0, 35.0, "brave new".into()),
                (10.0, 60.0, "world".into()),
            ]
        );
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
    }

    #[test]
    fn field_block_breaks_long_words_forced_breaks_and_overflow() {
        let l = render("^XA^FO0,0^A0N,20,20^FB60,2^FDabcdefgh\\&x y z^FS^XZ", 203);
        let t: Vec<String> = texts(&l).into_iter().map(|t| t.2).collect();
        assert_eq!(t, vec!["abcde", "fgh"]);
        assert!(l
            .warnings
            .iter()
            .any(|w| w.message.contains("more than 2 lines")));
    }

    #[test]
    fn field_block_centers_and_resets_after_field() {
        let l = render(
            "^XA^FO0,0^A0N,20,20^FB120,1,0,C^FDab^FS^FO0,50^A0N,20,20^FDab cd ef gh ij kl^FS^XZ",
            203,
        );
        let t = texts(&l);
        assert_eq!(t[0], (48.0, 0.0, "ab".into()));
        assert_eq!(t[1].2, "ab cd ef gh ij kl", "next field is not wrapped");
    }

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

    fn rects(l: &Label) -> Vec<(f64, f64, f64, f64)> {
        l.shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Rect { x, y, w, h } => Some((*x, *y, *w, *h)),
                _ => None,
            })
            .collect()
    }

    /// Re-read a rendered square symbol as a pixel grid.
    fn grid(l: &Label, x0: f64, y0: f64, module: f64, n: usize) -> Vec<bool> {
        let mut px = vec![false; n * n];
        for (x, y, w, h) in rects(l) {
            for r in 0..n {
                for c in 0..n {
                    let (cx, cy) = (
                        x0 + (c as f64 + 0.5) * module,
                        y0 + (r as f64 + 0.5) * module,
                    );
                    if cx > x && cx < x + w && cy > y && cy < y + h {
                        px[r * n + c] = true;
                    }
                }
            }
        }
        px
    }

    #[test]
    fn data_matrix_round_trips() {
        let l = render("^XA^FO10,20^BXN,4,200^FDSN 0001234^FS^XZ", 203);
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        // "SN 0001234" fits a 14x14 symbol.
        let px = grid(&l, 10.0, 20.0, 4.0, 14);
        let got = datamatrix::DataMatrix::decode(&px, 14).unwrap();
        assert_eq!(got, b"SN 0001234");
    }

    #[test]
    fn gs1_data_matrix_uses_fnc1() {
        let l = render(
            "^XA^FO0,0^BXN,2,200,,,,_^FD_10109506000134352_1715123110ABC_121XYZ^FS^XZ",
            203,
        );
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        assert_eq!(
            dm_escapes("_10109506000134352_110AB", '_'),
            (true, b"010950600013435210AB".to_vec(), vec![])
        );
        assert_eq!(dm_escapes("a__b_d065", '_').1, b"a_bA".to_vec());
        assert_eq!(dm_escapes("a_q", '_').2.len(), 1);
    }

    #[test]
    fn graphic_field_draws_runs() {
        // 2 rows of 1 byte: 11110000, 00000011.
        let l = render("^XA^FO5,5^GFA,2,2,1,F003^FS^XZ", 203);
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        assert_eq!(rects(&l), vec![(5.0, 5.0, 4.0, 1.0), (11.0, 6.0, 2.0, 1.0)]);
        let bad = render("^XA^FO0,0^GFB,2,2,1,xx^FS^XZ", 203);
        assert_eq!(bad.warnings.len(), 1);
    }

    #[test]
    fn rotation_keeps_box_at_origin() {
        // A 1-byte-wide, 2-row graphic has no orientation; use Code 128.
        let n = render("^XA^BY2^FO100,50^BCN,40,N^FD12^FS^XZ", 203);
        let r = render("^XA^BY2^FO100,50^BCR,40,N^FD12^FS^XZ", 203);
        let i = render("^XA^BY2^FO100,50^BCI,40,N^FD12^FS^XZ", 203);
        let b = render("^XA^BY2^FO100,50^BCB,40,N^FD12^FS^XZ", 203);
        let bbox = |l: &Label| {
            rects(l)
                .iter()
                .fold((f64::MAX, f64::MAX, 0f64, 0f64), |a, &(x, y, w, h)| {
                    (a.0.min(x), a.1.min(y), a.2.max(x + w), a.3.max(y + h))
                })
        };
        let (nx0, ny0, nx1, ny1) = bbox(&n);
        let (w, h) = (nx1 - nx0, ny1 - ny0);
        assert_eq!((nx0, ny0, h), (100.0, 50.0, 40.0));
        for l in [&r, &b] {
            assert_eq!(bbox(l), (100.0, 50.0, 100.0 + h, 50.0 + w));
            assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        }
        assert_eq!(bbox(&i), (100.0, 50.0, 100.0 + w, 50.0 + h));
        // 180° mirrors the bars: the first bar of N ends at the right edge of I.
        let first_n = rects(&n)[0];
        let first_i = rects(&i)[0];
        assert_eq!(first_n.0, nx0);
        assert_eq!(first_i.0 + first_i.2, nx1);
    }

    #[test]
    fn rotated_text_and_field_default() {
        let l = render(
            "^XA^FWR^FO10,10^A0,20,20^FDAB^FS^FO0,0^A0N,20,20^FDC^FS^XZ",
            203,
        );
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        match &l.shapes[0] {
            Shape::Text { x, y, rotation, .. } => assert_eq!((*x, *y, *rotation), (30.0, 10.0, 90)),
            s => panic!("{s:?}"),
        }
        assert!(matches!(&l.shapes[1], Shape::Text { rotation: 0, .. }));
        assert!(l.to_svg().contains("rotate(90)"));
    }

    #[test]
    fn gs1_128_mode_d_matches_invocation_codes() {
        let d = render(
            "^XA^BY2^FO0,0^BCN,50,Y,N,N,D^FD(01)09506000134352(10)A1^FS^XZ",
            203,
        );
        let n = render(
            "^XA^BY2^FO0,0^BCN,50,Y,N,N^FD>;>8010950600013435210A1^FS^XZ",
            203,
        );
        assert!(
            d.warnings.is_empty() && n.warnings.is_empty(),
            "{:?}",
            n.warnings
        );
        assert_eq!(rects(&d), rects(&n));
        let hr = |l: &Label| {
            l.shapes.iter().find_map(|s| match s {
                Shape::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
        };
        assert_eq!(hr(&d).as_deref(), Some("(01)09506000134352(10)A1"));
        assert_eq!(hr(&n).as_deref(), Some("010950600013435210A1"));
        assert_eq!(
            render("^XA^FO0,0^BCN,50,Y,N,N,D^FD01^FS^XZ", 203)
                .warnings
                .len(),
            1
        );
    }

    #[test]
    fn ean_upc_draw() {
        for zpl in [
            "^XA^BY2^FO10,10^BEN,60,Y,N^FD400638133393^FS^XZ",
            "^XA^BY2^FO10,10^BUN,60,Y,N,Y^FD03600029145^FS^XZ",
            "^XA^BY2^FO10,10^B8N,60,Y,N^FD9638507^FS^XZ",
        ] {
            let l = render(zpl, 203);
            assert!(l.warnings.is_empty(), "{zpl}: {:?}", l.warnings);
            assert!(rects(&l).len() > 15, "{zpl}");
        }
        let l = render("^XA^BY2^FO0,0^BEN,60,Y,N^FD4006381333932^FS^XZ", 203);
        assert_eq!(l.warnings.len(), 1, "bad check digit must warn");
        // 95 modules wide at 2 dots per module, guard bars taller.
        let l = render("^XA^BY2^FO0,0^BEN,60,N,N^FD400638133393^FS^XZ", 203);
        let r = rects(&l);
        assert_eq!(r.last().map(|r| r.0 + r.2), Some(190.0));
        assert!(r.iter().all(|r| r.3 == 60.0));
    }

    #[test]
    fn huge_inputs_stay_bounded() {
        // A 3 MB graphic (all one compressed row marker) becomes a placeholder.
        let l = render("^XA^FO0,0^GFA,3000000,3000000,1000,,^FS^XZ", 203);
        assert_eq!(l.shapes.len(), 1);
        assert_eq!(l.warnings.len(), 1);
        // A checkerboard graphic under the size cap still stops at MAX_SHAPES.
        let zpl = format!(
            "^XA^FO0,0^GFA,2000000,2000000,1000,zzzzz5{}^FS^XZ",
            ":".repeat(1999)
        );
        let l = render(&zpl, 203);
        assert_eq!(l.shapes.len(), MAX_SHAPES);
        assert_eq!(l.warnings.len(), 1, "{:?}", l.warnings);
        // Non-finite numbers are ignored.
        let l = render("^XA^PWinf^LLNaN^XZ", 203);
        assert!(l.width.is_finite() && l.height.is_finite());
    }
}
