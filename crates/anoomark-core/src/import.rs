// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Import existing ZPL labels into AnooMark templates.
//!
//! Sites that run BarTender, NiceLabel, Loftware or Dynamics 365 already
//! have hundreds of labels, and every one of them can print its ZPL to a
//! file. This module turns that printed ZPL (or a stored `^DF` format with
//! `^FN` variable fields) into a [`Template`], so a migration starts from the
//! labels a site already has. It reads only the printer language, as
//! documented in Zebra's public ZPL II Programming Guide; it never opens
//! vendor design files (see `docs/clean-room.md`).
//!
//! What is not understood is kept out of the template and reported in
//! [`Import::warnings`], so nothing is dropped silently.

use std::collections::HashMap;

use anoomark_zpl::{object_name, split_formats, Command};

use crate::model::Diagonal;
use crate::{Align, Element, FieldDef, Symbology, Template, TextWrap};

/// The result of importing ZPL.
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    /// The template. Literal field data stays literal; `^FN` fields become
    /// `{{placeholders}}` with matching [`FieldDef`]s.
    pub template: Template,
    /// Commands that were skipped or approximated, one line each.
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Pending {
    None,
    Code128 {
        h: f64,
        hr: bool,
        gs1: bool,
    },
    Qr {
        mag: u32,
    },
    Retail {
        sym: Symbology,
        h: f64,
        hr: bool,
    },
    DataMatrix {
        mag: u32,
        esc: char,
        size: Option<(u8, u8)>,
    },
    TwoWidth {
        sym: Symbology,
        h: f64,
        hr: bool,
        check: bool,
    },
    Pdf417 {
        cols: Option<u8>,
        security: Option<u8>,
        row_h: Option<u8>,
    },
    MaxiCode {
        mode: u8,
    },
    Aztec {
        mag: u32,
        size: u16,
    },
}

/// A barcode element with the options that only some symbologies use
/// left at their defaults.
#[allow(clippy::too_many_arguments)]
fn barcode(
    x_mm: f64,
    y_mm: f64,
    symbology: Symbology,
    height_mm: f64,
    module_dots: u32,
    human_readable: bool,
    content: String,
    rotation: u16,
) -> Element {
    Element::Barcode {
        x_mm,
        y_mm,
        symbology,
        height_mm,
        module_dots,
        human_readable,
        content,
        rotation,
        check_digit: false,
        columns: None,
        security_level: None,
        mode: None,
        ratio: None,
        row_height: None,
        aztec_size: None,
        reverse: false,
        rows: None,
        error_correction: None,
        bearer_mm: None,
        bearer_quiet_mm: None,
    }
}

struct State {
    dpi: f64,
    width: f64,
    height: f64,
    home: (f64, f64),
    origin: (f64, f64),
    baseline: bool,
    font_h: f64,
    default_h: f64,
    /// Character width in dots for font 0 (0: proportional to the height).
    font_w: f64,
    default_w: f64,
    /// Current and default font letter (`0`, or a built-in font).
    font: char,
    default_font: char,
    default_orient: u16,
    orient: u16,
    module: u32,
    bar_h: f64,
    hex: Option<char>,
    pending: Pending,
    data: Option<String>,
    field: Option<(u32, Option<String>)>,
    block: Option<TextWrap>,
    elements: Vec<Element>,
    fields: Vec<FieldDef>,
    warnings: Vec<String>,
    /// `^FR` on the current field.
    reverse: bool,
    /// `^LRY`: fields are printed reversed until `^LRN`.
    label_reverse: bool,
    /// `^FO`/`^FT` justification 1: x is the right edge of the field.
    right_justify: bool,
    /// `^BY` wide-to-narrow ratio.
    ratio: f64,
    /// Graphics downloaded with `~DG`: total bytes, bytes per row, data.
    graphics: HashMap<String, (usize, usize, String)>,
    /// Values a recall format (`^XF`) gave `^FN` fields; they become the
    /// fields' defaults.
    fn_defaults: HashMap<u32, String>,
}

fn orient(c: Option<char>) -> Option<u16> {
    match c.map(|c| c.to_ascii_uppercase()) {
        Some('N') => Some(0),
        Some('R') => Some(90),
        Some('I') => Some(180),
        Some('B') => Some(270),
        _ => None,
    }
}

/// Round millimetres to 0.01 mm, enough for any printer resolution.
fn round(mm: f64) -> f64 {
    (mm * 100.0).round() / 100.0
}

/// Field name from a `^FN` prompt: lower case ASCII letters, digits and `_`.
fn field_name(n: u32, prompt: Option<&str>) -> String {
    let base: String = prompt
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
        .split('_')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("_");
    if base.is_empty() || base.starts_with(|c: char| c.is_ascii_digit()) {
        format!("field{n}")
    } else {
        base
    }
}

impl State {
    fn mm(&self, dots: f64) -> f64 {
        round(dots * 25.4 / self.dpi)
    }

    fn warn(&mut self, cmd: &Command, msg: &str) {
        self.warnings.push(format!(
            "{}{} at byte {}: {msg}",
            cmd.prefix, cmd.name, cmd.offset
        ));
    }

