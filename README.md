# arrow-dicom

A DICOM reader, strict by default, that turns files into [Apache Arrow](https://arrow.apache.org)
data, usable from Rust, C, C++ and Python.

**Status: early.** It lists every data element of a file with its original
bytes. It does not decode pixels or provide typed numeric and date columns yet.
It has not been validated for clinical use. If it becomes part of a medical
device, it and its dependencies must go through that device's own process (for
example as SOUP under IEC 62304).

Priorities, in order: never return wrong data, never lose data silently, then
performance.

```python
import arrow_dicom, polars as pl

df = pl.DataFrame(arrow_dicom.read(["a.dcm", "b.dcm"]))
df.filter(pl.col("keyword") == "PatientName").select("file", "text")
```

```rust
let batches = arrow_dicom::read_file("a.dcm", arrow_dicom::ReadOptions::default())?;
```

```cpp
arrow_dicom::ElementReader reader({"a.dcm", "b.dcm"});
auto arrow_reader = arrow::ImportRecordBatchReader(reader.stream());
```

### Files that break the standard

They are refused, with the reason and the position in the file. Tolerant mode
accepts a fixed set of deviations instead and records each one in the
`deviations` column:

```python
df = pl.DataFrame(arrow_dicom.read("old-scanner.dcm", tolerant=True))
df.filter(pl.col("deviations").is_not_null()).select("path", "deviations")
```

In Rust use `ReadOptions::default().with_tolerant(true)`, in C the flag
`ARROW_DICOM_TOLERANT`, and in C++ `ReadOptions::tolerant`. The accepted
deviations are listed in [ARCHITECTURE.md](docs/ARCHITECTURE.md#tolerant-mode).
Truncated files are refused in both modes.

The output contains patient data, as the input does. Nothing is de-identified.

## Layout

| Path | Contents |
|---|---|
| `crates/arrow-dicom` | The reader. No `unsafe` code. |
| `crates/arrow-dicom-capi` | C header, C++ header, and a CMake project |
| `crates/arrow-dicom-python` | Python package, built with maturin |
| `fuzz` | Fuzz target for `cargo fuzz` |
| `docs/ARCHITECTURE.md` | Schema, design decisions, known limits |
| `docs/LANDSCAPE.md` | Related projects and where this one fits |

## Development

Rust and C or C++:

```sh
cargo test
cargo clippy --workspace --all-targets -- -D warnings
cargo bench -p arrow-dicom

cmake -S crates/arrow-dicom-capi -B build
cmake --build build --config Release
ctest --test-dir build -C Release
```

Python, from `crates/arrow-dicom-python`:

```sh
uv run pytest
```

Fuzzing needs a nightly toolchain and `cargo install cargo-fuzz`:

```sh
cargo +nightly fuzz run read
```

On Windows, keep the repository in a short path. The linker fails with
`LNK1104` when build paths exceed 260 characters.

Never commit DICOM files. Tests build their own, or use those in pydicom.
