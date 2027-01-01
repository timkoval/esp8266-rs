use esp8266_net::lwip;
use esp8266_net::{FrameIo, Instant, InterfaceMode, NetStack, PollResult, TcpState};
use esp8266_nonos_rt::{SdkFlash, Uart0, Uart1};
use esp8266_nonos_sys::system;
use esp8266_nonos_sys::wifi as sys_wifi;
use esp8266_wifi::{JoinError as WifiJoinError, SdkRadio, Wifi, DEFAULT_SOFTAP_SSID};
use nor_config_store::ConfigStore;
use relay_core::{DeviceConfig, JoinError, Mode, Platform, PlatformError, MAX_CONFIG_BYTES};

pub const FLASH_SIZE: u32 = 0x400000;
/// Two sectors reserved for the config record, below the EEPROM/RF sectors.
pub const CONFIG_FLASH_BASE: u32 = 0x3F8000;
pub const JOIN_TIMEOUT_US: u32 = 20_000_000;
/// Keep retrying transient association failures (the SDK reconnects on its own).
pub const JOIN_RETRY_GRACE_US: u32 = 8_000_000;

extern "C" {
    fn eagle_lwip_getif(index: u8) -> *mut lwip::netif;
    fn ets_printf(fmt: *const u8, ...) -> i32;
}

unsafe extern "C" fn putc_sink(_c: u8) {}

/// Address of the ROM UART0 putc1 driver, installed again when debug is on.
static mut DEFAULT_PUTC1: usize = 0;

/// Early boot default: relay-only UART0 at 57600 with all debug output off.
pub fn quiet_boot() {
    unsafe {
        DEFAULT_PUTC1 = esp8266_nonos_sys::ets::ets_install_uart_printf();
        esp8266_nonos_sys::ets::ets_install_putc1(Some(putc_sink));
        system::system_set_os_print(0);
    }
    esp8266_nonos_sys::console::set_debug_enabled(false);
    esp8266_net::set_debug_logging(false);
    let mut uart0 = Uart0::new();
    uart0.set_baud(57_600);
}

fn debug_enabled() -> bool {
    esp8266_nonos_sys::console::debug_enabled()
}

fn log(msg: &[u8]) {
    if !debug_enabled() {
        return;
    }
    unsafe { ets_printf(msg.as_ptr()) };
}

fn log_sp(tag: &[u8]) {
    if !debug_enabled() {
        return;
    }
    log(tag);
    let probe: u32 = 0;
    let sp = core::ptr::addr_of!(probe) as usize;
    unsafe { ets_printf(b"relay: sp %x\n\0".as_ptr(), sp) };
}

pub fn log_ap_netif_state() {
    unsafe {
        let netif = eagle_lwip_getif(1);
        if netif.is_null() {
            log(b"relay: ap netif null\n\0");
            return;
        }
        log(if (*netif).input.is_some() {
            b"relay: ap rx set\n\0"
        } else {
            b"relay: ap rx MISSING\n\0"
        });
        log(if (*netif).linkoutput.is_some() {
            b"relay: ap tx set\n\0"
        } else {
            b"relay: ap tx MISSING\n\0"
        });
    }
}

pub struct WifiFrames;

/// Both interface MACs. In AP+STA mode frames from the station side may be
/// addressed to the station MAC while smoltcp expects the AP MAC; rewrite
/// the destination to the currently configured one before smoltcp filters.
static mut OUR_MACS: [[u8; 6]; 2] = [[0; 6]; 2];
static mut CUR_HW_MAC: [u8; 6] = [0; 6];

impl FrameIo for WifiFrames {
    fn receive(&mut self, buf: &mut [u8]) -> Option<usize> {
        let len = lwip::next_rx_frame(buf)?;
        if len >= 6 {
            unsafe {
                let macs = *core::ptr::addr_of!(OUR_MACS);
                let cur = *core::ptr::addr_of!(CUR_HW_MAC);
                let dst = &mut buf[..6];
                if dst != &cur[..] && (dst == &macs[0][..] || dst == &macs[1][..]) {
                    dst.copy_from_slice(&cur);
                }
            }
        }
        Some(len)
    }