    fn apply(&mut self, cmd: &Command) {
        let n = |i: usize| cmd.num(i);
        match cmd.name.as_str() {
            "XA" | "XZ" | "FS" => {}
            "PW" => self.width = n(0).unwrap_or(self.width),
            "LL" => self.height = n(0).unwrap_or(self.height),
            "LH" => self.home = (n(0).unwrap_or(0.0), n(1).unwrap_or(0.0)),
            "FO" | "FT" => {
                self.origin = (
                    n(0).unwrap_or(0.0) + self.home.0,
                    n(1).unwrap_or(0.0) + self.home.1,
                );
                if cmd.name == "FT" && n(0).is_none() && n(1).is_none() {
                    self.warn(cmd, "^FT without a position (after the previous text) imported at the label home");
                }
                self.right_justify = n(2) == Some(1.0);
                self.baseline = cmd.name == "FT";
            }
            "FW" => {
                if let Some(o) = orient(cmd.params.chars().next()) {
                    self.default_orient = o;
                    self.orient = o;
                }
            }
            "CF" => {
                let f = cmd.params.chars().next().filter(|c| *c != ',');
                if f.is_some_and(|f| f != '0') || n(1).is_some() || n(2).is_some() {
                    let (h, w) = anoomark_zpl::font_cell(
                        f.unwrap_or('0'),
                        n(1),
                        n(2),
                        (self.default_h, self.default_w),
                    );
                    self.default_h = h;
                    self.default_w = w;
                }
                if let Some(f) = f {
                    self.default_font = f.to_ascii_uppercase();
                }
                self.font = self.default_font;
                self.font_h = self.default_h;
                self.font_w = self.default_w;
            }
            "A" | "A@" => {
                // ^A<font><o>,h,w; ^A@<o>,h,w,<font file> is a downloaded
                // font, imported as font 0 at the same height.
                let (f, o) = if cmd.name == "A@" {
                    ('0', cmd.params.chars().next())
                } else {
                    let mut c = cmd.params.chars();
                    (c.next().unwrap_or('0').to_ascii_uppercase(), c.next())
                };
                // Same cell as the preview draws; a built-in font is kept
                // (see `font` on the text element).
                let (h, w) = anoomark_zpl::font_cell(f, n(1), n(2), (self.default_h, 0.0));
                self.font_h = h;
                self.font_w = w;
                self.font = f;
                self.orient = orient(o).unwrap_or(self.default_orient);
            }
            "BY" => {
                self.module = n(0).map_or(self.module, |m| m.clamp(1.0, 10.0) as u32);
                self.ratio = n(1).map_or(self.ratio, |r| (r.clamp(2.0, 3.0) * 10.0).round() / 10.0);
                self.bar_h = n(2).unwrap_or(self.bar_h);
            }
            "BC" => {
                let a = cmd.args();
                self.orient =
                    orient(a.first().and_then(|o| o.chars().next())).unwrap_or(self.default_orient);
                let mode = a.get(5).copied().unwrap_or("N");
                if !matches!(mode, "" | "N" | "A" | "D") {
                    self.warn(cmd, "Code 128 mode imported as automatic");
                }
                self.pending = Pending::Code128 {
                    h: n(1).unwrap_or(self.bar_h),
                    hr: a.get(2).is_none_or(|v| *v != "N"),
                    gs1: mode == "D",
                };
            }
            "BE" | "BU" | "B8" => {
                let a = cmd.args();
                self.orient =
                    orient(a.first().and_then(|o| o.chars().next())).unwrap_or(self.default_orient);
                self.pending = Pending::Retail {
                    sym: match cmd.name.as_str() {
                        "BE" => Symbology::Ean13,
                        "BU" => Symbology::UpcA,
                        _ => Symbology::Ean8,
                    },
                    h: n(1).unwrap_or(self.bar_h),
                    hr: a.get(2).is_none_or(|v| *v != "N"),
                };
            }
            "B3" | "B2" => {
                // ^B3o,e,h,f,g (Code 39) and ^B2o,h,f,g,e (Interleaved 2 of 5).
                let a = cmd.args();
                self.orient =
                    orient(a.first().and_then(|o| o.chars().next())).unwrap_or(self.default_orient);
                let code39 = cmd.name == "B3";
                let (hi, fi, ei) = if code39 { (2, 3, 1) } else { (1, 2, 4) };
                self.pending = Pending::TwoWidth {
                    sym: if code39 {
                        Symbology::Code39
                    } else {
                        Symbology::Itf
                    },
                    h: n(hi).unwrap_or(self.bar_h),
                    hr: a.get(fi).is_none_or(|v| *v != "N"),
                    check: a.get(ei).is_some_and(|v| *v == "Y"),
                };
                if a.get(fi + 1).is_some_and(|v| *v == "Y") {
                    self.warn(cmd, "interpretation line above the bars imported as below");
                }
            }
            "B7" => {
                let a = cmd.args();
                self.orient =
                    orient(a.first().and_then(|o| o.chars().next())).unwrap_or(self.default_orient);
                self.pending = Pending::Pdf417 {
                    cols: n(3).filter(|c| (1.0..=30.0).contains(c)).map(|c| c as u8),
                    security: n(2).map(|s| s.clamp(0.0, 8.0) as u8),
                    // h, else the ^BY height, times the module.
                    row_h: Some(n(1).unwrap_or(self.bar_h).clamp(1.0, 255.0) as u8),
                };
                if n(4).is_some() || a.get(5).is_some_and(|t| *t == "Y") {
                    self.warn(
                        cmd,
                        "PDF417 rows and truncation are chosen automatically on compile",
                    );
                }
            }
            "BO" => {
                let a = cmd.args();
                if let Some(o) = orient(a.first().and_then(|o| o.chars().next())) {
                    self.orient = o;
                }
                let default_mag = if self.dpi <= 150.0 {
                    1
                } else if self.dpi <= 203.0 {
                    2
                } else if self.dpi <= 300.0 {
                    3
                } else {
                    6
                };
                self.pending = Pending::Aztec {
                    mag: n(1).map_or(default_mag, |m| m.clamp(1.0, 10.0) as u32),
                    size: n(3).map_or(0, |v| v as u16),
                };
            }
            "BD" => {
                self.orient = 0;
                let mode = n(0).map_or(2, |m| m as u8);
                if !matches!(mode, 2 | 3 | 4 | 6) {
                    self.warn(cmd, "MaxiCode mode 5 is not supported; imported as mode 4");
                }
                self.pending = Pending::MaxiCode {
                    mode: if matches!(mode, 2 | 3 | 4 | 6) {
                        mode
                    } else {
                        4
                    },
                };
            }
            "BQ" => {
                self.orient = 0;
                self.pending = Pending::Qr {
                    mag: n(2).map_or(2, |m| m.clamp(1.0, 10.0) as u32),
                };
            }
            "BX" => {
                let a = cmd.args();
                self.orient =
                    orient(a.first().and_then(|o| o.chars().next())).unwrap_or(self.default_orient);
                let (c, r) = (n(3).map(|v| v as u8), n(4).map(|v| v as u8));
                self.pending = Pending::DataMatrix {
                    mag: n(1).map_or(self.module, |m| m.clamp(1.0, 10.0) as u32),
                    esc: a.get(6).and_then(|e| e.chars().next()).unwrap_or('~'),
                    size: match (c, r) {
                        (Some(c), Some(r)) if c > 0 && r > 0 => Some((c, r)),
                        (Some(c), None) if c > 0 => Some((c, c)),
                        _ => None,
                    },
                };
            }
            "FH" => self.hex = Some(cmd.params.chars().next().unwrap_or('_')),
            "FD" | "FV" => self.data = Some(self.decode(&cmd.params)),
            "FN" => {
                let p = cmd.params.trim();
                let digits: String = p.chars().take_while(char::is_ascii_digit).collect();
                let prompt = p[digits.len()..]
                    .trim()
                    .strip_prefix('"')
                    .and_then(|r| r.split('"').next())
                    .map(str::to_string);
                self.field = Some((digits.parse().unwrap_or(0), prompt));
            }
            "GF" => self.graphic(cmd),
            "XG" | "IM" => self.stored_graphic(cmd),
            "FR" => self.reverse = true,
            "SN" => {
                let start = cmd.params.split(',').next().unwrap_or("");
                self.data = Some(self.decode(start));
                self.warn(
                    cmd,
                    "serial number (^SN) imported as its starting value; use a field for the serial",
                );
            }
            "LR" => self.label_reverse = cmd.params.trim().eq_ignore_ascii_case("Y"),
            "GC" | "GE" => {
                let (x, y) = self.origin;
                let (w, h, t) = if cmd.name == "GC" {
                    let d = n(0).unwrap_or(3.0).max(3.0);
                    (d, d, n(1).unwrap_or(1.0).max(1.0))
                } else {
                    let t = n(2).unwrap_or(1.0).max(1.0);
                    (n(0).unwrap_or(t).max(3.0), n(1).unwrap_or(t).max(3.0), t)
                };
                self.elements.push(Element::Ellipse {
                    x_mm: self.mm(x),
                    y_mm: self.mm(y),
                    width_mm: self.mm(w),
                    height_mm: self.mm(h),
                    thickness_mm: self.mm(t),
                });
                self.shape_color(cmd, if cmd.name == "GC" { 2 } else { 3 });
            }
            "GD" => {
                let (x, y) = self.origin;
                let t = n(2).unwrap_or(1.0).max(1.0);
                let left = cmd
                    .args()
                    .get(4)
                    .is_some_and(|o| o.eq_ignore_ascii_case("L") || *o == "\\");
                self.elements.push(Element::Line {
                    x_mm: self.mm(x),
                    y_mm: self.mm(y),
                    width_mm: self.mm(n(0).unwrap_or(t).max(t)),
                    height_mm: self.mm(n(1).unwrap_or(t).max(t)),
                    thickness_mm: self.mm(t),
                    direction: Some(if left { Diagonal::Down } else { Diagonal::Up }),
                    white: cmd
                        .args()
                        .get(3)
                        .is_some_and(|c| c.eq_ignore_ascii_case("W")),
                });
            }
            "FB" => {
                let align = cmd
                    .args()
                    .get(3)
                    .and_then(|v| v.chars().next())
                    .map_or(Align::Left, Align::from_zpl);
                self.block = Some(TextWrap {
                    width_mm: self.mm(n(0).unwrap_or(0.0).max(1.0)),
                    max_lines: n(1).unwrap_or(1.0).clamp(1.0, 9999.0) as u16,
                    line_spacing_mm: self.mm(n(2).unwrap_or(0.0).max(0.0)),
                    align,
                });
                if n(4).is_some_and(|i| i != 0.0) {
                    self.warn(cmd, "hanging indent not imported");
                }
            }
            "GB" => {
                let t = n(2).unwrap_or(1.0).max(1.0);
                let (x, y) = self.origin;
                let white = cmd
                    .args()
                    .get(3)
                    .is_some_and(|c| c.eq_ignore_ascii_case("W"));
                self.elements.push(Element::Box {
                    x_mm: self.mm(x),
                    y_mm: self.mm(y),
                    width_mm: self.mm(n(0).unwrap_or(t).max(t)),
                    height_mm: self.mm(n(1).unwrap_or(t).max(t)),
                    thickness_mm: self.mm(t),
                    rounding: n(4).unwrap_or(0.0).clamp(0.0, 8.0) as u8,
                    white,
                    reverse: self.reverse || self.label_reverse,
                });
            }
            // Printer settings, not part of the label design.
            "CI" | "PQ" | "PR" | "MD" | "MN" | "MT" | "MM" | "PO" | "PM" | "JM" | "FX" | "CC"
            | "CT" | "LS" | "LT" | "PON" | "SD" | "DF" | "XF" | "IL" | "MU" | "TA" | "JS"
            | "JU" | "CD" | "" | "SZ" | "MF" | "JT" | "ML" | "PH" | "PP" | "CW" | "JJ" | "KD"
            | "KL" | "NC" | "PF" | "DG" | "MC" | "CV" | "XB" | "DN" => {
                if cmd.name == "LS" && n(0).is_some_and(|v| v != 0.0) {
                    self.warn(cmd, "label shift is a printer setting and was not imported");
                }
            }
            _ => self.warn(cmd, "not imported"),
        }
        if cmd.name == "FS" {
            self.finish(cmd);
        }
    }

