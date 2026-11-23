use core::fmt;

pub use iso7816::command::FromSliceError as ParseError;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApduError {
    Parse(ParseError),
}

impl From<ParseError> for ApduError {
    fn from(error: ParseError) -> Self {
        Self::Parse(error)
    }
}

impl fmt::Display for ApduError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(error) => write!(formatter, "invalid command APDU: {error:?}"),
        }
    }
}

impl std::error::Error for ApduError {}