    fn transmit(&mut self, frame: &[u8]) {
        let index = tx_interface(frame);
        unsafe {
            let mut netif = eagle_lwip_getif(index);
            let mut which = index;
            if netif.is_null() {
                let alt = index ^ 1;
                netif = eagle_lwip_getif(alt);
                which = 2;
            }
            if netif.is_null() {
                log(b"relay: tx no netif\n\0");
                return;
            }
            let ok = lwip::tx_frame_on(netif, frame);
            if !ok && debug_enabled() {
                ets_printf(
                    b"relay: tx fail %u if %u\n\0".as_ptr(),
                    frame.len() as u32,
                    which as u32,
                );
            }
        }
    }
}

/// Pick the netif for an outgoing frame: SoftAP subnet and DHCP replies to
/// AP clients go out the AP interface, everything else uses the station one.
fn tx_interface(frame: &[u8]) -> u8 {
    if frame.len() >= 42 && frame[12] == 0x08 && frame[13] == 0x06 {
        // ARP: route by target protocol address (bytes 38..42).
        return if frame[38] == 192 && frame[39] == 168 && frame[40] == 4 {
            1
        } else {
            0
        };
    }
    if frame.len() < 34 || frame[12] != 0x08 || frame[13] != 0x00 {
        return 0;
    }
    let dst = [frame[30], frame[31], frame[32], frame[33]];
    if dst[0] == 192 && dst[1] == 168 && dst[2] == 4 {
        return 1;
    }
    if dst == [255, 255, 255, 255] {
        // DHCP reply (server -> client port 68) belongs to the SoftAP side.
        let ihl = ((frame[14] & 0x0f) as usize) * 4;
        if frame[23] == 17 && frame.len() >= 14 + ihl + 4 {
            let udp_off = 14 + ihl;
            let dst_port = u16::from_be_bytes([frame[udp_off + 2], frame[udp_off + 3]]);
            if dst_port == 68 {
                return 1;
            }
        }
    }
    0
}

pub struct DevicePlatform {
    store: ConfigStore<SdkFlash>,
    wifi: Wifi<SdkRadio>,
    stack: NetStack<WifiFrames>,
    ap_mac: [u8; 6],
    sta_mac: [u8; 6],
    uart: Uart1,
    uart0: Uart0,
    uart_baud: u32,
    debug: bool,
    softap_active: bool,
    station_started: bool,
    station_ip: Option<[u8; 4]>,
    notified_ip: Option<[u8; 4]>,
    sta_error: Option<&'static str>,
    join_keep_ap: bool,
    join_started: u32,
    join_error: Option<(JoinError, u32)>,
}

impl DevicePlatform {
    pub fn new() -> Result<Self, PlatformError> {
        esp8266_nonos_sys::console::set_debug_enabled(false);
        esp8266_net::set_debug_logging(false);
        if unsafe { DEFAULT_PUTC1 } == 0 {
            unsafe {
                DEFAULT_PUTC1 = esp8266_nonos_sys::ets::ets_install_uart_printf();
                esp8266_nonos_sys::ets::ets_install_putc1(Some(putc_sink));
                system::system_set_os_print(0);
            }
        }
        log(b"D1\n\0");
        let flash = SdkFlash::new(0, FLASH_SIZE);
        let store =
            ConfigStore::new(flash, CONFIG_FLASH_BASE).map_err(|_| PlatformError::Storage)?;
        log(b"D2\n\0");

        let mut sta_mac = [0u8; 6];
        let have_sta =
            unsafe { sys_wifi::wifi_get_macaddr(sys_wifi::STATION_IF, sta_mac.as_mut_ptr()) };
        if !have_sta {
            sta_mac = [0x02, 0, 0, 0, 0, 1];
        }
        let mut ap_mac = [0u8; 6];
        let have_ap =
            unsafe { sys_wifi::wifi_get_macaddr(sys_wifi::SOFTAP_IF, ap_mac.as_mut_ptr()) };
        if !have_ap {
            ap_mac = sta_mac;
            ap_mac[5] = ap_mac[5].wrapping_add(1);
        }
        if debug_enabled() {
            unsafe {
                ets_printf(
                b"relay: mac sta %02x:%02x:%02x:%02x:%02x:%02x ap %02x:%02x:%02x:%02x:%02x:%02x\n\0"
                    .as_ptr(),
            sta_mac[0] as u32,
            sta_mac[1] as u32,
            sta_mac[2] as u32,
            sta_mac[3] as u32,
            sta_mac[4] as u32,
            sta_mac[5] as u32,
            ap_mac[0] as u32,
            ap_mac[1] as u32,
            ap_mac[2] as u32,
            ap_mac[3] as u32,
            ap_mac[4] as u32,
            ap_mac[5] as u32,
            );
            }
        }
        let now = current_instant();
        let seed = (unsafe { system::system_get_chip_id() } as u64)
            ^ (unsafe { system::system_get_time() } as u64);
        unsafe {
            *core::ptr::addr_of_mut!(OUR_MACS) = [ap_mac, sta_mac];
            *core::ptr::addr_of_mut!(CUR_HW_MAC) = ap_mac;
        }
        log(b"D3\n\0");
        log_sp(b"sp: before NetStack\n\0");
        let stack = NetStack::new(WifiFrames, ap_mac, seed, InterfaceMode::ApSta, now);
        log(b"D4\n\0");
        log_ap_netif_state();

        let mut uart = Uart1::new();
        uart.set_baud(57_600);
        let mut uart0 = Uart0::new();
        uart0.set_baud(57_600);
        if debug_enabled() {
            let (mux, conf, div, status) = uart.debug_regs();
            unsafe {
                ets_printf(
                    b"relay: uart1 mux=%x conf=%x div=%x st=%x\n\0".as_ptr(),
                    mux,
                    conf,
                    div,
                    status,
                );
            }
        }
        log(b"D5\n\0");
        Ok(Self {
            store,
            wifi: Wifi::new(SdkRadio),
            stack,
            ap_mac,
            sta_mac,
            uart,
            uart0,
            uart_baud: 57_600,
            debug: false,
            softap_active: false,
            station_started: false,
            station_ip: None,
            notified_ip: None,
            sta_error: None,
            join_keep_ap: false,
            join_started: 0,
            join_error: None,
        })
    }