    /// White line colour on `^GC`/`^GE`/`^GD` is not in the template model.
    fn shape_color(&mut self, cmd: &Command, arg: usize) {
        if cmd
            .args()
            .get(arg)
            .is_some_and(|c| c.eq_ignore_ascii_case("W"))
        {
            self.warn(cmd, "white line colour imported as black");
        }
    }

    /// `^XG`/`^IM`: a graphic downloaded earlier in the file with `~DG`.
    fn stored_graphic(&mut self, cmd: &Command) {
        let a = cmd.args();
        let name = object_name(a.first().copied().unwrap_or(""));
        let Some((total, per_row, data)) = self.graphics.get(&name).cloned() else {
            return self.warn(
                cmd,
                "graphic stored on the printer, not in this file; not imported",
            );
        };
        let mag = |i: usize| {
            cmd.num(i)
                .filter(|_| cmd.name == "XG")
                .unwrap_or(1.0)
                .clamp(1.0, 10.0)
        };
        let (mx, my) = (mag(1), mag(2));
        if mx != my {
            self.warn(
                cmd,
                "graphic stretched unevenly; imported with even scaling",
            );
        }
        let bm = match anoomark_zpl::gf::decode_graphic_field(total, per_row, &data) {
            Ok(bm) => bm,
            Err(e) => return self.warn(cmd, &format!("graphic not imported: {e}")),
        };
        match crate::image::from_bitmap(&bm) {
            Ok(png) => {
                let (x, y) = self.origin;
                self.elements.push(Element::Image {
                    x_mm: self.mm(x),
                    y_mm: self.mm(y),
                    width_mm: self.mm((per_row * 8) as f64 * mx),
                    png_base64: png,
                    threshold: 128,
                });
            }
            Err(e) => self.warn(cmd, &e.to_string()),
        }
    }

