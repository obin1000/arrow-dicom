"""DICOM reader that produces Apache Arrow data."""

from __future__ import annotations

import os
from collections.abc import Iterable

from ._native import ElementStream, __version__, read_files

__all__ = ["ElementStream", "__version__", "read"]


def read(
    paths: str | os.PathLike[str] | Iterable[str | os.PathLike[str]],
    *,
    include_pixel_data: bool = False,
    tolerant: bool = False,
) -> ElementStream:
    """Read the data elements of one or more DICOM files, one row per element.

    The result can be consumed once by any library that supports the Arrow
    PyCapsule interface::

        table = pyarrow.table(arrow_dicom.read("image.dcm"))
        frame = polars.DataFrame(arrow_dicom.read(["a.dcm", "b.dcm"]))

    Files are opened while the stream is consumed. The first file that cannot
    be read raises an error that names it. Files are never skipped.

    Files that break the standard are refused. With ``tolerant=True``, a fixed
    set of deviations is accepted instead, such as odd lengths and duplicate
    tags. Each one is recorded in the ``deviations`` column, which is null for
    elements without any. Truncated files are refused either way.
    """
    if isinstance(paths, (str, os.PathLike)):
        paths = [paths]
    return read_files([os.fspath(p) for p in paths], include_pixel_data, tolerant)