    fn apply_hardware_addr(&mut self, mac: [u8; 6]) {
        self.stack.set_hardware_addr(mac);
        unsafe { *core::ptr::addr_of_mut!(CUR_HW_MAC) = mac };
    }

    fn set_debug_switch(&mut self, enabled: bool) {
        if self.debug == enabled {
            return;
        }
        self.debug = enabled;
        if enabled {
            esp8266_nonos_sys::console::set_debug_enabled(true);
            esp8266_net::set_debug_logging(true);
            unsafe {
                system::system_set_os_print(1);
                let default = DEFAULT_PUTC1;
                if default != 0 {
                    let f: unsafe extern "C" fn(u8) = core::mem::transmute(default);
                    esp8266_nonos_sys::ets::ets_install_putc1(Some(f));
                }
            }
            self.uart0.set_baud(74_880);
            log(b"relay: debug on\n\0");
        } else {
            // Route every ets_printf/os_printf_plus character through the sink
            // before switching baud so no SDK log leaks into the relay stream.
            unsafe {
                esp8266_nonos_sys::ets::ets_install_putc1(Some(putc_sink));
                system::system_set_os_print(0);
            }
            esp8266_nonos_sys::console::set_debug_enabled(false);
            esp8266_net::set_debug_logging(false);
            self.uart0.set_baud(self.uart_baud);
        }
    }

    /// Boot into the saved station configuration.
    pub fn start_station(&mut self, cfg: &DeviceConfig) -> Result<(), PlatformError> {
        self.wifi
            .begin_join(&cfg.wifi_ssid, &cfg.wifi_password, false)
            .map_err(|_| PlatformError::Wifi)?;
        self.apply_hardware_addr(self.sta_mac);
        self.stack.enter_station();
        self.station_started = true;
        self.softap_active = false;
        self.station_ip = None;
        self.notified_ip = None;
        self.set_uart_baud(cfg.uart_baud)
    }

    pub fn poll_network(&mut self) -> PollResult {
        let now = current_instant();
        let result = self.stack.poll(now);
        self.sync_station_ip();
        result
    }

    pub fn tcp_state(&self) -> TcpState {
        self.stack.tcp_state()
    }

    pub fn tcp_recv(&mut self, out: &mut [u8]) -> usize {
        self.stack.tcp_recv(out).unwrap_or(0)
    }

    pub fn tcp_send(&mut self, data: &[u8]) -> usize {
        self.stack.tcp_send(data).unwrap_or(0)
    }

    pub fn tcp_close(&mut self) {
        self.stack.tcp_close();
    }

    pub fn tcp_abort(&mut self) {
        self.stack.tcp_abort();
    }

