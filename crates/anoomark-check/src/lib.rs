// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! # anoomark-check
//!
//! Preflight checks for a printer label before it prints. Given ZPL (or a
//! rendered [`Label`]), it:
//!
//! - **reads back every barcode** from a printer-resolution image with an
//!   independent decoder (rxing, the Rust port of ZXing) and compares the
//!   result with the data the label asks for;
//! - checks each barcode's **quiet zone** (the clear space a scanner needs)
//!   for marks and text from other fields, and for running off the label;
//! - flags anything **cut off at the label edge**;
//! - flags **bars or modules too thin** to print reliably on a thermal
//!   printer;
//! - validates **GS1 data** (application identifiers, check digits, formats)
//!   per symbol and the GS1 pairing rules across the whole label;
//! - lists what the previewer could not draw, so nothing is silently
//!   unchecked.
//!
//! The result is a [`Report`] of [`Finding`]s with a stable `code`, meant
//! for people and for programs (an AI label engineer uses it to check and
//! fix its own work). Quiet-zone sizes and minimum X dimensions come from
//! the public symbology standards (ISO/IEC 15417, 15420, 16388, 16390,
//! 18004, 16022, 24778, 15438) and the GS1 General Specifications.
//!
//! This is a design-time check of what the label *should* look like when
//! printed. It is not an ISO/IEC 15416/15415 print-quality grade of a
//! printed label, which needs a calibrated verifier.
//!
//! ```
//! let zpl = "^XA^PW406^LL203^FO60,40^BY2^BCN,80,Y,N,N^FDAB-12345^FS^XZ";
//! let report = anoomark_check::check_zpl(zpl, 203);
//! assert!(report.passed(), "{report:?}");
//! assert_eq!(report.symbols_read, 1);
//! ```

use anoomark_zpl::{render, Label, Raster, Shape, Symbol, Symbology};
use rxing::{BarcodeFormat, DecodeHints};
use serde::Serialize;

/// How serious a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// The label should not print as it is: a barcode will not scan, scans
    /// as the wrong data, is cut off, or carries invalid GS1 data.
    Error,
    /// Likely to cause trouble on some printers or scanners, or not checked.
    Warning,
}

/// One problem found on a label.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    /// Error or warning.
    pub severity: Severity,
    /// Stable machine-readable code, e.g. `unreadable` or `quiet_zone`.
    pub code: &'static str,
    /// Plain-language explanation with the numbers behind it.
    pub message: String,
    /// Byte offset in the ZPL of the field concerned, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<usize>,
    /// Area concerned in printer dots: x, y, width, height.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<[f64; 4]>,
}

/// What the preflight check found on one barcode.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SymbolResult {
    /// Symbology name, e.g. "Code 128".
    pub symbology: &'static str,
    /// Bounding box in dots: x, y, width, height.
    pub area: [f64; 4],
    /// X dimension (narrow bar or module) in millimetres.
    pub x_dimension_mm: f64,
    /// What the label asks the barcode to hold, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    /// What the decoder read from the rendered barcode, if it read it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read: Option<String>,
    /// GS1 data in bracketed form, when the symbol carries valid GS1 data.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gs1: Option<String>,
}

/// The preflight result for one label.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// Print resolution checked, dots per inch.
    pub dpi: u32,
    /// Label size in millimetres: width, height.
    pub size_mm: [f64; 2],
    /// Barcodes on the label.
    pub symbols: Vec<SymbolResult>,
    /// Barcodes the decoder read with the expected data.
    pub symbols_read: usize,
    /// Problems, errors first.
    pub findings: Vec<Finding>,
}

impl Report {
    /// No errors (warnings allowed).
    pub fn passed(&self) -> bool {
        self.errors() == 0
    }

    /// Number of errors.
    pub fn errors(&self) -> usize {
        self.count(Severity::Error)
    }

    /// Number of warnings.
    pub fn warnings(&self) -> usize {
        self.count(Severity::Warning)
    }

    fn count(&self, s: Severity) -> usize {
        self.findings.iter().filter(|f| f.severity == s).count()
    }

