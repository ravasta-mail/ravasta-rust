use std::fmt;
use std::time::Duration;

use serde::Deserialize;

/// One invalid input field (the envelope's `details`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FieldError {
    #[serde(default)]
    pub field: String,
    #[serde(default)]
    pub message: String,
}

/// Classification of an API error by HTTP status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    BadRequest,
    Authentication,
    PermissionDenied,
    NotFound,
    Conflict,
    Validation,
    RateLimit,
    Server,
    Other,
}

/// Any answer the API gave with a non-2xx status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: u16,
    /// The envelope's stable `error.code` (`unexpected_response` when the
    /// body was not the envelope).
    pub code: String,
    pub message: String,
    pub request_id: Option<String>,
    pub details: Vec<FieldError>,
    pub resource_id: Option<String>,
    /// From the `Retry-After` header, when present.
    pub retry_after: Option<Duration>,
}

impl ApiError {
    pub fn kind(&self) -> ErrorKind {
        match self.status {
            400 => ErrorKind::BadRequest,
            401 => ErrorKind::Authentication,
            403 => ErrorKind::PermissionDenied,
            404 => ErrorKind::NotFound,
            409 => ErrorKind::Conflict,
            422 => ErrorKind::Validation,
            429 => ErrorKind::RateLimit,
            500..=599 => ErrorKind::Server,
            _ => ErrorKind::Other,
        }
    }
    pub fn is_bad_request(&self) -> bool {
        self.kind() == ErrorKind::BadRequest
    }
    pub fn is_authentication(&self) -> bool {
        self.kind() == ErrorKind::Authentication
    }
    pub fn is_permission_denied(&self) -> bool {
        self.kind() == ErrorKind::PermissionDenied
    }
    pub fn is_not_found(&self) -> bool {
        self.kind() == ErrorKind::NotFound
    }
    pub fn is_conflict(&self) -> bool {
        self.kind() == ErrorKind::Conflict
    }
    pub fn is_validation(&self) -> bool {
        self.kind() == ErrorKind::Validation
    }
    pub fn is_rate_limit(&self) -> bool {
        self.kind() == ErrorKind::RateLimit
    }
    pub fn is_server(&self) -> bool {
        self.kind() == ErrorKind::Server
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ravasta: {} {}: {}",
            self.status, self.code, self.message
        )?;
        if let Some(id) = &self.request_id {
            write!(f, " (request {id})")?;
        }
        Ok(())
    }
}

impl std::error::Error for ApiError {}

/// Everything the client can fail with.
#[derive(Debug)]
pub enum Error {
    /// The API answered with a non-2xx status.
    Api(ApiError),
    /// No usable HTTP answer arrived: DNS, TCP, TLS or a timeout.
    Connection(String),
    /// A 2xx answer whose body could not be decoded.
    Decode(String),
}

impl Error {
    /// The API error, if this is one.
    pub fn as_api(&self) -> Option<&ApiError> {
        match self {
            Error::Api(e) => Some(e),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Api(e) => e.fmt(f),
            Error::Connection(m) => write!(f, "ravasta: connection failed: {m}"),
            Error::Decode(m) => write!(f, "ravasta: unexpected response body: {m}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Api(e) => Some(e),
            _ => None,
        }
    }
}

impl From<ApiError> for Error {
    fn from(e: ApiError) -> Self {
        Error::Api(e)
    }
}
