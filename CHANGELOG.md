# Changelog

Changes that users notice. Versions follow [Semantic Versioning](https://semver.org).

## Unreleased

First version.

- Reads DICOM files into Apache Arrow, from Python, Rust, C and C++:
  - `read_attributes`: one row per file, with a typed column for each requested attribute
  - `read_elements`: one row per data element, with everything in the file. This was called
    `read` before, and `arrow_dicom_read_files` in C
- Strict by default: a file that breaks the standard is refused with the position
  and the reason
- Tolerant mode, which accepts a fixed set of deviations and records each one