    /// A short plain-text report, one line per finding.
    pub fn to_text(&self) -> String {
        let mut out = format!(
            "{} x {} mm at {} dpi: {} barcode(s), {} read back correctly; {} error(s), {} warning(s)\n",
            fmt_mm(self.size_mm[0]),
            fmt_mm(self.size_mm[1]),
            self.dpi,
            self.symbols.len(),
            self.symbols_read,
            self.errors(),
            self.warnings()
        );
        for f in &self.findings {
            let sev = match f.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            };
            out.push_str(&format!("{sev} [{}] {}\n", f.code, f.message));
        }
        out.push_str(if self.passed() { "PASS\n" } else { "FAIL\n" });
        out
    }
}

/// Thinnest bar or module (in mm) that prints reliably on a thermal
/// printer and scans with common scanners: 7.5 mil.
pub const MIN_X_MM: f64 = 0.19;

/// Render ZPL at `dpi` and check it.
pub fn check_zpl(zpl: &str, dpi: u32) -> Report {
    check(&render(zpl, dpi))
}

/// Check a rendered label.
pub fn check(label: &Label) -> Report {
    let dpi = f64::from(label.dpi);
    let mm = |dots: f64| dots * 25.4 / dpi;
    // Two pixels per dot: decoders do better with more than one pixel per
    // module, and the image still shows exactly the dots a printer lays.
    let scale = 2.0;
    let raster = label.rasterize(scale);
    let k = raster.width as f64 / label.width.max(1.0);
    let mut findings = Vec::new();
    let mut symbols = Vec::new();
    let mut read_ok = 0;
    let mut gs1_messages = Vec::new();

    for w in &label.warnings {
        // Line breaks depend on glyph widths the preview only estimates.
        if w.message.starts_with("text needs more than") {
            continue;
        }
        findings.push(Finding {
            severity: Severity::Warning,
            code: "not_previewed",
            message: format!(
                "{} not fully previewed, so not checked: {}",
                w.command, w.message
            ),
            offset: Some(w.offset),
            area: None,
        });
    }

    for s in &label.symbols {
        let name = s.symbology.name();
        let area = [s.x, s.y, s.w, s.h];
        let mut result = SymbolResult {
            symbology: name,
            area,
            x_dimension_mm: round2(mm(s.module)),
            expected: s.data.clone(),
            read: None,
            gs1: None,
        };
        let here = |severity, code, message: String| Finding {
            severity,
            code,
            message,
            offset: Some(s.offset),
            area: Some(area),
        };
        let what = describe(s);

        // Cut off at the label edge.
        if s.x < -0.5
            || s.y < -0.5
            || s.x + s.w > label.width + 0.5
            || s.y + s.h > label.height + 0.5
        {
            findings.push(here(
                Severity::Error,
                "off_label",
                format!("{what} runs past the edge of the label and will be cut off"),
            ));
        }

        // Thin bars.
        if mm(s.module) < MIN_X_MM - 1e-9 {
            findings.push(here(
                Severity::Warning,
                "thin_bars",
                format!(
                    "{what} has {} mm bars ({} dot(s) at {} dpi); below {MIN_X_MM} mm they often print unevenly and fail to scan. Use a larger module (^BY or magnification)",
                    round2(mm(s.module)),
                    s.module,
                    label.dpi
                ),
            ));
        }

        // Read back.
        match s.symbology {
            Symbology::MaxiCode => findings.push(here(
                Severity::Warning,
                "not_verified",
                format!("{what} is drawn but not read back (MaxiCode read-back is not supported yet)"),
            )),
            _ => match decode(&raster, k, s) {
                Some(text) => {
                    let ok = s.data.as_ref().is_none_or(|e| same_data(e, &text));
                    if ok {
                        read_ok += 1;
                    } else {
                        findings.push(here(
                            Severity::Error,
                            "wrong_data",
                            format!(
                                "{what} scans as {:?} but the label asks for {:?}",
                                printable(&text),
                                printable(s.data.as_deref().unwrap_or_default())
                            ),
                        ));
                    }
                    result.read = Some(printable(&text));
                }
                None => findings.push(here(
                    Severity::Error,
                    "unreadable",
                    format!("{what} does not scan: an independent decoder could not read it from the printed dots"),
                )),
            },
        }

        // Quiet zone.
        quiet_zone(label, &raster, k, s, &what, &mut findings);

        // GS1 data.
        if s.gs1 {
            if let Some(data) = &s.data {
                match anoomark_gs1::Message::parse_unpaired(data) {
                    Ok(m) => {
                        result.gs1 = Some(m.to_bracketed());
                        gs1_messages.push(m);
                    }
                    // Data that does not even start like GS1 is usually a
                    // carrier's own code with FNC1; anything else is a
                    // broken GS1 barcode (check digit, length, format).
                    Err(
                        e @ (anoomark_gs1::Error::UnknownAi(_)
                        | anoomark_gs1::Error::Empty
                        | anoomark_gs1::Error::Syntax(_)),
                    ) => findings.push(here(
                        Severity::Warning,
                        "not_gs1",
                        format!("{what} starts with FNC1, the GS1 marker, but is not GS1 data ({e}). Fine for a carrier's own code; wrong on a GS1 label"),
                    )),
                    Err(e) => findings.push(here(
                        Severity::Error,
                        "gs1_invalid",
                        format!("{what} holds invalid GS1 data: {e}"),
                    )),
                }
            }
        }
        result.expected = result.expected.map(|e| printable(&e));
        symbols.push(result);
    }

    if !gs1_messages.is_empty() {
        if let Err(e) = anoomark_gs1::Message::combine(&gs1_messages) {
            findings.push(Finding {
                severity: Severity::Warning,
                code: "gs1_label",
                message: format!("the GS1 data on this label does not form a valid message: {e}"),
                offset: None,
                area: None,
            });
        }
    }

    // Other shapes past the edge.
    let mut clipped = 0;
    let mut first = None;
    for (i, sh) in label.shapes.iter().enumerate() {
        if label.symbols.iter().any(|s| s.shapes.contains(&i)) {
            continue;
        }
        let (x, y, w, h) = sh.bounds();
        if w <= 0.0 && h <= 0.0 {
            continue;
        }
        // Text widths are estimates; lines a dot past the edge are harmless.
        let tol = if matches!(sh, Shape::Text { .. }) {
            0.25 * w.max(h)
        } else {
            f64::from(label.dpi) / 25.4
        };
        if x < -tol || y < -tol || x + w > label.width + tol || y + h > label.height + tol {
            clipped += 1;
            if first.is_none() {
                first = Some((sh, [x, y, w, h]));
            }
        }
    }
    if let Some((sh, area)) = first {
        let what = match sh {
            Shape::Text { text, .. } => format!("text {:?}", printable(text)),
            _ => "a line, box or graphic".to_string(),
        };
        findings.push(Finding {
            severity: Severity::Warning,
            code: "off_label",
            message: if clipped == 1 {
                format!("{what} runs past the edge of the label and will be cut off")
            } else {
                format!("{what} and {} other element(s) run past the edge of the label and will be cut off", clipped - 1)
            },
            offset: None,
            area: Some(area),
        });
    }

    findings.sort_by_key(|f| f.severity);
    Report {
        dpi: label.dpi,
        size_mm: [round2(mm(label.width)), round2(mm(label.height))],
        symbols,
        symbols_read: read_ok,
        findings,
    }
}

