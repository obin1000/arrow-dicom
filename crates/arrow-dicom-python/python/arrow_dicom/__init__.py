"""DICOM reader that produces Apache Arrow data."""

from __future__ import annotations

import os
from collections.abc import Iterable, Mapping
from typing import Literal

from . import _native
from ._native import ArrowStream, __version__

__all__ = ["ArrowStream", "__version__", "read_attributes", "read_elements"]

Paths = str | os.PathLike[str] | Iterable[str | os.PathLike[str]]


def read_attributes(
    paths: Paths,
    columns: Iterable[str] | Mapping[str, str],
    *,
    tolerant: bool = False,
    errors: Literal["raise", "report"] = "raise",
) -> ArrowStream:
    """Read chosen attributes of one or more DICOM files, one row per file.

    The result can be consumed once by any library that supports the Arrow
    PyCapsule interface::

        table = pyarrow.table(arrow_dicom.read_attributes(paths, ["PatientID", "Rows"]))

    Request an attribute by keyword (``"PatientID"``), by tag (``"00100020"``), or
    inside an item of a sequence
    (``"ReferencedImageSequence[0].ReferencedSOPInstanceUID"``). A mapping from
    name to attribute chooses the names of the columns. A request that cannot
    work raises a ``ValueError``.

    The type of a column follows from the DICOM dictionary, never from the files.
    Attributes that may have several values become lists. A value that does not
    fit its type exactly is null, with the reason in the ``issues`` column. A null
    without a reason means that the attribute is absent or empty.

    Files are opened while the stream is consumed. The first file that cannot be
    read raises an error that names it. With ``errors="report"``, such a file gets
    a row with only ``file`` and ``error`` instead, and reading goes on.

    With ``tolerant=True``, a fixed set of deviations from the standard is
    accepted. Those that concern the file as a whole or a requested attribute are
    listed in ``issues``. A duplicated attribute is null.
    """
    if errors not in ("raise", "report"):
        raise ValueError(f"errors must be 'raise' or 'report', not {errors!r}")
    if isinstance(columns, str):
        columns = [columns]
    pairs = columns.items() if isinstance(columns, Mapping) else ((c, c) for c in columns)
    return _native.read_attributes(_as_list(paths), list(pairs), tolerant, errors == "report")


def read_elements(
    paths: Paths,
    *,
    include_pixel_data: bool = False,
    tolerant: bool = False,
) -> ArrowStream:
    """Read all data elements of one or more DICOM files, one row per element.

    The result can be consumed once by any library that supports the Arrow
    PyCapsule interface::

        table = pyarrow.table(arrow_dicom.read_elements("image.dcm"))
        frame = polars.DataFrame(arrow_dicom.read_elements(["a.dcm", "b.dcm"]))

    Files are opened while the stream is consumed. The first file that cannot
    be read raises an error that names it. Files are never skipped.

    Files that break the standard are refused. With ``tolerant=True``, a fixed
    set of deviations is accepted instead, such as odd lengths and duplicate
    tags. Each one is recorded in the ``deviations`` column, which is null for
    elements without any. Truncated files are refused either way.
    """
    return _native.read_elements(_as_list(paths), include_pixel_data, tolerant)


def _as_list(paths: Paths) -> list[str]:
    if isinstance(paths, (str, os.PathLike)):
        paths = [paths]
    return [os.fspath(p) for p in paths]
