use std::collections::VecDeque;

use esp8266_nonos_sys::wifi as sys;
use esp8266_wifi::{JoinError, Radio, Wifi, WifiError, WifiMode};

struct MockRadio {
    mode: Option<WifiMode>,
    station_config: Option<(Vec<u8>, Vec<u8>)>,
    softap_config: Option<(Vec<u8>, Vec<u8>)>,
    statuses: VecDeque<u32>,
    last_status: u32,
    ip: Option<[u8; 4]>,
    delays: usize,
    dhcp_started: bool,
    dhcp_stopped: bool,
    dhcps_started: bool,
    notified: bool,
    connected: bool,
}

impl MockRadio {
    fn new(statuses: &[u32], ip: Option<[u8; 4]>) -> Self {
        Self {
            mode: None,
            station_config: None,
            softap_config: None,
            statuses: statuses.iter().copied().collect(),
            last_status: statuses.first().copied().unwrap_or(0),
            ip,
            delays: 0,
            dhcp_started: false,
            dhcp_stopped: false,
            dhcps_started: false,
            notified: false,
            connected: false,
        }
    }
}

impl Radio for MockRadio {
    fn set_mode(&mut self, mode: WifiMode) -> bool {
        self.mode = Some(mode);
        true
    }

    fn set_station_config(&mut self, ssid: &[u8], password: &[u8]) -> bool {
        self.station_config = Some((ssid.to_vec(), password.to_vec()));
        true
    }

    fn connect(&mut self) -> bool {
        self.connected = true;
        true
    }

    fn disconnect(&mut self) -> bool {
        self.connected = false;
        true
    }

    fn connect_status(&self) -> u32 {
        self.last_status
    }

    fn start_dhcp(&mut self) -> bool {
        self.dhcp_started = true;
        true
    }

    fn stop_dhcp(&mut self) -> bool {
        self.dhcp_stopped = true;
        true
    }

    fn set_softap_config(&mut self, ssid: &[u8], password: &[u8]) -> bool {
        self.softap_config = Some((ssid.to_vec(), password.to_vec()));
        true
    }

    fn start_dhcps(&mut self) -> bool {
        self.dhcps_started = true;
        true
    }

    fn stop_dhcps(&mut self) -> bool {
        false
    }

    fn station_ip(&mut self) -> Option<[u8; 4]> {
        self.ip
    }

    fn notify_station_ip(&mut self, _ip: [u8; 4], _mask: [u8; 4], _gw: [u8; 4]) {
        self.notified = true;
    }

    fn delay_ms(&mut self, _ms: u32) {
        self.delays += 1;
        if let Some(next) = self.statuses.pop_front() {
            self.last_status = next;
        }
    }
}

#[test]
fn softap_configuration_is_validated() {
    let mut wifi = Wifi::new(MockRadio::new(&[], None));
    assert_eq!(wifi.start_softap("", ""), Err(WifiError::InvalidSsid));
    assert_eq!(
        wifi.start_softap(&"a".repeat(33), ""),
        Err(WifiError::InvalidSsid)
    );
    assert_eq!(
        wifi.start_softap("esp", &"p".repeat(65)),
        Err(WifiError::InvalidPassword)
    );
    wifi.start_softap("esp-relay-setup", "secret").unwrap();
    assert_eq!(wifi.radio().mode, Some(WifiMode::StationAp));
    assert_eq!(
        wifi.radio().softap_config.as_ref().unwrap(),
        &(b"esp-relay-setup".to_vec(), b"secret".to_vec())
    );
    assert!(wifi.radio().dhcps_started);
}

#[test]
fn join_waits_for_got_ip() {
    let mut wifi = Wifi::new(MockRadio::new(
        &[sys::STATION_CONNECTING, sys::STATION_GOT_IP],
        Some([192, 168, 1, 50]),
    ));
    let ip = wifi.join("home", "password", true, 1000).unwrap();
    assert_eq!(ip, [192, 168, 1, 50]);
    assert_eq!(wifi.radio().mode, Some(WifiMode::StationAp));
    assert_eq!(
        wifi.radio().station_config.as_ref().unwrap(),
        &(b"home".to_vec(), b"password".to_vec())
    );
    assert!(wifi.radio().dhcp_started);
    assert!(wifi.radio().connected);
    assert_eq!(wifi.radio().delays, 2);
}

#[test]
fn join_maps_failures() {
    let mut wifi = Wifi::new(MockRadio::new(&[sys::STATION_WRONG_PASSWORD], None));
    assert_eq!(
        wifi.join("home", "bad", false, 1000),
        Err(JoinError::WrongPassword)
    );

    let mut wifi = Wifi::new(MockRadio::new(&[sys::STATION_NO_AP_FOUND], None));
    assert_eq!(
        wifi.join("home", "pw", false, 1000),
        Err(JoinError::SsidNotFound)
    );

    let mut wifi = Wifi::new(MockRadio::new(&[sys::STATION_CONNECT_FAIL], None));
    assert_eq!(
        wifi.join("home", "pw", false, 1000),
        Err(JoinError::ConnectFailed)
    );

    let mut wifi = Wifi::new(MockRadio::new(
        &[sys::STATION_CONNECTING; 20],
        Some([10, 0, 0, 2]),
    ));
    assert_eq!(wifi.join("home", "pw", false, 250), Err(JoinError::Timeout));
    assert!(wifi.radio().dhcp_stopped);
    assert!(wifi.radio().delays >= 2);
}

#[test]
fn join_rejects_invalid_credentials() {
    let mut wifi = Wifi::new(MockRadio::new(&[], None));
    assert_eq!(
        wifi.join("", "pw", false, 100),
        Err(JoinError::SsidNotFound)
    );
    assert_eq!(
        wifi.join(&"s".repeat(33), "pw", false, 100),
        Err(JoinError::SsidNotFound)
    );
    assert_eq!(
        wifi.join("ssid", &"p".repeat(65), false, 100),
        Err(JoinError::WrongPassword)
    );
}

#[test]
fn notify_station_ip_passes_to_radio() {
    let mut wifi = Wifi::new(MockRadio::new(&[], None));
    wifi.notify_station_ip([192, 168, 1, 5], [255, 255, 255, 0], [192, 168, 1, 1]);
    assert!(wifi.radio().notified);
}