    pub fn recycle_timewait(&mut self) {
        self.stack.recycle_timewait();
    }

    pub fn uart_baud(&self) -> u32 {
        self.uart_baud
    }

    fn sync_station_ip(&mut self) {
        let Some(cidr) = self.stack.station_cidr() else {
            return;
        };
        let ip = cidr.address().octets();
        if self.notified_ip == Some(ip) {
            self.station_ip = Some(ip);
            return;
        }
        let mask = prefix_to_mask(cidr.prefix_len());
        let gw = self
            .stack
            .station_router()
            .map(|router| router.octets())
            .unwrap_or([0; 4]);
        if debug_enabled() {
            unsafe {
                ets_printf(
                    b"relay: sta ip %u.%u.%u.%u\n\0".as_ptr(),
                    ip[0] as u32,
                    ip[1] as u32,
                    ip[2] as u32,
                    ip[3] as u32,
                );
            }
        }
        self.wifi.notify_station_ip(ip, mask, gw);
        self.update_lwip_netif(ip, mask, gw);
        self.notified_ip = Some(ip);
        self.station_ip = Some(ip);
        self.sta_error = None;
    }

    fn update_lwip_netif(&self, ip: [u8; 4], mask: [u8; 4], gw: [u8; 4]) {
        unsafe {
            let netif = eagle_lwip_getif(sys_wifi::STATION_IF);
            if !netif.is_null() {
                (*netif).ip_addr = lwip::ip_addr {
                    addr: u32::from_ne_bytes(ip),
                };
                (*netif).netmask = lwip::ip_addr {
                    addr: u32::from_ne_bytes(mask),
                };
                (*netif).gw = lwip::ip_addr {
                    addr: u32::from_ne_bytes(gw),
                };
            }
        }
    }

    fn fail_join(&mut self, keep_ap: bool, error: JoinError) {
        self.sta_error = Some(error.message());
        self.station_ip = None;
        self.notified_ip = None;
        self.station_started = false;
        if keep_ap {
            let _ = self.wifi.start_softap(DEFAULT_SOFTAP_SSID, "");
            self.softap_active = true;
            self.apply_hardware_addr(self.ap_mac);
            self.stack.enter_softap();
        } else {
            self.wifi.disconnect();
            self.softap_active = false;
            self.apply_hardware_addr(self.sta_mac);
            self.stack.enter_station();
        }
    }
}

impl Platform for DevicePlatform {
    fn config_load(&mut self, out: &mut [u8]) -> Result<Option<usize>, PlatformError> {
        let result = self.store.load(out);
        match result {
            Ok(Some(loaded)) if loaded.len <= MAX_CONFIG_BYTES => Ok(Some(loaded.len)),
            Ok(Some(_)) => Err(PlatformError::Storage),
            Ok(None) => Ok(None),
            Err(_) => Err(PlatformError::Storage),
        }
    }

    fn config_save(&mut self, bytes: &[u8]) -> Result<(), PlatformError> {
        self.store.save(bytes).map_err(|_| PlatformError::Storage)
    }

    fn config_clear(&mut self) -> Result<(), PlatformError> {
        self.store.clear().map_err(|_| PlatformError::Storage)
    }

    fn wifi_mode(&self) -> Mode {
        if self.softap_active || self.station_ip.is_none() {
            Mode::Ap
        } else {
            Mode::Sta
        }
    }

    fn sta_ip(&self) -> Option<[u8; 4]> {
        self.station_ip
    }

