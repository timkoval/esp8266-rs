#![no_std]
#![no_main]
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

use core::panic::PanicInfo;

use esp8266_nonos_rt::SdkAllocator;
use esp8266_nonos_sys::ets::ETSEvent;
use esp8266_nonos_sys::system;
use esp8266_wifi_relay::DevicePlatform;
use micro_http_server::{request_len, write_response, ParseError, Request, ResponseWriter};
use relay_core::{Platform, RelayApp};

const REQUEST_BUF_SIZE: usize = 1600;
const RESPONSE_BUF_SIZE: usize = 512;
const LOOP_TASK_PRIORITY: u8 = 1;

static mut REQUEST_BUF: [u8; REQUEST_BUF_SIZE] = [0; REQUEST_BUF_SIZE];
static mut RESPONSE_BUF: [u8; RESPONSE_BUF_SIZE] = [0; RESPONSE_BUF_SIZE];
static mut LOOP_QUEUE: [ETSEvent; 1] = [ETSEvent { sig: 0, par: 0 }];
static mut RUNTIME_STORAGE: core::mem::MaybeUninit<Runtime> = core::mem::MaybeUninit::uninit();
static mut RUNTIME: *mut Runtime = core::ptr::null_mut();

#[global_allocator]
static ALLOCATOR: SdkAllocator = SdkAllocator;

