//! C interface to `arrow-dicom`. The contract is documented in
//! `include/arrow_dicom.h`, which must be kept in step with this file.

use std::ffi::{CStr, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use arrow_array::ffi_stream::FFI_ArrowArrayStream;
use arrow_dicom::{ElementReader, ReadOptions};

const OK: i32 = 0;
const INVALID_ARGUMENT: i32 = 1;
const INTERNAL_ERROR: i32 = 2;

const INCLUDE_PIXEL_DATA: u32 = 1;
const TOLERANT: u32 = 1 << 1;

const VERSION: &CStr =
    match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
        Ok(version) => version,
        Err(_) => c"unknown",
    };

/// See `arrow_dicom_version` in `arrow_dicom.h`.
#[unsafe(no_mangle)]
pub extern "C" fn arrow_dicom_version() -> *const c_char {
    VERSION.as_ptr()
}

/// See `arrow_dicom_read_files` in `arrow_dicom.h`.
///
/// # Safety
///
/// `paths` must point to `path_count` valid NUL-terminated strings, and `out`
/// to writable memory for one `ArrowArrayStream`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arrow_dicom_read_files(
    paths: *const *const c_char,
    path_count: usize,
    flags: u32,
    out: *mut FFI_ArrowArrayStream,
) -> i32 {
    let unknown_flags = flags & !(INCLUDE_PIXEL_DATA | TOLERANT);
    if out.is_null() || (paths.is_null() && path_count != 0) || unknown_flags != 0 {
        return INVALID_ARGUMENT;
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        let paths = if path_count == 0 {
            &[]
        } else {
            // SAFETY: not null, and the caller promises `path_count` entries.
            unsafe { std::slice::from_raw_parts(paths, path_count) }
        };
        let mut owned = Vec::with_capacity(paths.len());
        for &path in paths {
            if path.is_null() {
                return None;
            }
            // SAFETY: not null, and the caller promises a NUL-terminated string.
            let path = unsafe { CStr::from_ptr(path) };
            owned.push(PathBuf::from(path.to_str().ok()?));
        }
        let options = ReadOptions::default()
            .with_pixel_data(flags & INCLUDE_PIXEL_DATA != 0)
            .with_tolerant(flags & TOLERANT != 0);
        Some(FFI_ArrowArrayStream::new(Box::new(ElementReader::new(owned, options))))
    }));
    match result {
        Ok(Some(stream)) => {
            // SAFETY: the caller promises `out` is writable. It may be
            // uninitialised, so the old contents must not be dropped.
            unsafe { out.write(stream) };
            OK
        }
        Ok(None) => INVALID_ARGUMENT,
        Err(_) => INTERNAL_ERROR,
    }
}
