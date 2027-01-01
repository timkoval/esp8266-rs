use heapless::{String, Vec};
use serde::{Deserialize, Serialize};

use crate::frame::{decode_frame, encode_frame, FrameError, MAX_PAYLOAD};

pub const PROTOCOL_VERSION: u8 = 1;
pub const MAX_TEXT: usize = 64;
pub const MAX_RAW: usize = 128;
pub const MAX_SLIDES: usize = 6;
pub const MAX_SLIDE_LINE: usize = 16;
/// One centered two-line slide shown for `hold_ms` before advancing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slide {
    pub top: String<MAX_SLIDE_LINE>,
    pub bottom: String<MAX_SLIDE_LINE>,
    pub hold_ms: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Ping,
    SetPin {
        pin: u8,
        high: bool,
    },
    SetPwm {
        pin: u8,
        duty: u8,
    },
    Text(String<MAX_TEXT>),
    RawBytes(Vec<u8, MAX_RAW>),
    Slides {
        slides: Vec<Slide, MAX_SLIDES>,
        repeat: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    pub version: u8,
    pub seq: u16,
    pub payload: Command,
}

#[derive(Debug)]
pub enum ProtocolError {
    Postcard(postcard::Error),
    Frame(FrameError),
    VersionMismatch { got: u8, expected: u8 },
    BufferTooSmall,
}

impl From<FrameError> for ProtocolError {
    fn from(e: FrameError) -> Self {
        ProtocolError::Frame(e)
    }
}

pub fn encode_message(envelope: &Envelope, out: &mut [u8]) -> Result<usize, ProtocolError> {
    let written = postcard::to_slice(envelope, out).map_err(ProtocolError::Postcard)?;
    Ok(written.len())
}

pub fn decode_message(bytes: &[u8]) -> Result<Envelope, ProtocolError> {
    let envelope: Envelope = postcard::from_bytes(bytes).map_err(ProtocolError::Postcard)?;
    if envelope.version != PROTOCOL_VERSION {
        return Err(ProtocolError::VersionMismatch {
            got: envelope.version,
            expected: PROTOCOL_VERSION,
        });
    }
    Ok(envelope)
}

/// Serialize `envelope` with postcard and wrap the bytes in a UART frame.
pub fn encode_message_frame(envelope: &Envelope, out: &mut [u8]) -> Result<usize, ProtocolError> {
    let mut scratch = [0u8; MAX_PAYLOAD];
    let len = encode_message(envelope, &mut scratch)?;
    Ok(encode_frame(&scratch[..len], out)?)
}

/// Decode a UART frame (with optional trailing delimiter) into an envelope.
pub fn decode_message_frame(frame: &[u8]) -> Result<Envelope, ProtocolError> {
    let mut scratch = [0u8; MAX_PAYLOAD];
    let len = decode_frame(frame, &mut scratch)?;
    decode_message(&scratch[..len])
}
