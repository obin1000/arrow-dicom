use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use arrow_array::{RecordBatch, RecordBatchReader};
use arrow_schema::{ArrowError, SchemaRef};

use crate::batch::{BuildError, ReadOptions, build, element_schema};
use crate::error::Error;

/// Read one DICOM file.
///
/// No batches are returned unless the whole file parsed successfully.
pub fn read_file(path: impl AsRef<Path>, options: ReadOptions) -> Result<Vec<RecordBatch>, Error> {
    let path = path.as_ref();
    let data = load(path)?;
    build(&path.to_string_lossy(), &data, options).map_err(|e| match e {
        BuildError::Parse(source) => Error::Parse { path: path.into(), source },
        BuildError::Arrow(e) => Error::Arrow(e),
    })
}

pub(crate) fn load(path: &Path) -> Result<Vec<u8>, Error> {
    std::fs::read(path).map_err(|source| Error::Io { path: path.into(), source })
}

/// Stream of batches from a list of files, read one at a time in order.
///
/// The first file that fails ends the stream with an error naming that file.
/// Files are never skipped, and a failed file contributes no rows.
#[derive(Debug)]
pub struct ElementReader {
    paths: std::vec::IntoIter<PathBuf>,
    options: ReadOptions,
    ready: VecDeque<RecordBatch>,
}

impl ElementReader {
    /// Nothing is opened until the first batch is requested.
    pub fn new(paths: impl IntoIterator<Item = PathBuf>, options: ReadOptions) -> Self {
        let paths = paths.into_iter().collect::<Vec<_>>().into_iter();
        Self { paths, options, ready: VecDeque::new() }
    }
}

impl Iterator for ElementReader {
    type Item = Result<RecordBatch, ArrowError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(batch) = self.ready.pop_front() {
                return Some(Ok(batch));
            }
            let path = self.paths.next()?;
            // Panics must not cross the C stream interface: that aborts the host.
            let error = match catch_unwind(AssertUnwindSafe(|| read_file(&path, self.options))) {
                Ok(Ok(batches)) => {
                    self.ready = batches.into();
                    continue;
                }
                Ok(Err(error)) => ArrowError::ExternalError(Box::new(error)),
                Err(_) => ArrowError::ComputeError(format!("{}: internal error", path.display())),
            };
            self.paths = Vec::new().into_iter();
            return Some(Err(error));
        }
    }
}

impl RecordBatchReader for ElementReader {
    fn schema(&self) -> SchemaRef {
        element_schema()
    }
}