/// Quiet zone each side, in modules: (along the bars' reading direction,
/// across it). Linear codes need clear space only at both ends.
fn quiet_modules(s: Symbology) -> (f64, f64) {
    match s {
        Symbology::Code128 | Symbology::Code39 | Symbology::Itf => (10.0, 0.0),
        // EAN-13 needs 11 on the left and 7 on the right; 7 is the least.
        Symbology::Ean13 | Symbology::Ean8 => (7.0, 0.0),
        Symbology::UpcA => (9.0, 0.0),
        Symbology::Qr => (4.0, 4.0),
        Symbology::DataMatrix => (1.0, 1.0),
        Symbology::MaxiCode => (1.0, 1.0),
        Symbology::Pdf417 => (2.0, 2.0),
        Symbology::Aztec => (0.0, 0.0),
    }
}

fn quiet_zone(
    label: &Label,
    raster: &Raster,
    k: f64,
    s: &Symbol,
    what: &str,
    findings: &mut Vec<Finding>,
) {
    let (along, across) = quiet_modules(s.symbology);
    if along == 0.0 && across == 0.0 {
        return;
    }
    // MaxiCode's module is its hexagon pitch, already a generous margin.
    let module = if s.symbology == Symbology::MaxiCode {
        1.0
    } else {
        s.module
    };
    let (qa, qc) = (along * module, across * module);
    let vertical = s.rotation == 90 || s.rotation == 270;
    // Horizontal and vertical clear space around the bounding box.
    let (qx, qy) = if s.symbology.is_linear() {
        if vertical {
            (qc, qa)
        } else {
            (qa, qc)
        }
    } else {
        (qa, qc)
    };
    let zone = [s.x - qx, s.y - qy, s.w + 2.0 * qx, s.h + 2.0 * qy];
    let dpi = f64::from(label.dpi);
    let mm = |d: f64| round2(d * 25.4 / dpi);

    // Off the label: the scanner sees the label edge or the liner.
    let short = [
        -zone[0],
        -zone[1],
        zone[0] + zone[2] - label.width,
        zone[1] + zone[3] - label.height,
    ]
    .into_iter()
    .fold(0.0f64, f64::max);
    if short > 0.5 && short < qx.max(qy) + 0.5 {
        findings.push(Finding {
            severity: Severity::Warning,
            code: "quiet_zone",
            message: format!(
                "{what} needs {} mm of clear space ({} modules) but sits {} mm from the label edge",
                mm(qx.max(qy)),
                along.max(across),
                mm((qx.max(qy) - short).max(0.0))
            ),
            offset: Some(s.offset),
            area: Some(zone),
        });
    }

    // Marks from other fields inside the zone (the symbol's own box is
    // skipped; text is not rasterised and is checked below).
    let px = |v: f64| (v * k).round().max(0.0) as usize;
    let (x0, y0) = (px(zone[0]), px(zone[1]));
    let (x1, y1) = (
        px(zone[0] + zone[2]).min(raster.width),
        px(zone[1] + zone[3]).min(raster.height),
    );
    let (bx0, by0, bx1, by1) = (px(s.x), px(s.y), px(s.x + s.w), px(s.y + s.h));
    let mut marks = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            if x >= bx0 && x < bx1 && y >= by0 && y < by1 {
                continue;
            }
            if raster.get(x, y) {
                marks += 1;
            }
        }
    }
    let texts: Vec<String> = label
        .shapes
        .iter()
        .enumerate()
        .filter(|(i, _)| !s.shapes.contains(i))
        .filter_map(|(_, sh)| match sh {
            Shape::Text { text, .. } if !text.trim().is_empty() => {
                let (x, y, w, h) = sh.bounds();
                // Text widths are estimates: only count a clear overlap.
                let (x, y, w, h) = (x + 0.1 * w, y + 0.1 * h, 0.8 * w, 0.8 * h);
                let hit = x < zone[0] + zone[2]
                    && x + w > zone[0]
                    && y < zone[1] + zone[3]
                    && y + h > zone[1];
                hit.then(|| printable(text.trim()))
            }
            _ => None,
        })
        .collect();
    // A dot or two of anti-aliasing at the box edge is not a mark.
    let min_marks = (k * k * 2.0) as usize;
    if marks > min_marks || !texts.is_empty() {
        let mut parts = Vec::new();
        if marks > min_marks {
            parts.push("lines or graphics".to_string());
        }
        if !texts.is_empty() {
            let shown: Vec<String> = texts.iter().take(3).map(|t| format!("{t:?}")).collect();
            parts.push(format!("text {}", shown.join(", ")));
        }
        findings.push(Finding {
            severity: Severity::Warning,
            code: "quiet_zone",
            message: format!(
                "{what} needs {} mm of clear space ({} modules) around it, but {} intrude",
                mm(qx.max(qy)),
                along.max(across),
                parts.join(" and ")
            ),
            offset: Some(s.offset),
            area: Some(zone),
        });
    }
}

