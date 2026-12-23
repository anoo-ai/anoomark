// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! ZPL II backend. Command semantics follow Zebra's public ZPL II
//! Programming Guide; see `docs/clean-room.md`.

use std::fmt::Write;

use crate::bind::{bind, render};
use crate::{Data, Element, Result, Symbology, Template};

const MM_PER_INCH: f64 = 25.4;

fn dots(mm: f64, dpi: u32) -> u32 {
    (mm * f64::from(dpi) / MM_PER_INCH).round().max(0.0) as u32
}

/// Escape field data. `^`, `~` and `_` would otherwise be read as command
/// prefixes (or the hex indicator), and control characters (such as the
/// GS and RS separators in a MaxiCode message) would be dropped or break
/// the line, so the field is emitted with `^FH_` and those bytes as `_XX`
/// hex escapes. Returns `(needs_fh, escaped)`.
pub(crate) fn escape_field(s: &str) -> (bool, String) {
    let special = |c: char| matches!(c, '^' | '~' | '_') || c.is_ascii_control();
    if !s.contains(special) {
        return (false, s.to_string());
    }
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        if special(c) {
            let _ = write!(out, "_{:02X}", c as u32);
        } else {
            out.push(c);
        }
    }
    (true, out)
}

/// ZPL field orientation for a validated rotation in degrees.
fn orientation(rotation: u16) -> char {
    match rotation {
        90 => 'R',
        180 => 'I',
        270 => 'B',
        _ => 'N',
    }
}

/// Parse and check one symbol's GS1 element strings (check digits, AI
/// formats). Pairing rules are checked across the whole label.
fn gs1(value: &str) -> Result<anoomark_gs1::Message> {
    let msg = anoomark_gs1::Message::parse_unpaired(value)
        .map_err(|e| crate::Error::Template(format!("GS1 data `{value}`: {e}")))?;
    if msg.elements().iter().any(|e| e.value.contains(['(', ')'])) {
        return Err(crate::Error::Template(
            "GS1 values containing parentheses are not supported".into(),
        ));
    }
    Ok(msg)
}

fn field_data(out: &mut String, prefix: &str, data: &str) {
    let (fh, esc) = escape_field(data);
    if fh {
        out.push_str("^FH_");
    }
    let _ = write!(out, "^FD{prefix}{esc}^FS");
}

impl Template {
    /// GS1 pairing rules (e.g. "(37) requires (00) with (02)") apply to the
    /// label as a whole: a GS1 logistic label carries (00) in one barcode
    /// and (02)/(37) in another.
    fn check_gs1_pairings(&self, values: &crate::Data) -> Result<()> {
        let mut msgs = Vec::new();
        for el in &self.elements {
            if let Element::Barcode {
                symbology: Symbology::Gs1_128 | Symbology::Gs1DataMatrix,
                content,
                ..
            } = el
            {
                msgs.push(gs1(&render(content, values)?)?);
            }
        }
        if !msgs.is_empty() {
            anoomark_gs1::Message::combine(&msgs)
                .map_err(|e| crate::Error::Template(format!("GS1 data on this label: {e}")))?;
        }
        Ok(())
    }

