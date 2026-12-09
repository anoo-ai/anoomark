// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 ANOO Intelligence, LLC

//! # anoomark-d365
//!
//! Connector for the *external label service* integration of Microsoft
//! Dynamics 365 Supply Chain Management (10.0.34 and later).
//!
//! In that integration, D365 sends one HTTP request per print, built from an
//! **operation** (URL, headers, body envelope) and a **label layout** (the
//! label content). D365 substitutes these placeholders before sending:
//!
//! | Placeholder | Value |
//! |---|---|
//! | `$auth.secret$` | the service instance's authentication secret |
//! | `$label.printer$` | the *label print service printer name* |
//! | `$label.body$` | the rendered label layout |
//! | `$label.body:base64$` | the rendered label layout, base64 encoded |
//!
//! Label layouts can themselves contain field placeholders such as
//! `$ItemId$` or `$LicensePlateId$`.
//!
//! Everything here is built from Microsoft's public documentation for the
//! feature. The request format AnooMark accepts is ours: because D365 lets
//! the customer write the body envelope, we document the envelope to use
//! (see `docs/connectors/d365.md`) and parse it with [`parse_print_request`].
//! [`simulate`] reproduces D365's substitution so the whole flow can be
//! tested without a D365 environment.

use std::collections::BTreeMap;

use base64::Engine;
use serde::Deserialize;

/// What D365 asked us to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LabelContent {
    /// A ZPL layout, already merged with data by D365.
    Zpl(String),
    /// A variables layout: an AnooMark template name plus field values.
    Template {
        /// Template name in the agent's template registry.
        name: String,
        /// Field values.
        variables: BTreeMap<String, String>,
    },
}

/// A parsed print request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintRequest {
    /// Printer name as configured in D365 ("label print service printer name").
    pub printer: String,
    /// What to print.
    pub content: LabelContent,
    /// Number of copies (default 1).
    pub copies: u32,
}

/// Why a request body was rejected.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// Body is not JSON or has the wrong shape.
    #[error("invalid request body: {0}")]
    Body(String),
    /// `zpl_base64` is not valid base64 or not UTF-8.
    #[error("zpl_base64 is not valid base64-encoded UTF-8")]
    Base64,
    /// None or more than one of `zpl`, `zpl_base64`, `template` was given.
    #[error("give exactly one of `zpl`, `zpl_base64` or `template`")]
    Content,
    /// A D365 placeholder survived into the body, which means the operation
    /// or layout is misconfigured (for example a typo in a placeholder).
    #[error("unresolved D365 placeholder `{0}`: check the operation and label layout")]
    Unresolved(String),
    /// `copies` out of range.
    #[error("copies must be between 1 and 1000")]
    Copies,
    /// Printer name missing.
    #[error("printer is required")]
    Printer,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    printer: String,
    #[serde(default)]
    zpl: Option<String>,
    #[serde(default)]
    zpl_base64: Option<String>,
    #[serde(default, alias = "labelfile")]
    template: Option<String>,
    #[serde(default)]
    variables: BTreeMap<String, String>,
    #[serde(default)]
    copies: Option<u32>,
}

/// Find a leftover `$name$` or `$name.part$` D365 placeholder.
fn unresolved(s: &str) -> Option<String> {
    let mut rest = s;
    while let Some(i) = rest.find('$') {
        let after = &rest[i + 1..];
        let Some(j) = after.find('$') else { break };
        let name = &after[..j];
        if !name.is_empty()
            && name.len() <= 64
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':'))
            && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        {
            return Some(format!("${name}$"));
        }
        rest = &after[j..];
    }
    None
}

/// Parse the JSON body that a D365 operation sends to AnooMark.
///
/// Accepted shapes (exactly one content field):
///
/// ```json
/// { "printer": "DOCK-01", "zpl_base64": "XlhB..." }
/// { "printer": "DOCK-01", "zpl": "^XA...^XZ" }
/// { "printer": "DOCK-01", "template": "lp-4x6", "variables": { "LicensePlateId": "LP0001" } }
/// ```
///
/// `labelfile` is accepted as an alias of `template`.
pub fn parse_print_request(body: &[u8]) -> Result<PrintRequest, Error> {
    let text = std::str::from_utf8(body).map_err(|e| Error::Body(e.to_string()))?;
    if let Some(p) = unresolved(text) {
        return Err(Error::Unresolved(p));
    }
    let w: Wire = serde_json::from_str(text).map_err(|e| Error::Body(e.to_string()))?;
    if w.printer.trim().is_empty() {
        return Err(Error::Printer);
    }
    let copies = w.copies.unwrap_or(1);
    if !(1..=1000).contains(&copies) {
        return Err(Error::Copies);
    }
    let content = match (w.zpl, w.zpl_base64, w.template) {
        (Some(z), None, None) => LabelContent::Zpl(z),
        (None, Some(b), None) => {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b.trim())
                .map_err(|_| Error::Base64)?;
            LabelContent::Zpl(String::from_utf8(bytes).map_err(|_| Error::Base64)?)
        }
        (None, None, Some(name)) => LabelContent::Template {
            // D365's documented example uses paths like "/Labels/Name".
            name: name
                .trim_start_matches('/')
                .trim_start_matches("Labels/")
                .to_string(),
            variables: w.variables,
        },
        _ => return Err(Error::Content),
    };
    Ok(PrintRequest {
        printer: w.printer.trim().to_string(),
        content,
        copies,
    })
}

