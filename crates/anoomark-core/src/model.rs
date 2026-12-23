// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

use serde::{Deserialize, Serialize};

/// A printer-neutral label template.
///
/// Templates are plain data (JSON today) so they can be diffed, reviewed and
/// versioned in Git like code.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    /// Human-readable template name.
    pub name: String,
    /// Label width in millimetres.
    pub width_mm: f64,
    /// Label height in millimetres.
    pub height_mm: f64,
    /// Declared input fields. Every `{{placeholder}}` must be declared here.
    #[serde(default)]
    pub fields: Vec<FieldDef>,
    /// Drawing elements, painted in order.
    pub elements: Vec<Element>,
}

/// An input field the template expects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldDef {
    /// Field name used in `{{name}}` placeholders.
    pub name: String,
    /// Whether the field must be present (non-empty) in the data.
    #[serde(default)]
    pub required: bool,
    /// Value used when the field is absent.
    #[serde(default)]
    pub default: Option<String>,
    /// Maximum length in characters.
    #[serde(default)]
    pub max_length: Option<usize>,
    /// Restrict the value to ASCII digits (useful for GTINs, serials).
    #[serde(default)]
    pub numeric: bool,
    /// Treat the value as a date and print it in this form, whatever form
    /// the ERP sent it in (for example `yymmdd` for GS1 dates).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<DateFormat>,
    /// How to read a date written with separators and the year last, such
    /// as `4/24/2027`: month first (`mdy`) or day first (`dmy`). Without it
    /// such a date is refused, because `4/5/2027` could be either.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_order: Option<DateOrder>,
}

/// How a date field is printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateFormat {
    /// `YYMMDD`, as GS1 application identifiers 11 to 17 need.
    Yymmdd,
    /// `YYYYMMDD`.
    Yyyymmdd,
    /// `YYYY-MM-DD` (ISO 8601).
    Iso,
}

/// Field order of a date written with separators and the year last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateOrder {
    /// Month, day, year: `4/24/2027` (United States).
    Mdy,
    /// Day, month, year: `24/4/2027` or `24.04.2027`.
    Dmy,
}

/// Barcode symbologies supported by the template model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Symbology {
    /// Code 128 (ISO/IEC 15417).
    Code128,
    /// QR Code (ISO/IEC 18004).
    Qr,
    /// Data Matrix ECC 200 (ISO/IEC 16022).
    DataMatrix,
    /// GS1-128: Code 128 carrying GS1 element strings. Content is bracketed
    /// GS1 syntax, e.g. `(01){{gtin}}(10){{lot}}`; check digits are verified.
    #[serde(rename = "gs1_128")]
    Gs1_128,
    /// GS1 Data Matrix: Data Matrix ECC 200 with a leading FNC1 and GS1
    /// element strings. Content is bracketed GS1 syntax, as for `gs1_128`.
    Gs1DataMatrix,
    /// EAN-13 (retail products outside North America): 12 digits, or 13
    /// with a check digit that is verified.
    Ean13,
    /// UPC-A (retail products in North America): 11 digits, or 12 with a
    /// verified check digit.
    UpcA,
    /// EAN-8 (small retail packs): 7 digits, or 8 with a verified check digit.
    Ean8,
    /// Code 39 (ISO/IEC 16388): upper-case letters, digits and `-. $/+%`.
    /// Used by automotive (AIAG B-10) and many older systems.
    Code39,
    /// Interleaved 2 of 5 (ISO/IEC 16390): digits. 14 digits is ITF-14,
    /// the GS1 carton barcode (GTIN-14).
    Itf,
    /// PDF417 (ISO/IEC 15438): any text; used on shipping and ID labels.
    Pdf417,
    /// MaxiCode (ISO/IEC 16023): the parcel carrier symbol. Content is the
    /// ZPL `^BD` field: in modes 2 and 3, class of service (3 digits),
    /// country (3 digits) and postal code (9 digits in mode 2, 6
    /// characters in mode 3), then the message.
    #[serde(rename = "maxicode")]
    MaxiCode,
    /// Aztec Code (ISO/IEC 24778): any text; used on parcel labels by
    /// Nordic and European carriers.
    Aztec,
}