    /// Bind `data` and compile the template to a ZPL II label for a printer
    /// of the given resolution in dots per inch (e.g. 203, 300, 600).
    pub fn compile_zpl(&self, data: &Data, dpi: u32) -> Result<String> {
        self.validate()?;
        let values = bind(&self.fields, data)?;
        self.check_gs1_pairings(&values)?;
        let d = |mm: f64| dots(mm, dpi);

        let mut z = String::new();
        let _ = writeln!(z, "^XA");
        let _ = writeln!(z, "^CI28"); // UTF-8 field data
        let _ = writeln!(z, "^PW{}^LL{}^LH0,0", d(self.width_mm), d(self.height_mm));

        for el in &self.elements {
            match el {
                Element::Text {
                    x_mm,
                    y_mm,
                    height_mm,
                    content,
                    rotation,
                    wrap,
                    reverse,
                    font_width_mm,
                    font,
                    baseline,
                } => {
                    let at = if *baseline { "FT" } else { "FO" };
                    let h = d(*height_mm).max(1);
                    let w = font_width_mm.map_or(h, |w| d(w).max(1));
                    let o = orientation(*rotation);
                    let f = font
                        .as_deref()
                        .and_then(|f| f.chars().next())
                        .unwrap_or('0');
                    match anoomark_zpl::font_params(f, f64::from(h), f64::from(w)) {
                        // A built-in font: the parameters that draw this cell.
                        Some((fh, fw)) if font_width_mm.is_some() && fw > 0.0 => {
                            let _ = write!(
                                z,
                                "^{at}{},{}^A{f}{o},{},{}",
                                d(*x_mm),
                                d(*y_mm),
                                fh.round(),
                                fw.round()
                            );
                        }
                        Some((fh, _)) => {
                            let _ =
                                write!(z, "^{at}{},{}^A{f}{o},{}", d(*x_mm), d(*y_mm), fh.round());
                        }
                        None => {
                            let _ = write!(z, "^{at}{},{}^A0{o},{h},{w}", d(*x_mm), d(*y_mm));
                        }
                    }
                    let mut text = render(content, &values)?;
                    if let Some(w) = wrap {
                        let _ = write!(
                            z,
                            "^FB{},{},{},{},0",
                            d(w.width_mm).max(1),
                            w.max_lines,
                            d(w.line_spacing_mm),
                            w.align.zpl()
                        );
                        // In a field block "\&" is a line break and "\\" a
                        // backslash: keep data backslashes literal and turn
                        // newlines in the data into line breaks.
                        text = text.replace('\\', "\\\\").replace('\n', "\\&");
                    }
                    if *reverse {
                        z.push_str("^FR");
                    }
                    field_data(&mut z, "", &text);
                }
                Element::Box {
                    x_mm,
                    y_mm,
                    width_mm,
                    height_mm,
                    thickness_mm,
                    rounding,
                    white,
                    reverse,
                } => {
                    let t = d(*thickness_mm).max(1);
                    let _ = write!(
                        z,
                        "^FO{},{}{}^GB{},{},{t}",
                        d(*x_mm),
                        d(*y_mm),
                        if *reverse { "^FR" } else { "" },
                        d(*width_mm).max(t),
                        d(*height_mm).max(t)
                    );
                    if *white || *rounding > 0 {
                        let _ = write!(z, ",{},{rounding}", if *white { 'W' } else { 'B' });
                    }
                    z.push_str("^FS");
                }
                Element::Ellipse {
                    x_mm,
                    y_mm,
                    width_mm,
                    height_mm,
                    thickness_mm,
                } => {
                    let t = d(*thickness_mm).max(1);
                    let (w, h) = (d(*width_mm).max(3), d(*height_mm).max(3));
                    let _ = write!(z, "^FO{},{}", d(*x_mm), d(*y_mm));
                    if w == h {
                        let _ = write!(z, "^GC{w},{t}^FS");
                    } else {
                        let _ = write!(z, "^GE{w},{h},{t}^FS");
                    }
                }
                Element::Line {
                    x_mm,
                    y_mm,
                    width_mm,
                    height_mm,
                    thickness_mm,
                    white,
                    ..
                } => {
                    use crate::model::Diagonal;
                    let t = d(*thickness_mm).max(1);
                    let c = if *white { 'W' } else { 'B' };
                    // validate() refuses a diagonal with no direction.
                    let direction = el.line_direction().unwrap_or(Diagonal::Down);
                    let o = match direction {
                        Diagonal::Down => 'L',
                        Diagonal::Up => 'R',
                        Diagonal::Horizontal | Diagonal::Vertical => {
                            let (w, h) = if direction == Diagonal::Horizontal {
                                (d(*width_mm).max(t), t)
                            } else {
                                (t, d(*height_mm).max(t))
                            };
                            let _ =
                                write!(z, "^FO{},{}^GB{w},{h},{t},{c},0^FS", d(*x_mm), d(*y_mm));
                            z.push('\n');
                            continue;
                        }
                    };
                    let _ = write!(
                        z,
                        "^FO{},{}^GD{},{},{t},{c},{o}^FS",
                        d(*x_mm),
                        d(*y_mm),
                        d(*width_mm).max(t),
                        d(*height_mm).max(t)
                    );
                }
                Element::Barcode {
                    x_mm,
                    y_mm,
                    symbology,
                    height_mm,
                    module_dots,
                    human_readable,
                    content,
                    rotation,
                    check_digit,
                    columns,
                    security_level,
                    mode,
                    ratio,
                    row_height,
                    aztec_size,
                    reverse,
                    rows,
                    error_correction,
                    bearer_mm,
                    bearer_quiet_mm,
                } => {
                    let value = render(content, &values)?;
                    let m = (*module_dots).clamp(1, 10);
                    let o = orientation(*rotation);
                    let hr = if *human_readable { 'Y' } else { 'N' };
                    let _ = write!(z, "^FO{},{}", d(*x_mm), d(*y_mm));
                    if *reverse {
                        z.push_str("^FR");
                    }
                    match symbology {
                        Symbology::Code128 => {
                            let _ = write!(z, "^BY{m}^BC{o},{},{hr},N,N", d(*height_mm).max(1));
                            // ">" starts an invocation code (">8" is FNC1,
                            // ">:" a subset switch); "><" is a literal ">".
                            // GS in the content stands for FNC1.
                            let data = value.replace('>', "><").replace('\u{1d}', ">8");
                            field_data(&mut z, "", &data);
                        }
                        Symbology::Gs1_128 => {
                            let msg = gs1(&value)?;
                            // Mode D (UCC/EAN): the printer inserts FNC1s
                            // and prints the bracketed human-readable line.
                            let _ = write!(z, "^BY{m}^BC{o},{},{hr},N,N,D", d(*height_mm).max(1));
                            field_data(&mut z, "", &msg.to_bracketed());
                        }
                        Symbology::Gs1DataMatrix => {
                            let msg = gs1(&value)?;
                            // Escape character '|': "|1" is FNC1 (leading:
                            // GS1 mode; later: separator). GS1 data never
                            // contains '|' (not in GS1 character set 82).
                            let data = msg.to_barcode_data().replace(anoomark_gs1::GS, "|1");
                            let _ = write!(z, "^BX{o},{m},200,{},,|", dm_size(*columns, *rows));
                            field_data(&mut z, "|1", &data);
                        }
                        Symbology::Ean13 | Symbology::UpcA | Symbology::Ean8 => {
                            let digits: String =
                                value.chars().filter(|c| !c.is_whitespace()).collect();
                            let sym = match symbology {
                                Symbology::Ean13 => anoomark_zpl::ean::ean13(&digits),
                                Symbology::UpcA => anoomark_zpl::ean::upc_a(&digits),
                                _ => anoomark_zpl::ean::ean8(&digits),
                            }
                            .map_err(|e| {
                                crate::Error::Template(format!("barcode `{value}`: {e}"))
                            })?;
                            // The printer adds the check digit itself.
                            let body = &sym.digits[..sym.digits.len() - 1];
                            let (cmd, extra) = match symbology {
                                Symbology::Ean13 => ("BE", ""),
                                Symbology::UpcA => ("BU", ",Y"),
                                _ => ("B8", ""),
                            };
                            let _ = write!(
                                z,
                                "^BY{m}^{cmd}{o},{},{hr},N{extra}^FD{body}^FS",
                                d(*height_mm).max(1)
                            );
                        }
                        Symbology::Code39 | Symbology::Itf => {
                            let itf = *symbology == Symbology::Itf;
                            let checked = if itf {
                                anoomark_zpl::linear::itf(&value, *check_digit)
                            } else {
                                anoomark_zpl::linear::code39(&value, *check_digit)
                            };
                            let sym = checked.map_err(|e| {
                                crate::Error::Template(format!("barcode `{value}`: {e}"))
                            })?;
                            let e = if *check_digit { 'Y' } else { 'N' };
                            let h = d(*height_mm).max(1);
                            // Ratio in tenths, as the printer takes it.
                            let r = (ratio.unwrap_or(3.0).clamp(2.0, 3.0) * 10.0).round() / 10.0;
                            if itf {
                                let _ = write!(z, "^BY{m},{r}^B2{o},{h},{hr},N,{e}");
                            } else {
                                let _ = write!(z, "^BY{m},{r}^B3{o},{e},{h},{hr},N");
                            }
                            field_data(&mut z, "", &value);
                            if let Some(b) = bearer_mm.filter(|_| itf) {
                                // GS1 bearer bars: a frame around the bars
                                // and their 10X quiet zones, its inside
                                // edge on the top and bottom of the bars.
                                let narrow = f64::from(m);
                                let width: f64 = sym
                                    .elements
                                    .iter()
                                    .map(|el| match el {
                                        anoomark_zpl::linear::Element::Narrow => narrow,
                                        anoomark_zpl::linear::Element::Wide => narrow * r,
                                    })
                                    .sum();
                                let t = d(b).max(1);
                                let quiet = match bearer_quiet_mm {
                                    None => 10 * m,
                                    Some(q) if d(*q) >= 10 * m => d(*q),
                                    Some(q) => {
                                        return Err(crate::Error::Template(format!(
                                            "`bearer_quiet_mm` {q} is narrower than the GS1 quiet zone, 10 narrow bars ({:.2} mm)",
                                            f64::from(10 * m) * 25.4 / f64::from(dpi)
                                        )))
                                    }
                                };
                                let (x0, y0) = (d(*x_mm), d(*y_mm));
                                let (bw, bh) = (width.round() as u32, h);
                                let (fw, fh) = (bw + 2 * (quiet + t), bh + 2 * t);
                                let (fx, fy) = match rotation {
                                    90 | 270 => {
                                        (x0.saturating_sub(t), y0.saturating_sub(quiet + t))
                                    }
                                    _ => (x0.saturating_sub(quiet + t), y0.saturating_sub(t)),
                                };
                                let (fw, fh) = if matches!(rotation, 90 | 270) {
                                    (fh, fw)
                                } else {
                                    (fw, fh)
                                };
                                let _ = write!(z, "\n^FO{fx},{fy}^GB{fw},{fh},{t},B,0^FS");
                            }
                        }
                        Symbology::Pdf417 => {
                            // Fix rows and columns, so printer and preview
                            // lay out the same symbol. Rows are 3 modules
                            // high, the ISO/IEC 15438 minimum.
                            let bytes = value.as_bytes();
                            let level = security_level.map_or_else(
                                || {
                                    anoomark_zpl::pdf417::recommended_level(
                                        anoomark_zpl::pdf417::data_codewords(bytes),
                                    )
                                },
                                u32::from,
                            );
                            let sym = anoomark_zpl::pdf417::encode(
                                bytes,
                                level,
                                columns.map(usize::from),
                                None,
                                false,
                            )
                            .map_err(|e| crate::Error::Template(format!("PDF417: {e}")))?;
                            let _ = write!(
                                z,
                                "^BY{m}^B7{o},{},{level},{},{},N",
                                row_height.unwrap_or(3),
                                sym.columns,
                                sym.rows.len()
                            );
                            field_data(&mut z, "", &value);
                        }
                        Symbology::MaxiCode => {
                            let md = mode.unwrap_or(2);
                            anoomark_zpl::maxicode::encode(md, &value)
                                .map_err(|e| crate::Error::Template(format!("MaxiCode: {e}")))?;
                            let _ = write!(z, "^BD{md},1,1");
                            field_data(&mut z, "", &value);
                        }
                        Symbology::Aztec => {
                            let size = aztec_size.unwrap_or(0);
                            anoomark_zpl::aztec::encode(value.as_bytes(), size)
                                .map_err(|e| crate::Error::Template(format!("Aztec: {e}")))?;
                            let _ = write!(z, "^BO{o},{m},N,{size}");
                            field_data(&mut z, "", &value);
                        }
                        Symbology::Qr => {
                            // Model 2, magnification m; "QA," = error level Q, automatic input mode.
                            let _ = write!(z, "^BQN,2,{m}");
                            let level = error_correction.unwrap_or('Q');
                            field_data(&mut z, &format!("{level}A,"), &value);
                        }
                        Symbology::DataMatrix => {
                            // Quality 200 = ECC 200. Name an escape character
                            // that does not occur in the data, so no part of
                            // it is read as an escape sequence (the default,
                            // `~`, could be).
                            let esc = ['|', '`', '#', '@', '%', '&', '*', '+']
                                .into_iter()
                                .find(|c| !value.contains(*c));
                            match esc {
                                Some(e) => {
                                    let _ = write!(
                                        z,
                                        "^BX{o},{m},200,{},,{e}",
                                        dm_size(*columns, *rows)
                                    );
                                    field_data(&mut z, "", &value);
                                }
                                None => {
                                    // Every candidate occurs: double the
                                    // escape character to keep it literal.
                                    let _ =
                                        write!(z, "^BX{o},{m},200,{},,|", dm_size(*columns, *rows));
                                    field_data(&mut z, "", &value.replace('|', "||"));
                                }
                            }
                        }
                    }
                }
                Element::Image {
                    x_mm,
                    y_mm,
                    width_mm,
                    png_base64,
                    threshold,
                } => {
                    let bm = crate::image::to_bitmap(png_base64, d(*width_mm).max(1), *threshold)?;
                    let _ = write!(
                        z,
                        "^FO{},{}{}",
                        d(*x_mm),
                        d(*y_mm),
                        anoomark_zpl::gf::gf_command(&bm)
                    );
                }
            }
            z.push('\n');
        }
        z.push_str("^XZ\n");
        Ok(z)
    }
}

