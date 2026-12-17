// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC
// GS1-128/FNC1 additions drafted by Google Gemini 3.8 Flash (via Antigravity CLI), reviewed and tested by the maintainers; see docs/ai-provenance.md.

//! Code 128 and GS1-128 encoder (ISO/IEC 15417), producing bar/space module widths.
//!
//! Uses code set B for text and switches to code set C for digit runs,
//! which is what keeps serial numbers and GTINs compact. Supports GS1-128
//! application identifiers and Zebra ZPL II `^BC` invocation codes.

/// Element widths (bar, space, bar, space, bar, space) for symbol values
/// 0..=105, from the public symbology specification. Index 106 is STOP.
const PATTERNS: [&str; 107] = [
    "212222", "222122", "222221", "121223", "121322", "131222", "122213", "122312", "132212",
    "221213", "221312", "231212", "112232", "122132", "122231", "113222", "123122", "123221",
    "223211", "221132", "221231", "213212", "223112", "312131", "311222", "321122", "321221",
    "312212", "322112", "322211", "212123", "212321", "232121", "111323", "131123", "131321",
    "112313", "132113", "132311", "211313", "231113", "231311", "112133", "112331", "132131",
    "113123", "113321", "133121", "313121", "211331", "231131", "213113", "213311", "213131",
    "311123", "311321", "331121", "312113", "312311", "332111", "314111", "221411", "431111",
    "111224", "111422", "121124", "121421", "141122", "141221", "112214", "112412", "122114",
    "122411", "142112", "142211", "241211", "221114", "413111", "241112", "134111", "111242",
    "121142", "121241", "114212", "124112", "124211", "411212", "421112", "421211", "212141",
    "214121", "412121", "111143", "111341", "131141", "114113", "114311", "411113", "411311",
    "113141", "114131", "311141", "411131", "211412", "211214", "211232", "2331112",
];

const CODE_C: u8 = 99;
const CODE_B: u8 = 100;
const FNC1: u8 = 102;
const START_B: u8 = 104;
const START_C: u8 = 105;
const STOP: usize = 106;

/// An input element to be encoded in a Code 128 / GS1-128 symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// Printable ASCII character in the range 32..=126.
    Byte(u8),
    /// Function Character 1 (FNC1).
    Fnc1,
}

/// Why a value cannot be encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeError {
    /// Empty input.
    Empty,
    /// A character outside printable ASCII (32..=126) was found.
    Unsupported(char),
    /// A GS1-128 formatting error occurred.
    Gs1(String),
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "empty input"),
            Self::Unsupported(c) => write!(f, "unsupported character: {c:?}"),
            Self::Gs1(msg) => write!(f, "GS1 formatting error: {msg}"),
        }
    }
}

impl std::error::Error for EncodeError {}

fn digit_run(input: &[Input]) -> usize {
    input
        .iter()
        .take_while(|item| matches!(item, Input::Byte(b) if b.is_ascii_digit()))
        .count()
}

fn is_predefined_len_ai(ai: &str) -> bool {
    if ai.len() < 2 {
        return false;
    }
    matches!(
        &ai[0..2],
        "00" | "01"
            | "02"
            | "03"
            | "04"
            | "11"
            | "12"
            | "13"
            | "14"
            | "15"
            | "16"
            | "17"
            | "18"
            | "19"
            | "20"
            | "31"
            | "32"
            | "33"
            | "34"
            | "35"
            | "36"
            | "41"
    )
}

