#![no_std]
//! ESP8266 NONOS SDK 3.0.5 runtime helpers.

pub mod boot;
pub mod flash;
pub mod heap;
pub mod uart;

pub use boot::{partition_table, PartitionItem};
pub use flash::{FlashError, SdkFlash};
pub use heap::SdkAllocator;
pub use uart::{Uart0, Uart1};
