// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! The real-world label set in `examples/labels`: every template compiles
//! at 203, 300 and 600 dpi, the previewer draws the result without a single
//! warning, and the 203 dpi output matches the checked-in `.zpl` exactly.
//! Regenerate the goldens with `scripts/labels.sh`.

use anoomark_core::{Data, Template};

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/labels");

#[test]
fn label_set_compiles_previews_and_matches_golden() {
    let mut names: Vec<String> = std::fs::read_dir(DIR)
        .unwrap()
        .filter_map(|e| {
            let n = e.ok()?.file_name().into_string().ok()?;
            n.strip_suffix(".data.json").map(str::to_string)
        })
        .collect();
    names.sort();
    assert!(names.len() >= 10, "{names:?}");
    for name in names {
        let read = |ext: &str| std::fs::read_to_string(format!("{DIR}/{name}{ext}")).unwrap();
        let t = Template::from_json(&read(".json")).unwrap();
        let data: Data = serde_json::from_str(&read(".data.json")).unwrap();
        for dpi in [203, 300, 600] {
            let zpl = t
                .compile_zpl(&data, dpi)
                .unwrap_or_else(|e| panic!("{name} @ {dpi}: {e}"));
            let label = anoomark_zpl::render(&zpl, dpi);
            assert!(
                label.warnings.is_empty(),
                "{name} @ {dpi}: {:?}",
                label.warnings
            );
            if dpi == 203 {
                assert_eq!(
                    zpl,
                    read(".zpl").replace("\r\n", "\n"),
                    "{name}: compiler output changed; regenerate with scripts/labels.sh"
                );
            }
        }
    }
}