/// How a text element wraps: words move to the next line at `width_mm`,
/// over at most `max_lines` lines. Text that needs more lines than that is
/// overprinted on the last line by the printer, so size the block for the
/// longest value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextWrap {
    /// Width of the block.
    pub width_mm: f64,
    /// Most lines the block may use (1 to 9999).
    pub max_lines: u16,
    /// Extra space between lines.
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub line_spacing_mm: f64,
    /// Alignment of each line inside the block.
    #[serde(default, skip_serializing_if = "Align::is_left")]
    pub align: Align,
}

/// Horizontal alignment of wrapped text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    /// Flush left (the default).
    #[default]
    Left,
    /// Centred.
    Center,
    /// Flush right.
    Right,
    /// Justified: lines stretch to the full width.
    Justify,
}

impl Align {
    fn is_left(&self) -> bool {
        *self == Align::Left
    }

    /// The ZPL `^FB` justification letter.
    pub fn zpl(self) -> char {
        match self {
            Align::Left => 'L',
            Align::Center => 'C',
            Align::Right => 'R',
            Align::Justify => 'J',
        }
    }

    /// From a ZPL `^FB` justification letter (left when unknown).
    pub fn from_zpl(c: char) -> Self {
        match c.to_ascii_uppercase() {
            'C' => Align::Center,
            'R' => Align::Right,
            'J' => Align::Justify,
            _ => Align::Left,
        }
    }
}

