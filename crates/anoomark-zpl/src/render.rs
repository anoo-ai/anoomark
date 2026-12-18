// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

use std::collections::HashMap;

use crate::{aztec, code128, ean, gf, linear, maxicode, parse, pdf417, Command};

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
        /// A fixed-pitch bitmap font (A–H): every character takes `w`
        /// times [`FONT0_ADVANCE`]. Otherwise characters have their own
        /// advances, as in the scalable font 0 (see [`text_width`]).
        mono: bool,
        /// Clockwise rotation in degrees (0, 90, 180 or 270). For rotated
        /// text, (x, y) is where the unrotated top-left corner ends up.
        rotation: u16,
    },
    /// Filled ellipse ring inside the box (x, y, w, h) with border
    /// thickness `t`; solid when `t` reaches the centre (`^GC`, `^GE`).
    Ellipse {
        /// Left.
        x: f64,
        /// Top.
        y: f64,
        /// Width.
        w: f64,
        /// Height.
        h: f64,
        /// Border thickness.
        t: f64,
    },
    /// Filled polygon (`^GD` diagonal lines, rounded boxes, MaxiCode
    /// hexagons). Rings are filled with the even-odd rule, so a ring inside
    /// another makes a hole.
    Polygon {
        /// Closed rings of corner points.
        rings: Vec<Vec<(f64, f64)>>,
    },
    /// A shape painted in white (`^GB…,W`), or reversed against what is
    /// already printed (`^FR`, `^LRY`): black over white, white over black.
    Paint {
        /// How to paint.
        paint: Paint,
        /// The shape.
        shape: Box<Shape>,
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

/// How a [`Shape::Paint`] shape is painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    /// White ink (clears what is under it).
    White,
    /// Field reverse: inverts what is under it.
    Reverse,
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
    /// Every barcode drawn, with where it is and what it should read as,
    /// for preflight checks (read-back, quiet zones, edges).
    pub symbols: Vec<Symbol>,
}

/// Barcode symbologies the previewer draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Symbology {
    /// Code 128, including GS1-128 (`^BC`).
    Code128,
    /// EAN-13 (`^BE`).
    Ean13,
    /// UPC-A (`^BU`).
    UpcA,
    /// EAN-8 (`^B8`).
    Ean8,
    /// Code 39 (`^B3`).
    Code39,
    /// Interleaved 2 of 5, including ITF-14 (`^B2`).
    Itf,
    /// QR Code (`^BQ`).
    Qr,
    /// Data Matrix ECC 200, including GS1 Data Matrix (`^BX`).
    DataMatrix,
    /// Aztec Code (`^BO`).
    Aztec,
    /// PDF417 (`^B7`).
    Pdf417,
    /// MaxiCode (`^BD`).
    MaxiCode,
}

impl Symbology {
    /// One-dimensional (bars only, read across).
    pub fn is_linear(self) -> bool {
        matches!(
            self,
            Self::Code128 | Self::Ean13 | Self::UpcA | Self::Ean8 | Self::Code39 | Self::Itf
        )
    }

    /// Display name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Code128 => "Code 128",
            Self::Ean13 => "EAN-13",
            Self::UpcA => "UPC-A",
            Self::Ean8 => "EAN-8",
            Self::Code39 => "Code 39",
            Self::Itf => "Interleaved 2 of 5",
            Self::Qr => "QR Code",
            Self::DataMatrix => "Data Matrix",
            Self::Aztec => "Aztec",
            Self::Pdf417 => "PDF417",
            Self::MaxiCode => "MaxiCode",
        }
    }
}

/// A barcode on a rendered label.
#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    /// Symbology.
    pub symbology: Symbology,
    /// Bounding box of the symbol's bars or modules, in dots, after rotation.
    pub x: f64,
    /// Top.
    pub y: f64,
    /// Width.
    pub w: f64,
    /// Height.
    pub h: f64,
    /// Narrow bar or module size in dots (X dimension).
    pub module: f64,
    /// Field rotation in degrees (0, 90, 180, 270).
    pub rotation: u16,
    /// What a scanner should return, with FNC1 separators as ASCII 29 and
    /// no symbology identifier; `None` when the previewer cannot tell
    /// (MaxiCode structured messages, Code 39 with a check character).
    pub data: Option<String>,
    /// GS1 data (leading FNC1).
    pub gs1: bool,
    /// Byte offset of the field's `^FS`.
    pub offset: usize,
    /// Index range of this field's shapes in [`Label::shapes`] (bars and
    /// its human-readable line).
    pub shapes: std::ops::Range<usize>,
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
        /// Symbol columns and rows (`^BX` c, r); smallest square when absent.
        size: Option<(usize, usize)>,
    },
    /// Aztec (`^BO`): module size and the ZPL size parameter.
    Aztec {
        mag: f64,
        size: u16,
    },
    /// Code 39 (`^B3`) or Interleaved 2 of 5 (`^B2`).
    TwoWidth {
        itf: bool,
        check: bool,
        h: f64,
        hr: bool,
        above: bool,
    },
    /// PDF417 (`^B7`): row height, security level, columns, rows, truncated.
    Pdf417 {
        row_h: Option<f64>,
        security: u32,
        cols: Option<u32>,
        rows: Option<u32>,
        truncate: bool,
    },
    /// MaxiCode (`^BD`) in the given mode.
    MaxiCode {
        mode: u8,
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
    "JB", "JZ", "SD", "~SD", "PA", "MU", "LT", "LS", "JU", "TA", "JS", "CD", "SZ", "MF", "JT",
    "ML", "PH", "PP", "CW", "JJ", "KD", "KL", "NC", "PF", "MC", "CV", "XB", "DN", "",
];

/// Commands from earlier formats in the same stream that still apply to a
/// later one (printers keep these settings until changed).
const PERSISTENT: &[&str] = &["PW", "LL", "LH", "LR", "CF", "BY", "FW"];

/// Bitmap font sizes from the public ZPL II font matrix: base height,
/// base width and inter-character gap, in dots.
fn bitmap_font(f: char) -> Option<(f64, f64, f64)> {
    Some(match f {
        'A' => (9.0, 5.0, 1.0),
        'B' => (11.0, 7.0, 2.0),
        'C' | 'D' => (18.0, 10.0, 2.0),
        'E' => (28.0, 15.0, 5.0),
        'F' => (26.0, 13.0, 3.0),
        'G' => (60.0, 40.0, 8.0),
        'H' => (21.0, 13.0, 6.0),
        _ => return None,
    })
}

