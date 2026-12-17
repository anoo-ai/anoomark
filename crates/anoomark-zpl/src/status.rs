// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC
// Drafted by Google Gemini 3.8 Flash (via Antigravity CLI), reviewed and tested by the maintainers;
// see docs/ai-provenance.md.

//! Parser and status models for Zebra ZPL II Host Status Return (`~HS`) command.
//!
//! Based strictly on the public Zebra ZPL II Programming Guide specification.
//! The printer returns three strings framed by STX (`0x02`) and ETX (`0x03`):
//! - String 1: communication settings, paper out, pause, label length, buffer count, etc.
//! - String 2: function settings, head up, ribbon out, thermal transfer, print mode, etc.
//! - String 3: password, static RAM installed flag.

/// Maximum allowed byte length for a host status response buffer (4 KiB = 4096 bytes).
pub const MAX_RESPONSE_SIZE: usize = 4096;

/// Parsed host status from a Zebra printer's `~HS` response.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HostStatus {
    /// True if the printer has detected paper/media out.
    pub paper_out: bool,
    /// True if the printer is currently in paused state.
    pub paused: bool,
    /// Label length measured in dots.
    pub label_length_dots: u32,
    /// Number of label formats currently residing in the receive buffer.
    pub formats_in_buffer: u32,
    /// True if the receive buffer is full.
    pub buffer_full: bool,
    /// True if the printer is in communications diagnostic mode.
    pub diagnostic_mode: bool,
    /// True if a partial format was in progress when status was checked.
    pub partial_format: bool,
    /// True if corrupt RAM error is detected.
    pub corrupt_ram: bool,
    /// True if the printhead is under operating temperature.
    pub under_temperature: bool,
    /// True if the printhead is over operating temperature.
    pub over_temperature: bool,
    /// True if the printhead is open / raised.
    pub head_up: bool,
    /// True if ribbon out condition is detected.
    pub ribbon_out: bool,
    /// True if printer is configured for thermal transfer mode (ribbon required).
    pub thermal_transfer: bool,
    /// Operating print mode (e.g., Rewind, Peel-off, Tear-off, Cutter).
    pub print_mode: u8,
    /// True if a label is waiting to be removed / peeled.
    pub label_waiting: bool,
    /// Number of labels remaining in the current print batch.
    pub labels_remaining: u32,
    /// Total number of graphic images stored in printer memory.
    pub graphics_stored: u32,
}

impl HostStatus {
    /// Problems that stop printing, as short English phrases:
    /// `"paper out"`, `"head open"`, `"ribbon out"`, `"paused"`, `"buffer full"`,
    /// `"corrupt RAM"`, `"under temperature"`, `"over temperature"`.
    ///
    /// Note: `"ribbon out"` is only considered a problem when `thermal_transfer` is true.
    /// Returns an empty vector when the printer is ready.
    #[must_use]
    pub fn problems(&self) -> Vec<&'static str> {
        let mut list = Vec::new();
        if self.paper_out {
            list.push("paper out");
        }
        if self.head_up {
            list.push("head open");
        }
        if self.ribbon_out && self.thermal_transfer {
            list.push("ribbon out");
        }
        if self.paused {
            list.push("paused");
        }
        if self.buffer_full {
            list.push("buffer full");
        }
        if self.corrupt_ram {
            list.push("corrupt RAM");
        }
        if self.under_temperature {
            list.push("under temperature");
        }
        if self.over_temperature {
            list.push("over temperature");
        }
        list
    }

    /// Returns `true` when `problems()` is empty.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.problems().is_empty()
    }
}