/// A drawable label element. Positions are in millimetres from the top-left.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Element {
    /// A line of text in the printer's scalable font.
    Text {
        /// Left edge.
        x_mm: f64,
        /// Top edge.
        y_mm: f64,
        /// Character cell height.
        height_mm: f64,
        /// Text, may contain `{{field}}` placeholders.
        content: String,
        /// Clockwise rotation in degrees: 0, 90, 180 or 270. The element's
        /// rotated bounding box keeps its top-left corner at (x, y).
        #[serde(default, skip_serializing_if = "is_zero")]
        rotation: u16,
        /// Wrap the text into a block of lines (ZPL `^FB`), for addresses
        /// and descriptions. Without it the text is one line.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wrap: Option<TextWrap>,
        /// Print reversed (ZPL `^FR`): white where it overlaps black, for
        /// text on a filled box.
        #[serde(default, skip_serializing_if = "is_false")]
        reverse: bool,
        /// Character width, for condensed or expanded text; the same as
        /// the height when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        font_width_mm: Option<f64>,
        /// A built-in printer font other than the scalable font 0: a
        /// bitmap font `A` to `H` (fixed pitch, scaled by whole multiples)
        /// or `P` to `V`. Imported labels keep the font they were made
        /// with, so they print the same. Absent: font 0.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        font: Option<String>,
        /// Place the text by its baseline, as ZPL `^FT` does: (x, y) is
        /// where the baseline starts (of the last line, for a wrapped
        /// block) and rotated text turns about that point. Imported labels
        /// keep it so rotated text prints where it did. Absent: (x, y) is
        /// the top-left corner of the rotated box.
        #[serde(default, skip_serializing_if = "is_false")]
        baseline: bool,
    },
    /// A rectangle outline (or a line when one side equals the thickness).
    Box {
        /// Left edge.
        x_mm: f64,
        /// Top edge.
        y_mm: f64,
        /// Width.
        width_mm: f64,
        /// Height.
        height_mm: f64,
        /// Border thickness.
        #[serde(default = "default_thickness")]
        thickness_mm: f64,
        /// Corner rounding, 0 (square) to 8 (most rounded).
        #[serde(default, skip_serializing_if = "is_zero_u8")]
        rounding: u8,
        /// Draw in white instead of black (clears what is under it).
        #[serde(default, skip_serializing_if = "is_false")]
        white: bool,
        /// Print reversed (ZPL `^FR`): white where it overlaps black.
        #[serde(default, skip_serializing_if = "is_false")]
        reverse: bool,
    },
    /// An ellipse (a circle when width equals height), outlined or, when
    /// the thickness reaches the centre, filled.
    Ellipse {
        /// Left edge.
        x_mm: f64,
        /// Top edge.
        y_mm: f64,
        /// Width.
        width_mm: f64,
        /// Height.
        height_mm: f64,
        /// Line thickness.
        #[serde(default = "default_thickness")]
        thickness_mm: f64,
    },
    /// A line across the box (x, y, width, height): a diagonal, for
    /// example the sides of a hazard diamond, or a straight rule.
    Line {
        /// Left edge.
        x_mm: f64,
        /// Top edge.
        y_mm: f64,
        /// Width: the length of a horizontal line. May be left out for a
        /// vertical one.
        #[serde(default, skip_serializing_if = "is_zero_f64")]
        width_mm: f64,
        /// Height: the length of a vertical line. May be left out for a
        /// horizontal one.
        #[serde(default, skip_serializing_if = "is_zero_f64")]
        height_mm: f64,
        /// Horizontal line thickness.
        #[serde(default = "default_thickness")]
        thickness_mm: f64,
        /// `down`: top-left to bottom-right; `up`: bottom-left to top-right;
        /// `horizontal` or `vertical`: a straight rule along the box's top
        /// or left edge. Optional when the box is no taller (or no wider)
        /// than the thickness: the line is then horizontal (or vertical).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        direction: Option<Diagonal>,
        /// Draw in white instead of black.
        #[serde(default, skip_serializing_if = "is_false")]
        white: bool,
    },
    /// A 1D or 2D barcode.
    Barcode {
        /// Left edge.
        x_mm: f64,
        /// Top edge.
        y_mm: f64,
        /// Symbology.
        symbology: Symbology,
        /// Bar height for 1D codes (ignored for 2D).
        #[serde(default = "default_bar_height")]
        height_mm: f64,
        /// Narrow bar / module size in printer dots.
        #[serde(default = "default_module")]
        module_dots: u32,
        /// Print human-readable interpretation line under 1D codes.
        #[serde(default = "default_true")]
        human_readable: bool,
        /// Encoded data, may contain `{{field}}` placeholders.
        content: String,
        /// Clockwise rotation in degrees: 0, 90, 180 or 270.
        #[serde(default, skip_serializing_if = "is_zero")]
        rotation: u16,
        /// Code 39 and Interleaved 2 of 5: add a check character (mod 43,
        /// or mod 10 for Interleaved 2 of 5).
        #[serde(default, skip_serializing_if = "is_false")]
        check_digit: bool,
        /// PDF417 data columns (1–30); automatic when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        columns: Option<u8>,
        /// PDF417 error correction level (0–8); when absent, the level
        /// ISO/IEC 15438 recommends for the data size.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        security_level: Option<u8>,
        /// MaxiCode mode (2, 3, 4 or 6); 2 when absent, as in ZPL.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<u8>,
        /// Code 39 and Interleaved 2 of 5: wide-to-narrow bar ratio, 2.0 to
        /// 3.0 (3.0 when absent).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ratio: Option<f64>,
        /// PDF417 row height in modules (3 when absent, the ISO/IEC 15438
        /// minimum).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row_height: Option<u8>,
        /// Aztec symbol size, as ZPL `^BO` writes it: 1–99 is the error
        /// correction percentage, 101–104 a compact symbol with 1–4 layers,
        /// 201–232 a full-range symbol with 1–32 layers. Automatic (23%)
        /// when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        aztec_size: Option<u16>,
        /// Data Matrix symbol rows (with `columns`, a fixed symbol size such
        /// as 18 × 18); the smallest square that fits when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rows: Option<u8>,
        /// QR error correction level: `L`, `M`, `Q` or `H` (`Q` when absent).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error_correction: Option<char>,
        /// Print reversed (ZPL `^FR`): white where it overlaps black, for
        /// a symbol on a filled box.
        #[serde(default, skip_serializing_if = "is_false")]
        reverse: bool,
        /// Interleaved 2 of 5 (ITF-14): a bearer bar frame this thick, in
        /// mm, around the bars and their quiet zones (10 narrow bars each
        /// side), touching the top and bottom of the bars, as GS1 asks on
        /// cartons. (x, y) stays the top-left of the bars. Needs
        /// `human_readable: false`: print the digits as a text below the
        /// frame, e.g. `{{gtin:1 2 5 5 1}}`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bearer_mm: Option<f64>,
        /// With `bearer_mm`: the white between the bars and the frame's
        /// sides, in mm. Default and minimum: 10 narrow bars, the GS1
        /// quiet zone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bearer_quiet_mm: Option<f64>,
    },
    /// A logo or other picture, printed in black and white.
    Image {
        /// Left edge.
        x_mm: f64,
        /// Top edge.
        y_mm: f64,
        /// Printed width; the height follows the picture's aspect ratio.
        width_mm: f64,
        /// The picture as a base64-encoded PNG (any colour type).
        png_base64: String,
        /// Pixels darker than this (0–255, after flattening onto white)
        /// print black.
        #[serde(default = "default_threshold")]
        threshold: u8,
    },
}

