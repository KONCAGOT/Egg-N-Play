//! Error with a code that the page turns into plain words (what happened, why, what to do next).
use serde::Serialize;
use serde_json::{Map, Value};
use std::{fmt, io, path::Path};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AppError { pub code: String, pub params: Map<String, Value>, pub detail: String }
pub type Result<T> = std::result::Result<T, AppError>;

impl AppError {
    pub fn new(code: &str) -> Self { Self { code: code.into(), params: Map::new(), detail: String::new() } }
    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self { self.params.insert(key.into(), value.into()); self }
    pub fn detail(mut self, d: impl fmt::Display) -> Self { self.detail = d.to_string(); self }
    pub fn unexpected(d: impl fmt::Display) -> Self { Self::new("unexpected").detail(d) }
    pub fn cancelled() -> Self { Self::new("cancelled") }
    pub fn is(&self, code: &str) -> bool { self.code == code }
    /// A system error about a known path. Codes follow what Node reported: full disk, file in use or no permission.
    pub fn io(e: io::Error, path: impl AsRef<Path>) -> Self {
        let full = e.kind() == io::ErrorKind::StorageFull || matches!(e.raw_os_error(), Some(39 | 112) if cfg!(windows));
        let busy = e.kind() == io::ErrorKind::PermissionDenied || matches!(e.raw_os_error(), Some(5 | 32 | 33) if cfg!(windows)) || matches!(e.raw_os_error(), Some(16) if cfg!(unix));
        if full { Self::new("diskFull").detail(e) } else if busy { Self::new("fileBusy").with("path", path.as_ref().to_string_lossy().into_owned()).detail(e) } else { Self::unexpected(format!("{e}: {}", path.as_ref().display())) }
    }
}
impl fmt::Display for AppError { fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{} {} {}", self.code, Value::Object(self.params.clone()), self.detail) } }
impl std::error::Error for AppError {}
impl From<io::Error> for AppError { fn from(e: io::Error) -> Self { Self::io(e, "") } }
/// `fs::read(p).at(p)?` keeps the path for the message.
pub trait At<T> { fn at(self, p: impl AsRef<Path>) -> Result<T>; }
impl<T> At<T> for io::Result<T> { fn at(self, p: impl AsRef<Path>) -> Result<T> { self.map_err(|e| AppError::io(e, p)) } }