extern "C" {
    fn ets_printf(fmt: *const u8, ...) -> i32;
    fn system_soft_wdt_feed();
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    log(b"relay: PANIC\n\0");
    loop {}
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

fn log_heap() {
    if !debug_enabled() {
        return;
    }
    unsafe {
        ets_printf(
            b"relay: heap %u\n\0".as_ptr(),
            system::system_get_free_heap_size(),
        )
    };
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

#[no_mangle]
pub extern "C" fn user_pre_init() {
    log(b"relay: user_pre_init\n\0");
    if !esp8266_nonos_rt::boot::register_partitions() {
        log(b"relay: partition table failed\n\0");
        loop {}
    }
}

unsafe extern "C" fn wifi_event(event: *mut esp8266_nonos_sys::wifi::System_Event_t) {
    if !debug_enabled() {
        return;
    }
    if event.is_null() {
        log(b"relay: ev null\n\0");
        return;
    }
    let id = (*event).event;
    if id != 7 {
        ets_printf(b"relay: ev %u\n\0".as_ptr(), id);
    }
    match id {
        0 => log(b"relay: ev sta connected\n\0"),
        1 => log(b"relay: ev sta disconnected\n\0"),
        3 => log(b"relay: ev sta got ip\n\0"),
        4 => log(b"relay: ev sta dhcp timeout\n\0"),
        5 => log(b"relay: ev ap sta connected\n\0"),
        6 => log(b"relay: ev ap sta disconnected\n\0"),
        8 => log(b"relay: ev opmode changed\n\0"),
        9 => log(b"relay: ev ap sta got ip\n\0"),
        _ => {}
    }
}

#[no_mangle]
pub extern "C" fn user_init() {
    esp8266_wifi_relay::quiet_boot();
    log(b"relay: user_init\n\0");
    unsafe {
        esp8266_nonos_sys::wifi::wifi_set_event_handler_cb(Some(wifi_event));
    }
    let ok = unsafe {
        let queue = core::ptr::addr_of_mut!(LOOP_QUEUE) as *mut ETSEvent;
        system::system_os_task(Some(loop_task), LOOP_TASK_PRIORITY, queue, 1)
    };
    log(if ok {
        b"relay: task ok\n\0"
    } else {
        b"relay: task fail\n\0"
    });
    esp8266_nonos_rt::boot::on_init_done(init_done);
}

fn log_reset_info() {
    if !debug_enabled() {
        return;
    }
    unsafe {
        let info = system::system_get_rst_info();
        if info.is_null() {
            log(b"relay: rst none\n\0");
            return;
        }
        let r = &*info;
        ets_printf(
            b"relay: rst reason=%u exc=%u epc1=%x epc2=%x epc3=%x va=%x depc=%x\n\0".as_ptr(),
            r.reason,
            r.exccause,
            r.epc1,
            r.epc2,
            r.epc3,
            r.excvaddr,
            r.depc,
        );
    }
}

unsafe extern "C" fn init_done() {
    log(b"relay: init_done\n\0");
    log_reset_info();
    log_heap();
    log_sp(b"sp: init_done\n\0");
    let posted = system::system_os_post(LOOP_TASK_PRIORITY, 0, 0);
    log(if posted {
        b"relay: posted\n\0"
    } else {
        b"relay: post fail\n\0"
    });
}

#[inline(never)]
unsafe fn bootstrap() {
    log(b"relay: task run\n\0");
    log_sp(b"sp: bootstrap\n\0");
    let platform = match DevicePlatform::new() {
        Ok(platform) => platform,
        Err(_) => {
            log(b"relay: platform init failed\n\0");
            return;
        }
    };
    log(b"relay: platform ok\n\0");
    let app = RelayApp::new(platform);

    let runtime = Runtime {
        app,
        started: false,
        req_len: 0,
        resp_len: 0,
        resp_off: 0,
        pending_response: false,
        waiting_for_close: false,
        setup_pending: false,
        hb_last: unsafe { system::system_get_time() },
        last_tcp: 0xff,
    };
    let storage = core::ptr::addr_of_mut!(RUNTIME_STORAGE) as *mut Runtime;
    core::ptr::write(storage, runtime);
    *core::ptr::addr_of_mut!(RUNTIME) = storage;
    log(b"relay: runtime ready\n\0");
}

#[inline(never)]
unsafe extern "C" fn loop_task(_events: *mut ETSEvent) {
    let ptr = *core::ptr::addr_of!(RUNTIME);
    if ptr.is_null() {
        bootstrap();
    } else {
        (*ptr).step();
    }
    system_soft_wdt_feed();
    let _ = system::system_os_post(LOOP_TASK_PRIORITY, 0, 0);
}

struct Runtime {
    app: RelayApp<DevicePlatform>,
    started: bool,
    req_len: usize,
    resp_len: usize,
    resp_off: usize,
    pending_response: bool,
    waiting_for_close: bool,
    setup_pending: bool,
    hb_last: u32,
    last_tcp: u8,
}

impl Runtime {
    #[inline(never)]
    fn start(&mut self) {
        log(b"A\n\0");
        let mut word = 0u32;
        let flash_result = unsafe {
            esp8266_nonos_sys::ets::ets_intr_lock();
            let result = esp8266_nonos_sys::flash::spi_flash_read(0x1000, &mut word, 4);
            esp8266_nonos_sys::ets::ets_intr_unlock();
            result
        };
        log(b"B\n\0");
        log(
            if flash_result == esp8266_nonos_sys::flash::SPI_FLASH_RESULT_OK {
                b"C\n\0"
            } else {
                b"D\n\0"
            },
        );
        log(b"relay: boot_config...\n\0");
        match self.app.boot_config() {
            Ok(Some(cfg)) => {
                log(b"relay: saved config, joining station\n\0");
                if self.app.platform_mut().start_station(&cfg).is_err() {
                    log(b"relay: station start failed, softap\n\0");
                    let _ = self.app.platform_mut().start_softap();
                }
            }
            _ => {
                log(b"relay: starting softap\n\0");
                let result = self.app.platform_mut().start_softap();
                log(if result.is_ok() {
                    b"relay: softap ok\n\0"
                } else {
                    b"relay: softap err\n\0"
                });
                esp8266_wifi_relay::log_ap_netif_state();
            }
        }
        log(b"relay: loop\n\0");
    }

    #[inline(never)]
    fn step(&mut self) {
        if !self.started {
            self.started = true;
            self.start();
            return;
        }
        let now = unsafe { system::system_get_time() };
        if now.wrapping_sub(self.hb_last) >= 2_000_000 {
            self.hb_last = now;
            log_heap();
        }
        let req_buf = unsafe { &mut *core::ptr::addr_of_mut!(REQUEST_BUF) };
        let resp_buf = unsafe { &mut *core::ptr::addr_of_mut!(RESPONSE_BUF) };

        self.app.platform_mut().poll_network();

        let code = tcp_state_code(self.app.platform().tcp_state());
        if code != self.last_tcp {
            self.last_tcp = code;
            if debug_enabled() {
                unsafe { ets_printf(b"relay: tcp %u\n\0".as_ptr(), code as u32) };
            }
        }

        if self.setup_pending {
            if let Some(len) = self.app.setup_poll(resp_buf) {
                self.setup_pending = false;
                if debug_enabled() {
                    unsafe { ets_printf(b"relay: setup done %u\n\0".as_ptr(), len as u32) };
                }
                if self.app.platform().tcp_state() == esp8266_net::TcpState::Established {
                    self.resp_len = len;
                    self.resp_off = 0;
                    self.pending_response = len > 0;
                    if debug_enabled() {
                        unsafe { ets_printf(b"relay: resp %u\n\0".as_ptr(), len as u32) };
                    }
                } else {
                    let _ = self.app.after_response();
                }
            }
        }

        match self.app.platform().tcp_state() {
            esp8266_net::TcpState::Established => {
                self.waiting_for_close = false;
                if self.pending_response {
                    if self.resp_off < self.resp_len {
                        let sent = self
                            .app
                            .platform_mut()
                            .tcp_send(&resp_buf[self.resp_off..self.resp_len]);
                        self.resp_off += sent;
                    }
                    if self.resp_off >= self.resp_len {
                        self.app.platform_mut().tcp_close();
                        self.pending_response = false;
                        self.waiting_for_close = true;
                    }
                } else if !self.setup_pending && self.req_len < req_buf.len() {
                    let n = self
                        .app
                        .platform_mut()
                        .tcp_recv(&mut req_buf[self.req_len..]);
                    if n > 0 {
                        self.req_len += n;
                    }
                    match request_len(&req_buf[..self.req_len]) {
                        Ok(Some(_)) => {
                            let setup_request =
                                match micro_http_server::Request::parse(&req_buf[..self.req_len]) {
                                    Ok(req) => {
                                        req.method == micro_http_server::Method::Post
                                            && req.path == "/setup"
                                    }
                                    Err(_) => false,
                                };
                            if setup_request {
                                let action = match micro_http_server::Request::parse(
                                    &req_buf[..self.req_len],
                                ) {
                                    Ok(req) => self.app.setup_begin(req.body, resp_buf),
                                    Err(_) => relay_core::SetupBegin::Reply(0),
                                };
                                match action {
                                    relay_core::SetupBegin::Reply(len) => {
                                        self.resp_len = len;
                                        if debug_enabled() {
                                            unsafe {
                                                ets_printf(
                                                    b"relay: resp %u\n\0".as_ptr(),
                                                    len as u32,
                                                )
                                            };
                                        }
                                        self.resp_off = 0;
                                        self.pending_response = len > 0;
                                    }
                                    relay_core::SetupBegin::JoinStarted => {
                                        self.setup_pending = true;
                                        log(b"relay: setup pending\n\0");
                                    }
                                }
                                self.req_len = 0;
                            } else {
                                self.resp_len = build_response(
                                    &mut self.app,
                                    &req_buf[..self.req_len],
                                    resp_buf,
                                );
                                if debug_enabled() {
                                    unsafe {
                                        ets_printf(
                                            b"relay: resp %u\n\0".as_ptr(),
                                            self.resp_len as u32,
                                        )
                                    };
                                }
                                self.resp_off = 0;
                                self.pending_response = self.resp_len > 0;
                                self.req_len = 0;
                            }
                        }
                        Ok(None) => {
                            if self.req_len == req_buf.len() {
                                self.resp_len = write_response(
                                    resp_buf,
                                    413,
                                    "text/plain",
                                    b"request too large",
                                )
                                .unwrap_or(0);
                                self.resp_off = 0;
                                self.pending_response = self.resp_len > 0;
                                self.req_len = 0;
                            }
                        }
                        Err(err) => {
                            let message = match err {
                                ParseError::BodyTooLarge => "payload too large",
                                ParseError::HeaderTooLarge => "request headers too large",
                                _ => "bad request",
                            };
                            self.resp_len = write_response(
                                resp_buf,
                                if matches!(err, ParseError::BodyTooLarge) {
                                    413
                                } else {
                                    400
                                },
                                "text/plain",
                                message.as_bytes(),
                            )
                            .unwrap_or(0);
                            self.resp_off = 0;
                            self.pending_response = self.resp_len > 0;
                            self.req_len = 0;
                        }
                    }
                }
            }
            esp8266_net::TcpState::Closed | esp8266_net::TcpState::TimeWait => {
                if self.waiting_for_close || self.req_len > 0 || self.resp_len > 0 {
                    let _ = self.app.after_response();
                }
                self.req_len = 0;
                self.resp_len = 0;
                self.resp_off = 0;
                self.pending_response = false;
                self.waiting_for_close = false;
                self.app.platform_mut().recycle_timewait();
            }
            _ => {
                if self.pending_response && self.resp_off < self.resp_len {
                    let sent = self
                        .app
                        .platform_mut()
                        .tcp_send(&resp_buf[self.resp_off..self.resp_len]);
                    self.resp_off += sent;
                    if self.resp_off >= self.resp_len {
                        self.app.platform_mut().tcp_close();
                        self.pending_response = false;
                        self.waiting_for_close = true;
                    }
                }
            }
        }
    }
}

fn tcp_state_code(state: esp8266_net::TcpState) -> u8 {
    use esp8266_net::TcpState::*;
    match state {
        Closed => 0,
        Listen => 1,
        SynSent => 2,
        SynReceived => 3,
        Established => 4,
        FinWait1 => 5,
        FinWait2 => 6,
        CloseWait => 7,
        Closing => 8,
        LastAck => 9,
        TimeWait => 10,
    }
}

fn build_response(app: &mut RelayApp<DevicePlatform>, raw: &[u8], out: &mut [u8]) -> usize {
    let req = match Request::parse(raw) {
        Ok(req) => req,
        Err(_) => {
            return write_response(out, 400, "text/plain", b"bad request").unwrap_or(0);
        }
    };
    let result = {
        let mut writer = ResponseWriter::new(out);
        app.handle_request(&req, &mut writer)
            .map(|_| writer.bytes_written())
    };
    match result {
        Ok(len) => len,
        Err(_) => write_response(out, 500, "text/plain", b"internal error").unwrap_or(0),
    }
}