/// Direction of an [`Element::Line`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Diagonal {
    /// Top-left to bottom-right (`\`).
    Down,
    /// Bottom-left to top-right (`/`).
    Up,
    /// A straight rule along the top of the box, its full width.
    Horizontal,
    /// A straight rule down the left of the box, its full height.
    Vertical,
}

impl Element {
    /// A line's direction: as given, or for a line no taller (no wider)
    /// than its thickness, horizontal (vertical). None for a diagonal with
    /// no direction, which [`Template::validate`] refuses.
    pub fn line_direction(&self) -> Option<Diagonal> {
        let Element::Line {
            width_mm,
            height_mm,
            thickness_mm,
            direction,
            ..
        } = self
        else {
            return None;
        };
        direction.or(if *height_mm <= *thickness_mm {
            Some(Diagonal::Horizontal)
        } else if *width_mm <= *thickness_mm {
            Some(Diagonal::Vertical)
        } else {
            None
        })
    }
}

/// Above zero (false for NaN).
fn positive(v: f64) -> bool {
    v > 0.0
}

fn is_false(v: &bool) -> bool {
    !*v
}
fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

fn default_threshold() -> u8 {
    128
}

fn default_thickness() -> f64 {
    0.3
}
fn default_bar_height() -> f64 {
    12.0
}
fn default_module() -> u32 {
    2
}
fn default_true() -> bool {
    true
}
fn is_zero(v: &u16) -> bool {
    *v == 0
}
fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

/// Largest label side, in millimetres.
pub const MAX_LABEL_MM: f64 = 1000.0;
/// Most elements in one template.
pub const MAX_ELEMENTS: usize = 2000;

impl Template {
    /// Parse a template from JSON.
    ///
    /// An element that does not parse is named by its index and type, e.g.
    /// "elements[3] (line): unknown field `length_mm`", so that whoever
    /// wrote it (a person or an AI model) knows which one to fix.
    pub fn from_json(s: &str) -> crate::Result<Self> {
        serde_json::from_str(s)
            .map_err(|e| crate::Error::Template(Self::locate(s).unwrap_or_else(|| e.to_string())))
    }

    /// The first element that does not parse on its own, with its error.
    fn locate(s: &str) -> Option<String> {
        let v: serde_json::Value = serde_json::from_str(s).ok()?;
        let elements = v.get("elements")?.as_array()?;
        elements.iter().enumerate().find_map(|(i, e)| {
            let err = Element::deserialize(e).err()?;
            let kind = e.get("type").and_then(|t| t.as_str()).unwrap_or("no type");
            Some(format!("elements[{i}] ({kind}): {err}"))
        })
    }