/// Encode `input` elements into symbol values, including start and check values,
/// excluding stop.
///
/// Emits FNC1 as symbol value 102 without forcing a subset switch. A leading
/// FNC1 allows Start C when followed by a qualifying digit run.
///
/// # Errors
///
/// Returns [`EncodeError::Empty`] if `input` is empty, or [`EncodeError::Unsupported`]
/// if an [`Input::Byte`] contains a non-printable character outside `32..=126`.
pub fn encode_input(input: &[Input]) -> Result<Vec<u8>, EncodeError> {
    if input.is_empty() {
        return Err(EncodeError::Empty);
    }
    for item in input {
        if let Input::Byte(b) = *item {
            if !(32..=126).contains(&b) {
                return Err(EncodeError::Unsupported(b as char));
            }
        }
    }

    let mut vals = Vec::with_capacity(input.len() + 4);

    let mut start_idx = 0;
    while start_idx < input.len() && input[start_idx] == Input::Fnc1 {
        start_idx += 1;
    }
    let remaining = &input[start_idx..];
    let lead = digit_run(remaining);
    let mut in_c = lead >= 4 && (lead == remaining.len() || lead.is_multiple_of(2));
    vals.push(if in_c { START_C } else { START_B });

    let mut i = 0;
    while i < input.len() {
        if input[i] == Input::Fnc1 {
            vals.push(FNC1);
            i += 1;
            continue;
        }

        if in_c {
            if digit_run(&input[i..]) >= 2 {
                let d0 = match input[i] {
                    Input::Byte(b) => b - b'0',
                    Input::Fnc1 => unreachable!(),
                };
                let d1 = match input[i + 1] {
                    Input::Byte(b) => b - b'0',
                    Input::Fnc1 => unreachable!(),
                };
                vals.push(d0 * 10 + d1);
                i += 2;
            } else {
                vals.push(CODE_B);
                in_c = false;
            }
        } else {
            let run = digit_run(&input[i..]);
            // Switching costs one symbol; it pays off for runs of 6+
            // (or 4+ that finish the data).
            if (run >= 6 || (run >= 4 && i + run == input.len())) && run.is_multiple_of(2) {
                vals.push(CODE_C);
                in_c = true;
            } else {
                match input[i] {
                    Input::Byte(b) => {
                        vals.push(b - 32);
                        i += 1;
                    }
                    Input::Fnc1 => unreachable!(),
                }
            }
        }
    }

    let check = vals
        .iter()
        .enumerate()
        .map(|(pos, &v)| u32::from(v) * (pos.max(1) as u32))
        .sum::<u32>()
        % 103;
    vals.push(check as u8);
    Ok(vals)
}

/// Encode `data` into symbol values, including start and check, excluding stop.
///
/// # Errors
///
/// Returns [`EncodeError::Empty`] if `data` is empty, or [`EncodeError::Unsupported`]
/// if a character outside printable ASCII is found.
pub fn encode_values(data: &str) -> Result<Vec<u8>, EncodeError> {
    if data.is_empty() {
        return Err(EncodeError::Empty);
    }
    if let Some(c) = data.chars().find(|c| !(' '..='~').contains(c)) {
        return Err(EncodeError::Unsupported(c));
    }
    let input: Vec<Input> = data.bytes().map(Input::Byte).collect();
    encode_input(&input)
}

/// Convert symbol values into alternating bar/space widths in modules,
/// starting with a bar and including the stop pattern.
#[must_use]
pub fn widths(values: &[u8]) -> Vec<u8> {
    let mut w = Vec::with_capacity(values.len() * 6 + 7);
    for v in values
        .iter()
        .map(|&v| usize::from(v))
        .chain(std::iter::once(STOP))
    {
        if let Some(pattern) = PATTERNS.get(v) {
            w.extend(pattern.bytes().map(|b| b - b'0'));
        }
    }
    w
}

/// Encode `input` elements into alternating bar/space widths in modules,
/// starting with a bar and including the stop pattern. Quiet zones are not included.
///
/// # Errors
///
/// Returns [`EncodeError::Empty`] if `input` is empty, or [`EncodeError::Unsupported`]
/// if an [`Input::Byte`] contains a non-printable character outside `32..=126`.
pub fn encode_input_widths(input: &[Input]) -> Result<Vec<u8>, EncodeError> {
    let vals = encode_input(input)?;
    Ok(widths(&vals))
}

/// Encode `data` into alternating bar/space widths in modules, starting with
/// a bar and including the stop pattern. Quiet zones are not included.
///
/// # Errors
///
/// Returns [`EncodeError::Empty`] if `data` is empty, or [`EncodeError::Unsupported`]
/// if a character outside printable ASCII is found.
pub fn encode(data: &str) -> Result<Vec<u8>, EncodeError> {
    let vals = encode_values(data)?;
    Ok(widths(&vals))
}