    /// `^GF` inline graphic (a logo) → `image` element with a PNG.
    fn graphic(&mut self, cmd: &Command) {
        let mut parts = cmd.params.splitn(5, ',');
        let format = parts.next().unwrap_or("A").trim();
        let _binary = parts.next();
        let total = parts.next().and_then(|v| v.trim().parse::<usize>().ok());
        let per_row = parts.next().and_then(|v| v.trim().parse::<usize>().ok());
        let data = parts.next().unwrap_or("");
        if !(format.is_empty() || format.eq_ignore_ascii_case("A")) {
            return self.warn(cmd, "only ASCII (format A) graphic fields are imported");
        }
        let (Some(total), Some(per_row)) = (total, per_row) else {
            return self.warn(cmd, "graphic field is missing its byte counts");
        };
        let bm = match anoomark_zpl::gf::decode_graphic_field(total, per_row, data) {
            Ok(bm) => bm,
            Err(e) => return self.warn(cmd, &format!("graphic not imported: {e}")),
        };
        match crate::image::from_bitmap(&bm) {
            Ok(png) => {
                let (x, y) = self.origin;
                self.elements.push(Element::Image {
                    x_mm: self.mm(x),
                    y_mm: self.mm(y),
                    width_mm: self.mm((per_row * 8) as f64),
                    png_base64: png,
                    threshold: 128,
                });
            }
            Err(e) => self.warn(cmd, &e.to_string()),
        }
    }

    /// GS1 barcode data (GS between elements) as bracketed GS1 syntax. If
    /// it is not valid GS1, keep it as plain data and say so.
    fn gs1_or_plain(
        &mut self,
        cmd: &Command,
        raw: &str,
        gs1: Symbology,
        plain: Symbology,
    ) -> (Symbology, String) {
        match anoomark_gs1::Message::parse_unpaired(raw) {
            Ok(m) => (gs1, m.to_bracketed()),
            // Code 128 content keeps FNC1 as GS, so the symbol is unchanged.
            Err(e) if plain == Symbology::Code128 => {
                self.warn(
                    cmd,
                    &format!(
                        "not valid GS1 data ({e}); imported as Code 128 with its FNC1 characters"
                    ),
                );
                (plain, format!("\u{1d}{raw}"))
            }
            Err(e) => {
                self.warn(
                    cmd,
                    &format!(
                        "not valid GS1 data ({e}); imported as a plain barcode without FNC1 separators"
                    ),
                );
                (plain, raw.replace('\u{1d}', ""))
            }
        }
    }

    /// GS1 symbols on one label must agree (pairing rules, no AI twice
    /// with different values). Carrier labels often break this, as their
    /// barcodes are not GS1 logistic labels: then the GS1-128 symbols are
    /// kept as Code 128 with their FNC1 characters, which prints the same.
    fn check_gs1_label(&mut self) {
        let msgs = |els: &[Element]| -> Vec<anoomark_gs1::Message> {
            els.iter()
                .filter_map(|el| match el {
                    Element::Barcode {
                        symbology: Symbology::Gs1_128 | Symbology::Gs1DataMatrix,
                        content,
                        ..
                    } if !content.contains("{{") => {
                        anoomark_gs1::Message::parse_unpaired(content).ok()
                    }
                    _ => None,
                })
                .collect()
        };
        let all = msgs(&self.elements);
        if all.is_empty() {
            return;
        }
        let Err(e) = anoomark_gs1::Message::combine(&all) else {
            return;
        };
        let mut changed = 0;
        for el in &mut self.elements {
            if let Element::Barcode {
                symbology: symbology @ Symbology::Gs1_128,
                content,
                ..
            } = el
            {
                if content.contains("{{") {
                    continue;
                }
                if let Ok(m) = anoomark_gs1::Message::parse_unpaired(content) {
                    *symbology = Symbology::Code128;
                    *content = format!("\u{1d}{}", m.to_barcode_data());
                    changed += 1;
                }
            }
        }
        if changed > 0 {
            self.warnings.push(format!(
                "the GS1 barcodes on this label do not form one GS1 message ({e}); \
                 {changed} GS1-128 barcode{} imported as Code 128 with FNC1 characters",
                if changed > 1 { "s" } else { "" }
            ));
        } else {
            self.warnings.push(format!(
                "the GS1 barcodes on this label do not form one GS1 message ({e})"
            ));
        }
    }

    /// Resolve `^BX` escape sequences in non-GS1 Data Matrix data, so the
    /// template holds plain text: `<esc>dNNN` is a byte, `<esc><esc>` the
    /// escape character. Others are kept literally, with a warning.
    fn dm_unescape(&mut self, cmd: &Command, data: &str, esc: char) -> String {
        let mut out = String::with_capacity(data.len());
        let mut it = data.chars().peekable();
        let mut kept = false;
        while let Some(c) = it.next() {
            if c != esc {
                out.push(c);
                continue;
            }
            match it.peek().copied() {
                Some(e) if e == esc => {
                    it.next();
                    out.push(esc);
                }
                Some('d' | 'D') => {
                    let mut probe = it.clone();
                    probe.next();
                    let digits: String = (0..3)
                        .filter_map(|_| probe.next_if(char::is_ascii_digit))
                        .collect();
                    match digits.parse::<u8>() {
                        Ok(v) if digits.len() == 3 && v.is_ascii() => {
                            it = probe;
                            out.push(char::from(v));
                        }
                        _ => {
                            kept = true;
                            out.push(c);
                        }
                    }
                }
                _ => {
                    kept = true;
                    out.push(c);
                }
            }
        }
        if kept {
            self.warn(cmd, "Data Matrix escape sequences kept as literal text");
        }
        out
    }

    fn decode(&self, raw: &str) -> String {
        decode_hex(raw, self.hex)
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
        if let (Some(t), Some(w)) = (total, per_row) {
            if self.graphics.len() < 64 {
                self.graphics
                    .insert(name, (t, w, parts.next().unwrap_or("").to_string()));
            }
        }
    }

    fn into_import(mut self, name: &str) -> Import {
        self.check_gs1_label();
        Import {
            template: Template {
                name: name.to_string(),
                width_mm: self.mm(self.width),
                height_mm: self.mm(self.height),
                fields: self.fields,
                elements: self.elements,
            },
            warnings: self.warnings,
        }
    }
}