/// Decode the symbol from the raster, cropped to its box with a white
/// margin, so neighbouring fields do not interfere.
fn decode(r: &Raster, k: f64, s: &Symbol) -> Option<String> {
    let x0 = ((s.x * k).floor().max(0.0)) as usize;
    let y0 = ((s.y * k).floor().max(0.0)) as usize;
    let x1 = (((s.x + s.w) * k).ceil() as usize).min(r.width);
    let y1 = (((s.y + s.h) * k).ceil() as usize).min(r.height);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (w, h) = (x1 - x0, y1 - y0);
    let m = ((10.0 * s.module * k) as usize).clamp(16, 200);
    // Linear symbols turned 90 or 270 degrees are turned back to read.
    let turn = s.symbology.is_linear() && (s.rotation == 90 || s.rotation == 270);
    let (ow, oh) = if turn { (h, w) } else { (w, h) };
    let (ww, hh) = (ow + 2 * m, oh + 2 * m);
    let mut luma = vec![255u8; ww * hh];
    for y in 0..h {
        for x in 0..w {
            if r.get(x0 + x, y0 + y) {
                let (ox, oy) = if turn { (y, w - 1 - x) } else { (x, y) };
                luma[(oy + m) * ww + ox + m] = 0;
            }
        }
    }
    let format = match s.symbology {
        Symbology::Code128 => BarcodeFormat::CODE_128,
        Symbology::Ean13 => BarcodeFormat::EAN_13,
        Symbology::UpcA => BarcodeFormat::UPC_A,
        Symbology::Ean8 => BarcodeFormat::EAN_8,
        Symbology::Code39 => BarcodeFormat::CODE_39,
        Symbology::Itf => BarcodeFormat::ITF,
        Symbology::Qr => BarcodeFormat::QR_CODE,
        Symbology::DataMatrix => BarcodeFormat::DATA_MATRIX,
        Symbology::Aztec => BarcodeFormat::AZTEC,
        Symbology::Pdf417 => BarcodeFormat::PDF_417,
        Symbology::MaxiCode => BarcodeFormat::MAXICODE,
    };
    let mut hints = DecodeHints {
        TryHarder: Some(true),
        AssumeGs1: s.gs1.then_some(true),
        ..Default::default()
    };
    let text = rxing::helpers::detect_in_luma_with_hints(
        luma,
        ww as u32,
        hh as u32,
        Some(format),
        &mut hints,
    )
    .ok()?
    .getText()
    .to_string();
    Some(strip_identifier(&text).to_string())
}

