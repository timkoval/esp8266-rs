#![no_std]
//! Safe station and SoftAP control for the ESP8266 NONOS SDK.

use esp8266_nonos_sys::ets::ets_delay_us;
use esp8266_nonos_sys::wifi as sys;
use esp8266_nonos_sys::wifi::{
    ip_info, ipv4_addr, softap_config, station_config, wifi_fast_scan_threshold_t,
};

pub const DEFAULT_SOFTAP_SSID: &str = "esp-relay-setup";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WifiMode {
    Off,
    Station,
    SoftAp,
    StationAp,
}

impl WifiMode {
    pub const fn raw(self) -> u8 {
        match self {
            WifiMode::Off => sys::NULL_MODE,
            WifiMode::Station => sys::STATION_MODE,
            WifiMode::SoftAp => sys::SOFTAP_MODE,
            WifiMode::StationAp => sys::STATIONAP_MODE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinError {
    SsidNotFound,
    WrongPassword,
    ConnectFailed,
    Timeout,
    Radio,
}

impl JoinError {
    pub const fn message(self) -> &'static str {
        match self {
            JoinError::SsidNotFound => "ssid not found",
            JoinError::WrongPassword => "wrong password",
            JoinError::ConnectFailed => "connect failed",
            JoinError::Timeout => "join timeout",
            JoinError::Radio => "wifi unavailable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WifiError {
    Radio,
    InvalidSsid,
    InvalidPassword,
}

pub trait Radio {
    fn set_mode(&mut self, mode: WifiMode) -> bool;
    fn set_station_config(&mut self, ssid: &[u8], password: &[u8]) -> bool;
    fn connect(&mut self) -> bool;
    fn disconnect(&mut self) -> bool;
    fn connect_status(&self) -> u32;
    fn start_dhcp(&mut self) -> bool;
    fn stop_dhcp(&mut self) -> bool;
    fn set_softap_config(&mut self, ssid: &[u8], password: &[u8]) -> bool;
    fn start_dhcps(&mut self) -> bool;
    fn stop_dhcps(&mut self) -> bool;
    fn station_ip(&mut self) -> Option<[u8; 4]>;
    fn notify_station_ip(&mut self, _ip: [u8; 4], _mask: [u8; 4], _gw: [u8; 4]) {}
    fn delay_ms(&mut self, ms: u32);
}

pub struct Wifi<B: Radio> {
    radio: B,
    mode: WifiMode,
}

impl<B: Radio> Wifi<B> {
    pub fn new(radio: B) -> Self {
        Self {
            radio,
            mode: WifiMode::Off,
        }
    }

    fn ensure_mode(&mut self, mode: WifiMode) -> bool {
        if self.mode == mode {
            return true;
        }
        if self.radio.set_mode(mode) {
            self.mode = mode;
            true
        } else {
            false
        }
    }

    pub fn radio(&self) -> &B {
        &self.radio
    }

    pub fn radio_mut(&mut self) -> &mut B {
        &mut self.radio
    }

    pub fn start_softap(&mut self, ssid: &str, password: &str) -> Result<(), WifiError> {
        let ssid = ssid.as_bytes();
        let password = password.as_bytes();
        if ssid.is_empty() || ssid.len() > 32 {
            return Err(WifiError::InvalidSsid);
        }
        if password.len() > 64 {
            return Err(WifiError::InvalidPassword);
        }
        // Keep the station interface alive alongside the setup AP so a later
        // /setup only configures and connects the station without switching
        // opmode (which would restart the SoftAP and drop the HTTP client).
        if !self.ensure_mode(WifiMode::StationAp) {
            return Err(WifiError::Radio);
        }
        if !self.radio.set_softap_config(ssid, password) {
            return Err(WifiError::Radio);
        }
        let _ = self.radio.start_dhcps();
        Ok(())
    }

    /// Start associating as a station. The caller polls [`Self::join_progress`].
    pub fn begin_join(
        &mut self,
        ssid: &str,
        password: &str,
        keep_ap: bool,
    ) -> Result<(), JoinError> {
        let ssid = ssid.as_bytes();
        let password = password.as_bytes();
        if ssid.is_empty() || ssid.len() > 32 {
            return Err(JoinError::SsidNotFound);
        }
        if password.len() > 64 {
            return Err(JoinError::WrongPassword);
        }
        let mode = if keep_ap {
            WifiMode::StationAp
        } else {
            WifiMode::Station
        };
        if !self.ensure_mode(mode) {
            return Err(JoinError::Radio);
        }
        if !self.radio.set_station_config(ssid, password) {
            return Err(JoinError::Radio);
        }
        if !self.radio.connect() {
            return Err(JoinError::Radio);
        }
        let _ = self.radio.start_dhcp();
        Ok(())
    }

    /// Check association progress once.
    pub fn join_progress(&mut self) -> Option<Result<[u8; 4], JoinError>> {
        match self.radio.connect_status() {
            sys::STATION_GOT_IP => Some(self.radio.station_ip().ok_or(JoinError::Radio)),
            sys::STATION_WRONG_PASSWORD => Some(Err(JoinError::WrongPassword)),
            sys::STATION_NO_AP_FOUND => Some(Err(JoinError::SsidNotFound)),
            sys::STATION_CONNECT_FAIL => Some(Err(JoinError::ConnectFailed)),
            _ => None,
        }
    }

    /// Associate as a station while keeping an existing SoftAP up.
    pub fn join(
        &mut self,
        ssid: &str,
        password: &str,
        keep_ap: bool,
        timeout_ms: u32,
    ) -> Result<[u8; 4], JoinError> {
        self.begin_join(ssid, password, keep_ap)?;
        let mut elapsed = 0u32;
        loop {
            if let Some(result) = self.join_progress() {
                if result.is_err() {
                    let _ = self.radio.stop_dhcp();
                }
                return result;
            }
            if elapsed >= timeout_ms {
                let _ = self.radio.stop_dhcp();
                return Err(JoinError::Timeout);
            }
            self.radio.delay_ms(100);
            elapsed = elapsed.saturating_add(100);
        }
    }

    pub fn disconnect(&mut self) {
        let _ = self.radio.disconnect();
        let _ = self.radio.stop_dhcp();
    }

    pub fn stop_softap(&mut self) {
        let _ = self.radio.stop_dhcps();
        let _ = self.ensure_mode(WifiMode::Station);
    }

    pub fn notify_station_ip(&mut self, ip: [u8; 4], mask: [u8; 4], gw: [u8; 4]) {
        self.radio.notify_station_ip(ip, mask, gw);
    }
}

extern "C" {
    fn system_station_got_ip_set(
        ip: *mut ipv4_addr,
        mask: *mut ipv4_addr,
        gw: *mut ipv4_addr,
    ) -> i32;
}

pub struct SdkRadio;

impl Radio for SdkRadio {
    fn set_mode(&mut self, mode: WifiMode) -> bool {
        unsafe { sys::wifi_set_opmode_current(mode.raw()) }
    }

    fn set_station_config(&mut self, ssid: &[u8], password: &[u8]) -> bool {
        let mut conf: station_config = unsafe { core::mem::zeroed() };
        let ssid_len = ssid.len().min(32);
        conf.ssid[..ssid_len].copy_from_slice(&ssid[..ssid_len]);
        let pass_len = password.len().min(64);
        conf.password[..pass_len].copy_from_slice(&password[..pass_len]);
        conf.threshold = wifi_fast_scan_threshold_t {
            rssi: -127,
            authmode: if pass_len == 0 {
                sys::AUTH_OPEN
            } else {
                sys::AUTH_WPA_WPA2_PSK
            },
        };
        conf.open_and_wep_mode_disable = pass_len != 0;
        conf.all_channel_scan = true;
        unsafe { sys::wifi_station_set_config_current(&mut conf) }
    }

    fn connect(&mut self) -> bool {
        unsafe { sys::wifi_station_connect() }
    }

    fn disconnect(&mut self) -> bool {
        unsafe { sys::wifi_station_disconnect() }
    }

    fn connect_status(&self) -> u32 {
        unsafe { sys::wifi_station_get_connect_status() }
    }

    fn start_dhcp(&mut self) -> bool {
        unsafe { sys::wifi_station_dhcpc_start() }
    }

    fn stop_dhcp(&mut self) -> bool {
        unsafe { sys::wifi_station_dhcpc_stop() }
    }

    fn set_softap_config(&mut self, ssid: &[u8], password: &[u8]) -> bool {
        let mut conf: softap_config = unsafe { core::mem::zeroed() };
        let ssid_len = ssid.len().min(32);
        conf.ssid[..ssid_len].copy_from_slice(&ssid[..ssid_len]);
        conf.ssid_len = ssid_len as u8;
        let pass_len = password.len().min(64);
        conf.password[..pass_len].copy_from_slice(&password[..pass_len]);
        conf.channel = 1;
        conf.authmode = if pass_len == 0 {
            sys::AUTH_OPEN
        } else {
            sys::AUTH_WPA2_PSK
        };
        conf.ssid_hidden = 0;
        conf.max_connection = 4;
        conf.beacon_interval = 100;
        unsafe { sys::wifi_softap_set_config_current(&mut conf) }
    }

    fn start_dhcps(&mut self) -> bool {
        unsafe { sys::wifi_softap_dhcps_start() }
    }

    fn stop_dhcps(&mut self) -> bool {
        unsafe { sys::wifi_softap_dhcps_stop() }
    }

    fn station_ip(&mut self) -> Option<[u8; 4]> {
        let mut info: ip_info = unsafe { core::mem::zeroed() };
        if unsafe { sys::wifi_get_ip_info(sys::STATION_IF, &mut info) } {
            Some(info.ip.addr.to_ne_bytes())
        } else {
            None
        }
    }

    fn notify_station_ip(&mut self, ip: [u8; 4], mask: [u8; 4], gw: [u8; 4]) {
        let mut ip = ipv4_addr {
            addr: u32::from_ne_bytes(ip),
        };
        let mut mask = ipv4_addr {
            addr: u32::from_ne_bytes(mask),
        };
        let mut gw = ipv4_addr {
            addr: u32::from_ne_bytes(gw),
        };
        unsafe {
            let _ = system_station_got_ip_set(&mut ip, &mut mask, &mut gw);
        }
    }

    fn delay_ms(&mut self, ms: u32) {
        unsafe { ets_delay_us(ms.saturating_mul(1000)) };
    }
}

/// Optional hook for the lwIP shim: call after smoltcp DHCP configures the
/// station address so the SDK raises its got-IP event.
pub fn notify_station_got_ip(ip: [u8; 4], mask: [u8; 4], gw: [u8; 4]) {
    let mut ip = ipv4_addr {
        addr: u32::from_ne_bytes(ip),
    };
    let mut mask = ipv4_addr {
        addr: u32::from_ne_bytes(mask),
    };
    let mut gw = ipv4_addr {
        addr: u32::from_ne_bytes(gw),
    };
    unsafe {
        let _ = system_station_got_ip_set(&mut ip, &mut mask, &mut gw);
    }
}