/// Errors that can occur while parsing a `~HS` host status response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HsError {
    /// Response exceeds the maximum allowed size limit.
    ResponseTooLarge {
        /// Actual size received in bytes.
        size: usize,
        /// Maximum allowed size in bytes.
        max: usize,
    },
    /// Response does not contain the required number of complete STX..ETX frames.
    IncompleteResponse {
        /// Number of complete frames found.
        found: usize,
        /// Expected number of frames (3).
        expected: usize,
    },
    /// A frame contains invalid UTF-8 sequence.
    InvalidEncoding(std::str::Utf8Error),
    /// A frame contains fewer comma-separated fields than required by specification.
    TooFewFields {
        /// 1-based index of the string response (1, 2, or 3).
        string_index: usize,
        /// Minimum number of fields required.
        expected: usize,
        /// Actual number of fields present in the response string.
        actual: usize,
    },
    /// A flag field could not be parsed as a boolean (`0` or `1`).
    InvalidFlag {
        /// Name of the flag field.
        field: &'static str,
        /// Offending raw string value.
        value: String,
    },
    /// A numeric field could not be parsed as an integer.
    InvalidNumber {
        /// Name of the numeric field.
        field: &'static str,
        /// Offending raw string value.
        value: String,
    },
}

impl std::fmt::Display for HsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ResponseTooLarge { size, max } => {
                write!(
                    f,
                    "response size of {size} bytes exceeds maximum limit of {max} bytes"
                )
            }
            Self::IncompleteResponse { found, expected } => {
                write!(
                    f,
                    "incomplete ~HS response: found {found} frame(s), expected {expected}"
                )
            }
            Self::InvalidEncoding(err) => {
                write!(f, "invalid UTF-8 encoding in ~HS frame: {err}")
            }
            Self::TooFewFields {
                string_index,
                expected,
                actual,
            } => {
                write!(
                    f,
                    "~HS string {string_index} has {actual} field(s), expected at least {expected}"
                )
            }
            Self::InvalidFlag { field, value } => {
                write!(
                    f,
                    "invalid boolean flag for '{field}': '{value}', expected '0' or '1'"
                )
            }
            Self::InvalidNumber { field, value } => {
                write!(f, "invalid numeric value for '{field}': '{value}'")
            }
        }
    }
}

impl std::error::Error for HsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidEncoding(err) => Some(err),
            _ => None,
        }
    }
}

/// True once `buf` holds three complete STX (`0x02`)..ETX (`0x03`) frames (to know when to stop reading).
#[must_use]
pub fn is_complete(buf: &[u8]) -> bool {
    let mut count = 0usize;
    let mut in_frame = false;
    for &b in buf {
        if b == 0x02 {
            in_frame = true;
        } else if b == 0x03 && in_frame {
            count += 1;
            in_frame = false;
            if count >= 3 {
                return true;
            }
        }
    }
    false
}

/// Parse a boolean flag where `0` is false and `1` is true.
/// Allows numbers with leading zeros (e.g. `00` or `01`).
fn parse_flag(raw: &str, field: &'static str) -> Result<bool, HsError> {
    let s = raw.trim();
    if s == "0" {
        Ok(false)
    } else if s == "1" {
        Ok(true)
    } else if let Ok(val) = s.parse::<u32>() {
        if val == 0 {
            Ok(false)
        } else if val == 1 {
            Ok(true)
        } else {
            Err(HsError::InvalidFlag {
                field,
                value: s.to_string(),
            })
        }
    } else {
        Err(HsError::InvalidFlag {
            field,
            value: s.to_string(),
        })
    }
}

/// Parse an unsigned 32-bit integer, allowing leading zeros.
fn parse_u32(raw: &str, field: &'static str) -> Result<u32, HsError> {
    let s = raw.trim();
    s.parse::<u32>().map_err(|_| HsError::InvalidNumber {
        field,
        value: s.to_string(),
    })
}

/// Parse print mode which may be a numeric code (0..9) or single ASCII character.
fn parse_print_mode(raw: &str) -> Result<u8, HsError> {
    let s = raw.trim();
    if let Ok(num) = s.parse::<u8>() {
        Ok(num)
    } else if s.len() == 1 && s.is_ascii() {
        Ok(s.as_bytes()[0])
    } else {
        Err(HsError::InvalidNumber {
            field: "print_mode",
            value: s.to_string(),
        })
    }
}

