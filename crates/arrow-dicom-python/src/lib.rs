//! Python bindings for `arrow-dicom`, exposed as `arrow_dicom._native`.

use std::path::PathBuf;
use std::sync::Mutex;

use arrow_array::RecordBatchReader;
use arrow_array::ffi_stream::FFI_ArrowArrayStream;
use arrow_dicom::{AttributeOptions, AttributeReader, Column, ElementReader, ReadOptions};
use arrow_schema::SchemaRef;
use arrow_schema::ffi::FFI_ArrowSchema;
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyCapsule;

/// Stream of Arrow record batches.
///
/// It can be consumed once, by anything that supports the Arrow PyCapsule
/// interface, such as `pyarrow.table(stream)` or `polars.DataFrame(stream)`.
#[pyclass(module = "arrow_dicom", frozen)]
struct ArrowStream {
    schema: SchemaRef,
    reader: Mutex<Option<Box<dyn RecordBatchReader + Send>>>,
}

impl ArrowStream {
    fn new(reader: impl RecordBatchReader + Send + 'static) -> Self {
        Self { schema: reader.schema(), reader: Mutex::new(Some(Box::new(reader))) }
    }
}

#[pymethods]
impl ArrowStream {
    #[pyo3(signature = (requested_schema=None))]
    fn __arrow_c_stream__<'py>(
        &self,
        py: Python<'py>,
        requested_schema: Option<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyCapsule>> {
        // The protocol allows ignoring this: consumers must check the schema.
        let _ = requested_schema;
        let reader = self.reader.lock().map_err(|e| PyRuntimeError::new_err(e.to_string()))?.take();
        let reader =
            reader.ok_or_else(|| PyValueError::new_err("this stream has already been consumed"))?;
        PyCapsule::new_with_value(py, FFI_ArrowArrayStream::new(reader), c"arrow_array_stream")
    }

    fn __arrow_c_schema__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyCapsule>> {
        let schema = FFI_ArrowSchema::try_from(self.schema.as_ref())
            .map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
        PyCapsule::new_with_value(py, schema, c"arrow_schema")
    }
}

#[pyfunction]
fn read_elements(paths: Vec<PathBuf>, include_pixel_data: bool, tolerant: bool) -> ArrowStream {
    let options =
        ReadOptions::default().with_pixel_data(include_pixel_data).with_tolerant(tolerant);
    ArrowStream::new(ElementReader::new(paths, options))
}

/// `columns` has the name and the requested attribute of each column.
#[pyfunction]
fn read_attributes(
    paths: Vec<PathBuf>,
    columns: Vec<(String, String)>,
    tolerant: bool,
    report_errors: bool,
) -> PyResult<ArrowStream> {
    let options =
        AttributeOptions::default().with_tolerant(tolerant).with_report_errors(report_errors);
    let columns: Result<Vec<_>, _> = columns
        .into_iter()
        .map(|(name, request)| Column::new(&request).map(|column| column.named(name)))
        .collect();
    columns
        .and_then(|columns| AttributeReader::new(paths, columns, options))
        .map(ArrowStream::new)
        .map_err(|e| PyValueError::new_err(e.to_string()))
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_class::<ArrowStream>()?;
    m.add_function(wrap_pyfunction!(read_elements, m)?)?;
    m.add_function(wrap_pyfunction!(read_attributes, m)?)
}
