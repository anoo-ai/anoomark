// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

/// One ZPL command, e.g. `^FO50,60` → prefix `^`, name `FO`, params `50,60`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// `^` (format) or `~` (control), after any `^CC`/`^CT` remapping.
    pub prefix: char,
    /// Upper-cased mnemonic. Font commands are reported as `A` with the
    /// font name as the first character of `params` (`^A0N,30` → `A`, `0N,30`).
    pub name: String,
    /// Raw parameter text up to the next command prefix, line breaks removed.
    pub params: String,
    /// Byte offset of the command in the input, for diagnostics.
    pub offset: usize,
}

impl Command {
    /// Split params on commas.
    pub fn args(&self) -> Vec<&str> {
        self.params.split(',').map(str::trim).collect()
    }

    /// Parse the `i`th argument as a number, if present and valid.
    pub fn num(&self, i: usize) -> Option<f64> {
        self.args()
            .get(i)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite())
    }
}

/// Tokenise a ZPL stream into commands.
///
/// Field data (`^FD`) runs until the next command prefix, which is how
/// printers read it too: a literal caret inside data must be hex-escaped
/// with `^FH`. Change-prefix commands (`^CC`, `~CC`, `^CT`, `~CT`) are
/// honoured.
pub fn parse(input: &str) -> Vec<Command> {
    let mut caret = '^';
    let mut tilde = '~';
    let mut out = Vec::new();
    let chars: Vec<(usize, char)> = input.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (offset, c) = chars[i];
        if c != caret && c != tilde {
            i += 1; // stray text between commands is ignored
            continue;
        }
        let prefix = if c == caret { '^' } else { '~' };
        let mut name = String::new();
        let mut j = i + 1;
        let take = if chars
            .get(j)
            .is_some_and(|&(_, ch)| ch.eq_ignore_ascii_case(&'A'))
            && chars.get(j + 1).is_some_and(|&(_, ch)| ch != '@')
        {
            1 // ^A<font>: one-letter mnemonic, font name lives in params
        } else {
            2
        };
        while name.len() < take && j < chars.len() {
            let ch = chars[j].1;
            if ch == caret || ch == tilde {
                break;
            }
            if !matches!(ch, '\r' | '\n') {
                name.push(ch.to_ascii_uppercase());
            }
            j += 1;
        }
        let mut params = String::new();
        if matches!(name.as_str(), "CC" | "CT") {
            // Change-prefix commands take exactly one character, which may
            // itself be the new prefix.
            if let Some(&(_, ch)) = chars.get(j) {
                params.push(ch);
                j += 1;
            }
        } else {
            while j < chars.len() && chars[j].1 != caret && chars[j].1 != tilde {
                if !matches!(chars[j].1, '\r' | '\n') {
                    params.push(chars[j].1);
                }
                j += 1;
            }
        }
        // Change-prefix commands take effect immediately.
        if let Some(new) = params.chars().next() {
            match name.as_str() {
                "CC" => caret = new,
                "CT" => tilde = new,
                _ => {}
            }
        }
        out.push(Command {
            prefix,
            name,
            params,
            offset,
        });
        i = j;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_tokens() {
        let cmds = parse("^XA\n^FO10,20^A0N,30,30^FDHi there^FS\r\n^XZ");
        let names: Vec<_> = cmds.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["XA", "FO", "A", "FD", "FS", "XZ"]);
        assert_eq!(cmds[2].params, "0N,30,30");
        assert_eq!(cmds[3].params, "Hi there");
        assert_eq!(cmds[1].num(1), Some(20.0));
    }

    #[test]
    fn font_by_name() {
        let cmds = parse("^A@N,30,30,E:FONT.TTF");
        assert_eq!(cmds[0].name, "A@");
    }

    #[test]
    fn change_caret() {
        let cmds = parse("^XA^CC+\n+FO1,2+FS+XZ");
        let names: Vec<_> = cmds.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["XA", "CC", "FO", "FS", "XZ"]);
    }
}
