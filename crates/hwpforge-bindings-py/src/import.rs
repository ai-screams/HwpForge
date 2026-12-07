//! Explicit imports into an HWPX document.

use pyo3::prelude::*;
use pyo3::pybacked::PyBackedBytes;
use pyo3::types::PyBytes;

use crate::errors::OrPy;
use crate::results::bytes_and_meta;

/// Imports DOCX bytes and returns the generated HWPX with its import report.
#[pyfunction]
#[pyo3(signature = (data, /))]
pub(crate) fn convert_docx<'py>(
    py: Python<'py>,
    data: PyBackedBytes,
) -> PyResult<(Bound<'py, PyBytes>, Bound<'py, PyAny>)> {
    let bytes: &[u8] = &data;
    let output = py.detach(|| hwpforge::ops::convert_docx(bytes)).or_py(py)?;
    bytes_and_meta(py, &output.bytes, &output.meta())
}
