# Landscape

Researched on 22 December 2026 with web and GitHub searches. Descriptions come
from each project's own page and have not been tested here. Private and poorly
indexed projects will have been missed.

## Conclusion

Reading DICOM is well covered. Getting DICOM metadata into tables is an active
niche of small tools, most of which write Parquet or JSON. The searches found no
maintained library that returns Arrow data in memory and serves several
languages. The closest attempt describes itself as unfinished.

## Closest projects

| Project | What it does | Difference |
|---|---|---|
| [datapythonista/dicom_reader](https://github.com/datapythonista/dicom_reader) | Rust, loads a directory of files into Arrow for Polars or pandas | Same idea, but unfinished by its own description |
| [dicom-miner](https://github.com/medcognetics/dicom-miner) | Rust command line tool on dicom-rs and arrow-rs, writes Parquet shards | A tool rather than a library. Metadata only |
| [dicom2pandas](https://github.com/cairo-lab/dicom2pandas) | Python, writes typed Parquet with nested sequences | Research tool, output is a file. Its documentation is a good guide to the problems of a wide schema |
| [DuckDB dicom extension](https://github.com/nmontesg/duck-dicom) | `read_dicom` in SQL, on top of DCMTK | Returns the contents as JSON, one row per file |
| [dicom_to_parquet](https://github.com/kyulee-jeon/dicom_to_parquet) | One row per value with a path column, as Parquet | Similar row layout, not a library |
| [Databricks Pixels](https://github.com/databricks-industry-solutions/pixels) | Loads metadata into Spark tables, using pydicom | Tied to Databricks |

## General DICOM libraries

| Project | Language | Notes |
|---|---|---|
| [pydicom](https://pydicom.github.io) | Python | The usual choice in Python. Used here to check results |
| [DCMTK](https://dcmtk.org) | C++ | Long-standing reference toolkit |
| [GDCM](https://gdcm.sourceforge.net) | C++ | Used widely for pixel decoding |
| [dicom-rs](https://github.com/Enet4/dicom-rs) | Rust | Active, MIT or Apache-2.0. Source of our data dictionary |
| [dcmnorm](https://github.com/pohcee/dcmnorm) | Rust | On dicom-rs. Bindings for Python, Node.js, Java and WebAssembly. Outputs JSON and images |
| [fastdicom](https://pypi.org/project/fastdicom/) | Rust, Python | On dicom-rs, aimed at machine learning. Seen in search results only |
| [dicomsdl](https://pypi.org/project/dicomsdl/) | C++, Python | Returns arrays. Last release seen: January 2025 |
| [fw-file-rs](https://pypi.org/project/fw-file-rs/) | Rust, Python | Reads and de-identifies headers |
| [DCMfx](https://github.com/dcmfx/dcmfx) | Rust, Gleam | AGPL |
| [nvImageCodec](https://docs.nvidia.com/cuda/nvimagecodec/samples/DICOM-pydicom.html) | C++, Python | Pixel decoding on NVIDIA GPUs |

## Why strictness and memory safety matter here

Malformed files are a real source of vulnerabilities in the C++ toolkits.
Recent examples are [CVE-2025-11266](https://nvd.nist.gov/vuln/detail/CVE-2025-11266)
(out-of-bounds write in GDCM) and
[CVE-2026-44034](https://access.redhat.com/security/cve/CVE-2026-44034)
(out-of-bounds read in DCMTK).

## Caution when searching GitHub

Several repositories created around 13 December 2026 carry the names of
well-known viewers (RadiAnt, 3D Slicer, OsiriX, Horos, Weasis, MeVisLab) and
nearly identical star counts, but come from unrelated accounts. They look like
impersonations. Do not download from them.
