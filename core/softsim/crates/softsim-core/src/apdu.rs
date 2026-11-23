use crate::error::ApduError;

pub use iso7816::{Instruction, Status};

pub const MAX_COMMAND_DATA: usize = 256;

pub type Command = iso7816::Command<MAX_COMMAND_DATA>;

pub fn parse_command(bytes: &[u8]) -> Result<Command, ApduError> {
    Command::try_from(bytes).map_err(ApduError::from)
}

#[inline]
pub fn parse_command_apdu(bytes: &[u8]) -> Result<Command, ApduError> {
    parse_command(bytes)
}

pub fn response(data: &[u8], status: Status) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 2);
    out.extend_from_slice(data);
    out.extend_from_slice(&<[u8; 2]>::from(status));
    out
}

pub fn status(status: Status) -> Vec<u8> {
    response(&[], status)
}

pub fn sw(sw1: u8, sw2: u8) -> Vec<u8> {
    status(Status::from_u16(u16::from_be_bytes([sw1, sw2])))
}