/// Interpret ZPL `^BC` invocation codes in field data.
///
/// Supported codes:
/// - `>8`: FNC1 ([`Input::Fnc1`])
/// - `><`: literal `>`
/// - `>9`, `>:`, `>;`, `>5`, `>6`, `>7`: dropped (the encoder automatically selects subsets)
///
/// Any other `>x` pair or a trailing lone `>` is kept literally and produces a warning.
/// Non-printable characters (outside ASCII `32..=126`) produce a warning and are skipped.
#[must_use]
pub fn from_zpl_invocations(field: &str) -> (Vec<Input>, Vec<String>) {
    let mut inputs = Vec::new();
    let mut warnings = Vec::new();

    let chars: Vec<char> = field.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if !(' '..='~').contains(&c) {
            warnings.push(format!("skipped non-printable character: {c:?}"));
            i += 1;
            continue;
        }

        if c == '>' {
            if i + 1 < chars.len() {
                let next = chars[i + 1];
                match next {
                    '8' => {
                        inputs.push(Input::Fnc1);
                        i += 2;
                    }
                    '<' => {
                        inputs.push(Input::Byte(b'>'));
                        i += 2;
                    }
                    '9' | ':' | ';' | '5' | '6' | '7' => {
                        // Dropped: encoder chooses subsets itself.
                        i += 2;
                    }
                    _ => {
                        warnings.push(format!(
                            "unrecognized invocation code '>{next}' kept literally"
                        ));
                        inputs.push(Input::Byte(b'>'));
                        if (' '..='~').contains(&next) {
                            inputs.push(Input::Byte(next as u8));
                        } else {
                            warnings.push(format!("skipped non-printable character: {next:?}"));
                        }
                        i += 2;
                    }
                }
            } else {
                warnings.push("trailing lone '>' kept literally".to_string());
                inputs.push(Input::Byte(b'>'));
                i += 1;
            }
        } else {
            inputs.push(Input::Byte(c as u8));
            i += 1;
        }
    }

    (inputs, warnings)
}