/// Fixed default sizes of the other built-in fonts (scalable on current
/// printers): height and width.
fn fixed_font(f: char) -> Option<(f64, f64)> {
    Some(match f {
        'P' => (20.0, 18.0),
        'Q' => (28.0, 24.0),
        'R' => (35.0, 31.0),
        'S' => (40.0, 35.0),
        'T' => (51.0, 42.0),
        'U' => (61.0, 51.0),
        'V' => (80.0, 71.0),
        _ => return None,
    })
}

/// Size of a built-in font other than the scalable font 0, as the printer
/// draws it for a requested height and width (`^A<f>,h,w`): cell height
/// and character advance, in dots. Bitmap fonts A–H scale by whole
/// multiples of their base size; P–V default to their fixed size. `None`
/// for font 0 and downloaded fonts.
pub fn builtin_font_size(font: char, h: Option<f64>, w: Option<f64>) -> Option<(f64, f64)> {
    let font = font.to_ascii_uppercase();
    if let Some((bh, bw, gap)) = bitmap_font(font) {
        let mh = h.map_or(1.0, |h| (h / bh).round().clamp(1.0, 10.0));
        let mw = w.map_or(mh, |w| (w / bw).round().clamp(1.0, 10.0));
        return Some((bh * mh, (bw + gap) * mw));
    }
    fixed_font(font).map(|(fh, fw)| (h.unwrap_or(fh), w.unwrap_or(fw)))
}

/// Text size the preview uses for `^A<font>,h,w` (or `^CF`): height and
/// width in dots, as scalable font 0 would need them to draw the same
/// line length (width 0: proportional to the height). `dflt` is the
/// current default for missing values.
pub fn font_cell(font: char, h: Option<f64>, w: Option<f64>, dflt: (f64, f64)) -> (f64, f64) {
    let f = font.to_ascii_uppercase();
    if let Some((bh, bw, gap)) = bitmap_font(f) {
        let mh = h.map_or(1.0, |h| (h / bh).round().clamp(1.0, 10.0));
        let mw = w.map_or(mh, |w| (w / bw).round().clamp(1.0, 10.0));
        return (bh * mh, (bw + gap) * mw / FONT0_ADVANCE);
    }
    if let Some((fh, fw)) = fixed_font(f) {
        return (
            h.unwrap_or(fh),
            w.unwrap_or(if h.is_some() { 0.0 } else { fw }),
        );
    }
    (h.unwrap_or(dflt.0), w.unwrap_or(dflt.1))
}

/// The `^A<font>,h,w` parameters that give a text cell of `cell_h` by
/// `cell_w` dots as [`font_cell`] reports it: the inverse of
/// [`font_cell`] for the built-in fonts A–H and P–V. `w` is 0 for a P–V
/// font drawn proportionally. `None` for font 0 and unknown fonts.
pub fn font_params(font: char, cell_h: f64, cell_w: f64) -> Option<(f64, f64)> {
    let f = font.to_ascii_uppercase();
    if let Some((bh, bw, gap)) = bitmap_font(f) {
        let mh = (cell_h / bh).round().clamp(1.0, 10.0);
        let mw = (cell_w * FONT0_ADVANCE / (bw + gap))
            .round()
            .clamp(1.0, 10.0);
        return Some((bh * mh, bw * mw));
    }
    fixed_font(f).map(|_| (cell_h, cell_w))
}

/// Split ZPL into label formats (`^XA` … `^XZ`). Commands outside any
/// format (downloads such as `~DG`, printer setup) are returned second.
pub fn split_formats(zpl: &str) -> (Vec<Vec<Command>>, Vec<Command>) {
    formats(parse(zpl))
}

/// Split a command stream into formats (`^XA` … `^XZ`). Commands outside
/// any format (downloads such as `~DG`, printer setup) go to `outside`.
fn formats(cmds: Vec<Command>) -> (Vec<Vec<Command>>, Vec<Command>) {
    let mut out = Vec::new();
    let mut outside = Vec::new();
    let mut cur: Option<Vec<Command>> = None;
    for cmd in cmds {
        match (cmd.name.as_str(), cur.as_mut()) {
            // A second ^XA inside an open format does not start a new one.
            ("XA", Some(_)) => {}
            ("XA", None) => cur = Some(Vec::new()),
            ("XZ", Some(_)) => out.extend(cur.take()),
            (_, Some(f)) => f.push(cmd),
            (_, None) => outside.push(cmd),
        }
    }
    out.extend(cur);
    (out, outside)
}

/// Whether a format puts anything on the label: field data, a graphic or a
/// recalled format. A setup format holding only settings and `^FX`
/// comments does not.
pub fn format_draws(f: &[Command]) -> bool {
    f.iter().any(|c| {
        matches!(
            c.name.as_str(),
            "FD" | "FV" | "SN" | "XF" | "GB" | "GC" | "GE" | "GD" | "GF" | "XG" | "IM"
        )
    })
}

/// Normalise a stored object name: `R:LOGO.GRF` and `LOGO` are the same.
pub fn object_name(raw: &str) -> String {
    let raw = raw.trim();
    let name = raw.split_once(':').map_or(raw, |(_, n)| n);
    let name = name.split_once('.').map_or(name, |(n, _)| n);
    name.trim().to_ascii_uppercase()
}

/// Leading field number of `^FN` params (`1"Prompt"` → 1).
pub fn field_number(params: &str) -> Option<u32> {
    let d: String = params
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    d.parse().ok()
}

/// Expand a recall format (`^XF`) into the stored format's commands, with
/// `^FN` values taken from the recall's `^FNn^FD…^FS` groups.
fn expand_recall(
    format: Vec<Command>,
    stored: &HashMap<String, Vec<Command>>,
    values: &mut HashMap<u32, Command>,
) -> (Vec<Command>, Vec<Command>) {
    let mut out = Vec::new();
    let mut missing = Vec::new();
    let mut group: Vec<Command> = Vec::new();
    for cmd in format {
        let end = cmd.name == "FS";
        group.push(cmd);
        if !end {
            continue;
        }
        let positioned = group.iter().any(|c| matches!(c.name.as_str(), "FO" | "FT"));
        let fn_no = group
            .iter()
            .find(|c| c.name == "FN")
            .and_then(|c| field_number(&c.params));
        match (positioned, fn_no) {
            (false, Some(n)) => {
                if let Some(fd) = group
                    .iter()
                    .find(|c| matches!(c.name.as_str(), "FD" | "FV"))
                {
                    values.insert(n, fd.clone());
                }
                // Keep ^FH so the value decodes like it would on the printer.
                if let Some(fh) = group.iter().find(|c| c.name == "FH") {
                    values.insert(n + 1_000_000, fh.clone());
                }
            }
            _ => {
                for c in group.drain(..) {
                    if c.name == "XF" {
                        match stored.get(&object_name(&c.params)) {
                            Some(cmds) => out.extend(cmds.iter().cloned()),
                            None => missing.push(c),
                        }
                    } else {
                        out.push(c);
                    }
                }
            }
        }
        group.clear();
    }
    for c in group {
        if c.name == "XF" {
            match stored.get(&object_name(&c.params)) {
                Some(cmds) => out.extend(cmds.iter().cloned()),
                None => missing.push(c),
            }
        } else {
            out.push(c);
        }
    }
    (out, missing)
}

