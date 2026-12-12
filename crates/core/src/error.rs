use std::path::PathBuf;

/// Crate error type. Most fallible paths return `anyhow::Result` for context, but
/// public API boundaries use this for stable, matchable failure classes.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("configuration error: {0}")]
    Config(String),

    #[error("invalid state: {0}")]
    State(String),

    #[error("approval gate refused execution: {0}")]
    ApprovalRequired(String),

    #[error("unsafe path: {0}")]
    UnsafePath(String),

    #[error("source file changed since analysis: {0}")]
    SourceChanged(String),

    #[error("cross-device transfer failed: {0}")]
    Transfer(String),

    #[error("rollback failed: {0}")]
    Rollback(String),

    #[error("i/o error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl Error {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Error::Io {
            path: path.into(),
            source,
        }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

pub fn io_err(path: impl Into<PathBuf>) -> impl FnOnce(std::io::Error) -> Error {
    let path = path.into();
    move |source| Error::Io { path, source }
}
