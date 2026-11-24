use std::fmt;

/// Stable error codes shared with the C ABI (`interfaces/control.h`).
pub const CONTROL_OK: i32 = 0;
pub const CONTROL_ERR_NULL: i32 = -1;
pub const CONTROL_ERR_BAD_ARG: i32 = -2;
pub const CONTROL_ERR_NO_FRONT: i32 = -3;
pub const CONTROL_ERR_NO_BACKEND: i32 = -4;
pub const CONTROL_ERR_NO_HOST: i32 = -5;
pub const CONTROL_ERR_STATE: i32 = -6;
pub const CONTROL_ERR_CALLBACK: i32 = -7;
pub const CONTROL_ERR_BUFFER_TOO_SMALL: i32 = -8;
pub const CONTROL_ERR_INTERNAL: i32 = -9;
pub const CONTROL_ERR_PANIC: i32 = -10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ControlError {
    Null,
    BadArgument(&'static str),
    NoFront,
    NoBackend,
    NoHost,
    State(&'static str),
    Callback(i32),
    BufferTooSmall { required: usize },
    Internal(&'static str),
}

impl ControlError {
    pub fn code(&self) -> i32 {
        match self {
            Self::Null => CONTROL_ERR_NULL,
            Self::BadArgument(_) => CONTROL_ERR_BAD_ARG,
            Self::NoFront => CONTROL_ERR_NO_FRONT,
            Self::NoBackend => CONTROL_ERR_NO_BACKEND,
            Self::NoHost => CONTROL_ERR_NO_HOST,
            Self::State(_) => CONTROL_ERR_STATE,
            Self::Callback(_) => CONTROL_ERR_CALLBACK,
            Self::BufferTooSmall { .. } => CONTROL_ERR_BUFFER_TOO_SMALL,
            Self::Internal(_) => CONTROL_ERR_INTERNAL,
        }
    }
}

impl fmt::Display for ControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => write!(f, "null pointer"),
            Self::BadArgument(what) => write!(f, "bad argument: {what}"),
            Self::NoFront => write!(f, "no UIM front registered"),
            Self::NoBackend => write!(f, "no card backend registered"),
            Self::NoHost => write!(f, "no host API registered"),
            Self::State(what) => write!(f, "invalid state: {what}"),
            Self::Callback(rc) => write!(f, "callback failed: {rc}"),
            Self::BufferTooSmall { required } => write!(f, "buffer too small: need {required} bytes"),
            Self::Internal(what) => write!(f, "internal error: {what}"),
        }
    }
}

impl std::error::Error for ControlError {}

pub type Result<T> = std::result::Result<T, ControlError>;