/// `^BX` columns and rows parameters ("c,r"), empty for automatic.
fn dm_size(columns: Option<u8>, rows: Option<u8>) -> String {
    match (columns, rows) {
        (Some(c), Some(r)) => format!("{c},{r}"),
        _ => ",".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mm_to_dots() {
        assert_eq!(dots(25.4, 203), 203);
        assert_eq!(dots(10.0, 300), 118);
    }

    #[test]
    fn escapes_control_chars() {
        assert_eq!(escape_field("plain"), (false, "plain".into()));
        assert_eq!(escape_field("a^b~c_d"), (true, "a_5Eb_7Ec_5Fd".into()));
    }

    fn one_el(json_el: &str, data: &[(&str, &str)]) -> String {
        let t = Template::from_json(&format!(
            r#"{{"name":"t","width_mm":100,"height_mm":50,
                "fields":[{{"name":"v"}}],"elements":[{json_el}]}}"#
        ))
        .unwrap();
        t.validate().unwrap();
        let mut d = Data::new();
        for (k, v) in data {
            d.insert((*k).into(), (*v).into());
        }
        t.compile_zpl(&d, 203).unwrap()
    }

    #[test]
    fn lines_straight_or_diagonal() {
        // A straight rule needs no direction: it is drawn as a box.
        let h = one_el(
            r#"{"type":"line","x_mm":2,"y_mm":10,"width_mm":50,"height_mm":0,"thickness_mm":0.5}"#,
            &[],
        );
        assert!(h.contains("^FO16,80^GB400,4,4,B,0^FS"), "{h}");
        let v = one_el(
            r#"{"type":"line","x_mm":2,"y_mm":10,"width_mm":0.2,"height_mm":20,"direction":"vertical"}"#,
            &[],
        );
        assert!(v.contains("^GB2,160,2,B,0^FS"), "{v}");
        let d = one_el(
            r#"{"type":"line","x_mm":0,"y_mm":0,"width_mm":20,"height_mm":20,"direction":"up"}"#,
            &[],
        );
        assert!(d.contains("^GD160,160,2,B,R^FS"), "{d}");
        // A diagonal with no direction is refused with a clear message.
        let t = Template::from_json(
            r#"{"name":"t","width_mm":100,"height_mm":50,"fields":[],
                "elements":[{"type":"line","x_mm":0,"y_mm":0,"width_mm":20,"height_mm":20}]}"#,
        )
        .unwrap();
        let e = t.validate().unwrap_err().to_string();
        assert!(
            e.contains("elements[0] (line): a diagonal line needs `direction`"),
            "{e}"
        );
        // A rule needs only its length: AI models write it that way.
        let h = one_el(
            r#"{"type":"line","x_mm":2,"y_mm":10,"width_mm":50,"direction":"horizontal","thickness_mm":0.5}"#,
            &[],
        );
        assert!(h.contains("^FO16,80^GB400,4,4,B,0^FS"), "{h}");
        let v = one_el(
            r#"{"type":"line","x_mm":2,"y_mm":10,"height_mm":20,"direction":"vertical"}"#,
            &[],
        );
        assert!(v.contains("^GB2,160,2,B,0^FS"), "{v}");
        // Without its length it is refused, saying which element and why.
        let t = Template::from_json(
            r#"{"name":"t","width_mm":100,"height_mm":50,"fields":[],
                "elements":[{"type":"box","x_mm":0,"y_mm":0,"width_mm":9,"height_mm":9},
                            {"type":"line","x_mm":0,"y_mm":0,"direction":"horizontal"}]}"#,
        )
        .unwrap();
        let e = t.validate().unwrap_err().to_string();
        assert!(
            e.contains("elements[1] (line): a horizontal line needs `width_mm`"),
            "{e}"
        );
    }

    #[test]
    fn a_bad_element_is_named_by_index_and_type() {
        let e = Template::from_json(
            r#"{"name":"t","width_mm":100,"height_mm":50,"elements":[
                {"type":"text","x_mm":1,"y_mm":1,"height_mm":3,"content":"A"},
                {"type":"line","x_mm":2,"y_mm":32,"direction":"horizontal","length_mm":97.6}]}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(
            e.contains("elements[1] (line): unknown field `length_mm`"),
            "{e}"
        );
        // Not an element problem: serde's own message, with its position.
        let e =
            Template::from_json(r#"{"name":"t","width_mm":100,"height_mm":50,"elements":null}"#)
                .unwrap_err()
                .to_string();
        assert!(e.contains("expected a sequence"), "{e}");
    }

    #[test]
    fn itf14_bearer_frame_surrounds_bars_and_quiet_zones() {
        let t = |extra: &str| {
            Template::from_json(&format!(
                r#"{{"name":"t","width_mm":101.6,"height_mm":50.8,
                "fields":[{{"name":"gtin"}}],
                "elements":[{{"type":"barcode","symbology":"itf","x_mm":12.5,"y_mm":17.12,
                  "height_mm":20.75,"module_dots":4,"ratio":2.5,"content":"{{{{gtin}}}}"{extra}}},
                  {{"type":"text","x_mm":22.5,"y_mm":42.5,"height_mm":5.5,"content":"{{{{gtin:1 2 5 5 1}}}}"}}]}}"#
            ))
        };
        let mut data = Data::new();
        data.insert("gtin".into(), "10614141000019".into());
        let z = t(r#","human_readable":false,"bearer_mm":1.75"#)
            .unwrap()
            .compile_zpl(&data, 203)
            .unwrap();
        // 14 digits at 4 dots, ratio 2.5: start 16 + 7 pairs of 2 digits
        // (2 x (2 wide + 3 narrow)) 448 + stop 18 = 482 dots of bars; the
        // frame adds 40 dots of quiet zone and the 14-dot bar each side.
        assert!(
            z.contains("^FO100,137^BY4,2.5^B2N,166,N,N,N^FD10614141000019^FS"),
            "{z}"
        );
        assert!(z.contains("^FO46,123^GB590,194,14,B,0^FS"), "{z}");
        assert!(z.contains("^FD1 06 14141 00001 9^FS"), "{z}");
        let e = t(r#","bearer_mm":1.75"#)
            .unwrap()
            .compile_zpl(&data, 203)
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("elements[0] (barcode): with `bearer_mm`, set `human_readable: false`"),
            "{e}"
        );
        let e = t(r#","human_readable":false,"bearer_mm":0"#)
            .unwrap()
            .compile_zpl(&data, 203)
            .unwrap_err()
            .to_string();
        assert!(e.contains("must be above 0"), "{e}");
        let z = t(r#","human_readable":false,"bearer_mm":1.75,"bearer_quiet_mm":7.5"#)
            .unwrap()
            .compile_zpl(&data, 203)
            .unwrap();
        assert!(z.contains("^FO26,123^GB630,194,14,B,0^FS"), "{z}");
        let e = t(r#","human_readable":false,"bearer_mm":1.75,"bearer_quiet_mm":3"#)
            .unwrap()
            .compile_zpl(&data, 203)
            .unwrap_err()
            .to_string();
        assert!(e.contains("narrower than the GS1 quiet zone"), "{e}");
    }

    #[test]
    fn code128_escapes_invocation_character() {
        let z = one_el(
            r#"{"type":"barcode","x_mm":1,"y_mm":1,"symbology":"code128","content":"{{v}}"}"#,
            &[("v", "A>8B><")],
        );
        assert!(z.contains("^FDA><8B><<^FS"), "{z}");
        // The previewer reads it back as the literal data.
        let l = anoomark_zpl::render(&z, 203);
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
    }

    #[test]
    fn wrapped_text_compiles_to_field_block() {
        let z = one_el(
            r#"{"type":"text","x_mm":0,"y_mm":0,"height_mm":3,"content":"{{v}}",
                "wrap":{"width_mm":50,"max_lines":3,"align":"center"}}"#,
            &[("v", "12 Main St\nSpringfield a\\b")],
        );
        assert!(
            z.contains("^FB400,3,0,C,0^FD12 Main St\\&Springfield a\\\\b^FS"),
            "{z}"
        );
    }

    #[test]
    fn wrap_is_validated() {
        let t = Template::from_json(
            r#"{"name":"t","width_mm":10,"height_mm":10,"elements":[
                {"type":"text","x_mm":0,"y_mm":0,"height_mm":3,"content":"x",
                 "wrap":{"width_mm":5,"max_lines":0}}]}"#,
        )
        .unwrap();
        assert!(t.validate().is_err());
    }

    #[test]
    fn resolution_independent() {
        let t = Template::from_json(
            r#"{"name":"t","width_mm":50.8,"height_mm":25.4,"elements":[
                {"type":"box","x_mm":0,"y_mm":0,"width_mm":50.8,"height_mm":25.4}]}"#,
        )
        .unwrap();
        let z203 = t.compile_zpl(&Data::new(), 203).unwrap();
        let z300 = t.compile_zpl(&Data::new(), 300).unwrap();
        assert!(z203.contains("^PW406^LL203"));
        assert!(z300.contains("^PW600^LL300"));
    }

    #[test]
    fn undeclared_placeholder_rejected() {
        let t = Template::from_json(
            r#"{"name":"t","width_mm":10,"height_mm":10,"elements":[
                {"type":"text","x_mm":0,"y_mm":0,"height_mm":2,"content":"{{nope}}"}]}"#,
        )
        .unwrap();
        assert_eq!(
            t.compile_zpl(&Data::new(), 203),
            Err(crate::Error::UndeclaredField("nope".into()))
        );
    }

    fn one(el: &str, data: &[(&str, &str)]) -> Result<String> {
        let t = Template::from_json(&format!(
            r#"{{"name":"t","width_mm":50,"height_mm":30,
                "fields":[{{"name":"gtin"}},{{"name":"lot"}}],"elements":[{el}]}}"#
        ))
        .unwrap();
        let mut d = Data::new();
        for (k, v) in data {
            d.insert((*k).into(), (*v).into());
        }
        t.compile_zpl(&d, 203)
    }

    #[test]
    fn gs1_128_uses_mode_d_and_checks_digits() {
        let el = r#"{"type":"barcode","symbology":"gs1_128","x_mm":1,"y_mm":1,
            "content":"(01){{gtin}}(10){{lot}}"}"#;
        let z = one(el, &[("gtin", "09506000134352"), ("lot", "A1")]).unwrap();
        assert!(
            z.contains("^BCN,96,Y,N,N,D^FD(01)09506000134352(10)A1^FS"),
            "{z}"
        );
        let bad = one(el, &[("gtin", "09506000134353"), ("lot", "A1")]);
        assert!(matches!(bad, Err(crate::Error::Template(m)) if m.contains("GS1")));
    }

    #[test]
    fn gs1_data_matrix_escapes_fnc1() {
        let el = r#"{"type":"barcode","symbology":"gs1_data_matrix","x_mm":0,"y_mm":0,
            "module_dots":4,"content":"(10){{lot}}(01){{gtin}}(21)S1"}"#;
        let z = one(el, &[("gtin", "09506000134352"), ("lot", "L7")]).unwrap();
        // Pre-defined-length AI 01 first, then variable fields split by FNC1.
        assert!(
            z.contains("^BXN,4,200,,,,|^FD|1010950600013435210L7|121S1^FS"),
            "{z}"
        );
    }

    #[test]
    fn rotation_maps_to_orientation() {
        let el = r#"{"type":"text","x_mm":0,"y_mm":0,"height_mm":3,"content":"x","rotation":90},
            {"type":"barcode","symbology":"code128","x_mm":0,"y_mm":0,"content":"1","rotation":270},
            {"type":"barcode","symbology":"data_matrix","x_mm":0,"y_mm":0,"content":"1","rotation":180}"#;
        let z = one(el, &[]).unwrap();
        assert!(z.contains("^A0R,24,24"), "{z}");
        assert!(z.contains("^BCB,"), "{z}");
        assert!(z.contains("^BXI,"), "{z}");
        let bad = r#"{"type":"text","x_mm":0,"y_mm":0,"height_mm":3,"content":"x","rotation":45}"#;
        assert!(one(bad, &[]).is_err());
    }

    #[test]
    fn image_compiles_to_graphic_field_and_previews() {
        // 2x1 PNG: black, white; printed 4 mm wide at 203 dpi = 32 dots.
        let png = crate::image::tests::gray_png(2, 1, &[0, 255]);
        let el =
            format!(r#"{{"type":"image","x_mm":0,"y_mm":0,"width_mm":4,"png_base64":"{png}"}}"#);
        let z = one(&el, &[]).unwrap();
        // 32 dots wide = 4 bytes per row, 16 rows (aspect 2:1).
        assert!(z.contains("^FO0,0^GFA,64,64,4,"), "{z}");
        let label = anoomark_zpl::render(&z, 203);
        assert!(label.warnings.is_empty(), "{:?}", label.warnings);
        // Left half black on every row: one 16-dot run per row.
        let rects: Vec<_> = label
            .shapes
            .iter()
            .filter_map(|s| match s {
                anoomark_zpl::Shape::Rect { x, w, .. } => Some((*x, *w)),
                _ => None,
            })
            .collect();
        assert_eq!(rects.len(), 16);
        assert!(rects.iter().all(|r| *r == (0.0, 16.0)), "{rects:?}");
    }

    #[test]
    fn retail_barcodes() {
        let el = |sym: &str, v: &str| {
            format!(
                r#"{{"type":"barcode","symbology":"{sym}","x_mm":0,"y_mm":0,"height_mm":10,"content":"{v}"}}"#
            )
        };
        let z = one(&el("ean13", "4006381333931"), &[]).unwrap();
        assert!(z.contains("^BY2^BEN,80,Y,N^FD400638133393^FS"), "{z}");
        let z = one(&el("upc_a", "03600029145"), &[]).unwrap();
        assert!(z.contains("^BUN,80,Y,N,Y^FD03600029145^FS"), "{z}");
        let z = one(&el("ean8", "96385074"), &[]).unwrap();
        assert!(z.contains("^B8N,80,Y,N^FD9638507^FS"), "{z}");
        assert!(one(&el("ean13", "4006381333932"), &[]).is_err());
        // What the compiler emits, the previewer draws without warnings.
        let z = one(&el("ean13", "400638133393"), &[]).unwrap();
        assert!(anoomark_zpl::render(&z, 203).warnings.is_empty());
    }

    #[test]
    fn gs1_pairings_apply_across_the_label() {
        let two = r#"{"type":"barcode","symbology":"gs1_128","x_mm":0,"y_mm":0,"content":"(02){{gtin}}(37){{lot}}"},
            {"type":"barcode","symbology":"gs1_128","x_mm":0,"y_mm":15,"content":"(00)106141411234567897"}"#;
        assert!(one(two, &[("gtin", "10614141000415"), ("lot", "40")]).is_ok());
        let alone = r#"{"type":"barcode","symbology":"gs1_128","x_mm":0,"y_mm":0,"content":"(02){{gtin}}(37){{lot}}"}"#;
        let err = one(alone, &[("gtin", "10614141000415"), ("lot", "40")]).unwrap_err();
        assert!(err.to_string().contains("(37) requires"), "{err}");
    }
}
