use core::ffi::{c_char, c_void};

pub const NULL_MODE: u8 = 0x00;
pub const STATION_MODE: u8 = 0x01;
pub const SOFTAP_MODE: u8 = 0x02;
pub const STATIONAP_MODE: u8 = 0x03;

pub const STATION_IF: u8 = 0x00;
pub const SOFTAP_IF: u8 = 0x01;

pub type AUTH_MODE = u32;
pub const AUTH_OPEN: AUTH_MODE = 0;
pub const AUTH_WEP: AUTH_MODE = 1;
pub const AUTH_WPA_PSK: AUTH_MODE = 2;
pub const AUTH_WPA2_PSK: AUTH_MODE = 3;
pub const AUTH_WPA_WPA2_PSK: AUTH_MODE = 4;
pub const AUTH_MAX: AUTH_MODE = 5;

pub type station_status_t = u32;
pub const STATION_IDLE: station_status_t = 0;
pub const STATION_CONNECTING: station_status_t = 1;
pub const STATION_WRONG_PASSWORD: station_status_t = 2;
pub const STATION_NO_AP_FOUND: station_status_t = 3;
pub const STATION_CONNECT_FAIL: station_status_t = 4;
pub const STATION_GOT_IP: station_status_t = 5;

pub type dhcp_status = u32;
pub const DHCP_STOPPED: dhcp_status = 0;
pub const DHCP_STARTED: dhcp_status = 1;

pub const EVENT_STAMODE_CONNECTED: u32 = 0;
pub const EVENT_STAMODE_DISCONNECTED: u32 = 1;
pub const EVENT_STAMODE_AUTHMODE_CHANGE: u32 = 2;
pub const EVENT_STAMODE_GOT_IP: u32 = 3;
pub const EVENT_STAMODE_DHCP_TIMEOUT: u32 = 4;
pub const EVENT_SOFTAPMODE_STACONNECTED: u32 = 5;
pub const EVENT_SOFTAPMODE_STADISCONNECTED: u32 = 6;
pub const EVENT_SOFTAPMODE_PROBEREQRECVED: u32 = 7;
pub const EVENT_OPMODE_CHANGED: u32 = 8;
pub const EVENT_SOFTAPMODE_DISTRIBUTE_STA_IP: u32 = 9;
pub const EVENT_MAX: u32 = 10;

pub const REASON_UNSPECIFIED: u32 = 1;
pub const REASON_AUTH_EXPIRE: u32 = 2;
pub const REASON_AUTH_LEAVE: u32 = 3;
pub const REASON_ASSOC_EXPIRE: u32 = 4;
pub const REASON_ASSOC_TOOMANY: u32 = 5;
pub const REASON_NOT_AUTHED: u32 = 6;
pub const REASON_NOT_ASSOCED: u32 = 7;
pub const REASON_ASSOC_LEAVE: u32 = 8;
pub const REASON_ASSOC_NOT_AUTHED: u32 = 9;
pub const REASON_DISASSOC_PWRCAP_BAD: u32 = 10;
pub const REASON_DISASSOC_SUPCHAN_BAD: u32 = 11;
pub const REASON_IE_INVALID: u32 = 13;
pub const REASON_MIC_FAILURE: u32 = 14;
pub const REASON_4WAY_HANDSHAKE_TIMEOUT: u32 = 15;
pub const REASON_GROUP_KEY_UPDATE_TIMEOUT: u32 = 16;
pub const REASON_IE_IN_4WAY_DIFFERS: u32 = 17;
pub const REASON_GROUP_CIPHER_INVALID: u32 = 18;
pub const REASON_PAIRWISE_CIPHER_INVALID: u32 = 19;
pub const REASON_AKMP_INVALID: u32 = 20;
pub const REASON_UNSUPP_RSN_IE_VERSION: u32 = 21;
pub const REASON_INVALID_RSN_IE_CAP: u32 = 22;
pub const REASON_802_1X_AUTH_FAILED: u32 = 23;
pub const REASON_CIPHER_SUITE_REJECTED: u32 = 24;
pub const REASON_BEACON_TIMEOUT: u32 = 200;
pub const REASON_NO_AP_FOUND: u32 = 201;
pub const REASON_AUTH_FAIL: u32 = 202;
pub const REASON_ASSOC_FAIL: u32 = 203;
pub const REASON_HANDSHAKE_TIMEOUT: u32 = 204;

pub const OFFER_START: u8 = 0x00;
pub const OFFER_ROUTER: u8 = 0x01;
pub const OFFER_END: u8 = 0x02;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ip4_addr {
    pub addr: u32,
}