/// Render the first printable label format (`^XA` … `^XZ`) in `zpl` at
/// `dpi`.
///
/// Files saved by label software often start with a setup-only format
/// (media, darkness, `^JUS`) and download formats (`^DF`) or graphics
/// (`~DG`) before the label itself. Those are not labels: the preview shows
/// the first format that draws something, with stored formats recalled by
/// `^XF` and graphics recalled by `^XG` filled in, and with page settings
/// (`^PW`, `^LL`, `^LH`, …) from earlier formats still in effect.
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
            symbols: Vec::new(),
        },
        sym: None,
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
        font: '0',
        default_font: '0',
        graphics: HashMap::new(),
        values: HashMap::new(),
        label_reverse: false,
        field_start: 0,
        fn_set: false,
        symbol: false,
        right_justify: false,
        next_text: None,
    };
    let (formats, outside) = formats(parse(zpl));
    let mut stored: HashMap<String, Vec<Command>> = HashMap::new();
    let mut chosen = None;
    let mut fallback = None;
    let mut before: Vec<Command> = Vec::new();
    for cmd in &outside {
        st.collect_download(cmd);
    }
    for f in formats {
        for cmd in &f {
            st.collect_download(cmd);
        }
        if let Some(df) = f.iter().find(|c| c.name == "DF") {
            let name = object_name(&df.params);
            stored.insert(name, f.into_iter().filter(|c| c.name != "DF").collect());
            continue;
        }
        if format_draws(&f) {
            chosen = Some(f);
            break;
        }
        if fallback.is_none() {
            fallback = Some(f.clone());
        }
        before.extend(
            f.into_iter()
                .filter(|c| PERSISTENT.contains(&c.name.as_str())),
        );
    }
    if chosen.is_none() {
        // Nothing draws: show the first format, so its warnings are seen.
        before.clear();
        chosen = fallback;
    }
    for cmd in &before {
        st.apply(cmd);
    }
    let Some(format) = chosen else {
        return st.label;
    };
    let cmds = if format.iter().any(|c| c.name == "XF") {
        let (cmds, missing) = expand_recall(format, &stored, &mut st.values);
        for m in &missing {
            st.warn(
                m,
                "recalled format was not downloaded in this file; not previewed",
            );
        }
        cmds
    } else {
        format
    };
    for cmd in &cmds {
        st.apply(cmd);
    }
    let length_set = before.iter().chain(&cmds).any(|c| c.name == "LL");
    if !length_set {
        // No ^LL: the printer takes the length of the loaded media, so show
        // everything the label draws (shipping labels run to 8 inches).
        let bottom = st
            .label
            .shapes
            .iter()
            .map(|s| {
                let (_, y, _, h) = extent(s);
                y + h
            })
            .fold(0.0, f64::max);
        if bottom > st.label.height {
            st.label.height = bottom.ceil();
        }
    }
    st.label
}

/// The symbol the current field drew: kind, module, expected data, GS1.
type SymInfo = (Symbology, f64, Option<String>, bool);

