#![no_std]
//! smoltcp network stack and the lwIP 1.4 compatibility boundary for the
//! ESP8266 SDK blobs.

extern crate alloc;

pub mod device;
pub mod dhcp_server;
#[allow(non_camel_case_types, clippy::missing_safety_doc)]
pub mod lwip;
pub mod stack;

pub use device::{FrameIo, IoDevice, MAX_FRAME};
pub use smoltcp::iface::PollResult;
pub use smoltcp::socket::tcp::State as TcpState;
pub use smoltcp::time::Instant;
pub use stack::{InterfaceMode, NetStack};

static mut DEBUG_LOGGING: bool = false;

/// Enable or disable `relay: ...` diagnostics emitted by this crate.
pub fn set_debug_logging(enabled: bool) {
    unsafe { DEBUG_LOGGING = enabled };
}

pub(crate) fn debug_logging() -> bool {
    unsafe { DEBUG_LOGGING }
}