pub type ipv4_addr = ip4_addr;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ip_info {
    pub ip: ipv4_addr,
    pub netmask: ipv4_addr,
    pub gw: ipv4_addr,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct wifi_fast_scan_threshold_t {
    pub rssi: i8,
    pub authmode: AUTH_MODE,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct station_config {
    pub ssid: [u8; 32],
    pub password: [u8; 64],
    pub channel: u8,
    pub bssid_set: u8,
    pub bssid: [u8; 6],
    pub threshold: wifi_fast_scan_threshold_t,
    pub open_and_wep_mode_disable: bool,
    pub all_channel_scan: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct softap_config {
    pub ssid: [u8; 32],
    pub password: [u8; 64],
    pub ssid_len: u8,
    pub channel: u8,
    pub authmode: AUTH_MODE,
    pub ssid_hidden: u8,
    pub max_connection: u8,
    pub beacon_interval: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct dhcps_lease {
    pub enable: bool,
    pub start_ip: ipv4_addr,
    pub end_ip: ipv4_addr,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Event_StaMode_Connected_t {
    pub ssid: [u8; 32],
    pub ssid_len: u8,
    pub bssid: [u8; 6],
    pub channel: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Event_StaMode_Disconnected_t {
    pub ssid: [u8; 32],
    pub ssid_len: u8,
    pub bssid: [u8; 6],
    pub reason: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Event_StaMode_AuthMode_Change_t {
    pub old_mode: u8,
    pub new_mode: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Event_StaMode_Got_IP_t {
    pub ip: ipv4_addr,
    pub mask: ipv4_addr,
    pub gw: ipv4_addr,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Event_SoftAPMode_StaConnected_t {
    pub mac: [u8; 6],
    pub aid: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Event_SoftAPMode_Distribute_Sta_IP_t {
    pub mac: [u8; 6],
    pub ip: ipv4_addr,
    pub aid: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Event_SoftAPMode_StaDisconnected_t {
    pub mac: [u8; 6],
    pub aid: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Event_SoftAPMode_ProbeReqRecved_t {
    pub rssi: i32,
    pub mac: [u8; 6],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Event_OpMode_Change_t {
    pub old_opmode: u8,
    pub new_opmode: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union Event_Info_u {
    pub connected: Event_StaMode_Connected_t,
    pub disconnected: Event_StaMode_Disconnected_t,
    pub auth_change: Event_StaMode_AuthMode_Change_t,
    pub got_ip: Event_StaMode_Got_IP_t,
    pub sta_connected: Event_SoftAPMode_StaConnected_t,
    pub sta_disconnected: Event_SoftAPMode_StaDisconnected_t,
    pub ap_probereqrecved: Event_SoftAPMode_ProbeReqRecved_t,
    pub distribute_sta_ip: Event_SoftAPMode_Distribute_Sta_IP_t,
    pub opmode_changed: Event_OpMode_Change_t,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct System_Event_t {
    pub event: u32,
    pub event_info: Event_Info_u,
}

pub type wifi_event_handler_cb_t = Option<unsafe extern "C" fn(event: *mut System_Event_t)>;

const _: () = {
    use core::mem::{offset_of, size_of};

    assert!(size_of::<ip4_addr>() == 4);
    assert!(size_of::<ip_info>() == 12);
    assert!(offset_of!(ip_info, netmask) == 4);
    assert!(offset_of!(ip_info, gw) == 8);

    assert!(size_of::<wifi_fast_scan_threshold_t>() == 8);
    assert!(offset_of!(wifi_fast_scan_threshold_t, authmode) == 4);

    assert!(size_of::<station_config>() == 116);
    assert!(offset_of!(station_config, ssid) == 0);
    assert!(offset_of!(station_config, password) == 32);
    assert!(offset_of!(station_config, channel) == 96);
    assert!(offset_of!(station_config, bssid_set) == 97);
    assert!(offset_of!(station_config, bssid) == 98);
    assert!(offset_of!(station_config, threshold) == 104);
    assert!(offset_of!(station_config, open_and_wep_mode_disable) == 112);
    assert!(offset_of!(station_config, all_channel_scan) == 113);

    assert!(size_of::<softap_config>() == 108);
    assert!(offset_of!(softap_config, ssid) == 0);
    assert!(offset_of!(softap_config, password) == 32);
    assert!(offset_of!(softap_config, ssid_len) == 96);
    assert!(offset_of!(softap_config, channel) == 97);
    assert!(offset_of!(softap_config, authmode) == 100);
    assert!(offset_of!(softap_config, ssid_hidden) == 104);
    assert!(offset_of!(softap_config, max_connection) == 105);
    assert!(offset_of!(softap_config, beacon_interval) == 106);

    assert!(size_of::<dhcps_lease>() == 12);
    assert!(offset_of!(dhcps_lease, start_ip) == 4);
    assert!(offset_of!(dhcps_lease, end_ip) == 8);

    assert!(size_of::<Event_StaMode_Connected_t>() == 40);
    assert!(size_of::<Event_StaMode_Disconnected_t>() == 40);
    assert!(size_of::<Event_StaMode_AuthMode_Change_t>() == 2);
    assert!(size_of::<Event_StaMode_Got_IP_t>() == 12);
    assert!(size_of::<Event_SoftAPMode_StaConnected_t>() == 7);
    assert!(size_of::<Event_SoftAPMode_StaDisconnected_t>() == 7);
    assert!(size_of::<Event_SoftAPMode_ProbeReqRecved_t>() == 12);
    assert!(size_of::<Event_SoftAPMode_Distribute_Sta_IP_t>() == 16);
    assert!(offset_of!(Event_SoftAPMode_Distribute_Sta_IP_t, ip) == 8);
    assert!(offset_of!(Event_SoftAPMode_Distribute_Sta_IP_t, aid) == 12);
    assert!(size_of::<Event_OpMode_Change_t>() == 2);
    assert!(size_of::<Event_Info_u>() == 40);
    assert!(size_of::<System_Event_t>() == 44);
    assert!(offset_of!(System_Event_t, event) == 0);
    assert!(offset_of!(System_Event_t, event_info) == 4);
};

extern "C" {
    pub fn wifi_get_opmode() -> u8;
    pub fn wifi_get_opmode_default() -> u8;
    pub fn wifi_set_opmode(opmode: u8) -> bool;
    pub fn wifi_set_opmode_current(opmode: u8) -> bool;

    pub fn wifi_station_get_config(config: *mut station_config) -> bool;
    pub fn wifi_station_get_config_default(config: *mut station_config) -> bool;
    pub fn wifi_station_set_config(config: *mut station_config) -> bool;
    pub fn wifi_station_set_config_current(config: *mut station_config) -> bool;
    pub fn wifi_station_connect() -> bool;
    pub fn wifi_station_disconnect() -> bool;
    pub fn wifi_station_get_connect_status() -> station_status_t;
    pub fn wifi_station_get_auto_connect() -> u8;
    pub fn wifi_station_set_auto_connect(set: u8) -> bool;
    pub fn wifi_station_set_reconnect_policy(set: bool) -> bool;
    pub fn wifi_station_get_reconnect_policy() -> bool;
    pub fn wifi_station_get_rssi() -> i8;
    pub fn wifi_station_dhcpc_start() -> bool;
    pub fn wifi_station_dhcpc_stop() -> bool;
    pub fn wifi_station_dhcpc_status() -> dhcp_status;
    pub fn wifi_station_dhcpc_set_maxtry(num: u8) -> bool;
    pub fn wifi_station_get_hostname() -> *const c_char;
    pub fn wifi_station_set_hostname(name: *const c_char) -> bool;

    pub fn wifi_softap_get_config(config: *mut softap_config) -> bool;
    pub fn wifi_softap_get_config_default(config: *mut softap_config) -> bool;
    pub fn wifi_softap_set_config(config: *mut softap_config) -> bool;
    pub fn wifi_softap_set_config_current(config: *mut softap_config) -> bool;
    pub fn wifi_softap_get_station_num() -> u8;
    pub fn wifi_softap_dhcps_start() -> bool;
    pub fn wifi_softap_dhcps_stop() -> bool;
    pub fn wifi_softap_dhcps_status() -> dhcp_status;
    pub fn wifi_softap_set_dhcps_lease(please: *mut dhcps_lease) -> bool;
    pub fn wifi_softap_get_dhcps_lease(please: *mut dhcps_lease) -> bool;
    pub fn wifi_softap_get_dhcps_lease_time() -> u32;
    pub fn wifi_softap_set_dhcps_lease_time(minute: u32) -> bool;
    pub fn wifi_softap_reset_dhcps_lease_time() -> bool;
    pub fn wifi_softap_add_dhcps_lease(macaddr: *mut u8) -> bool;
    pub fn wifi_softap_set_dhcps_offer_option(level: u8, optarg: *mut c_void) -> bool;

    pub fn wifi_get_ip_info(if_index: u8, info: *mut ip_info) -> bool;
    pub fn wifi_set_ip_info(if_index: u8, info: *const ip_info) -> bool;
    pub fn wifi_get_macaddr(if_index: u8, macaddr: *mut u8) -> bool;
    pub fn wifi_set_macaddr(if_index: u8, macaddr: *mut u8) -> bool;

    pub fn wifi_set_event_handler_cb(cb: wifi_event_handler_cb_t);
}
