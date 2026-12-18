// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! # anoomark-zpl
//!
//! Parse ZPL II into commands, lint it, and render a label preview as SVG
//! without a physical printer.
//!
//! Command semantics come from Zebra's publicly available ZPL II
//! Programming Guide and from symbology standards (ISO/IEC 15417 for
//! Code 128, ISO/IEC 18004 for QR). No vendor software was inspected; see
//! `docs/clean-room.md` in the repository.
//!
//! ```
//! let zpl = "^XA^FO20,20^GB200,100,4^FS^FO40,50^A0N,30,30^FDHello^FS^XZ";
//! let label = anoomark_zpl::render(zpl, 203);
//! assert!(label.warnings.is_empty());
//! let svg = label.to_svg();
//! assert!(svg.starts_with("<svg"));
//! ```

pub mod aztec;
pub mod code128;
pub mod ean;
pub mod gf;
pub mod linear;
pub mod maxicode;
mod parse;
pub mod pdf417;
mod raster;
mod render;
pub mod status;
mod svg;

pub use parse::{parse, Command};
pub use raster::Raster;
pub use render::{
    builtin_font_size, field_number, font_cell, font_params, format_draws, object_name, render,
    split_formats, text_width, Label, Paint, Shape, Symbol, Symbology, Warning,
};
