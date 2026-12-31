# NONOS SDK 3.0.5 ABI notes

`esp8266-nonos-sys` targets Espressif's ESP8266 NONOS SDK 3.0.5 with `LWIP_OPEN_SRC`
and `NONOSDK305`. The headers enable the `station_config` fields guarded by
`NONOSDK >= 0x30200` for this SDK version, and the bindings include them.

Sizes and offsets below were produced with `xtensa-lx106-elf-gcc` from the
PlatformIO `framework-arduinoespressif8266` package, compiling against
`tools/sdk/include` and `tools/sdk/lwip2/include` with
`-DNONOSDK305=1 -DLWIP_OPEN_SRC -DARDUINO=10819 -DTCP_MSS=1460 -DLWIP_FEATURES=1 -DLWIP_IPV6=0`.
The same values are asserted at compile time in `esp8266-nonos-sys`.

## Structs

### `station_config` (116 bytes)

| Field | Offset |
|---|---|
| `ssid[32]` | 0 |
| `password[64]` | 32 |
| `channel` | 96 |
| `bssid_set` | 97 |
| `bssid[6]` | 98 |
| `threshold` | 104 |
| `open_and_wep_mode_disable` | 112 |
| `all_channel_scan` | 113 |

### `wifi_fast_scan_threshold_t` (8 bytes)

| Field | Offset |
|---|---|
| `rssi` | 0 |
| `authmode` | 4 |

### `softap_config` (108 bytes)

| Field | Offset |
|---|---|
| `ssid[32]` | 0 |
| `password[64]` | 32 |
| `ssid_len` | 96 |
| `channel` | 97 |
| `authmode` | 100 |
| `ssid_hidden` | 104 |
| `max_connection` | 105 |
| `beacon_interval` | 106 |

### Event types

| Type | Size | Notes |
|---|---|---|
| `Event_StaMode_Connected_t` | 40 | |
| `Event_StaMode_Disconnected_t` | 40 | |
| `Event_StaMode_AuthMode_Change_t` | 2 | |
| `Event_StaMode_Got_IP_t` | 12 | |
| `Event_SoftAPMode_StaConnected_t` | 7 | |
| `Event_SoftAPMode_StaDisconnected_t` | 7 | |
| `Event_SoftAPMode_ProbeReqRecved_t` | 12 | |
| `Event_SoftAPMode_Distribute_Sta_IP_t` | 16 | `ip` at 8, `aid` at 12 |
| `Event_OpMode_Change_t` | 2 | |
| `Event_Info_u` | 40 | union |
| `System_Event_t` | 44 | `event` at 0, `event_info` at 4 |

### Other

| Type | Size | Notes |
|---|---|---|
| `ip4_addr` | 4 | network byte order |
| `ip_info` | 12 | `ip` at 0, `netmask` at 4, `gw` at 8 |
| `dhcps_lease` | 12 | `start_ip` at 4, `end_ip` at 8 |
| `ETSEvent` | 8 | two `u32` fields |
| `ETSTimer` | 20 (32-bit) | offsets 0, 4, 8, 12, 16 |
| `rst_info` | 28 | seven `u32` fields |
| `partition_item_t` | 12 | `type`, `addr`, `size` |

## Link inputs

The sys crate links the SDK archives from `ESP8266_NONOS_SDK_DIR` on Xtensa
targets. It accepts either the Espressif SDK layout (`include/`, `lib/*.a`) or
the Arduino layout (`include/`, `lib/NONOSDK305/*.a`). lwIP defaults to
`lwip2-536-feat`, matching the Arduino default; override with `ESP8266_LWIP_LIB`.