/// Field data with `^FH` hex escapes (`_XX` for indicator `_`) resolved.
fn decode_hex(raw: &str, hex: Option<char>) -> String {
    {
        let Some(ind) = hex else {
            return raw.to_string();
        };
        let mut bytes = Vec::with_capacity(raw.len());
        let mut i = 0;
        let b = raw.as_bytes();
        let mut ind_buf = [0u8; 4];
        let ind_bytes = ind.encode_utf8(&mut ind_buf).as_bytes();
        while i < b.len() {
            if b[i..].starts_with(ind_bytes) {
                if let Some(v) = b
                    .get(i + ind_bytes.len()..i + ind_bytes.len() + 2)
                    .filter(|h| h.iter().all(u8::is_ascii_hexdigit))
                    .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())
                {
                    bytes.push(v);
                    i += ind.len_utf8() + 2;
                    continue;
                }
            }
            bytes.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

impl State {
    /// The element content: a placeholder for `^FN` fields, else the data.
    fn content(&mut self, cmd: &Command, data: Option<String>) -> Option<String> {
        if let Some((num, prompt)) = self.field.take() {
            let mut name = field_name(num, prompt.as_deref());
            let existing = self.fields.iter().find(|f| f.name == name);
            if existing.is_none() || num == 0 {
                if existing.is_some() {
                    name = format!("{name}_{}", self.fields.len() + 1);
                }
                let data = data.or_else(|| self.fn_defaults.get(&num).cloned());
                self.fields.push(FieldDef {
                    name: name.clone(),
                    required: data.is_none(),
                    default: data,
                    max_length: None,
                    numeric: false,
                    date: None,
                    date_order: None,
                });
            }
            return Some(format!("{{{{{name}}}}}"));
        }
        let mut data = data?;
        if data.contains("{{") {
            self.warn(
                cmd,
                "`{{` in field data would read as a placeholder; changed to `{ {`",
            );
            data = data.replace("{{", "{ {");
        }
        Some(self.dollar_fields(&data))
    }

    /// Dynamics 365 label layouts mark fields as `$FieldName$`. Turn each
    /// into a `{{FieldName}}` placeholder with a required field, so data
    /// from a D365 variable layout binds to the template unchanged.
    fn dollar_fields(&mut self, data: &str) -> String {
        let mut out = String::with_capacity(data.len());
        let mut rest = data;
        while let Some(start) = rest.find('$') {
            let after = &rest[start + 1..];
            let ident_len = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .count();
            let is_field = ident_len > 0
                && after.as_bytes().get(ident_len) == Some(&b'$')
                && after.starts_with(|c: char| c.is_ascii_alphabetic());
            if !is_field {
                out.push_str(&rest[..=start]);
                rest = after;
                continue;
            }
            let name = &after[..ident_len];
            out.push_str(&rest[..start]);
            out.push_str(&format!("{{{{{name}}}}}"));
            if !self.fields.iter().any(|f| f.name == name) {
                self.fields.push(FieldDef {
                    name: name.to_string(),
                    required: true,
                    default: None,
                    max_length: None,
                    numeric: false,
                    date: None,
                    date_order: None,
                });
            }
            rest = &after[ident_len + 1..];
        }
        out.push_str(rest);
        out
    }

    fn finish(&mut self, cmd: &Command) {
        let data = self.data.take();
        let pending = std::mem::replace(&mut self.pending, Pending::None);
        let rotation = std::mem::replace(&mut self.orient, self.default_orient);
        let font_h = std::mem::replace(&mut self.font_h, self.default_h);
        let font_w = std::mem::replace(&mut self.font_w, self.default_w);
        let font = std::mem::replace(&mut self.font, self.default_font);
        let block = self.block.take();
        let (x, mut y) = self.origin;
        let has_field = self.field.is_some();
        let reverse = std::mem::take(&mut self.reverse) || self.label_reverse;
        let right_justify = std::mem::take(&mut self.right_justify);
        self.hex = None;
        if data.is_none() && !has_field {
            return;
        }
        let Some(content) = self.content(cmd, data) else {
            return;
        };
        let (x_mm, module_dots) = (self.mm(x), self.module);
        let el = match pending {
            Pending::None => {
                // Rotated ^FT text turns about the baseline point, which a
                // top-left position can't express for every content length:
                // keep the baseline anchor. Unrotated text converts exactly.
                let keep_baseline = self.baseline && rotation != 0;
                if self.baseline && rotation == 0 {
                    y -= font_h;
                    if let Some(b) = &block {
                        // ^FT marks the baseline of the block's last line.
                        let step = font_h + b.line_spacing_mm * self.dpi / 25.4;
                        y -= step * f64::from(b.max_lines - 1);
                    }
                }
                let content = match &block {
                    Some(_) => block_text(&content),
                    None => content,
                };
                // Right-justified text: a one-line block from the left
                // edge that ends at x, aligned right.
                let (x_mm, block) = match block {
                    None if right_justify && rotation == 0 => (
                        0.0,
                        Some(TextWrap {
                            width_mm: x_mm,
                            max_lines: 1,
                            line_spacing_mm: 0.0,
                            align: Align::Right,
                        }),
                    ),
                    b => (x_mm, b),
                };
                let builtin = anoomark_zpl::builtin_font_size(font, None, None).is_some();
                Element::Text {
                    x_mm,
                    y_mm: self.mm(y.max(0.0)),
                    height_mm: self.mm(font_h),
                    content,
                    rotation,
                    wrap: block,
                    reverse,
                    font_width_mm: (font_w > 0.0 && (builtin || (font_w - font_h).abs() > 0.5))
                        .then(|| self.mm(font_w)),
                    font: builtin.then(|| font.to_string()),
                    baseline: keep_baseline,
                }
            }
            Pending::Code128 { h, hr, gs1 } => {
                if self.baseline && rotation == 0 {
                    y -= h;
                }
                let (symbology, content) = match content.strip_prefix(">;>8") {
                    // Mode D with plain data, as carrier systems send it:
                    // FNC1 first, ">8" separators, spaces not encoded.
                    _ if gs1 && !content.trim_start().starts_with('(') => {
                        let raw =
                            strip_invocations(&content.replace(' ', "").replace(">8", "\u{1d}"));
                        let raw = raw.trim_start_matches('\u{1d}').to_string();
                        self.gs1_or_plain(cmd, &raw, Symbology::Gs1_128, Symbology::Code128)
                    }
                    _ if gs1 => {
                        if let Err(e) = anoomark_gs1::Message::parse_unpaired(&content) {
                            self.warn(
                                cmd,
                                &format!(
                                    "GS1 data does not validate ({e}); fix it before compiling"
                                ),
                            );
                        }
                        (Symbology::Gs1_128, content)
                    }
                    Some(rest) => {
                        let raw = strip_invocations(&rest.replace(">8", "\u{1d}"));
                        self.gs1_or_plain(cmd, &raw, Symbology::Gs1_128, Symbology::Code128)
                    }
                    None => (Symbology::Code128, strip_invocations(&content)),
                };
                barcode(
                    x_mm,
                    self.mm(y.max(0.0)),
                    symbology,
                    self.mm(h),
                    module_dots,
                    hr,
                    content,
                    rotation,
                )
            }
            Pending::Retail { sym, h, hr } => {
                if self.baseline && rotation == 0 {
                    y -= h;
                }
                barcode(
                    x_mm,
                    self.mm(y.max(0.0)),
                    sym,
                    self.mm(h),
                    module_dots,
                    hr,
                    content,
                    rotation,
                )
            }
            Pending::Qr { mag } => {
                // "QA," = error level and input mode, added back on compile.
                let (level, content) = match content.split_once(',') {
                    Some((hdr, rest)) if hdr.len() == 2 => {
                        let l = hdr.chars().next().unwrap_or('Q').to_ascii_uppercase();
                        (l, rest.to_string())
                    }
                    _ => ('Q', content),
                };
                let mut el = barcode(x_mm, self.mm(y), Symbology::Qr, 0.0, mag, false, content, 0);
                if let Element::Barcode {
                    error_correction, ..
                } = &mut el
                {
                    *error_correction = matches!(level, 'L' | 'M' | 'H').then_some(level);
                }
                el
            }
            Pending::DataMatrix { mag, esc, size } => {
                let lead = format!("{esc}1");
                let (symbology, content) = match content.strip_prefix(&lead) {
                    Some(rest) => {
                        let raw = rest.replace(&lead, "\u{1d}");
                        self.gs1_or_plain(
                            cmd,
                            &raw,
                            Symbology::Gs1DataMatrix,
                            Symbology::DataMatrix,
                        )
                    }
                    None => (Symbology::DataMatrix, self.dm_unescape(cmd, &content, esc)),
                };
                let mut el = barcode(
                    x_mm,
                    self.mm(y),
                    symbology,
                    0.0,
                    mag,
                    false,
                    content,
                    rotation,
                );
                if let (Element::Barcode { columns, rows, .. }, Some((c, r))) = (&mut el, size) {
                    *columns = Some(c);
                    *rows = Some(r);
                }
                el
            }
            Pending::TwoWidth { sym, h, hr, check } => {
                if self.baseline && rotation == 0 {
                    y -= h;
                }
                let mut el = barcode(
                    x_mm,
                    self.mm(y.max(0.0)),
                    sym,
                    self.mm(h),
                    module_dots,
                    hr,
                    content,
                    rotation,
                );
                let wide = self.ratio;
                if let Element::Barcode {
                    check_digit, ratio, ..
                } = &mut el
                {
                    *check_digit = check;
                    *ratio = Some(wide);
                }
                el
            }
            Pending::Pdf417 {
                cols,
                security,
                row_h,
            } => {
                if self.baseline {
                    self.warn(cmd, "PDF417 placed with ^FT is imported from its top");
                }
                let mut el = barcode(
                    x_mm,
                    self.mm(y.max(0.0)),
                    Symbology::Pdf417,
                    0.0,
                    module_dots,
                    false,
                    content,
                    rotation,
                );
                if let Element::Barcode {
                    columns,
                    security_level,
                    row_height,
                    ..
                } = &mut el
                {
                    *columns = cols;
                    *security_level = security;
                    *row_height = row_h;
                }
                el
            }
            Pending::Aztec { mag, size } => {
                let mut el = barcode(
                    x_mm,
                    self.mm(y.max(0.0)),
                    Symbology::Aztec,
                    0.0,
                    mag,
                    false,
                    content,
                    rotation,
                );
                if let Element::Barcode { aztec_size, .. } = &mut el {
                    *aztec_size = (size != 0).then_some(size);
                }
                el
            }
            Pending::MaxiCode { mode } => {
                let mut el = barcode(
                    x_mm,
                    self.mm(y.max(0.0)),
                    Symbology::MaxiCode,
                    0.0,
                    module_dots,
                    false,
                    content,
                    0,
                );
                if let Element::Barcode { mode: m, .. } = &mut el {
                    *m = Some(mode);
                }
                el
            }
        };
        let mut el = el;
        // Data the symbology cannot encode prints nothing: leave it out
        // rather than make a template that will not compile.
        if let Element::Barcode {
            symbology: sym @ (Symbology::Itf | Symbology::Code39),
            content,
            check_digit,
            ..
        } = &el
        {
            if !content.contains("{{") {
                let check = *check_digit;
                let r = match sym {
                    Symbology::Itf => anoomark_zpl::linear::itf(content, check).err(),
                    _ => anoomark_zpl::linear::code39(content, check).err(),
                };
                if let Some(e) = r {
                    self.warn(
                        cmd,
                        &format!("barcode `{content}` left out: {e}, so the printer draws nothing"),
                    );
                    return;
                }
            }
        }
        match &mut el {
            Element::Text { .. } => {}
            Element::Barcode { reverse: r, .. } => *r = reverse,
            _ if reverse => self.warn(cmd, "field reverse (^FR) is not imported for this field"),
            _ => {}
        }
        self.elements.push(el);
    }
}

/// `^FB` data to template text: `\&` (line break) becomes a newline and
/// `\\` a backslash, the inverse of what compiling a wrapped text does.
fn block_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match (c, it.peek()) {
            ('\\', Some('&')) => {
                it.next();
                out.push('\n');
            }
            ('\\', Some('\\')) => {
                it.next();
                out.push('\\');
            }
            _ => out.push(c),
        }
    }
    out
}

