use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum EsimError {
    #[error("truncated {0}")]
    Truncated(&'static str),
    #[error("invalid BER length")]
    BadLength,
    #[error("invalid activation code: {0}")]
    ActivationCode(String),
    #[error("unsupported profile element tag 0x{0:02x}")]
    UnsupportedElement(u32),
    #[error("profile structure: {0}")]
    Structure(String),
    #[error("I/O: {0}")]
    Io(String),
}

impl From<std::io::Error> for EsimError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}
