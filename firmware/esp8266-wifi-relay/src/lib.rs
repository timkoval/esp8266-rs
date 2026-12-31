#![no_std]
//! ESP8266 relay firmware library and device platform.

#[cfg(any(target_arch = "xtensa", feature = "host-check"))]
pub mod device;

#[cfg(any(target_arch = "xtensa", feature = "host-check"))]
pub use device::{log_ap_netif_state, quiet_boot, DevicePlatform};
