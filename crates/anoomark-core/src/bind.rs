// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

use std::collections::BTreeMap;

use crate::{DateFormat, DateOrder, Error, FieldDef, Result};

/// Field values supplied at print time.
pub type Data = BTreeMap<String, String>;

/// Return the placeholder names in `s`, in order of appearance.
pub(crate) fn placeholders(s: &str) -> Result<Vec<String>> {
    Ok(inner(s)?
        .into_iter()
        .map(|p| split(p).0.to_string())
        .collect())
}

/// The text inside each `{{ }}` of `s`.
fn inner(s: &str) -> Result<Vec<&str>> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let end = after
            .find("}}")
            .ok_or_else(|| Error::UnterminatedPlaceholder(s.to_string()))?;
        out.push(&after[..end]);
        rest = &after[end + 2..];
    }
    Ok(out)
}

/// A placeholder's field name and its digit grouping, if any:
/// `gtin:1 2 5 5 1` prints `10614141000019` as `1 06 14141 00001 9`, as
/// GTINs are written under ITF-14 barcodes.
fn split(p: &str) -> (&str, Option<&str>) {
    match p.split_once(':') {
        Some((name, groups)) => (name.trim(), Some(groups.trim())),
        None => (p.trim(), None),
    }
}

/// Group sizes from `1 2 5 5 1`.
fn groups(name: &str, spec: &str) -> Result<Vec<usize>> {
    let g: Option<Vec<usize>> = spec
        .split_whitespace()
        .map(|n| n.parse().ok().filter(|&n| n > 0))
        .collect();
    g.filter(|g| !g.is_empty()).ok_or_else(|| {
        Error::Template(format!(
            "`{{{{{name}:{spec}}}}}`: after the colon, give group sizes separated by spaces, e.g. `{{{{{name}:1 2 5 5 1}}}}`"
        ))
    })
}

/// Check the grouping of every placeholder in `s`.
pub(crate) fn check_formats(s: &str) -> Result<()> {
    for p in inner(s)? {
        if let (name, Some(spec)) = split(p) {
            groups(name, spec)?;
        }
    }
    Ok(())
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
        let value = match f.date {
            Some(fmt) if !value.is_empty() => {
                let (y, m, d) = parse_date(&value, f.date_order).ok_or(Error::Invalid {
                    field: f.name.clone(),
                    expected: "a date: YYYY-MM-DD, YYYYMMDD, YYMMDD, or with `date_order` set, M/D/YYYY or D/M/YYYY",
                })?;
                match fmt {
                    DateFormat::Yymmdd => format!("{:02}{m:02}{d:02}", y % 100),
                    DateFormat::Yyyymmdd => format!("{y:04}{m:02}{d:02}"),
                    DateFormat::Iso => format!("{y:04}-{m:02}-{d:02}"),
                }
            }
            _ => value,
        };
        resolved.insert(f.name.clone(), value);
    }
    Ok(resolved)
}

