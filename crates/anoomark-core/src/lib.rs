// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! # anoomark-core
//!
//! The printer-neutral heart of AnooMark: a declarative label [`Template`],
//! data binding with validation, and compilation to printer languages.
//!
//! The first backend is ZPL II, built from Zebra's publicly available
//! programming guide. Coordinates in templates are millimetres; the compiler
//! converts them to printer dots for the target resolution, so one template
//! prints at the same physical size on 203, 300 or 600 dpi printers.
//!
//! ```
//! use anoomark_core::{Template, Data};
//!
//! let template: Template = serde_json::from_str(r#"{
//!   "name": "demo", "width_mm": 50, "height_mm": 25,
//!   "fields": [{ "name": "sku", "required": true }],
//!   "elements": [
//!     { "type": "text", "x_mm": 2, "y_mm": 2, "height_mm": 4, "content": "SKU {{sku}}" }
//!   ]
//! }"#).unwrap();
//!
//! let mut data = Data::new();
//! data.insert("sku".into(), "A-100".into());
//! let zpl = template.compile_zpl(&data, 203).unwrap();
//! assert!(zpl.contains("^FDSKU A-100^FS"));
//! ```

mod bind;
mod image;
mod import;
mod model;
mod zpl;

pub use bind::{bind, Data};
pub use import::{import_zpl, Import};
pub use model::{
    Align, DateFormat, DateOrder, Diagonal, Element, FieldDef, Symbology, Template, TextWrap,
};

/// Errors raised while validating data or compiling a template.
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum Error {
    /// A placeholder or required field had no value in the supplied data.
    #[error("missing value for field `{0}`")]
    MissingField(String),
    /// A value is longer than the field's declared `max_length`.
    #[error("field `{field}` is {len} characters, max is {max}")]
    TooLong {
        /// Field name.
        field: String,
        /// Actual length in characters.
        len: usize,
        /// Declared maximum.
        max: usize,
    },
    /// A value does not match the field's declared character class.
    #[error("field `{field}` must be {expected}")]
    Invalid {
        /// Field name.
        field: String,
        /// Human description of the expected format.
        expected: &'static str,
    },
    /// A `{{` placeholder was opened but never closed.
    #[error("unterminated placeholder in `{0}`")]
    UnterminatedPlaceholder(String),
    /// The template refers to a field it does not declare.
    #[error("placeholder `{0}` is not declared in `fields`")]
    UndeclaredField(String),
    /// The template is structurally invalid.
    #[error("invalid template: {0}")]
    Template(String),
}

/// Convenience alias.
pub type Result<T> = std::result::Result<T, Error>;