    /// Check structural rules that serde cannot express.
    pub fn validate(&self) -> crate::Result<()> {
        if !(self.width_mm > 0.0 && self.height_mm > 0.0) {
            return Err(crate::Error::Template("label size must be positive".into()));
        }
        // Wider than any industrial printer; also bounds preview and
        // compile work for templates that arrive over the API.
        if self.width_mm > MAX_LABEL_MM || self.height_mm > MAX_LABEL_MM {
            return Err(crate::Error::Template(format!(
                "label size must be at most {MAX_LABEL_MM} mm per side"
            )));
        }
        if self.elements.len() > MAX_ELEMENTS {
            return Err(crate::Error::Template(format!(
                "a template may have at most {MAX_ELEMENTS} elements"
            )));
        }
        for (i, el) in self.elements.iter().enumerate() {
            self.check_element(el).map_err(|e| match e {
                crate::Error::Template(m) => {
                    crate::Error::Template(format!("elements[{i}] ({}): {m}", el.kind()))
                }
                other => other,
            })?;
        }
        Ok(())
    }

    fn check_element(&self, el: &Element) -> crate::Result<()> {
        if let Element::Text { wrap: Some(w), .. } = el {
            if !(w.width_mm > 0.0 && w.width_mm <= MAX_LABEL_MM) {
                return Err(crate::Error::Template(format!(
                    "wrap width must be above 0 and at most {MAX_LABEL_MM} mm"
                )));
            }
            if !(1..=9999).contains(&w.max_lines) {
                return Err(crate::Error::Template(
                    "wrap max_lines must be between 1 and 9999".into(),
                ));
            }
            if !(0.0..=MAX_LABEL_MM).contains(&w.line_spacing_mm) {
                return Err(crate::Error::Template(
                    "wrap line_spacing_mm must be 0 or more".into(),
                ));
            }
        }
        if let Element::Text { font: Some(f), .. } = el {
            let ok = matches!(f.as_bytes(), [b'A'..=b'H' | b'P'..=b'V']);
            if !ok {
                return Err(crate::Error::Template(format!(
                    "font `{f}` is not a built-in printer font: use A to H or P to V, or leave it out for font 0"
                )));
            }
        }
        if let Element::Line {
            width_mm,
            height_mm,
            ..
        } = el
        {
            match el.line_direction() {
                None => return Err(crate::Error::Template(
                    "a diagonal line needs `direction`: `down` (top-left to bottom-right) or `up` (bottom-left to top-right); a straight rule is `horizontal` or `vertical`, or give it a height (width) no more than its thickness".into(),
                )),
                Some(Diagonal::Horizontal) if !positive(*width_mm) => {
                    return Err(crate::Error::Template(
                        "a horizontal line needs `width_mm`, its length".into(),
                    ))
                }
                Some(Diagonal::Vertical) if !positive(*height_mm) => {
                    return Err(crate::Error::Template(
                        "a vertical line needs `height_mm`, its length".into(),
                    ))
                }
                Some(Diagonal::Down | Diagonal::Up) if !(positive(*width_mm) && positive(*height_mm)) => {
                    return Err(crate::Error::Template(
                        "a diagonal line needs `width_mm` and `height_mm`, the box it crosses".into(),
                    ))
                }
                _ => {}
            }
        }
        match el {
            Element::Box { rounding, .. } if *rounding > 8 => {
                return Err(crate::Error::Template("box rounding must be 0 to 8".into()));
            }
            Element::Barcode {
                columns,
                security_level,
                mode,
                ratio,
                row_height,
                aztec_size,
                rows,
                error_correction,
                symbology,
                bearer_mm,
                bearer_quiet_mm,
                human_readable,
                ..
            } => {
                if bearer_quiet_mm.is_some() && bearer_mm.is_none() {
                    return Err(crate::Error::Template(
                        "`bearer_quiet_mm` needs `bearer_mm`".into(),
                    ));
                }
                if let Some(b) = bearer_mm {
                    if *symbology != Symbology::Itf {
                        return Err(crate::Error::Template(
                            "`bearer_mm` is for Interleaved 2 of 5 (`itf`) only".into(),
                        ));
                    }
                    if !(positive(*b) && *b <= 10.0) {
                        return Err(crate::Error::Template(
                            "`bearer_mm` must be above 0 and at most 10 mm (GS1: at least twice the narrow bar)".into(),
                        ));
                    }
                    if *human_readable {
                        return Err(crate::Error::Template(
                            "with `bearer_mm`, set `human_readable: false` and print the digits as a text below the frame, e.g. `{{gtin:1 2 5 5 1}}`".into(),
                        ));
                    }
                }
                if aztec_size.is_some_and(|z| !matches!(z, 1..=99 | 101..=104 | 201..=232)) {
                    return Err(crate::Error::Template(
                        "aztec_size must be 1-99, 101-104 or 201-232".into(),
                    ));
                }
                if ratio.is_some_and(|r| !(2.0..=3.0).contains(&r)) {
                    return Err(crate::Error::Template(
                        "bar ratio must be 2.0 to 3.0".into(),
                    ));
                }
                if *row_height == Some(0) {
                    return Err(crate::Error::Template(
                        "PDF417 row_height must be at least 1".into(),
                    ));
                }
                let dm = matches!(symbology, Symbology::DataMatrix | Symbology::Gs1DataMatrix);
                if !dm && columns.is_some_and(|c| !(1..=30).contains(&c)) {
                    return Err(crate::Error::Template(
                        "PDF417 columns must be 1 to 30".into(),
                    ));
                }
                if dm
                    && (columns.is_some() != rows.is_some()
                        || columns.is_some_and(|c| !(8..=144).contains(&c))
                        || rows.is_some_and(|r| !(8..=144).contains(&r)))
                {
                    return Err(crate::Error::Template(
                        "Data Matrix columns and rows go together, 8 to 144 each".into(),
                    ));
                }
                if error_correction.is_some_and(|e| !matches!(e, 'L' | 'M' | 'Q' | 'H')) {
                    return Err(crate::Error::Template(
                        "QR error_correction must be L, M, Q or H".into(),
                    ));
                }
                if security_level.is_some_and(|s| s > 8) {
                    return Err(crate::Error::Template(
                        "PDF417 security_level must be 0 to 8".into(),
                    ));
                }
                if mode.is_some_and(|m| !matches!(m, 2 | 3 | 4 | 6)) {
                    return Err(crate::Error::Template(
                        "MaxiCode mode must be 2, 3, 4 or 6".into(),
                    ));
                }
            }
            _ => {}
        }
        if let Element::Text { rotation, .. } | Element::Barcode { rotation, .. } = el {
            if !matches!(rotation, 0 | 90 | 180 | 270) {
                return Err(crate::Error::Template(format!(
                    "rotation must be 0, 90, 180 or 270, not {rotation}"
                )));
            }
        }
        crate::bind::check_formats(el.content())?;
        for name in crate::bind::placeholders(el.content())? {
            if !self.fields.iter().any(|f| f.name == name) {
                return Err(crate::Error::UndeclaredField(name));
            }
        }
        Ok(())
    }
}

impl Element {
    /// The element's `type`, as written in JSON.
    pub fn kind(&self) -> &'static str {
        match self {
            Element::Text { .. } => "text",
            Element::Box { .. } => "box",
            Element::Ellipse { .. } => "ellipse",
            Element::Line { .. } => "line",
            Element::Barcode { .. } => "barcode",
            Element::Image { .. } => "image",
        }
    }

    /// The bindable content of the element (empty for shapes).
    pub fn content(&self) -> &str {
        match self {
            Element::Text { content, .. } | Element::Barcode { content, .. } => content,
            Element::Box { .. }
            | Element::Ellipse { .. }
            | Element::Line { .. }
            | Element::Image { .. } => "",
        }
    }
}
