// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 ANOO Intelligence, LLC

use std::collections::BTreeMap;

use crate::{Error, FieldDef, Result};

/// Field values supplied at print time.
pub type Data = BTreeMap<String, String>;

/// Return the placeholder names in `s`, in order of appearance.
pub(crate) fn placeholders(s: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let end = after
            .find("}}")
            .ok_or_else(|| Error::UnterminatedPlaceholder(s.to_string()))?;
        out.push(after[..end].trim().to_string());
        rest = &after[end + 2..];
    }
    Ok(out)
}

/// Resolve every declared field against `data`, applying defaults and
/// validation rules, and return the effective values.
pub fn bind(fields: &[FieldDef], data: &Data) -> Result<Data> {
    let mut resolved = Data::new();
    for f in fields {
        let value = match data.get(&f.name).filter(|v| !v.is_empty()) {
            Some(v) => v.clone(),
            None => match &f.default {
                Some(d) => d.clone(),
                None if f.required => return Err(Error::MissingField(f.name.clone())),
                None => String::new(),
            },
        };
        if let Some(max) = f.max_length {
            let len = value.chars().count();
            if len > max {
                return Err(Error::TooLong {
                    field: f.name.clone(),
                    len,
                    max,
                });
            }
        }
        if f.numeric && !value.chars().all(|c| c.is_ascii_digit()) {
            return Err(Error::Invalid {
                field: f.name.clone(),
                expected: "numeric (0-9)",
            });
        }
        resolved.insert(f.name.clone(), value);
    }
    Ok(resolved)
}

/// Substitute `{{field}}` placeholders in `s` with resolved values.
pub(crate) fn render(s: &str, values: &Data) -> Result<String> {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after
            .find("}}")
            .ok_or_else(|| Error::UnterminatedPlaceholder(s.to_string()))?;
        let name = after[..end].trim();
        let v = values
            .get(name)
            .ok_or_else(|| Error::UndeclaredField(name.to_string()))?;
        out.push_str(v);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(name: &str) -> FieldDef {
        FieldDef {
            name: name.into(),
            required: true,
            default: None,
            max_length: None,
            numeric: false,
        }
    }

    #[test]
    fn finds_placeholders() {
        assert_eq!(placeholders("a {{x}} b {{ y }}").unwrap(), vec!["x", "y"]);
        assert!(placeholders("{{x").is_err());
    }

    #[test]
    fn required_missing_is_error() {
        assert_eq!(
            bind(&[field("sku")], &Data::new()),
            Err(Error::MissingField("sku".into()))
        );
    }

    #[test]
    fn default_and_limits() {
        let mut f = field("qty");
        f.default = Some("1".into());
        f.numeric = true;
        f.max_length = Some(3);
        assert_eq!(bind(&[f.clone()], &Data::new()).unwrap()["qty"], "1");
        let mut d = Data::new();
        d.insert("qty".into(), "12a".into());
        assert!(matches!(bind(&[f.clone()], &d), Err(Error::Invalid { .. })));
        d.insert("qty".into(), "1234".into());
        assert!(matches!(bind(&[f], &d), Err(Error::TooLong { .. })));
    }

    #[test]
    fn renders() {
        let mut v = Data::new();
        v.insert("a".into(), "1".into());
        assert_eq!(render("x{{a}}y{{ a }}", &v).unwrap(), "x1y1");
    }
}
