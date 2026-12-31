use heapless::String;
use serde::{Deserialize, Serialize};

pub const DEFAULT_UART_BAUD: u32 = 57_600;
pub const MAX_CONFIG_BYTES: usize = 128;
pub const MIN_UART_BAUD: u32 = 9_600;
pub const MAX_UART_BAUD: u32 = 115_200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceConfig {
    pub wifi_ssid: String<32>,
    pub wifi_password: String<64>,
    pub uart_baud: u32,
}

impl Default for DeviceConfig {
    fn default() -> Self {
        Self {
            wifi_ssid: String::new(),
            wifi_password: String::new(),
            uart_baud: DEFAULT_UART_BAUD,
        }
    }
}

impl DeviceConfig {
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, ConfigError> {
        let written = postcard::to_slice(self, out).map_err(|_| ConfigError::BufferTooSmall)?;
        Ok(written.len())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ConfigError> {
        postcard::from_bytes(bytes).map_err(|_| ConfigError::Invalid)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigError {
    BufferTooSmall,
    Invalid,
}

pub fn valid_baud(baud: u32) -> bool {
    (MIN_UART_BAUD..=MAX_UART_BAUD).contains(&baud)
}
