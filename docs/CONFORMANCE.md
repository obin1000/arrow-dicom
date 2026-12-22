# DICOM conformance

arrow-dicom does not support the whole DICOM standard. It reads the structure of
most DICOM files, and interprets part of their content. This page lists what it
does and does not do. It is not a DICOM Conformance Statement as defined in PS3.2.

When something is not supported, one of these happens:

- **Refused**: the file gives an error, and no rows.
- **Bytes only**: the element has its row with the stored bytes in `value`, but
  they are not interpreted.
- **Not checked**: the library does not notice. This is where you need to be
  careful.

## File structure (PS3.5, PS3.10)

| Part | Support |
|---|---|
| Preamble, `DICM` marker, file meta group | Required. [Tolerant mode](ARCHITECTURE.md#tolerant-mode) accepts some deviations |
| Explicit and implicit VR, little and big endian | Supported |
| Nested sequences, defined and undefined length | Supported, up to 63 levels deep |
| `UN` elements of undefined length | Supported, read as sequences |
| Private elements | Supported. In implicit VR files their type is unknown, so bytes only |
| Standard elements stored as `UN` | Bytes only ([#17](https://github.com/obin1000/arrow-dicom/issues/17)) |
| DICOMDIR | Read as an ordinary file. Its records are not linked to the files they name |

## Transfer syntaxes (PS3.5, PS3.6)

| Transfer syntax | Data elements | Pixel data |
|---|---|---|
| Implicit VR Little Endian, Explicit VR Little Endian, Explicit VR Big Endian | Supported | Stored bytes, in little endian |
| Encapsulated: JPEG, JPEG-LS, JPEG 2000, HTJ2K, RLE, MPEG2, H.264, H.265, encapsulated uncompressed | Supported | Stored fragments, not decoded |
| JPIP Referenced (without deflate) | Supported | Not in the file. The file has a URL, which is not followed |
| Private transfer syntaxes | Refused ([#18](https://github.com/obin1000/arrow-dicom/issues/18)) | |

These transfer syntaxes in the standard are refused:

| UID | Name |
|---|---|
| `1.2.840.10008.1.2.1.99` | Deflated Explicit VR Little Endian ([#8](https://github.com/obin1000/arrow-dicom/issues/8)) |
| `1.2.840.10008.1.2.4.95` | JPIP Referenced Deflate |
| `1.2.840.10008.1.2.4.205` | JPIP HTJ2K Referenced Deflate |
| `1.2.840.10008.1.2.6.1` | RFC 2557 MIME encapsulation (retired) |
| `1.2.840.10008.1.2.6.2` | XML Encoding (retired) |
| `1.2.840.10008.1.20` | Papyrus 3 Implicit VR Little Endian (retired) |

## Values (PS3.5)

| Part | Support |
|---|---|
| Text in ASCII, Latin-1 (ISO_IR 100) and UTF-8 (ISO_IR 192) | Decoded |
| Text in other character sets | Decoded if it is plain ASCII. Otherwise bytes only, and `text_status` says so ([#7](https://github.com/obin1000/arrow-dicom/issues/7)) |
| Binary numbers (`US`, `SS`, `UL`, `SL`, `FL`, `FD` and similar) | Bytes only, in little endian ([#5](https://github.com/obin1000/arrow-dicom/issues/5)) |
| Dates, times and numbers stored as text (`DA`, `TM`, `DT`, `IS`, `DS`) | Text, not converted ([#5](https://github.com/obin1000/arrow-dicom/issues/5)) |
| Several values in one element | One string with backslashes, not split |
| Format and maximum length of values | Not checked. An invalid date is returned as it is |

## Images and other bulk data (PS3.3, PS3.5)

| Part | Support |
|---|---|
| Uncompressed pixel data | Bytes only. Shape them with Rows, Columns, Bits Allocated and so on ([#9](https://github.com/obin1000/arrow-dicom/issues/9)) |
| Compressed pixel data | Bytes only, one row per fragment ([#9](https://github.com/obin1000/arrow-dicom/issues/9)) |
| Frames of compressed pixel data | Not joined. **A fragment is not always a whole frame** ([#16](https://github.com/obin1000/arrow-dicom/issues/16)) |
| Rescaling, windowing, colour conversion | Not supported |
| Overlays and waveforms | Bytes only ([#19](https://github.com/obin1000/arrow-dicom/issues/19)) |
| Colour tables, ICC profiles, encapsulated documents | Bytes only |

Pixel data is included only on request. All other bulk data always is.

## Meaning of the content (PS3.3, PS3.4, PS3.16)

| Part | Support |
|---|---|
| Required attributes per type of image (IODs and modules) | **Not checked.** A file without Patient ID is read without a warning |
| Attributes that contradict each other, such as Rows and the size of the pixel data | **Not checked** |
| Structured reports, segmentations, radiotherapy objects | Read as nested elements. Their meaning is not interpreted |
| Dictionary of private elements | Not supported. `keyword` is null |

## Outside the scope

Writing or changing files, de-identification (PS3.15), networking (PS3.7, PS3.8),
DICOMweb (PS3.18), the JSON and XML forms of DICOM, and printing.

## How this page is checked

A test creates a file for every transfer syntax known to pydicom, and compares what
the reader refuses with the table above. The rest of this page is kept up to date by
hand. How the reading itself is tested is described in
[ARCHITECTURE.md](ARCHITECTURE.md#how-correctness-is-checked).
