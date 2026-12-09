// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 ANOO Intelligence, LLC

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
    },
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
        for el in &self.elements {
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
            Element::Box { .. } => "",
        }
    }
}
