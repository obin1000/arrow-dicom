# Changelog

Changes that users notice. Versions follow [Semantic Versioning](https://semver.org).

## Unreleased

First version.

- Reads DICOM files into Apache Arrow with one row per data element, from Python,
  Rust, C and C++
- Strict by default: a file that breaks the standard is refused with the position
  and the reason
- Tolerant mode, which accepts a fixed set of deviations and records each one
- Rust: `value::Attribute` converts the value of an element to a typed value, exactly or not
  at all
