// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Label code often comes from outside systems, so the parser and renderer
//! must never panic, whatever they are given. This feeds them many
//! pseudo-random and truncated inputs built from ZPL-like pieces.

#[rustfmt::skip]
const PIECES: &[&str] = &[
    "^XA", "^XZ", "^FO", "^FT", "^FS", "^FD", "^FH", "^A0N", "^ADN", "^GB", "^BC", "^BQ",
    "^BY", "^LH", "^LL", "^PW", "^CF", "^CC", "~CC", "^CT", "~CT", "^FB", "^FR", "^GS",
    ",", "0", "1", "9", "-1", "99999999999", "1e9", "N", "R", "Y", "A", "Q", "M", "_",
    "_7E", "_", "\n", " ", "\u{0}", "é", "日本", "^", "~", "\\", "\"", "<", ">", "&",
    "^B3", "^B2", "^B7", "^BD", "^BX", "^GC", "^GE", "^GD", "^XG", "~DG", "^DF", "^XF", "^FN",
    "^SN", "^LR", "^A@", "^AT", "^IM", "R:X.GRF", "2", "3", "4", "6", "8", "L", "W", "FF", "0001",
];

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn exercise(zpl: &str) {
    for dpi in [0, 1, 203, 300, 600, u32::MAX] {
        let label = anoomark_zpl::render(zpl, dpi);
        let svg = label.to_svg();
        assert!(svg.starts_with("<svg"));
        if label.width * label.height < 2_000_000.0 {
            let r = label.rasterize(1.0);
            assert_eq!(r.pixels.len(), r.width * r.height);
        }
    }
    let _ = anoomark_zpl::parse(zpl);
}

#[test]
fn random_zpl_never_panics() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..5_000 {
        let mut s = String::new();
        for _ in 0..rng.below(64) {
            s.push_str(PIECES[rng.below(PIECES.len())]);
        }
        exercise(&s);
    }
}

#[test]
fn every_prefix_of_a_real_label_renders() {
    let zpl = "^XA^CF0,30^FO20,20^GB760,560,4^FS^FO50,60^FDACME Widget^FS\
               ^BY3^FO50,120^BCN,100,Y,N,N^FD>;012345678901^FS\
               ^FO500,120^BQN,2,6^FDQA,https://id.gs1.org/01/09506000134352^FS\
               ^FO50,300^FH^FDPrice _2412.00^FS^XZ";
    for end in 0..=zpl.len() {
        if zpl.is_char_boundary(end) {
            exercise(&zpl[..end]);
        }
    }
}
