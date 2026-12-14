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
/// prefixes (or the hex indicator), so the field is emitted with `^FH_` and
/// those bytes as `_XX` hex escapes. Returns `(needs_fh, escaped)`.
pub(crate) fn escape_field(s: &str) -> (bool, String) {
    if !s.contains(['^', '~', '_']) {
        return (false, s.to_string());
    }
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '^' => out.push_str("_5E"),
            '~' => out.push_str("_7E"),
            '_' => out.push_str("_5F"),
            c => out.push(c),
        }
    }
    (true, out)
}

fn field_data(out: &mut String, prefix: &str, data: &str) {
    let (fh, esc) = escape_field(data);
    if fh {
        out.push_str("^FH_");
    }
    let _ = write!(out, "^FD{prefix}{esc}^FS");
}

impl Template {
    /// Bind `data` and compile the template to a ZPL II label for a printer
    /// of the given resolution in dots per inch (e.g. 203, 300, 600).
    pub fn compile_zpl(&self, data: &Data, dpi: u32) -> Result<String> {
        self.validate()?;
        let values = bind(&self.fields, data)?;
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
                } => {
                    let h = d(*height_mm).max(1);
                    let _ = write!(z, "^FO{},{}^A0N,{h},{h}", d(*x_mm), d(*y_mm));
                    field_data(&mut z, "", &render(content, &values)?);
                }
                Element::Box {
                    x_mm,
                    y_mm,
                    width_mm,
                    height_mm,
                    thickness_mm,
                } => {
                    let t = d(*thickness_mm).max(1);
                    let _ = write!(
                        z,
                        "^FO{},{}^GB{},{},{t}^FS",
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
                } => {
                    let value = render(content, &values)?;
                    let m = (*module_dots).clamp(1, 10);
                    let _ = write!(z, "^FO{},{}", d(*x_mm), d(*y_mm));
                    match symbology {
                        Symbology::Code128 => {
                            let hr = if *human_readable { 'Y' } else { 'N' };
                            let _ = write!(z, "^BY{m}^BCN,{},{hr},N,N", d(*height_mm).max(1));
                            field_data(&mut z, "", &value);
                        }
                        Symbology::Qr => {
                            // Model 2, magnification m; "QA," = error level Q, automatic input mode.
                            let _ = write!(z, "^BQN,2,{m}");
                            field_data(&mut z, "QA,", &value);
                        }
                        Symbology::DataMatrix => {
                            // Quality 200 = ECC 200.
                            let _ = write!(z, "^BXN,{m},200");
                            field_data(&mut z, "", &value);
                        }
                    }
                }
            }
            z.push('\n');
        }
        z.push_str("^XZ\n");
        Ok(z)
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
}