/// Extracts complete frames bounded by STX (`0x02`) and ETX (`0x03`).
fn extract_frames(buf: &[u8]) -> Vec<&[u8]> {
    let mut frames = Vec::new();
    let mut current_start = None;
    for (i, &b) in buf.iter().enumerate() {
        if b == 0x02 {
            current_start = Some(i + 1);
        } else if b == 0x03 {
            if let Some(start) = current_start.take() {
                frames.push(&buf[start..i]);
            }
        }
    }
    frames
}

/// Parse a complete `~HS` response (bytes as read from the socket).
///
/// Input is untrusted and capped at [`MAX_RESPONSE_SIZE`] (4 KiB); responses
/// larger than this will immediately return [`HsError::ResponseTooLarge`].
pub fn parse_host_status(response: &[u8]) -> Result<HostStatus, HsError> {
    if response.len() > MAX_RESPONSE_SIZE {
        return Err(HsError::ResponseTooLarge {
            size: response.len(),
            max: MAX_RESPONSE_SIZE,
        });
    }

    let frames = extract_frames(response);
    if frames.len() < 3 {
        return Err(HsError::IncompleteResponse {
            found: frames.len(),
            expected: 3,
        });
    }

    // Convert frames to UTF-8 strings
    let s1 = std::str::from_utf8(frames[0]).map_err(HsError::InvalidEncoding)?;
    let s2 = std::str::from_utf8(frames[1]).map_err(HsError::InvalidEncoding)?;
    let s3 = std::str::from_utf8(frames[2]).map_err(HsError::InvalidEncoding)?;

    let fields1: Vec<&str> = s1.split(',').collect();
    let fields2: Vec<&str> = s2.split(',').collect();
    let fields3: Vec<&str> = s3.split(',').collect();

    // String 1 requires at least 12 fields:
    // aaa,b,c,dddd,eee,f,g,h,iii,j,k,l
    if fields1.len() < 12 {
        return Err(HsError::TooFewFields {
            string_index: 1,
            expected: 12,
            actual: fields1.len(),
        });
    }

    // String 2 requires at least 11 fields:
    // mmm,n,o,p,q,r,s,t,uuuuuuuu,v,www
    if fields2.len() < 11 {
        return Err(HsError::TooFewFields {
            string_index: 2,
            expected: 11,
            actual: fields2.len(),
        });
    }

    // String 3 requires at least 2 fields:
    // xxxx,y
    if fields3.len() < 2 {
        return Err(HsError::TooFewFields {
            string_index: 3,
            expected: 2,
            actual: fields3.len(),
        });
    }

    let paper_out = parse_flag(fields1[1], "paper_out")?;
    let paused = parse_flag(fields1[2], "paused")?;
    let label_length_dots = parse_u32(fields1[3], "label_length_dots")?;
    let formats_in_buffer = parse_u32(fields1[4], "formats_in_buffer")?;
    let buffer_full = parse_flag(fields1[5], "buffer_full")?;
    let diagnostic_mode = parse_flag(fields1[6], "diagnostic_mode")?;
    let partial_format = parse_flag(fields1[7], "partial_format")?;
    let corrupt_ram = parse_flag(fields1[9], "corrupt_ram")?;
    let under_temperature = parse_flag(fields1[10], "under_temperature")?;
    let over_temperature = parse_flag(fields1[11], "over_temperature")?;

    let head_up = parse_flag(fields2[2], "head_up")?;
    let ribbon_out = parse_flag(fields2[3], "ribbon_out")?;
    let thermal_transfer = parse_flag(fields2[4], "thermal_transfer")?;
    let print_mode = parse_print_mode(fields2[5])?;
    let label_waiting = parse_flag(fields2[7], "label_waiting")?;
    let labels_remaining = parse_u32(fields2[8], "labels_remaining")?;
    let graphics_stored = parse_u32(fields2[10], "graphics_stored")?;

    Ok(HostStatus {
        paper_out,
        paused,
        label_length_dots,
        formats_in_buffer,
        buffer_full,
        diagnostic_mode,
        partial_format,
        corrupt_ram,
        under_temperature,
        over_temperature,
        head_up,
        ribbon_out,
        thermal_transfer,
        print_mode,
        label_waiting,
        labels_remaining,
        graphics_stored,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_response(s1: &str, s2: &str, s3: &str) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.push(0x02);
        buf.extend_from_slice(s1.as_bytes());
        buf.push(0x03);
        buf.extend_from_slice(b"\r\n");
        buf.push(0x02);
        buf.extend_from_slice(s2.as_bytes());
        buf.push(0x03);
        buf.extend_from_slice(b"\r\n");
        buf.push(0x02);
        buf.extend_from_slice(s3.as_bytes());
        buf.push(0x03);
        buf.extend_from_slice(b"\r\n");
        buf
    }

    #[test]
    fn test_parse_valid_ready() {
        let data = sample_response(
            "030,0,0,1200,000,0,0,0,000,0,0,0",
            "000,0,0,0,1,2,3,0,00000500,1,010",
            "1234,0",
        );
        assert!(is_complete(&data));
        let status = parse_host_status(&data).expect("should parse");
        assert_eq!(
            status,
            HostStatus {
                paper_out: false,
                paused: false,
                label_length_dots: 1200,
                formats_in_buffer: 0,
                buffer_full: false,
                diagnostic_mode: false,
                partial_format: false,
                corrupt_ram: false,
                under_temperature: false,
                over_temperature: false,
                head_up: false,
                ribbon_out: false,
                thermal_transfer: true,
                print_mode: 2,
                label_waiting: false,
                labels_remaining: 500,
                graphics_stored: 10,
            }
        );
        assert!(status.is_ready());
        assert!(status.problems().is_empty());
    }

    #[test]
    fn test_problems_detection() {
        let mut status = HostStatus {
            paper_out: true,
            paused: true,
            buffer_full: true,
            corrupt_ram: true,
            under_temperature: true,
            over_temperature: true,
            head_up: true,
            ribbon_out: true,
            thermal_transfer: true,
            ..Default::default()
        };
        assert!(!status.is_ready());
        assert_eq!(
            status.problems(),
            vec![
                "paper out",
                "head open",
                "ribbon out",
                "paused",
                "buffer full",
                "corrupt RAM",
                "under temperature",
                "over temperature",
            ]
        );

        // In direct thermal mode (thermal_transfer = false), ribbon_out is ignored
        status.thermal_transfer = false;
        assert_eq!(
            status.problems(),
            vec![
                "paper out",
                "head open",
                "paused",
                "buffer full",
                "corrupt RAM",
                "under temperature",
                "over temperature",
            ]
        );
    }

    #[test]
    fn test_ribbon_out_only_when_thermal_transfer() {
        let status = HostStatus {
            ribbon_out: true,
            thermal_transfer: false,
            ..Default::default()
        };
        assert!(status.is_ready());
        assert!(status.problems().is_empty());

        let status_tt = HostStatus {
            ribbon_out: true,
            thermal_transfer: true,
            ..Default::default()
        };
        assert!(!status_tt.is_ready());
        assert_eq!(status_tt.problems(), vec!["ribbon out"]);
    }

    #[test]
    fn test_tolerant_formatting_and_leading_zeros() {
        // Spaces, CR/LF before/after frames and fields, extra trailing fields
        let mut data = Vec::new();
        data.extend_from_slice(b"random prefix\r\n");
        data.push(0x02);
        data.extend_from_slice(
            b" 030 , 00 , 01 , 000450 , 005 , 0 , 0 , 0 , 000 , 0 , 0 , 0 , extra1 , extra2 ",
        );
        data.push(0x03);
        data.extend_from_slice(b" inter-frame noise ");
        data.push(0x02);
        data.extend_from_slice(b"000,0,0,0,0,03,0,0,00000000,0,000,extra");
        data.push(0x03);
        data.push(0x02);
        data.extend_from_slice(b"1234,0,extra");
        data.push(0x03);
        data.extend_from_slice(b" trailing garbage \r\n");

        assert!(is_complete(&data));
        let status = parse_host_status(&data).expect("should parse tolerant input");
        assert!(!status.paper_out);
        assert!(status.paused);
        assert_eq!(status.label_length_dots, 450);
        assert_eq!(status.formats_in_buffer, 5);
        assert_eq!(status.print_mode, 3);
        assert_eq!(status.problems(), vec!["paused"]);
    }

    #[test]
    fn test_is_complete() {
        assert!(!is_complete(b""));
        assert!(!is_complete(b"\x02first\x03"));
        assert!(!is_complete(b"\x02first\x03\x02second\x03"));
        assert!(!is_complete(b"\x02first\x03\x02second\x03\x02third"));
        assert!(is_complete(b"\x02first\x03\x02second\x03\x02third\x03"));
        assert!(is_complete(
            b"\r\n\x02first\x03\r\n\x02second\x03\r\n\x02third\x03\r\n"
        ));
    }

    #[test]
    fn test_too_few_fields_rejected() {
        // String 1 with only 11 fields (needs 12)
        let data = sample_response(
            "030,0,0,1200,000,0,0,0,000,0,0",
            "000,0,0,0,1,2,3,0,00000500,1,010",
            "1234,0",
        );
        match parse_host_status(&data) {
            Err(HsError::TooFewFields {
                string_index,
                expected,
                actual,
            }) => {
                assert_eq!(string_index, 1);
                assert_eq!(expected, 12);
                assert_eq!(actual, 11);
            }
            res => panic!("expected TooFewFields for string 1, got {res:?}"),
        }

        // String 2 with only 10 fields (needs 11)
        let data2 = sample_response(
            "030,0,0,1200,000,0,0,0,000,0,0,0",
            "000,0,0,0,1,2,3,0,00000500,1",
            "1234,0",
        );
        match parse_host_status(&data2) {
            Err(HsError::TooFewFields {
                string_index,
                expected,
                actual,
            }) => {
                assert_eq!(string_index, 2);
                assert_eq!(expected, 11);
                assert_eq!(actual, 10);
            }
            res => panic!("expected TooFewFields for string 2, got {res:?}"),
        }

        // String 3 with only 1 field (needs 2)
        let data3 = sample_response(
            "030,0,0,1200,000,0,0,0,000,0,0,0",
            "000,0,0,0,1,2,3,0,00000500,1,010",
            "1234",
        );
        match parse_host_status(&data3) {
            Err(HsError::TooFewFields {
                string_index,
                expected,
                actual,
            }) => {
                assert_eq!(string_index, 3);
                assert_eq!(expected, 2);
                assert_eq!(actual, 1);
            }
            res => panic!("expected TooFewFields for string 3, got {res:?}"),
        }
    }

    #[test]
    fn test_invalid_flag() {
        let data = sample_response(
            "030,invalid,0,1200,000,0,0,0,000,0,0,0",
            "000,0,0,0,1,2,3,0,00000500,1,010",
            "1234,0",
        );
        match parse_host_status(&data) {
            Err(HsError::InvalidFlag { field, value }) => {
                assert_eq!(field, "paper_out");
                assert_eq!(value, "invalid");
            }
            res => panic!("expected InvalidFlag, got {res:?}"),
        }
    }

    #[test]
    fn test_invalid_number() {
        let data = sample_response(
            "030,0,0,not_a_number,000,0,0,0,000,0,0,0",
            "000,0,0,0,1,2,3,0,00000500,1,010",
            "1234,0",
        );
        match parse_host_status(&data) {
            Err(HsError::InvalidNumber { field, value }) => {
                assert_eq!(field, "label_length_dots");
                assert_eq!(value, "not_a_number");
            }
            res => panic!("expected InvalidNumber, got {res:?}"),
        }
    }

    #[test]
    fn test_cap_at_4kib() {
        let mut big = vec![b'a'; 4097];
        match parse_host_status(&big) {
            Err(HsError::ResponseTooLarge { size, max }) => {
                assert_eq!(size, 4097);
                assert_eq!(max, 4096);
            }
            res => panic!("expected ResponseTooLarge, got {res:?}"),
        }

        // 4096 bytes is accepted by size check (even if incomplete frame)
        big.truncate(4096);
        match parse_host_status(&big) {
            Err(HsError::IncompleteResponse { .. }) => {}
            res => panic!("expected IncompleteResponse, got {res:?}"),
        }
    }

    #[test]
    fn test_incomplete_response() {
        let data = b"\x02030,0,0,1200,000,0,0,0,000,0,0,0\x03\r\n";
        match parse_host_status(data) {
            Err(HsError::IncompleteResponse { found, expected }) => {
                assert_eq!(found, 1);
                assert_eq!(expected, 3);
            }
            res => panic!("expected IncompleteResponse, got {res:?}"),
        }
    }

    #[test]
    fn test_error_display() {
        let err = HsError::ResponseTooLarge {
            size: 5000,
            max: 4096,
        };
        assert_eq!(
            err.to_string(),
            "response size of 5000 bytes exceeds maximum limit of 4096 bytes"
        );

        let err2 = HsError::TooFewFields {
            string_index: 2,
            expected: 11,
            actual: 9,
        };
        assert_eq!(
            err2.to_string(),
            "~HS string 2 has 9 field(s), expected at least 11"
        );
    }
}

/// Independent checks written by the maintainers (not by the drafting model).
#[cfg(test)]
mod maintainer_tests {
    use super::*;
    fn frame(s: &str) -> String {
        format!("\x02{s}\x03\r\n")
    }
    fn resp(a: &str, b: &str, c: &str) -> Vec<u8> {
        format!("{}{}{}", frame(a), frame(b), frame(c)).into_bytes()
    }
    #[test]
    fn ready() {
        let r = resp(
            "030,0,0,1245,000,0,0,0,000,0,0,0",
            "001,0,0,0,1,2,6,0,00000000,1,000",
            "1234,0",
        );
        let s = parse_host_status(&r).unwrap();
        assert!(s.is_ready());
        assert_eq!(s.label_length_dots, 1245);
        assert!(s.thermal_transfer);
        assert_eq!(s.print_mode, 2);
        assert!(is_complete(&r));
        assert!(!is_complete(&r[..r.len() - 10]));
    }
    #[test]
    fn problems() {
        let r = resp(
            "030,1,1,1245,003,1,0,0,000,0,0,1",
            "001,0,1,1,0,2,6,1,00000042,1,005",
            "1234,0",
        );
        let s = parse_host_status(&r).unwrap();
        assert!(
            s.paper_out
                && s.paused
                && s.buffer_full
                && s.over_temperature
                && s.head_up
                && s.label_waiting
        );
        assert_eq!(
            (s.formats_in_buffer, s.labels_remaining, s.graphics_stored),
            (3, 42, 5)
        );
        let p = s.problems();
        assert!(p.contains(&"paper out") && p.contains(&"head open") && p.contains(&"paused"));
        assert!(!p.contains(&"ribbon out")); // direct thermal
        assert!(!s.is_ready());
    }
    #[test]
    fn junk() {
        assert!(parse_host_status(b"").is_err());
        assert!(parse_host_status(&resp("030,0", "001", "1")).is_err());
        assert!(parse_host_status(&resp(
            "030,0,0,abc,000,0,0,0,000,0,0,0",
            "001,0,0,0,1,2,6,0,00000000,1,000",
            "1234,0"
        ))
        .is_err());
        assert!(parse_host_status(&vec![b'A'; 5000]).is_err());
        let mut r = b"noise".to_vec();
        r.extend(resp(
            "030,0,0,1245,000,0,0,0,000,0,0,0,9",
            "001,0,0,0,1,2,6,0,00000000,1,000,7",
            "1234,0",
        ));
        assert!(parse_host_status(&r).unwrap().is_ready());
    }
}
