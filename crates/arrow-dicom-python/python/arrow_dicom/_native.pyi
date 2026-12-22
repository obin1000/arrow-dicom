from collections.abc import Sequence

__version__: str

class ElementStream:
    def __arrow_c_stream__(self, requested_schema: object | None = None) -> object: ...
    def __arrow_c_schema__(self) -> object: ...

def read_files(
    paths: Sequence[str], include_pixel_data: bool, tolerant: bool
) -> ElementStream: ...
