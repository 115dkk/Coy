//! ONNX Runtime availability for local models.

use std::path::PathBuf;

/// `NoBinding` marks platforms where ONNX Runtime ships no binding (macOS Intel).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OrtRuntime {
    Library(PathBuf),
    NoBinding,
}
