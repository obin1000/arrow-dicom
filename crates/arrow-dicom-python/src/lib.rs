//! Python bindings for `arrow-dicom`, exposed as `arrow_dicom._native`.

use std::path::PathBuf;
use std::sync::Mutex;

use arrow_array::ffi_stream::FFI_ArrowArrayStream;
use arrow_dicom::{ElementReader, ReadOptions, element_schema};
use arrow_schema::ffi::FFI_ArrowSchema;
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyCapsule;

/// Stream of Arrow record batches with one row per data element.
///
/// It can be consumed once, by anything that supports the Arrow PyCapsule
/// interface, such as `pyarrow.table(stream)` or `polars.DataFrame(stream)`.
#[pyclass(module = "arrow_dicom", frozen)]
struct ElementStream(Mutex<Option<ElementReader>>);

#[pymethods]
impl ElementStream {
    #[pyo3(signature = (requested_schema=None))]
    fn __arrow_c_stream__<'py>(
        &self,
        py: Python<'py>,
        requested_schema: Option<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyCapsule>> {
        // The protocol allows ignoring this: consumers must check the schema.
        let _ = requested_schema;
        let reader = self.0.lock().map_err(|e| PyRuntimeError::new_err(e.to_string()))?.take();
        let reader =
            reader.ok_or_else(|| PyValueError::new_err("this stream has already been consumed"))?;
        let stream = FFI_ArrowArrayStream::new(Box::new(reader));
        PyCapsule::new_with_value(py, stream, c"arrow_array_stream")
    }

    fn __arrow_c_schema__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyCapsule>> {
        let schema = FFI_ArrowSchema::try_from(element_schema().as_ref())
            .map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
        PyCapsule::new_with_value(py, schema, c"arrow_schema")
    }
}

#[pyfunction]
fn read_files(paths: Vec<PathBuf>, include_pixel_data: bool, tolerant: bool) -> ElementStream {
    let options =
        ReadOptions::default().with_pixel_data(include_pixel_data).with_tolerant(tolerant);
    ElementStream(Mutex::new(Some(ElementReader::new(paths, options))))
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_class::<ElementStream>()?;
    m.add_function(wrap_pyfunction!(read_files, m)?)
}
