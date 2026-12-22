//! C interface to `arrow-dicom`. The contract is documented in
//! `include/arrow_dicom.h`, which must be kept in step with this file.

use std::ffi::{CStr, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use arrow_array::ffi_stream::FFI_ArrowArrayStream;
use arrow_dicom::{AttributeOptions, AttributeReader, Column, ElementReader, ReadOptions};

const OK: i32 = 0;
const INVALID_ARGUMENT: i32 = 1;
const INTERNAL_ERROR: i32 = 2;
const INVALID_COLUMN: i32 = 3;

const INCLUDE_PIXEL_DATA: u32 = 1;
const TOLERANT: u32 = 1 << 1;
const REPORT_ERRORS: u32 = 1 << 2;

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

/// See `arrow_dicom_read_elements` in `arrow_dicom.h`.
///
/// # Safety
///
/// `paths` must point to `path_count` valid NUL-terminated strings, and `out`
/// to writable memory for one `ArrowArrayStream`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arrow_dicom_read_elements(
    paths: *const *const c_char,
    path_count: usize,
    flags: u32,
    out: *mut FFI_ArrowArrayStream,
) -> i32 {
    if out.is_null() || flags & !(INCLUDE_PIXEL_DATA | TOLERANT) != 0 {
        return INVALID_ARGUMENT;
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the caller promises that these are valid.
        let paths = unsafe { strings(paths, path_count) }?;
        let options = ReadOptions::default()
            .with_pixel_data(flags & INCLUDE_PIXEL_DATA != 0)
            .with_tolerant(flags & TOLERANT != 0);
        let reader = ElementReader::new(paths.into_iter().map(PathBuf::from), options);
        Some(FFI_ArrowArrayStream::new(Box::new(reader)))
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

/// See `arrow_dicom_read_attributes` in `arrow_dicom.h`.
///
/// # Safety
///
/// `paths` must point to `path_count` valid NUL-terminated strings, `attributes`
/// to `column_count` of them, and so must `names` unless it is null. `out` must
/// point to writable memory for one `ArrowArrayStream`, and `message` to
/// `message_size` writable bytes unless it is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arrow_dicom_read_attributes(
    paths: *const *const c_char,
    path_count: usize,
    attributes: *const *const c_char,
    names: *const *const c_char,
    column_count: usize,
    flags: u32,
    out: *mut FFI_ArrowArrayStream,
    message: *mut c_char,
    message_size: usize,
) -> i32 {
    if out.is_null() || flags & !(TOLERANT | REPORT_ERRORS) != 0 {
        return INVALID_ARGUMENT;
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the caller promises that these are valid.
        let (paths, attributes, names) = unsafe {
            let names = if names.is_null() { attributes } else { names };
            (
                strings(paths, path_count)?,
                strings(attributes, column_count)?,
                strings(names, column_count)?,
            )
        };
        let options = AttributeOptions::default()
            .with_tolerant(flags & TOLERANT != 0)
            .with_report_errors(flags & REPORT_ERRORS != 0);
        let columns: Result<Vec<_>, _> = attributes
            .iter()
            .zip(names)
            .map(|(request, name)| Column::new(request).map(|column| column.named(name)))
            .collect();
        let reader = columns.and_then(|columns| {
            AttributeReader::new(paths.into_iter().map(PathBuf::from), columns, options)
        });
        Some(reader.map(|r| FFI_ArrowArrayStream::new(Box::new(r))).map_err(|e| e.to_string()))
    }));
    match result {
        Ok(Some(Ok(stream))) => {
            // SAFETY: as in `arrow_dicom_read_elements`.
            unsafe { out.write(stream) };
            OK
        }
        Ok(Some(Err(error))) => {
            if !message.is_null() {
                // SAFETY: not null, and the caller promises this size.
                unsafe { write_message(&error, message, message_size) };
            }
            INVALID_COLUMN
        }
        Ok(None) => INVALID_ARGUMENT,
        Err(_) => INTERNAL_ERROR,
    }
}

/// Copy an array of strings, or return `None` if it or one of them is invalid.
///
/// # Safety
///
/// `strings` must be null or point to `count` pointers, each of which must be null
/// or point to a NUL-terminated string.
unsafe fn strings(strings: *const *const c_char, count: usize) -> Option<Vec<String>> {
    if count == 0 {
        return Some(Vec::new());
    }
    if strings.is_null() {
        return None;
    }
    // SAFETY: not null, and the caller promises `count` entries.
    let strings = unsafe { std::slice::from_raw_parts(strings, count) };
    strings
        .iter()
        .map(|&string| {
            if string.is_null() {
                return None;
            }
            // SAFETY: not null, and the caller promises a NUL-terminated string.
            unsafe { CStr::from_ptr(string) }.to_str().ok().map(str::to_owned)
        })
        .collect()
}

/// Write as much of `text` as fits, ending with NUL. Characters stay whole.
///
/// # Safety
///
/// `out` must point to `size` writable bytes.
unsafe fn write_message(text: &str, out: *mut c_char, size: usize) {
    let Some(room) = size.checked_sub(1) else {
        return;
    };
    let mut length = room.min(text.len());
    while !text.is_char_boundary(length) {
        length = length.saturating_sub(1);
    }
    // SAFETY: `length` is within `text`, and less than the size of `out`.
    unsafe {
        out.cast::<u8>().copy_from_nonoverlapping(text.as_ptr(), length);
        out.add(length).write(0);
    }
}