    fn sta_error(&self) -> Option<&'static str> {
        self.sta_error
    }

    fn join_start(&mut self, ssid: &str, password: &str) -> Result<(), JoinError> {
        let keep_ap = self.softap_active;
        self.join_keep_ap = keep_ap;
        log(b"relay: join begin\n\0");
        if let Err(err) = self.wifi.begin_join(ssid, password, keep_ap) {
            let mapped = map_wifi_join(err);
            self.sta_error = Some(mapped.message());
            return Err(mapped);
        }
        if keep_ap {
            self.apply_hardware_addr(self.ap_mac);
            self.stack.enter_ap_sta();
        } else {
            self.apply_hardware_addr(self.sta_mac);
            self.stack.enter_station();
        }
        self.station_started = true;
        self.sta_error = None;
        self.join_started = unsafe { system::system_get_time() };
        self.join_error = None;
        log(b"relay: join poll\n\0");
        Ok(())
    }

    fn join_status(&mut self) -> Option<Result<[u8; 4], JoinError>> {
        if let Some(ip) = self.station_ip {
            log(b"relay: join done\n\0");
            return Some(Ok(ip));
        }
        if let Some(progress) = self.wifi.join_progress() {
            return match progress {
                Ok(ip) => {
                    log(b"relay: join got ip\n\0");
                    let effective = self.station_ip.unwrap_or(ip);
                    self.station_ip = Some(effective);
                    Some(Ok(effective))
                }
                Err(err) => {
                    let mapped = map_wifi_join(err);
                    let now = unsafe { system::system_get_time() };
                    match self.join_error {
                        None => {
                            self.join_error = Some((mapped, now));
                            log(b"relay: join retry\n\0");
                            None
                        }
                        Some((first, since)) => {
                            if now.wrapping_sub(since) >= JOIN_RETRY_GRACE_US {
                                log(b"relay: join failed\n\0");
                                let keep_ap = self.join_keep_ap;
                                self.fail_join(keep_ap, first);
                                Some(Err(first))
                            } else {
                                None
                            }
                        }
                    }
                }
            };
        }
        let elapsed = unsafe { system::system_get_time().wrapping_sub(self.join_started) };
        if elapsed >= JOIN_TIMEOUT_US {
            log(b"relay: join timeout\n\0");
            let keep_ap = self.join_keep_ap;
            let err = self
                .join_error
                .map(|(e, _)| e)
                .unwrap_or(JoinError::Timeout);
            self.fail_join(keep_ap, err);
            return Some(Err(err));
        }
        None
    }

    fn drop_softap(&mut self) -> Result<(), PlatformError> {
        if self.softap_active {
            self.wifi.stop_softap();
            self.softap_active = false;
            self.apply_hardware_addr(self.sta_mac);
            self.stack.drop_softap();
        }
        Ok(())
    }

    fn start_softap(&mut self) -> Result<(), PlatformError> {
        self.wifi
            .start_softap(DEFAULT_SOFTAP_SSID, "")
            .map_err(|_| PlatformError::Wifi)?;
        self.softap_active = true;
        self.station_started = false;
        self.station_ip = None;
        self.notified_ip = None;
        self.sta_error = None;
        self.apply_hardware_addr(self.ap_mac);
        self.stack.enter_softap();
        Ok(())
    }

    fn set_uart_baud(&mut self, baud: u32) -> Result<(), PlatformError> {
        self.uart.set_baud(baud);
        self.uart_baud = baud;
        if !self.debug {
            self.uart0.set_baud(baud);
        }
        Ok(())
    }

    fn relay_frame(&mut self, frame: &[u8]) -> Result<(), PlatformError> {
        self.uart.write(frame);
        if !self.debug {
            self.uart0.write(frame);
        }
        if debug_enabled() {
            let (mux, conf, div, status) = self.uart.debug_regs();
            unsafe {
                ets_printf(
                    b"relay: uart1 wrote %u st=%x mux=%x conf=%x div=%x\n\0".as_ptr(),
                    frame.len() as u32,
                    status,
                    mux,
                    conf,
                    div,
                );
            }
        }
        Ok(())
    }

    fn setup_deferred(&self) -> bool {
        true
    }

    fn set_debug(&mut self, enabled: bool) -> Result<(), PlatformError> {
        self.set_debug_switch(enabled);
        Ok(())
    }

    fn restart(&mut self) -> Result<(), PlatformError> {
        log(b"relay: restarting into station mode\n\0");
        unsafe { system::system_restart() };
        Ok(())
    }
}

fn map_wifi_join(error: WifiJoinError) -> JoinError {
    match error {
        WifiJoinError::SsidNotFound => JoinError::SsidNotFound,
        WifiJoinError::WrongPassword => JoinError::WrongPassword,
        WifiJoinError::ConnectFailed => JoinError::ConnectFailed,
        WifiJoinError::Timeout => JoinError::Timeout,
        WifiJoinError::Radio => JoinError::Radio,
    }
}

fn prefix_to_mask(prefix: u8) -> [u8; 4] {
    let bits = prefix.min(32) as u32;
    let mask = if bits == 0 {
        0
    } else {
        u32::MAX << (32 - bits)
    };
    mask.to_be_bytes()
}

fn current_instant() -> Instant {
    let micros = unsafe { system::system_get_time() };
    Instant::from_millis((micros / 1000) as i64)
}
