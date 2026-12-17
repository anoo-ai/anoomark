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
    pub fn from_json(s: &str) -> crate::Result<Self> {
        serde_json::from_str(s).map_err(|e| crate::Error::Template(e.to_string()))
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
        for el in &self.elements {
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
            if let Element::Text { rotation, .. } | Element::Barcode { rotation, .. } = el {
                if !matches!(rotation, 0 | 90 | 180 | 270) {
                    return Err(crate::Error::Template(format!(
                        "rotation must be 0, 90, 180 or 270, not {rotation}"
                    )));
                }
            }
            for name in crate::bind::placeholders(el.content())? {
                if !self.fields.iter().any(|f| f.name == name) {
                    return Err(crate::Error::UndeclaredField(name));
                }
            }
        }
        Ok(())
    }
}

impl Element {
    /// The bindable content of the element (empty for shapes).
    pub fn content(&self) -> &str {
        match self {
            Element::Text { content, .. } | Element::Barcode { content, .. } => content,
            Element::Box { .. } | Element::Image { .. } => "",
        }
    }
}