struct State {
    label: Label,
    sym: Option<SymInfo>,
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
    /// Current font name (`^A`), and the `^CF` default.
    font: char,
    default_font: char,
    /// Graphics downloaded with `~DG`: total bytes, bytes per row, data.
    graphics: HashMap<String, (usize, usize, String)>,
    /// `^FN` values from a recall format (`^FD` command by field number;
    /// key + 1 000 000 holds the group's `^FH`).
    values: HashMap<u32, Command>,
    /// `^LRY`: every field is printed reversed.
    label_reverse: bool,
    /// First shape of the current field, for `^FR`.
    field_start: usize,
    /// The current field's data came from a recall `^FN` value.
    fn_set: bool,
    /// `^GS`: the field's letters are graphic symbols.
    symbol: bool,
    /// `^FO`/`^FT` justification 1: x is the right edge of the field.
    right_justify: bool,
    /// Where a `^FT` without a position continues: after the last text.
    next_text: Option<(f64, f64)>,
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
    // A trailing `\&` (common in generated labels) adds no visible line.
    while lines.len() > 1 && lines.last().is_some_and(String::is_empty) {
        lines.pop();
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
                self.origin = match (cmd.name.as_str(), n(0), n(1)) {
                    // ^FT with no position continues after the last text.
                    ("FT", None, None) => self.next_text.unwrap_or(self.home),
                    // Printers address whole dots: fractional positions
                    // (some label generators write them) snap to the
                    // nearest dot.
                    (_, x, y) => (
                        x.unwrap_or(0.0).round() + self.home.0,
                        y.unwrap_or(0.0).round() + self.home.1,
                    ),
                };
                // Third parameter 1: the position is the field's right edge.
                self.right_justify = n(2) == Some(1.0);
                self.baseline = cmd.name == "FT";
                self.field_start = self.label.shapes.len();
            }
            "CF" => {
                // ^CFf,h,w: default font and size.
                let f = cmd
                    .params
                    .chars()
                    .next()
                    .filter(|c| *c != ',')
                    .map_or(self.default_font, |c| c.to_ascii_uppercase());
                if f != self.default_font || n(1).is_some() || n(2).is_some() {
                    let (h, w) = self.font_size(f, n(1), n(2), (self.default_h, self.default_w));
                    self.default_h = h;
                    self.default_w = w;
                }
                self.default_font = f;
                self.font = f;
                self.font_h = self.default_h;
                self.font_w = self.default_w;
            }
            "A" | "A@" => {
                // ^A<font><orientation>,h,w — or ^A@<o>,h,w,<font file>,
                // a downloaded font, previewed like font 0.
                let (f, o) = if cmd.name == "A@" {
                    ('0', cmd.params.chars().next())
                } else {
                    let mut c = cmd.params.chars();
                    (c.next().unwrap_or('0').to_ascii_uppercase(), c.next())
                };
                self.font = f;
                let (h, w) = self.font_size(f, n(1), n(2), (self.default_h, 0.0));
                self.font_h = h;
                self.font_w = w;
                self.orient = Orient::parse(o).unwrap_or(self.default_orient);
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
            "B3" => {
                // ^B3o,e,h,f,g: Code 39 with optional mod-43 check.
                let a = cmd.args();
                self.set_orient(a.first());
                self.pending = Pending::TwoWidth {
                    itf: false,
                    check: a.get(1).is_some_and(|v| *v == "Y"),
                    h: n(2).unwrap_or(self.bar_h),
                    hr: a.get(3).is_none_or(|v| *v != "N"),
                    above: a.get(4).is_some_and(|v| *v == "Y"),
                };
            }
            "B2" => {
                // ^B2o,h,f,g,e: Interleaved 2 of 5 (ITF-14 on cartons).
                let a = cmd.args();
                self.set_orient(a.first());
                self.pending = Pending::TwoWidth {
                    itf: true,
                    check: a.get(4).is_some_and(|v| *v == "Y"),
                    h: n(1).unwrap_or(self.bar_h),
                    hr: a.get(2).is_none_or(|v| *v != "N"),
                    above: a.get(3).is_some_and(|v| *v == "Y"),
                };
            }
            "B7" => {
                // ^B7o,h,s,c,r,t: PDF417.
                let a = cmd.args();
                self.set_orient(a.first());
                let count = |i: usize| n(i).filter(|v| *v >= 1.0).map(|v| v as u32);
                self.pending = Pending::Pdf417 {
                    row_h: n(1).filter(|v| *v >= 1.0),
                    security: n(2).unwrap_or(0.0).clamp(0.0, 8.0) as u32,
                    cols: count(3).map(|c| c.min(30)),
                    rows: count(4).map(|r| r.clamp(3, 90)),
                    truncate: a.get(5).is_some_and(|v| *v == "Y"),
                };
            }
            "BD" => {
                // ^BDm,n,t: MaxiCode; mode 2 by default.
                self.pending = Pending::MaxiCode {
                    mode: n(0).map_or(2, |m| m as u8),
                };
                if n(2).is_some_and(|t| t > 1.0) {
                    self.warn(cmd, "structured append is previewed as a single symbol");
                }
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
                let (c, r) = (n(3).map(|v| v as usize), n(4).map(|v| v as usize));
                self.pending = Pending::DataMatrix {
                    mag: n(1).unwrap_or(self.module).max(1.0),
                    esc: a.get(6).and_then(|e| e.chars().next()).unwrap_or('~'),
                    size: match (c, r) {
                        (Some(c), Some(r)) if c > 0 && r > 0 => Some((c, r)),
                        (Some(c), None) if c > 0 => Some((c, c)),
                        _ => None,
                    },
                }
            }
            "BO" => {
                // ^BOo,m,c,d,e,f,g: orientation, magnification, ECI flag,
                // error control and size, menu symbol, structured append.
                let a = cmd.args();
                self.set_orient(a.first());
                let dpi = f64::from(self.label.dpi);
                let default_mag = if dpi <= 150.0 {
                    1.0
                } else if dpi <= 203.0 {
                    2.0
                } else if dpi <= 300.0 {
                    3.0
                } else {
                    6.0
                };
                if a.get(4).is_some_and(|m| m.trim() == "Y")
                    || a.get(5)
                        .is_some_and(|f| f.trim().parse::<u32>().unwrap_or(1) > 1)
                {
                    self.warn(
                        cmd,
                        "Aztec menu and structured append symbols are not previewed",
                    );
                }
                self.pending = Pending::Aztec {
                    mag: n(1).unwrap_or(default_mag).clamp(1.0, 10.0),
                    size: n(3).map_or(0, |v| v as u16),
                };
            }
            "FW" => {
                if let Some(o) = Orient::parse(cmd.params.chars().next()) {
                    self.default_orient = o;
                    self.orient = o;
                }
            }
            "FH" => self.hex = Some(cmd.params.chars().next().unwrap_or('_')),
            "FR" => self.reverse = true,
            "GS" => {
                // ^GSo,h,w: graphic symbols (registered, copyright,
                // trademark, UL and CSA marks) at the given size.
                if let Some(o) = Orient::parse(cmd.params.chars().next()) {
                    self.orient = o;
                }
                self.font_h = n(1).unwrap_or(self.default_h);
                self.font_w = n(2).unwrap_or(self.font_h);
                self.symbol = true;
            }
            "FD" | "FV" if !self.fn_set => self.data = Some(self.decode(&cmd.params)),
            "FD" | "FV" => {}
            "SN" => {
                // Serialised field: the preview shows the starting value.
                let start = cmd.params.split(',').next().unwrap_or("");
                self.data = Some(self.decode(start));
            }
            "FN" => {
                let n = field_number(&cmd.params);
                if let Some(fd) = n.and_then(|n| self.values.get(&n)).cloned() {
                    let key = n.unwrap_or(0) + 1_000_000;
                    if let Some(fh) = self.values.get(&key) {
                        self.hex = Some(fh.params.chars().next().unwrap_or('_'));
                    }
                    self.data = Some(self.decode(&fd.params));
                    self.fn_set = true;
                }
            }
            "LR" => self.label_reverse = cmd.params.trim().eq_ignore_ascii_case("Y"),
            "GB" => {
                let start = self.label.shapes.len();
                // Sizes in whole dots, like positions.
                let t = n(2).unwrap_or(1.0).round().max(1.0);
                let w = n(0).unwrap_or(t).round().max(t);
                let h = n(1).unwrap_or(t).round().max(t);
                let r = n(4).unwrap_or(0.0).clamp(0.0, 8.0);
                if r > 0.0 {
                    self.rounded_box(w, h, t, r);
                } else {
                    self.draw_box(w, h, t);
                }
                self.color(cmd, start, 3);
            }
            "GC" | "GE" => {
                // ^GCd,t,c (circle) and ^GEw,h,t,c (ellipse).
                let start = self.label.shapes.len();
                let (w, h, ti) = if cmd.name == "GC" {
                    let d = n(0).unwrap_or(3.0).max(3.0);
                    (d, d, 1)
                } else {
                    let t = n(2).unwrap_or(1.0).max(1.0);
                    (n(0).unwrap_or(t).max(3.0), n(1).unwrap_or(t).max(3.0), 2)
                };
                let t = n(ti).unwrap_or(1.0).max(1.0);
                let (x, y) = self.origin;
                self.push(Shape::Ellipse { x, y, w, h, t });
                self.color(cmd, start, ti + 1);
            }
            "GD" => {
                // ^GDw,h,t,c,o: diagonal line; o = R leans right (/), L left (\).
                let start = self.label.shapes.len();
                let t = n(2).unwrap_or(1.0).max(1.0);
                let w = n(0).unwrap_or(t).max(t);
                let h = n(1).unwrap_or(t).max(t);
                let (x, y) = self.origin;
                let left = cmd
                    .args()
                    .get(4)
                    .is_some_and(|o| o.eq_ignore_ascii_case("L") || *o == "\\");
                let ring = if left {
                    vec![(x, y), (x + t, y), (x + w, y + h), (x + w - t, y + h)]
                } else {
                    vec![(x + w - t, y), (x + w, y), (x + t, y + h), (x, y + h)]
                };
                self.push(Shape::Polygon { rings: vec![ring] });
                self.color(cmd, start, 3);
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
            "XG" | "IM" => self.stored_graphic(cmd),
            // Downloads were collected before rendering.
            "DG" | "DF" | "XF" => {}
            "DY" => self.warn(cmd, "downloaded objects (~DY) are not previewed"),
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
        self.push(Shape::Rect { x, y, w, h });
    }

    fn push(&mut self, shape: Shape) {
        // Untrusted ZPL must not make the preview unbounded.
        if self.label.shapes.len() < MAX_SHAPES {
            self.label.shapes.push(shape);
        } else if !self.truncated {
            self.truncated = true;
            self.label.warnings.push(Warning {
                offset: 0,
                command: "preview".into(),
                message: format!("preview stopped after {MAX_SHAPES} shapes"),
            });
        }
    }

    /// Apply a graphic's line colour argument (`B` black, `W` white).
    fn color(&mut self, cmd: &Command, start: usize, arg: usize) {
        if cmd
            .args()
            .get(arg)
            .is_some_and(|c| c.eq_ignore_ascii_case("W"))
        {
            self.paint(start, Paint::White);
        }
    }

    /// Wrap the shapes from `start` on in `paint`.
    fn paint(&mut self, start: usize, paint: Paint) {
        let start = start.min(self.label.shapes.len());
        for s in &mut self.label.shapes[start..] {
            if matches!(
                s,
                Shape::Paint {
                    paint: Paint::White,
                    ..
                }
            ) && paint == Paint::Reverse
            {
                continue;
            }
            let inner = std::mem::replace(s, Shape::Polygon { rings: Vec::new() });
            *s = Shape::Paint {
                paint,
                shape: Box::new(inner),
            };
        }
    }

    /// A box with rounded corners (`^GB…,r`; r = 1–8 eighths of half the
    /// shorter side), drawn as an outline polygon with a hole.
    fn rounded_box(&mut self, w: f64, h: f64, t: f64, r: f64) {
        let (x, y) = self.origin;
        let rad = w.min(h) / 2.0 * r / 8.0;
        let mut rings = vec![rounded_ring(x, y, w, h, rad)];
        if t * 2.0 < w && t * 2.0 < h {
            rings.push(rounded_ring(
                x + t,
                y + t,
                w - 2.0 * t,
                h - 2.0 * t,
                (rad - t).max(0.0),
            ));
        }
        self.push(Shape::Polygon { rings });
    }

    /// Size of font `f` for a requested height and width: bitmap fonts
    /// scale by whole multiples of their base size, others as given.
    /// The width returned is the one [`char_width`] expects.
    fn font_size(&self, f: char, h: Option<f64>, w: Option<f64>, dflt: (f64, f64)) -> (f64, f64) {
        font_cell(f, h, w, dflt)
    }

    /// Remember a graphic downloaded with `~DGd:name,t,w,data`.
    fn collect_download(&mut self, cmd: &Command) {
        if cmd.name != "DG" {
            return;
        }
        let mut parts = cmd.params.splitn(4, ',');
        let name = object_name(parts.next().unwrap_or(""));
        let total = parts.next().and_then(|v| v.trim().parse().ok());
        let per_row = parts.next().and_then(|v| v.trim().parse().ok());
        let data = parts.next().unwrap_or("").to_string();
        match (total, per_row) {
            (Some(t), Some(w)) if !name.is_empty() => {
                // Bound memory held for untrusted downloads.
                if self.graphics.len() < 64 && data.len() <= 4 * MAX_PREVIEW_GRAPHIC {
                    self.graphics.insert(name, (t, w, data));
                }
            }
            _ => self.warn(cmd, "graphic download is missing its name or byte counts"),
        }
    }

    /// `^XGd:name,mx,my` / `^IMd:name`: draw a downloaded graphic.
    fn stored_graphic(&mut self, cmd: &Command) {
        let a = cmd.args();
        let name = object_name(a.first().copied().unwrap_or(""));
        let mag = |i: usize| {
            cmd.num(i)
                .filter(|_| cmd.name == "XG")
                .unwrap_or(1.0)
                .clamp(1.0, 10.0)
        };
        let (mx, my) = (mag(1), mag(2));
        let Some((total, per_row, data)) = self.graphics.get(&name).cloned() else {
            self.warn(
                cmd,
                format!("graphic {name} was not downloaded in this file (stored on the printer); not previewed"),
            );
            return;
        };
        match gf::decode_graphic_field(total, per_row, &data) {
            Ok(bm) if bm.data.len() <= MAX_PREVIEW_GRAPHIC => {
                let (x, y) = self.origin;
                let width = bm.bytes_per_row * 8;
                self.bitmap_xy(x, y, (mx, my), width, bm.rows, |c, r| {
                    bm.data[r * bm.bytes_per_row + c / 8] & (0x80 >> (c % 8)) != 0
                });
            }
            Ok(_) => self.warn(cmd, "graphic larger than 2 MiB is not previewed"),
            Err(e) => self.warn(cmd, format!("cannot decode graphic {name}: {e}")),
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
        // ^FT: the field is laid out with its bottom-left corner (the text
        // baseline) at the origin, then turned about that point.
        let baseline = self.baseline;
        match (pending, data) {
            (_, None) => {}
            (Pending::None, Some(text)) => match self.block {
                _ if self.symbol => {
                    if baseline {
                        y -= self.font_h;
                    }
                    let text = text
                        .chars()
                        .filter_map(|c| match c.to_ascii_uppercase() {
                            'A' => Some("\u{ae}"),
                            'B' => Some("\u{a9}"),
                            'C' => Some("\u{2122}"),
                            'D' => Some("UL"),
                            'E' => Some("CSA"),
                            _ => None,
                        })
                        .collect();
                    self.label.shapes.push(Shape::Text {
                        x,
                        y,
                        h: self.font_h,
                        w: self.font_w,
                        text,
                        mono: false,
                        rotation: 0,
                    });
                }
                None => {
                    let width = text_width(self.font_h, self.font_w, self.mono_font(), &text);
                    let x = if self.right_justify { x - width } else { x };
                    if baseline {
                        self.next_text = Some((x + width, y));
                        y -= self.font_h;
                    }
                    self.label.shapes.push(Shape::Text {
                        x,
                        y,
                        h: self.font_h,
                        w: self.font_w,
                        text,
                        mono: self.mono_font(),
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
                        let lw = text_width(self.font_h, self.font_w, self.mono_font(), &line);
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
                            mono: self.mono_font(),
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
                let encoded = if gs1 && field.trim_start().starts_with('(') {
                    code128::from_gs1_parens(&field)
                } else {
                    // Mode D without brackets, as carrier systems send it:
                    // the data starts with FNC1 and spaces are not encoded.
                    let field = if gs1 {
                        let raw: String = field.chars().filter(|c| *c != ' ').collect();
                        if raw.starts_with(">8") {
                            raw
                        } else {
                            format!(">8{raw}")
                        }
                    } else {
                        field
                    };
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
                    code128::encode_input_widths(&input).map(|w| (w, text, input))
                }) {
                    Ok((widths, text, input)) => {
                        let lead = matches!(input.first(), Some(code128::Input::Fnc1));
                        let data: String = input
                            .iter()
                            .skip(usize::from(lead))
                            .map(|i| match i {
                                code128::Input::Byte(b) => char::from(*b),
                                code128::Input::Fnc1 => '\u{1d}',
                            })
                            .collect();
                        self.sym = Some((Symbology::Code128, self.module, Some(data), lead));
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
                                mono: false,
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
            (Pending::Aztec { mag, size }, Some(text)) => {
                match aztec::encode(text.as_bytes(), size) {
                    Ok(sym) => {
                        self.sym = Some((Symbology::Aztec, mag, Some(text.clone()), false));
                        for my in 0..sym.size {
                            for mx in 0..sym.size {
                                if sym.get(mx, my) {
                                    self.rect(x + mx as f64 * mag, y + my as f64 * mag, mag, mag);
                                }
                            }
                        }
                    }
                    Err(e) => self.warn(cmd, format!("cannot encode Aztec data: {e}")),
                }
            }
            (Pending::DataMatrix { mag, esc, size }, Some(text)) => {
                self.data_matrix(cmd, x, y, mag.clamp(1.0, 40.0), esc, size, &text)
            }
            (
                Pending::TwoWidth {
                    itf,
                    check,
                    h,
                    hr,
                    above,
                },
                Some(text),
            ) => {
                if baseline {
                    y -= h;
                }
                let sym = if itf {
                    linear::itf(text.trim(), check)
                } else {
                    linear::code39(&text, check)
                };
                match sym {
                    Ok(sym) => {
                        let data = if itf {
                            Some(sym.text.chars().filter(char::is_ascii_digit).collect())
                        } else if check {
                            None
                        } else {
                            Some(text.clone())
                        };
                        let kind = if itf {
                            Symbology::Itf
                        } else {
                            Symbology::Code39
                        };
                        self.sym = Some((kind, self.module, data, false));
                        self.two_width(x, y, h, hr, above, &sym);
                    }
                    Err(e) => self.warn(
                        cmd,
                        format!(
                            "cannot encode {} data: {e}",
                            if itf { "Interleaved 2 of 5" } else { "Code 39" }
                        ),
                    ),
                }
            }
            (
                Pending::Pdf417 {
                    row_h,
                    security,
                    cols,
                    rows,
                    truncate,
                },
                Some(text),
            ) => {
                // ZPL II guide: h times the module is the row height in
                // dots; h defaults to the ^BY height.
                let row_h = row_h.unwrap_or(self.bar_h) * self.module;
                if baseline {
                    // ^FT sets the lower-left corner; the height is only
                    // known after encoding.
                    self.warn(cmd, "PDF417 with ^FT is positioned from the top");
                }
                self.pdf417(cmd, x, y, row_h, security, cols, rows, truncate, &text);
            }
            (Pending::MaxiCode { mode }, Some(text)) => self.maxicode(cmd, x, y, mode, &text),
        }
        if orient != Orient::N {
            rotate_shapes(
                &mut self.label.shapes[start..],
                self.origin,
                orient,
                baseline,
            );
        }
        if let Some((symbology, module, data, gs1)) = self.sym.take() {
            let end = self.label.shapes.len();
            let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
            for s in &self.label.shapes[start..end] {
                if matches!(s, Shape::Text { .. }) {
                    continue;
                }
                let (x, y, w, h) = extent(s);
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + w);
                y1 = y1.max(y + h);
            }
            if x0 <= x1 && !self.truncated {
                self.label.symbols.push(Symbol {
                    symbology,
                    x: x0,
                    y: y0,
                    w: x1 - x0,
                    h: y1 - y0,
                    module,
                    rotation: orient.degrees(),
                    data,
                    gs1,
                    offset: cmd.offset,
                    shapes: start..end,
                });
            }
        }
        if self.reverse || self.label_reverse {
            self.paint(self.field_start, Paint::Reverse);
        }
        self.field_start = self.label.shapes.len();
        self.fn_set = false;
        self.symbol = false;
        self.right_justify = false;
        self.font = self.default_font;
        self.hex = None;
        self.reverse = false;
        self.block = None;
        self.font_h = self.default_h;
        self.font_w = self.default_w;
    }

    /// Whether the current field font is a fixed-pitch bitmap font.
    fn mono_font(&self) -> bool {
        bitmap_font(self.font).is_some()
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
        self.bitmap_xy(x, y, (module, module), width, rows, dark);
    }

    /// [`Self::bitmap`] with separate horizontal and vertical module sizes.
    fn bitmap_xy(
        &mut self,
        x: f64,
        y: f64,
        (mx, my): (f64, f64),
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
                self.rect(x + c as f64 * mx, y + r as f64 * my, run as f64 * mx, my);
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

    #[allow(clippy::too_many_arguments)]
    fn data_matrix(
        &mut self,
        cmd: &Command,
        x: f64,
        y: f64,
        mag: f64,
        esc: char,
        size: Option<(usize, usize)>,
        field: &str,
    ) {
        use datamatrix::{DataMatrixBuilder, SymbolList};
        let (gs1, bytes, problems) = dm_escapes(field, esc);
        for p in problems {
            self.warn(cmd, p);
        }
        // The encoder's macro 05/06 shortcut drops the last two bytes of
        // any data with the macro header, and panics on short data; use it
        // only for a complete macro (header ... RS EOT), where it is exact.
        let macro_ok = [&b"[)>\x1e05\x1d"[..], b"[)>\x1e06\x1d"]
            .iter()
            .any(|h| bytes.starts_with(h))
            && bytes.ends_with(b"\x1e\x04")
            && bytes.len() >= 9;
        let build = |list: SymbolList| {
            DataMatrixBuilder::new()
                .with_symbol_list(list)
                .with_fnc1_start(gs1)
                .with_macros(macro_ok)
                .encode(&bytes)
        };
        let built = match size {
            Some((c, r)) => build(
                SymbolList::default()
                    .enforce_width_in(c..=c)
                    .enforce_height_in(r..=r),
            )
            .or_else(|_| {
                self.warn(
                    cmd,
                    format!("data does not fit a {c}x{r} Data Matrix; previewed at the smallest square that fits"),
                );
                build(SymbolList::default().enforce_square())
            }),
            None => build(SymbolList::default().enforce_square()),
        };
        match built {
            Ok(dm) => {
                self.sym = Some((
                    Symbology::DataMatrix,
                    mag,
                    Some(String::from_utf8_lossy(&bytes).into_owned()),
                    gs1,
                ));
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
        let kind = match kind {
            b'E' => Symbology::Ean13,
            b'U' => Symbology::UpcA,
            _ => Symbology::Ean8,
        };
        self.sym = Some((kind, self.module, Some(sym.digits.clone()), false));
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
                mono: false,
                rotation: 0,
            });
        }
    }

    /// Human-readable line centred under (or above) a linear symbol.
    fn interpretation(&mut self, x: f64, width: f64, y: f64, h: f64, above: bool, text: String) {
        let th = (self.module * 9.0).max(10.0);
        let ty = if above { y - th - 2.0 } else { y + h + 2.0 };
        let cw = th * 0.55;
        let tx = x + (width - cw * text.chars().count() as f64).max(0.0) / 2.0;
        self.label.shapes.push(Shape::Text {
            x: tx,
            y: ty,
            h: th,
            w: 0.0,
            text,
            mono: false,
            rotation: 0,
        });
    }

    fn two_width(&mut self, x: f64, y: f64, h: f64, hr: bool, above: bool, sym: &linear::Symbol) {
        let narrow = self.module;
        let wide = self.module * self.ratio.clamp(2.0, 3.0);
        let mut cx = x;
        for (i, e) in sym.elements.iter().enumerate() {
            let w = if *e == linear::Element::Wide {
                wide
            } else {
                narrow
            };
            if i % 2 == 0 {
                self.rect(cx, y, w, h);
            }
            cx += w;
        }
        if hr {
            self.interpretation(x, cx - x, y, h, above, sym.text.clone());
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pdf417(
        &mut self,
        cmd: &Command,
        x: f64,
        y: f64,
        row_h: f64,
        security: u32,
        cols: Option<u32>,
        rows: Option<u32>,
        truncate: bool,
        text: &str,
    ) {
        let sym = match pdf417::encode(
            text.as_bytes(),
            security,
            cols.map(|c| c as usize),
            rows.map(|r| r as usize),
            truncate,
        ) {
            Ok(s) => s,
            Err(e) => return self.warn(cmd, format!("cannot encode PDF417 data: {e}")),
        };
        let width = sym.rows.first().map_or(0, Vec::len);
        let rows = sym.rows.len();
        let m = self.module;
        self.sym = Some((Symbology::Pdf417, m, Some(text.to_string()), false));
        self.bitmap_xy(x, y, (m, row_h), width, rows, |c, r| sym.rows[r][c]);
    }

    /// MaxiCode: fixed 1.11 × 1.054 in symbol of hexagonal modules around
    /// a bullseye.
    fn maxicode(&mut self, cmd: &Command, x: f64, y: f64, mode: u8, text: &str) {
        let grid = match maxicode::encode(mode, text) {
            Ok(g) => g,
            Err(e) => return self.warn(cmd, format!("cannot encode MaxiCode data: {e}")),
        };
        let pitch = 1.11 * f64::from(self.label.dpi) / 30.0;
        let row = pitch * 3f64.sqrt() / 2.0;
        self.sym = Some((Symbology::MaxiCode, pitch, None, false));
        // Pointed-top hexagon, a little smaller than its cell.
        let r = pitch / 3f64.sqrt() * 0.92;
        for (gy, cells) in grid.iter().enumerate() {
            for (gx, dark) in cells.iter().enumerate() {
                if !dark {
                    continue;
                }
                let cx = x + (gx as f64 + 0.5 + (gy % 2) as f64 * 0.5) * pitch;
                let cy = y + pitch / 3f64.sqrt() + gy as f64 * row;
                let ring = (0..6)
                    .map(|k| {
                        let a = (90.0 + 60.0 * f64::from(k)).to_radians();
                        (cx + r * a.cos(), cy + r * a.sin())
                    })
                    .collect();
                self.push(Shape::Polygon { rings: vec![ring] });
            }
        }
        // Bullseye: a dark centre and two dark rings.
        let (bx, by) = (x + 15.5 * pitch, y + pitch / 3f64.sqrt() + 16.0 * row);
        for (outer, inner) in [(0.8, 0.0), (2.45, 1.65), (4.1, 3.3)] {
            let ro = outer * pitch;
            self.push(Shape::Ellipse {
                x: bx - ro,
                y: by - ro,
                w: 2.0 * ro,
                h: 2.0 * ro,
                t: if inner == 0.0 {
                    ro
                } else {
                    (outer - inner) * pitch
                },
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
                self.sym = Some((Symbology::Qr, mag, Some(payload.to_string()), false));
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
/// Corner points of a rounded rectangle, each corner as an 8-step arc.
fn rounded_ring(x: f64, y: f64, w: f64, h: f64, r: f64) -> Vec<(f64, f64)> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let mut pts = Vec::with_capacity(36);
    // Corner centres clockwise from top-left, with their start angles.
    let corners = [
        (x + r, y + r, 180.0f64),
        (x + w - r, y + r, 270.0),
        (x + w - r, y + h - r, 0.0),
        (x + r, y + h - r, 90.0),
    ];
    for (cx, cy, a0) in corners {
        for k in 0..=8 {
            let a = (a0 + 90.0 * f64::from(k) / 8.0).to_radians();
            pts.push((cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    pts
}

/// Turns a field's shapes. A `^FO` field keeps the top-left corner of its
/// turned bounding box at the origin; a `^FT` field (`about_origin`) turns
/// about the origin itself.
fn rotate_shapes(shapes: &mut [Shape], origin: (f64, f64), o: Orient, about_origin: bool) {
    let (ox, oy) = origin;
    if about_origin {
        for s in shapes.iter_mut() {
            rotate_shape(s, (ox, oy), (0.0, 0.0), o);
        }
        return;
    }
    // Bounding box of the unrotated field, relative to the origin.
    let (mut bw, mut bh) = (0.0f64, 0.0f64);
    for s in shapes.iter() {
        let (x, y, w, h) = extent(s);
        bw = bw.max(x + w - ox);
        bh = bh.max(y + h - oy);
    }
    for s in shapes.iter_mut() {
        rotate_shape(s, (ox, oy), (bw, bh), o);
    }
}

fn rotate_shape(s: &mut Shape, (ox, oy): (f64, f64), (bw, bh): (f64, f64), o: Orient) {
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
    // Where a point lands: the box corner mapping with zero size.
    let point = |px: f64, py: f64| {
        let (x, y, _, _) = map(px, py, 0.0, 0.0);
        (x, y)
    };
    match s {
        Shape::Rect { x, y, w, h } | Shape::Placeholder { x, y, w, h, .. } => {
            (*x, *y, *w, *h) = map(*x, *y, *w, *h);
        }
        Shape::Ellipse { x, y, w, h, .. } => {
            (*x, *y, *w, *h) = map(*x, *y, *w, *h);
        }
        Shape::Polygon { rings } => {
            for p in rings.iter_mut().flatten() {
                *p = point(p.0, p.1);
            }
        }
        Shape::Paint { shape, .. } => rotate_shape(shape, (ox, oy), (bw, bh), o),
        Shape::Text { x, y, rotation, .. } => {
            // The unrotated top-left corner, carried through the turn.
            (*x, *y) = point(*x, *y);
            *rotation = o.degrees();
        }
    }
}

impl Shape {
    /// Approximate bounding box (x, y, w, h) in dots. Text is estimated
    /// from scalable font 0 widths and does not account for rotation.
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        match self {
            Shape::Text {
                x, y, h, rotation, ..
            } => {
                let (_, _, len, _) = extent(self);
                // (x, y) is where the unrotated top-left corner lands.
                match rotation {
                    90 => (x - h, *y, *h, len),
                    180 => (x - len, y - h, len, *h),
                    270 => (*x, y - len, *h, len),
                    _ => (*x, *y, len, *h),
                }
            }
            Shape::Paint { shape, .. } => shape.bounds(),
            _ => extent(self),
        }
    }
}

/// Approximate unrotated extent (x, y, w, h) of a shape.
fn extent(s: &Shape) -> (f64, f64, f64, f64) {
    match s {
        Shape::Rect { x, y, w, h }
        | Shape::Placeholder { x, y, w, h, .. }
        | Shape::Ellipse { x, y, w, h, .. } => (*x, *y, *w, *h),
        Shape::Polygon { rings } => {
            let pts = || rings.iter().flatten();
            let (x0, y0) = pts().fold((f64::MAX, f64::MAX), |a, p| (a.0.min(p.0), a.1.min(p.1)));
            let (x1, y1) = pts().fold((f64::MIN, f64::MIN), |a, p| (a.0.max(p.0), a.1.max(p.1)));
            if x0 > x1 {
                (0.0, 0.0, 0.0, 0.0)
            } else {
                (x0, y0, x1 - x0, y1 - y0)
            }
        }
        Shape::Paint { shape, .. } => extent(shape),
        Shape::Text {
            x,
            y,
            h,
            w,
            text,
            mono,
            ..
        } => (*x, *y, text_width(*h, *w, *mono, text), *h),
    }
}

/// Approximate advance of one character of scalable font 0.
fn char_width(h: f64, w: f64) -> f64 {
    // Without a width the printer scales font 0 proportionally, the same
    // as a width equal to the height.
    if w > 0.0 {
        w * FONT0_ADVANCE
    } else {
        h * FONT0_ADVANCE
    }
}

/// Average advance of scalable font 0 per dot of character width.
pub const FONT0_ADVANCE: f64 = 0.55;

/// Relative advance widths of printable ASCII (space to `~`) for a bold
/// sans in the Helvetica/Arial metric family, in thousandths of an em.
/// Taken from the public metrics of Liberation Sans Bold (SIL OFL 1.1),
/// which is metric-compatible with Arial; no printer font is used.
const FONT0_WIDTHS: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278,
    278, // ' '..'/'
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584,
    611, // '0'..'?'
    975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722,
    778, // '@'..'O'
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584,
    556, // 'P'..'_'
    333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611,
    611, // '`'..'o'
    611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584, // 'p'..'~'
];

/// Width in dots of `text` at height `h` and width `w` (0: proportional
/// to the height). A fixed-pitch bitmap font (`mono`) gives every
/// character the same advance. In scalable font 0 Characters have their own
/// advances, so narrow ones such as `I`, `t`, `:` and spaces take less
/// room than wide ones: a caption like `Item: ` ends where a printer
/// would end it instead of running into the value placed after it. A
/// digit keeps the average advance [`FONT0_ADVANCE`].
pub fn text_width(h: f64, w: f64, mono: bool, text: &str) -> f64 {
    if mono {
        return char_width(h, w) * text.chars().count() as f64;
    }
    let per_em = char_width(h, w) / 556.0;
    text.chars()
        .map(|c| {
            let i = (c as u32).wrapping_sub(32) as usize;
            f64::from(FONT0_WIDTHS.get(i).copied().unwrap_or(556)) * per_em
        })
        .sum()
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
        // "ab" is 1167/1000 em of font 0 at 11 dots a digit: 23.1 dots.
        assert!((t[0].0 - 48.46).abs() < 0.01, "{:?}", t[0]);
        assert_eq!((t[0].1, t[0].2.as_str()), (0.0, "ab"));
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
    fn data_matrix_macro_header_keeps_all_data() {
        // Found by fuzzing: a macro 06 header without its trailer.
        for (data, want) in [
            ("[)>_1E06_1Dr", &b"[)>\x1e06\x1dr"[..]),
            ("[)>_1E06_1DABC", b"[)>\x1e06\x1dABC"),
            ("[)>_1E06_1DABC_1E_04", b"[)>\x1e06\x1dABC\x1e\x04"),
        ] {
            let l = render(&format!("^XA^FO10,20^BXN,4,200^FH^FD{data}^FS^XZ"), 203);
            assert!(l.warnings.is_empty(), "{:?}", l.warnings);
            let n = (rects(&l).iter().map(|r| r.0 + r.2).fold(0.0, f64::max) - 10.0) / 4.0;
            let px = grid(&l, 10.0, 20.0, 4.0, n as usize);
            let got = datamatrix::DataMatrix::decode(&px, n as usize).unwrap();
            assert_eq!(got, want);
        }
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
        // Mode D without brackets (as carrier systems send it): FNC1, then
        // the digits, the same symbol as ">8" in mode N.
        let plain = render("^XA^FO0,0^BCN,50,N,N,N,D^FD42053238^FS^XZ", 203);
        let fnc1 = render("^XA^FO0,0^BCN,50,N,N,N,N^FD>842053238^FS^XZ", 203);
        assert!(plain.warnings.is_empty(), "{:?}", plain.warnings);
        assert_eq!(rects(&plain), rects(&fnc1));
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