/// Drop a symbology identifier such as `]C1` or `]d2` that decoders put
/// in front of GS1 data.
fn strip_identifier(t: &str) -> &str {
    if t.starts_with(']') && t.len() >= 3 && t.is_char_boundary(3) {
        &t[3..]
    } else {
        t
    }
}

fn same_data(expected: &str, read: &str) -> bool {
    let norm = |s: &str| s.trim_start_matches('\u{1d}').to_string();
    norm(expected) == norm(read)
}

/// Control characters shown as `<GS>`, `<RS>`, `<EOT>` or `<0xNN>`.
fn printable(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{1d}' => "<GS>".to_string(),
            '\u{1e}' => "<RS>".to_string(),
            '\u{04}' => "<EOT>".to_string(),
            c if c.is_control() => format!("<0x{:02X}>", c as u32),
            c => c.to_string(),
        })
        .collect()
}

fn describe(s: &Symbol) -> String {
    let data = s
        .data
        .as_deref()
        .map(|d| {
            let p = printable(d);
            if p.chars().count() > 40 {
                format!(
                    " {:?}",
                    format!("{}…", p.chars().take(40).collect::<String>())
                )
            } else {
                format!(" {p:?}")
            }
        })
        .unwrap_or_default();
    let gs1 = if s.gs1 && s.symbology == Symbology::Code128 {
        "GS1-128".to_string()
    } else if s.gs1 && s.symbology == Symbology::DataMatrix {
        "GS1 Data Matrix".to_string()
    } else {
        s.symbology.name().to_string()
    };
    format!("{gs1}{data}")
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn fmt_mm(v: f64) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map_or(s.clone(), str::to_string)
}
