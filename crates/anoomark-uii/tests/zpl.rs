// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 ANOO Intelligence, LLC

//! The ZPL field renders as a Data Matrix that reads back as the message.

use anoomark_uii::{Enterprise, Format, Mark, Uii};

#[test]
fn zpl_data_matrix_reads_back() {
    let u = Uii::construct2(Enterprise::cage("1HLD9").unwrap(), "ABCDE", "000001").unwrap();
    for f in [Format::DataIdentifiers, Format::TextElements] {
        let zpl = format!("^XA^FO20,20{}^XZ", u.to_zpl(f, 6));
        let label = anoomark_zpl::render(&zpl, 203);
        assert!(label.warnings.is_empty(), "{:?}", label.warnings);
        let sym = &label.symbols[0];
        assert_eq!(sym.symbology, anoomark_zpl::Symbology::DataMatrix);
        let data = sym.data.as_deref().unwrap();
        assert_eq!(data, u.to_message(f));
        assert_eq!(Mark::parse(data).unwrap().uii().unwrap(), u);
    }
}
