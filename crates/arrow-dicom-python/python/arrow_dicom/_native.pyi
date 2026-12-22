from collections.abc import Sequence

__version__: str

class ArrowStream:
    def __arrow_c_stream__(self, requested_schema: object | None = None) -> object: ...
    def __arrow_c_schema__(self) -> object: ...

def read_elements(
    paths: Sequence[str], include_pixel_data: bool, tolerant: bool
) -> ArrowStream: ...
def read_attributes(
    paths: Sequence[str],
    columns: Sequence[tuple[str, str]],
    tolerant: bool,
    report_errors: bool,
) -> ArrowStream: ...
