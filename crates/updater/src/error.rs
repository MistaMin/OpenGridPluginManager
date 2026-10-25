use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// Could not connect, TLS failed, or the response was cut off.
    Transport(String),
    /// The service answered with an error status.
    Status { code: u16, message: String },
    /// Anonymous GitHub limit reached. `reset_at` is a Unix time when the limit resets, if given.
    RateLimited { reset_at: Option<u64> },
    Json(String),
    Io(String),
    /// A downloaded file does not match the digest the release gives for it. The file is removed.
    Checksum { expected: String, actual: String },
    /// The repository name is not `owner/name`.
    BadRepo(String),
    /// The release is missing something the operation needs, such as a manifest asset.
    Missing(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Transport(e) => write!(f, "network error: {e}"),
            Error::Status { code, message } => write!(f, "GitHub answered {code}: {message}"),
            Error::RateLimited { reset_at: Some(t) } => write!(f, "GitHub rate limit reached; resets at Unix time {t}"),
            Error::RateLimited { reset_at: None } => write!(f, "GitHub rate limit reached"),
            Error::Json(e) => write!(f, "unexpected response: {e}"),
            Error::Io(e) => write!(f, "file error: {e}"),
            Error::Checksum { expected, actual } => write!(f, "download failed its checksum (expected {expected}, got {actual})"),
            Error::BadRepo(r) => write!(f, "{r:?} is not owner/name"),
            Error::Missing(what) => write!(f, "release has no {what}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e.to_string())
    }
}
