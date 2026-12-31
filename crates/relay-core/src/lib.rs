#![no_std]
//! Provisioning and relay HTTP API shared by the ESP8266 firmware and the
//! host simulator.

pub mod app;
pub mod config;
pub mod json;

pub use app::{JoinError, Mode, Platform, PlatformError, RelayApp, SetupBegin};
pub use config::{ConfigError, DeviceConfig, DEFAULT_UART_BAUD, MAX_CONFIG_BYTES};
pub use json::{parse_setup, SetupInput, SetupJsonError};
