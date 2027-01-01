#![no_std]
//! Shared message schema and UART framing for the ESP8266 relay.
//!
//! Messages are serialized with `postcard`. On the UART wire each postcard
//! payload is followed by a CRC-16/XMODEM, COBS-encoded, and terminated by a
//! single `0x00` byte.

pub mod frame;
pub mod message;

pub use frame::{
    crc16_xmodem, decode_frame, encode_frame, FrameDecoder, FrameError, MAX_FRAME, MAX_PAYLOAD,
};
pub use message::{
    decode_message, decode_message_frame, encode_message, encode_message_frame, Command, Envelope,
    ProtocolError, Slide, MAX_SLIDES, MAX_SLIDE_LINE, PROTOCOL_VERSION,
};