/// Read a date as ERPs send it. A time after the date (`T...` or a space)
/// is ignored. Two-digit years are 2000 to 2099.
fn parse_date(s: &str, order: Option<DateOrder>) -> Option<(u32, u32, u32)> {
    let s = s.trim();
    let s = s.split([' ', 'T']).next()?;
    let num = |p: &str| -> Option<u32> {
        (!p.is_empty() && p.len() <= 4 && p.chars().all(|c| c.is_ascii_digit()))
            .then(|| p.parse().ok())
            .flatten()
    };
    let (y, m, d) = if s.chars().all(|c| c.is_ascii_digit()) {
        match s.len() {
            6 => (2000 + num(&s[..2])?, num(&s[2..4])?, num(&s[4..])?),
            8 => (num(&s[..4])?, num(&s[4..6])?, num(&s[6..])?),
            _ => return None,
        }
    } else {
        let parts: Vec<&str> = s.split(['-', '/', '.']).collect();
        let [a, b, c] = parts[..] else { return None };
        if a.len() == 4 {
            (num(a)?, num(b)?, num(c)?)
        } else {
            let year = |p: &str| match p.len() {
                4 => num(p),
                2 => num(p).map(|y| 2000 + y),
                _ => None,
            };
            match order? {
                DateOrder::Mdy => (year(c)?, num(a)?, num(b)?),
                DateOrder::Dmy => (year(c)?, num(b)?, num(a)?),
            }
        }
    };
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (d >= 1 && d <= days).then_some((y, m, d))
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
        let (name, spec) = split(&after[..end]);
        let v = values
            .get(name)
            .ok_or_else(|| Error::UndeclaredField(name.to_string()))?;
        match spec {
            None => out.push_str(v),
            Some(spec) => {
                let g = groups(name, spec)?;
                let chars: Vec<char> = v.chars().collect();
                let total: usize = g.iter().sum();
                if total != chars.len() {
                    return Err(Error::Template(format!(
                        "`{{{{{name}:{spec}}}}}` groups {total} characters, but `{name}` is `{v}` ({} characters)",
                        chars.len()
                    )));
                }
                let mut at = 0;
                let parts: Vec<String> = g
                    .iter()
                    .map(|n| {
                        let p: String = chars[at..at + n].iter().collect();
                        at += n;
                        p
                    })
                    .collect();
                out.push_str(&parts.join(" "));
            }
        }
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
            date: None,
            date_order: None,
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
    fn dates_are_printed_in_the_declared_form() {
        let mut f = field("exp");
        f.date = Some(DateFormat::Yymmdd);
        let one = |f: &FieldDef, v: &str| {
            let mut d = Data::new();
            d.insert("exp".into(), v.into());
            bind(std::slice::from_ref(f), &d).map(|r| r["exp"].clone())
        };
        assert_eq!(one(&f, "2027-04-24").unwrap(), "270424");
        assert_eq!(one(&f, "2027-04-24T00:00:00Z").unwrap(), "270424");
        assert_eq!(one(&f, "20270424").unwrap(), "270424");
        assert_eq!(one(&f, "270424").unwrap(), "270424");
        // Ambiguous without an order.
        assert!(one(&f, "4/5/2027").is_err());
        f.date_order = Some(DateOrder::Mdy);
        assert_eq!(one(&f, "4/24/2020 12:00:00 AM").unwrap(), "200424");
        assert_eq!(one(&f, "4/5/2027").unwrap(), "270405");
        f.date_order = Some(DateOrder::Dmy);
        assert_eq!(one(&f, "4/5/2027").unwrap(), "270504");
        assert_eq!(one(&f, "24.04.27").unwrap(), "270424");
        assert!(one(&f, "31/02/2027").is_err());
        assert!(one(&f, "29.02.2028").is_ok());
        f.date = Some(DateFormat::Iso);
        assert_eq!(one(&f, "24/4/2027").unwrap(), "2027-04-24");
        f.date = Some(DateFormat::Yyyymmdd);
        assert_eq!(one(&f, "270424").unwrap(), "20270424");
    }

    #[test]
    fn renders() {
        let mut v = Data::new();
        v.insert("a".into(), "1".into());
        assert_eq!(render("x{{a}}y{{ a }}", &v).unwrap(), "x1y1");
    }

    #[test]
    fn digits_are_grouped_as_printed_under_a_barcode() {
        let mut v = Data::new();
        v.insert("gtin".into(), "10614141000019".into());
        assert_eq!(
            render("{{gtin:1 2 5 5 1}}", &v).unwrap(),
            "1 06 14141 00001 9"
        );
        assert_eq!(
            placeholders("{{ gtin : 1 2 5 5 1 }}").unwrap(),
            vec!["gtin"]
        );
        let e = render("{{gtin:1 2 5 5}}", &v).unwrap_err().to_string();
        assert!(e.contains("groups 13 characters"), "{e}");
        assert!(check_formats("{{gtin:x}}").is_err());
        assert!(check_formats("{{gtin:0 14}}").is_err());
    }
}
