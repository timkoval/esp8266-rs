#![no_std]
#![allow(non_camel_case_types)]
//! Raw FFI bindings for the Espressif ESP8266 NONOS SDK 3.0.5.
//!
//! Only the symbols needed by the Rust layers above the SDK are declared.
//! Layouts were measured against the SDK headers compiled with
//! `xtensa-lx106-elf-gcc -DNONOSDK305=1 -DLWIP_OPEN_SRC`; see
//! `docs/sdk-305-abi.md`.

pub mod console;
pub mod ets;
pub mod flash;
pub mod mem;
pub mod system;
pub mod wifi;
