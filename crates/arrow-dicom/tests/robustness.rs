//! Hostile input must produce an error or rows, never a panic or a hang.
#![allow(clippy::restriction, clippy::pedantic, missing_docs)] // the strict lints are for library code

mod common;

use arrow_dicom::parse::Parser;
use arrow_dicom::{ReadOptions, read_bytes};
use common::*;
use proptest::prelude::*;

fn check(data: &[u8]) {
    let options = ReadOptions::default().with_pixel_data(true);
    let strict = read_bytes("fuzz", data, options);
    let tolerant = read_bytes("fuzz", data, options.with_tolerant(true));
    // Tolerance must not change how a valid file is read.
    if let Ok(strict) = strict {
        assert_eq!(strict, tolerant.unwrap());
    }
    // Every event consumes at least one header, so this bounds the work done.
    for parser in [Parser::new(data), Parser::tolerant(data)].into_iter().flatten() {
        assert!(parser.count() <= data.len());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn random_data_sets(body in prop::collection::vec(any::<u8>(), 0..256), syntax in 0..4usize) {
        let syntax = [IMPLICIT_LE, EXPLICIT_LE, EXPLICIT_BE, JPEG_BASELINE][syntax];
        check(&file(syntax, &body));
        // Without a header, so that the encoding has to be inferred.
        check(&[&[8, 0], body.as_slice()].concat());
    }

    #[test]
    fn mutated_file(edits in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..8)) {
        let mut data = file(EXPLICIT_LE, &rich_data_set());
        for (index, byte) in edits {
            let at = index.index(data.len());
            data[at] = byte;
        }
        check(&data);
    }
}