/// Drop Code 128 subset invocation codes; `><` is a literal `>`.
fn strip_invocations(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '>' {
            match it.peek() {
                Some('<') => {
                    it.next();
                    out.push('>');
                }
                Some('9' | ':' | ';' | '5' | '6' | '7') => {
                    it.next();
                }
                _ => out.push(c),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// GS1-128 data after the leading FNC1: `>8` separators become GS, then the
/// element string is written in bracketed form when it parses as GS1.
/// Import a ZPL label printed at `dpi` dots per inch as a template named `name`.
///
/// Files saved by label software often start with setup-only formats
/// (media, darkness, `^JUS`); the first format that draws something is
/// imported, with page settings from earlier formats. A stored format
/// (`^DF`) is imported with its `^FN` fields as placeholders; when the file
/// then recalls it (`^XF`), the recalled values become the fields'
/// defaults. Label size comes from `^PW`/`^LL`, defaulting to 4×6 inches.
pub fn import_zpl(zpl: &str, dpi: u32, name: &str) -> Import {
    let dpi = f64::from(dpi.max(100));
    let mut st = State {
        dpi,
        width: 4.0 * dpi,
        height: 6.0 * dpi,
        home: (0.0, 0.0),
        origin: (0.0, 0.0),
        baseline: false,
        font_h: 9.0,
        default_h: 9.0,
        font_w: 0.0,
        font: '0',
        default_font: '0',
        default_w: 0.0,
        default_orient: 0,
        orient: 0,
        module: 2,
        bar_h: 10.0,
        hex: None,
        pending: Pending::None,
        data: None,
        field: None,
        block: None,
        elements: Vec::new(),
        fields: Vec::new(),
        warnings: Vec::new(),
        reverse: false,
        label_reverse: false,
        right_justify: false,
        ratio: 3.0,
        graphics: HashMap::new(),
        fn_defaults: HashMap::new(),
    };
    let (formats, outside) = split_formats(zpl);
    for cmd in outside.iter().chain(formats.iter().flatten()) {
        st.collect_download(cmd);
    }
    let draws = |f: &[Command]| anoomark_zpl::format_draws(f);
    let mut stored: HashMap<String, usize> = HashMap::new();
    let mut chosen = None;
    for (i, f) in formats.iter().enumerate() {
        if let Some(df) = f.iter().find(|c| c.name == "DF") {
            stored.insert(object_name(&df.params), i);
        }
        if draws(f) {
            chosen = Some(i);
            break;
        }
    }
    let chosen = chosen.or(if formats.is_empty() { None } else { Some(0) });
    let Some(mut idx) = chosen else {
        return st.into_import(name);
    };
    // A stored format recalled later in the file: its values are defaults.
    if let Some(df) = formats[idx].iter().find(|c| c.name == "DF") {
        let name = object_name(&df.params);
        if let Some(recall) = formats[idx + 1..].iter().find(|f| {
            f.iter()
                .any(|c| c.name == "XF" && object_name(&c.params) == name)
        }) {
            st.fn_defaults = recall_values(recall);
        }
    }
    // A recall of a stored format imports the stored format, with the
    // recalled values as defaults.
    if let Some(xf) = formats[idx].iter().find(|c| c.name == "XF") {
        match stored.get(&object_name(&xf.params)) {
            Some(&s) => {
                st.fn_defaults = recall_values(&formats[idx]);
                idx = s;
            }
            None => st.warn(
                xf,
                "recalled format is not in this file; import the ^DF download instead",
            ),
        }
    }
    for f in &formats[..idx] {
        for cmd in f
            .iter()
            .filter(|c| matches!(c.name.as_str(), "PW" | "LL" | "LH" | "CF" | "BY" | "FW"))
        {
            st.apply(cmd);
        }
    }
    for cmd in &formats[idx] {
        if cmd.name != "XF" {
            st.apply(cmd);
        }
    }
    // Without ^LL the label is as long as the loaded media: keep the
    // length the preview shows, so nothing the label draws is cut off.
    let length_set = formats[..=idx].iter().flatten().any(|c| c.name == "LL");
    if !length_set {
        st.height = st.height.max(anoomark_zpl::render(zpl, dpi as u32).height);
    }
    st.into_import(name)
}

/// `^FNn^FD…^FS` values of a recall format, by field number.
fn recall_values(format: &[Command]) -> HashMap<u32, String> {
    let mut out = HashMap::new();
    let mut n = None;
    let mut hex = None;
    for c in format {
        match c.name.as_str() {
            "FN" => n = anoomark_zpl::field_number(&c.params),
            "FH" => hex = Some(c.params.chars().next().unwrap_or('_')),
            "FD" | "FV" => {
                if let Some(n) = n {
                    out.insert(n, decode_hex(&c.params, hex));
                }
            }
            "FS" => {
                n = None;
                hex = None;
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Data;

    #[test]
    fn printed_label_round_trips() {
        let zpl = "^XA^PW812^LL406^FO20,20^GB772,366,4^FS\
                   ^FO40,40^A0N,50,50^FDWidget^FS\
                   ^BY3^FO40,120^BCN,100,Y,N,N^FDSN-0042^FS\
                   ^FO600,40^BQN,2,5^FDQA,https://id.example.com/01/1^FS^XZ";
        let imp = import_zpl(zpl, 203, "widget");
        assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
        let t = &imp.template;
        assert_eq!((t.width_mm, t.height_mm), (101.6, 50.8));
        assert_eq!(t.elements.len(), 4);
        // Compiling the import gives back the same drawing commands.
        let z = t.compile_zpl(&Data::new(), 203).unwrap();
        for part in [
            "^FO20,20^GB772,366,4^FS",
            "^FO40,40^A0N,50,50^FDWidget^FS",
            "^FO40,120^BY3^BCN,100,Y,N,N^FDSN-0042^FS",
            "^FO600,40^BQN,2,5^FDQA,https://id.example.com/01/1^FS",
        ] {
            assert!(z.contains(part), "{part}\n{z}");
        }
    }

    #[test]
    fn field_blocks_import_as_wrapped_text_and_round_trip() {
        let zpl = "^XA^FO10,10^A0N,30,30^FB400,3,4,C,0^FDShip to:\\&12 Main St a\\\\b^FS\
                   ^FO10,200^A0N,30^FDplain^FS^XZ";
        let imp = import_zpl(zpl, 203, "addr");
        assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
        let t = &imp.template;
        let Element::Text {
            content,
            wrap: Some(w),
            ..
        } = &t.elements[0]
        else {
            panic!("{:?}", t.elements[0]);
        };
        assert_eq!(content, "Ship to:\n12 Main St a\\b");
        assert_eq!((w.max_lines, w.align), (3, Align::Center));
        assert!((w.width_mm - 50.05).abs() < 0.01, "{}", w.width_mm);
        assert!(matches!(&t.elements[1], Element::Text { wrap: None, .. }));
        t.validate().unwrap();
        let z = t.compile_zpl(&crate::Data::new(), 203).unwrap();
        assert!(
            z.contains("^FB400,3,4,C,0^FDShip to:\\&12 Main St a\\\\b^FS"),
            "{z}"
        );
    }

    #[test]
    fn stored_format_fields_become_placeholders() {
        let zpl = "^XA^DFR:SHIP.ZPL^FS^FO10,10^A0N,30^FN1\"Product Name\"^FS\
                   ^FO10,60^A0N,30^FN2^FDLOT-1^FS^XZ";
        let imp = import_zpl(zpl, 203, "ship");
        let t = &imp.template;
        assert_eq!(t.fields.len(), 2);
        assert_eq!(t.fields[0].name, "product_name");
        assert!(t.fields[0].required);
        assert_eq!(t.fields[1].name, "field2");
        assert_eq!(t.fields[1].default.as_deref(), Some("LOT-1"));
        assert_eq!(t.elements[0].content(), "{{product_name}}");
        t.validate().unwrap();
    }

    #[test]
    fn rotation_hex_and_gs1() {
        let zpl = "^XA^FWR^FO10,10^A0,30,30^FH_^FDa_5Eb^FS\
                   ^FO50,50^BCN,80,Y,N,N,D^FD(01)09506000134352(10)A1^FS\
                   ^FO50,200^BC,80^FD>;>80109506000134352>810A1^FS\
                   ^FO300,50^BXN,4,200,,,,_^FD_10109506000134352_110A1^FS^XZ";
        let imp = import_zpl(zpl, 203, "r");
        assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
        let e = &imp.template.elements;
        assert!(matches!(&e[0], Element::Text { rotation: 90, content, .. } if content == "a^b"));
        for (i, sym) in [
            (1, Symbology::Gs1_128),
            (2, Symbology::Gs1_128),
            (3, Symbology::Gs1DataMatrix),
        ] {
            match &e[i] {
                Element::Barcode {
                    symbology, content, ..
                } => {
                    assert_eq!(*symbology, sym);
                    assert_eq!(content, "(01)09506000134352(10)A1");
                }
                other => panic!("{other:?}"),
            }
        }
        // ^FW R applies to the ^BC without an orientation.
        assert!(matches!(&e[2], Element::Barcode { rotation: 90, .. }));
        imp.template.compile_zpl(&Data::new(), 203).unwrap();
    }

    #[test]
    fn logos_become_images() {
        let zpl = "^XA^FO8,16^GFA,8,8,2,F00F0FF0AAAA5555^FS^XZ";
        let imp = import_zpl(zpl, 203, "logo");
        assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
        let z = imp.template.compile_zpl(&Data::new(), 203).unwrap();
        // Same position and the same pixels, re-encoded.
        let a = anoomark_zpl::render(zpl, 203).shapes;
        let b = anoomark_zpl::render(&z, 203).shapes;
        assert_eq!(a, b, "{z}");
    }

    #[test]
    fn unknown_commands_are_reported() {
        let imp = import_zpl("^XA^FO1,1^XGR:LOGO.GRF,1,1^FS^ZZ^XZ", 203, "x");
        assert_eq!(imp.warnings.len(), 2);
        assert!(imp.warnings[0].starts_with("^XG"));
    }

    #[test]
    fn d365_dollar_fields() {
        let zpl = "^XA^FO70,160^A0N,36,36^FDWarehouse: $WarehouseId$^FS                   ^FO70,340^BY3^BCN,220,Y,N,N^FD$LicensePlateId$^FS                   ^FO70,700^BQN,2,8^FDQA,$LicensePlateId$^FS                   ^FO0,0^A0N,20^FDPrice $5 and $ 6, US$^FS^XZ";
        let imp = import_zpl(zpl, 203, "lp");
        let t = &imp.template;
        let names: Vec<_> = t.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["WarehouseId", "LicensePlateId"]);
        assert_eq!(t.elements[0].content(), "Warehouse: {{WarehouseId}}");
        assert_eq!(t.elements[2].content(), "{{LicensePlateId}}");
        assert_eq!(t.elements[3].content(), "Price $5 and $ 6, US$");
        let mut d = Data::new();
        d.insert("WarehouseId".into(), "24".into());
        d.insert("LicensePlateId".into(), "LP0001".into());
        let z = t.compile_zpl(&d, 203).unwrap();
        assert!(
            z.contains("^FDWarehouse: 24^FS") && z.contains("^FDQA,LP0001^FS"),
            "{z}"
        );
    }

    #[test]
    fn fuzz_regressions() {
        // Multi-byte text after a ^FH field indicator (found by fuzzing).
        let zpl = include_str!("../../../fuzz/seeds/zpl_import/regression-multibyte-fh.zpl");
        let _ = import_zpl(zpl, 203, "f");
        let imp = import_zpl("^XA^FO0,0^FH_^FD_+1_é1x^FS^XZ", 203, "f");
        assert_eq!(imp.template.elements[0].content(), "_+1_é1x");
    }

    #[test]
    fn retail_barcodes_import() {
        let zpl = "^XA^BY2^FO10,10^BEN,80,Y,N^FD400638133393^FS^FO10,120^BUN,80,Y,N,Y^FD03600029145^FS^XZ";
        let imp = import_zpl(zpl, 203, "r");
        assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
        let z = imp.template.compile_zpl(&Data::new(), 203).unwrap();
        assert!(
            z.contains("^FO10,10^BY2^BEN,80,Y,N^FD400638133393^FS"),
            "{z}"
        );
        assert!(z.contains("^BUN,80,Y,N,Y^FD03600029145^FS"), "{z}");
    }

    #[test]
    fn bad_gs1_and_data_matrix_escapes() {
        // >;>8 with data that is not valid GS1: plain Code 128 and a warning.
        let imp = import_zpl("^XA^FO0,0^BC^FD>;>8ABC>8DEF^FS^XZ", 203, "g");
        assert_eq!(imp.warnings.len(), 1, "{:?}", imp.warnings);
        assert!(matches!(&imp.template.elements[0],
            Element::Barcode { symbology: Symbology::Code128, content, .. } if content == "\u{1d}ABC\u{1d}DEF"));
        // Escapes in a plain Data Matrix are resolved, and survive a re-compile.
        let zpl = "^XA^FO0,0^BXN,4,200,,,,_^FDA_d066__C^FS^XZ";
        let imp = import_zpl(zpl, 203, "d");
        assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
        assert_eq!(imp.template.elements[0].content(), "AB_C");
        let z = imp.template.compile_zpl(&Data::new(), 203).unwrap();
        assert!(z.contains("^BXN,4,200,,,,|^FH_^FDAB_5FC^FS"), "{z}");
    }

    #[test]
    fn field_names() {
        assert_eq!(field_name(3, Some("Ship To: Name")), "ship_to_name");
        assert_eq!(field_name(3, Some("1st")), "field3");
        assert_eq!(field_name(4, None), "field4");
    }
}
