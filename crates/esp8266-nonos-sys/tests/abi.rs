use core::mem::{offset_of, size_of};
use esp8266_nonos_sys::{system, wifi};

#[test]
fn station_config_layout_matches_nonosdk_305() {
    assert_eq!(size_of::<wifi::station_config>(), 116);
    assert_eq!(offset_of!(wifi::station_config, ssid), 0);
    assert_eq!(offset_of!(wifi::station_config, password), 32);
    assert_eq!(offset_of!(wifi::station_config, channel), 96);
    assert_eq!(offset_of!(wifi::station_config, bssid_set), 97);
    assert_eq!(offset_of!(wifi::station_config, bssid), 98);
    assert_eq!(offset_of!(wifi::station_config, threshold), 104);
    assert_eq!(
        offset_of!(wifi::station_config, open_and_wep_mode_disable),
        112
    );
    assert_eq!(offset_of!(wifi::station_config, all_channel_scan), 113);
}

#[test]
fn softap_config_layout_matches_nonosdk_305() {
    assert_eq!(size_of::<wifi::softap_config>(), 108);
    assert_eq!(offset_of!(wifi::softap_config, ssid_len), 96);
    assert_eq!(offset_of!(wifi::softap_config, channel), 97);
    assert_eq!(offset_of!(wifi::softap_config, authmode), 100);
    assert_eq!(offset_of!(wifi::softap_config, ssid_hidden), 104);
    assert_eq!(offset_of!(wifi::softap_config, max_connection), 105);
    assert_eq!(offset_of!(wifi::softap_config, beacon_interval), 106);
}

#[test]
fn event_and_system_layouts_match_nonosdk_305() {
    assert_eq!(size_of::<wifi::Event_Info_u>(), 40);
    assert_eq!(size_of::<wifi::System_Event_t>(), 44);
    assert_eq!(offset_of!(wifi::System_Event_t, event_info), 4);
    assert_eq!(size_of::<system::rst_info>(), 28);
    assert_eq!(size_of::<system::partition_item_t>(), 12);
}
