#![no_main]

use arrow_dicom::{ReadOptions, read_bytes};
use libfuzzer_sys::fuzz_target;

// Any input may be refused, but none may panic, hang or exhaust memory.
fuzz_target!(|data: &[u8]| {
    let options = ReadOptions::default().with_pixel_data(true);
    let strict = read_bytes("fuzz", data, options);
    let tolerant = read_bytes("fuzz", data, options.with_tolerant(true));
    // Tolerance must not change how a valid file is read.
    if let Ok(strict) = strict {
        assert_eq!(strict, tolerant.unwrap());
    }
});
