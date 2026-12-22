# Guide for coding agents

arrow-dicom reads DICOM files into Apache Arrow. To *use* the library, read
[llms.txt](llms.txt). This file is about changing it.

## Priorities, in this order

1. Never return wrong data.
2. Never lose data silently. Refuse the file, or mark the row.
3. Performance.

If the standard or the file leaves more than one interpretation, do not pick one.

## Where things are

| Path | Contents |
|---|---|
| `crates/arrow-dicom/src/parse.rs` | Bytes to events. All structural rules, strict and tolerant |
| `crates/arrow-dicom/src/batch.rs` | Events to Arrow columns, and the schema |
| `crates/arrow-dicom/src/text.rs` | Character sets |
| `crates/arrow-dicom/src/stream.rs` | Several files as one stream |
| `crates/arrow-dicom-capi` | C and C++ interface |
| `crates/arrow-dicom-python` | Python interface, and the comparison with pydicom |
| `docs/ARCHITECTURE.md` | Why it is the way it is. Read this before changing behaviour |

## Commands

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test
cd crates/arrow-dicom-python && uv run pytest   # after Rust changes: add --reinstall-package arrow-dicom
cmake -S crates/arrow-dicom-capi -B build && cmake --build build --config Release && ctest --test-dir build -C Release
```

## Rules

- Library code must not panic, index, or use unchecked arithmetic. The lints
  enforce this. Do not silence them in library code.
- No `unsafe` in `crates/arrow-dicom`.
- Error messages contain tags and offsets, never element values: those are
  patient data.
- Never commit DICOM files. Tests build their own bytes or use those in pydicom.
- A new rule or fix needs a test that fails without it.
- A changed column or option has to be changed in all of these: `batch.rs`,
  `arrow_dicom.h`, `arrow_dicom.hpp`, `_native.pyi`, `__init__.py`, `llms.txt`,
  `README.md` and `docs/ARCHITECTURE.md`.

## Workflow

Every change starts from an issue and goes through a pull request whose
description says `Closes #<issue>`. Do not push to `main`. Do not merge, tag or
release unless the maintainer has approved that pull request or release.