/// Parse GS1 application identifier (AI) data in parentheses format (ZPL `^BC` mode D).
///
/// Returns the parsed [`Input`] sequence (beginning with FNC1) and the human-readable
/// interpretation with parentheses preserved and outer whitespace trimmed.
///
/// Predefined-length AIs do not have an FNC1 separator after their data; variable-length
/// AIs are followed by an FNC1 separator unless they are the last element.
///
/// # Errors
///
/// Returns [`EncodeError::Gs1`] if input lacks a leading `(`, contains unclosed parentheses,
/// has an AI that is not 2 to 4 digits, or contains empty data.
/// Returns [`EncodeError::Unsupported`] if non-printable characters are encountered.
pub fn from_gs1_parens(field: &str) -> Result<(Vec<Input>, String), EncodeError> {
    let trimmed = field.trim();
    if !trimmed.starts_with('(') {
        return Err(EncodeError::Gs1("expected leading '('".to_string()));
    }

    let mut elements = Vec::new();
    let mut rest = trimmed;

    while !rest.is_empty() {
        if !rest.starts_with('(') {
            return Err(EncodeError::Gs1(
                "expected '(' starting element".to_string(),
            ));
        }
        let close_paren = rest
            .find(')')
            .ok_or_else(|| EncodeError::Gs1("unclosed parenthesis".to_string()))?;
        let ai = &rest[1..close_paren];
        if ai.len() < 2 || ai.len() > 4 || !ai.chars().all(|c| c.is_ascii_digit()) {
            return Err(EncodeError::Gs1(format!(
                "AI must be 2 to 4 digits, found: {ai}"
            )));
        }
        let after_paren = &rest[close_paren + 1..];
        let next_open = after_paren.find('(').unwrap_or(after_paren.len());
        let data = &after_paren[..next_open];
        if data.is_empty() {
            return Err(EncodeError::Gs1(format!("empty data for AI ({ai})")));
        }
        for c in data.chars() {
            if !(' '..='~').contains(&c) {
                return Err(EncodeError::Unsupported(c));
            }
        }
        elements.push((ai, data));
        rest = &after_paren[next_open..];
    }

    if elements.is_empty() {
        return Err(EncodeError::Gs1("no elements found".to_string()));
    }

    let mut inputs = Vec::new();
    inputs.push(Input::Fnc1);

    let num_elements = elements.len();
    for (idx, (ai, data)) in elements.iter().enumerate() {
        inputs.extend(ai.bytes().map(Input::Byte));
        inputs.extend(data.bytes().map(Input::Byte));
        let is_last = idx + 1 == num_elements;
        if !is_last && !is_predefined_len_ai(ai) {
            inputs.push(Input::Fnc1);
        }
    }

    Ok((inputs, trimmed.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_well_formed() {
        for (i, p) in PATTERNS.iter().enumerate() {
            let sum: u32 = p.bytes().map(|b| u32::from(b - b'0')).sum();
            assert_eq!(sum, if i == STOP { 13 } else { 11 }, "pattern {i}");
        }
    }

    #[test]
    fn check_digit_set_b() {
        // Start B (104), then P J J 1 2 3 C = 48 42 42 17 18 19 35.
        // Check = (104 + 48*1 + 42*2 + 42*3 + 17*4 + 18*5 + 19*6 + 35*7) mod 103 = 55.
        let v = encode_values("PJJ123C").unwrap();
        assert_eq!(v, vec![START_B, 48, 42, 42, 17, 18, 19, 35, 55]);
    }

    #[test]
    fn digits_use_set_c() {
        let v = encode_values("12345678").unwrap();
        assert_eq!(
            v,
            vec![
                START_C,
                12,
                34,
                56,
                78,
                ((105u32 + 12 + 34 * 2 + 56 * 3 + 78 * 4) % 103) as u8
            ]
        );
    }

    #[test]
    fn mixed_switches() {
        let v = encode_values("SN-00012345").unwrap();
        assert!(v.contains(&CODE_C));
        let widths = encode("SN-00012345").unwrap();
        assert_eq!(widths.len() % 6, 1); // n symbols * 6 + 7-element stop
    }

    #[test]
    fn rejects_control_chars() {
        assert_eq!(encode("a\tb"), Err(EncodeError::Unsupported('\t')));
    }

    #[test]
    fn gs1_example_values() {
        let (inputs, text) = from_gs1_parens("(01)09506000134352(10)ABC").unwrap();
        assert_eq!(text, "(01)09506000134352(10)ABC");
        let vals = encode_input(&inputs).unwrap();
        assert_eq!(
            &vals[0..10],
            &[105, 102, 1, 9, 50, 60, 0, 13, 43, 52],
            "must start with Start C, FNC1, then digit pairs"
        );
    }

    #[test]
    fn gs1_variable_length_ai_fnc1_separator() {
        let (inputs, _) = from_gs1_parens("(10)AB(21)7").unwrap();
        assert_eq!(
            inputs,
            vec![
                Input::Fnc1,
                Input::Byte(b'1'),
                Input::Byte(b'0'),
                Input::Byte(b'A'),
                Input::Byte(b'B'),
                Input::Fnc1,
                Input::Byte(b'2'),
                Input::Byte(b'1'),
                Input::Byte(b'7'),
            ]
        );
        let vals = encode_input(&inputs).unwrap();
        assert_eq!(vals[0], START_B);
        assert_eq!(vals[1], FNC1);
        // FNC1 separator between variable-length AI data "AB" and AI "21"
        assert_eq!(vals[6], FNC1);
    }

    #[test]
    fn gs1_predefined_ai_no_separator() {
        let (inputs, text) = from_gs1_parens(" (01)09506000134352(17)271231(10)LOT 7 ").unwrap();
        assert_eq!(text, "(01)09506000134352(17)271231(10)LOT 7");
        let fnc1_count = inputs.iter().filter(|&&i| i == Input::Fnc1).count();
        // Leading FNC1 only, no separators for predefined 01 and 17, and 10 is last.
        assert_eq!(fnc1_count, 1);
    }

    #[test]
    fn gs1_malformed_errors() {
        assert!(matches!(
            from_gs1_parens("0109506000134352"),
            Err(EncodeError::Gs1(_))
        ));
        assert!(matches!(from_gs1_parens("(01)"), Err(EncodeError::Gs1(_))));
        assert!(matches!(
            from_gs1_parens("(1)1234"),
            Err(EncodeError::Gs1(_))
        ));
        assert!(matches!(
            from_gs1_parens("(12345)1234"),
            Err(EncodeError::Gs1(_))
        ));
        assert!(matches!(
            from_gs1_parens("(AB)1234"),
            Err(EncodeError::Gs1(_))
        ));
        assert!(matches!(
            from_gs1_parens("(0112345"),
            Err(EncodeError::Gs1(_))
        ));
    }

    #[test]
    fn zpl_invocations_interpretation() {
        let (inputs, warnings) = from_zpl_invocations(">81234><56>5>6>7>9>:>;");
        assert!(warnings.is_empty());
        assert_eq!(
            inputs,
            vec![
                Input::Fnc1,
                Input::Byte(b'1'),
                Input::Byte(b'2'),
                Input::Byte(b'3'),
                Input::Byte(b'4'),
                Input::Byte(b'>'),
                Input::Byte(b'5'),
                Input::Byte(b'6'),
            ]
        );

        let (inputs_warn, warnings2) = from_zpl_invocations(">Qtest>\t");
        assert_eq!(warnings2.len(), 3);
        assert_eq!(
            inputs_warn,
            vec![
                Input::Byte(b'>'),
                Input::Byte(b'Q'),
                Input::Byte(b't'),
                Input::Byte(b'e'),
                Input::Byte(b's'),
                Input::Byte(b't'),
                Input::Byte(b'>'),
            ]
        );
    }

    #[test]
    fn widths_and_encode_input_widths() {
        let w1 = encode("12345678").unwrap();
        let inputs: Vec<Input> = "12345678".bytes().map(Input::Byte).collect();
        let w2 = encode_input_widths(&inputs).unwrap();
        assert_eq!(w1, w2);
        assert_eq!(w1.len() % 6, 1);
    }

    #[test]
    fn input_validation() {
        assert_eq!(encode_input(&[]), Err(EncodeError::Empty));
        assert_eq!(
            encode_input(&[Input::Byte(0)]),
            Err(EncodeError::Unsupported('\0'))
        );
    }
}

/// Independent checks written by the maintainers (not by the drafting model).
#[cfg(test)]
mod maintainer_tests {
    use super::*;

    /// Decode symbol values back to text, FNC1 as `<F>`, checking the check value.
    fn decode(vals: &[u8]) -> String {
        let (body, check) = vals.split_at(vals.len() - 1);
        let sum: u32 = body
            .iter()
            .enumerate()
            .map(|(i, &v)| u32::from(v) * (i.max(1) as u32))
            .sum();
        assert_eq!(sum % 103, u32::from(check[0]), "check value");
        let mut set = match body[0] {
            104 => 'B',
            105 => 'C',
            s => panic!("start {s}"),
        };
        let mut out = String::new();
        for &v in &body[1..] {
            match (set, v) {
                (_, 102) => out.push_str("<F>"),
                ('B', 99) => set = 'C',
                ('C', 100) => set = 'B',
                ('C', v) if v < 100 => out.push_str(&format!("{v:02}")),
                ('B', v) if v < 95 => out.push((v + 32) as char),
                (s, v) => panic!("value {v} in set {s}"),
            }
        }
        out
    }

    fn text(s: &str) -> Vec<Input> {
        s.bytes().map(Input::Byte).collect()
    }

    #[test]
    fn round_trips() {
        for s in [
            "PJJ123C",
            "12345678",
            "SN-00012345",
            "a",
            "1",
            "ABC123456789",
            "0",
        ] {
            assert_eq!(decode(&encode_values(s).unwrap()), s);
        }
        let mut i = vec![Input::Fnc1];
        i.extend(text("0109506000134352"));
        i.push(Input::Fnc1);
        i.extend(text("10AB1"));
        let v = encode_input(&i).unwrap();
        assert_eq!(&v[..2], &[105, 102]);
        assert_eq!(decode(&v), "<F>0109506000134352<F>10AB1");
    }

    #[test]
    fn gs1_parens() {
        let (i, hr) = from_gs1_parens("(01)09506000134352(17)271231(10)LOT7(21)99").unwrap();
        assert_eq!(hr, "(01)09506000134352(17)271231(10)LOT7(21)99");
        assert_eq!(
            decode(&encode_input(&i).unwrap()),
            "<F>0109506000134352172712311".to_string() + "0LOT7<F>2199"
        );
        assert!(from_gs1_parens("01)123").is_err());
        assert!(from_gs1_parens("(01").is_err());
        assert!(from_gs1_parens("(1)23").is_err());
        assert!(from_gs1_parens("(10)").is_err());
    }

    #[test]
    fn zpl_invocations() {
        let (i, w) = from_zpl_invocations(">;>80109506000134352>810AB>< x");
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(
            decode(&encode_input(&i).unwrap()),
            "<F>0109506000134352<F>10AB> x"
        );
        let (_, w) = from_zpl_invocations("a>Zb>");
        assert_eq!(w.len(), 2);
    }
}