/// Inputs for [`simulate`]: what an administrator configures in D365.
#[derive(Debug, Clone, Default)]
pub struct Simulation {
    /// Operation request body template (the envelope).
    pub operation_body: String,
    /// Label layout text, possibly with `$Field$` placeholders.
    pub layout: String,
    /// Field values D365 would merge into the layout.
    pub fields: BTreeMap<String, String>,
    /// Label print service printer name.
    pub printer: String,
    /// Authentication secret.
    pub secret: String,
}

/// Reproduce D365's placeholder substitution, returning the request body it
/// would send. Header values can be rendered with [`substitute_header`].
pub fn simulate(sim: &Simulation) -> String {
    let mut layout = sim.layout.clone();
    for (k, v) in &sim.fields {
        layout = layout.replace(&format!("${k}$"), v);
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(layout.as_bytes());
    sim.operation_body
        .replace("$label.body:base64$", &b64)
        .replace("$label.body$", &layout)
        .replace("$label.printer$", &sim.printer)
        .replace("$auth.secret$", &sim.secret)
}

/// Substitute `$auth.secret$` in a header value, as D365 does.
pub fn substitute_header(value: &str, secret: &str) -> String {
    value.replace("$auth.secret$", secret)
}

/// The operation body we recommend for ZPL layouts.
pub const ZPL_OPERATION_BODY: &str =
    r#"{ "printer": "$label.printer$", "zpl_base64": "$label.body:base64$" }"#;

/// The operation body we recommend for variable layouts.
pub const VARIABLES_OPERATION_BODY: &str = r#"{ "printer": "$label.printer$", $label.body$ }"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(kv: &[(&str, &str)]) -> BTreeMap<String, String> {
        kv.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn zpl_layout_roundtrip() {
        let sim = Simulation {
            operation_body: ZPL_OPERATION_BODY.into(),
            layout: "^XA^FO50,50^A0N,40,40^FD$LicensePlateId$^FS^XZ".into(),
            fields: fields(&[("LicensePlateId", "LP-0001")]),
            printer: "DOCK-01".into(),
            secret: "s3cret".into(),
        };
        let req = parse_print_request(simulate(&sim).as_bytes()).unwrap();
        assert_eq!(req.printer, "DOCK-01");
        assert_eq!(
            req.content,
            LabelContent::Zpl("^XA^FO50,50^A0N,40,40^FDLP-0001^FS^XZ".into())
        );
        assert_eq!(req.copies, 1);
    }

    #[test]
    fn variables_layout_roundtrip() {
        let sim = Simulation {
            operation_body: VARIABLES_OPERATION_BODY.into(),
            layout: r#""template": "/Labels/license-plate-4x6", "variables": { "lp": "$LicensePlateId$", "item": "$ItemId$" }"#.into(),
            fields: fields(&[("LicensePlateId", "LP-0001"), ("ItemId", "A0001")]),
            printer: "DOCK-01".into(),
            secret: String::new(),
        };
        let req = parse_print_request(simulate(&sim).as_bytes()).unwrap();
        assert_eq!(
            req.content,
            LabelContent::Template {
                name: "license-plate-4x6".into(),
                variables: fields(&[("item", "A0001"), ("lp", "LP-0001")]),
            }
        );
    }

    #[test]
    fn labelfile_alias() {
        let req =
            parse_print_request(br#"{"printer":"P","labelfile":"x","variables":{}}"#).unwrap();
        assert!(matches!(req.content, LabelContent::Template { name, .. } if name == "x"));
    }

    #[test]
    fn rejects_unresolved_placeholders() {
        let body = br#"{"printer":"$label.printer$","zpl":"^XA^XZ"}"#;
        assert_eq!(
            parse_print_request(body),
            Err(Error::Unresolved("$label.printer$".into()))
        );
        let body = br#"{"printer":"P","template":"t","variables":{"lp":"$LicensePlateId$"}}"#;
        assert!(matches!(
            parse_print_request(body),
            Err(Error::Unresolved(_))
        ));
    }

    #[test]
    fn dollar_amounts_are_not_placeholders() {
        let body = br#"{"printer":"P","zpl":"^XA^FDPrice $5 or $10$^FS^XZ"}"#;
        assert!(parse_print_request(body).is_ok());
    }

    #[test]
    fn content_must_be_exactly_one() {
        assert_eq!(
            parse_print_request(br#"{"printer":"P"}"#),
            Err(Error::Content)
        );
        assert_eq!(
            parse_print_request(br#"{"printer":"P","zpl":"a","template":"b"}"#),
            Err(Error::Content)
        );
    }

    #[test]
    fn validates_copies_and_base64() {
        assert_eq!(
            parse_print_request(br#"{"printer":"P","zpl":"a","copies":0}"#),
            Err(Error::Copies)
        );
        assert_eq!(
            parse_print_request(br#"{"printer":"P","zpl_base64":"!!"}"#),
            Err(Error::Base64)
        );
        assert_eq!(
            parse_print_request(br#"{"printer":" ","zpl":"a"}"#),
            Err(Error::Printer)
        );
    }
}
