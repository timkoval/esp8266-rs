use micro_http_server::{
    dispatch, write_response, HttpError, Method, Request, ResponseWriter, Route,
};
use protocol::{encode_frame, FrameError, MAX_FRAME, MAX_PAYLOAD};

use crate::config::{valid_baud, ConfigError, DeviceConfig, DEFAULT_UART_BAUD, MAX_CONFIG_BYTES};
use crate::json::{parse_setup, JsonWriter, SetupJsonError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Ap,
    Sta,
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
pub enum PlatformError {
    Storage,
    Wifi,
    Uart,
    Unsupported,
}

pub trait Platform {
    fn config_load(&mut self, out: &mut [u8]) -> Result<Option<usize>, PlatformError>;
    fn config_save(&mut self, bytes: &[u8]) -> Result<(), PlatformError>;
    fn config_clear(&mut self) -> Result<(), PlatformError>;

    fn wifi_mode(&self) -> Mode;
    fn sta_ip(&self) -> Option<[u8; 4]>;
    fn sta_error(&self) -> Option<&'static str> {
        None
    }

    /// Begin joining the station without blocking; progress is reported by
    /// [`Self::join_status`].
    fn join_start(&mut self, ssid: &str, password: &str) -> Result<(), JoinError>;
    /// Returns `None` while the join is still in progress.
    fn join_status(&mut self) -> Option<Result<[u8; 4], JoinError>>;
    fn drop_softap(&mut self) -> Result<(), PlatformError>;
    fn start_softap(&mut self) -> Result<(), PlatformError>;
    fn set_uart_baud(&mut self, baud: u32) -> Result<(), PlatformError>;
    fn relay_frame(&mut self, frame: &[u8]) -> Result<(), PlatformError>;

    /// If true, `/setup` persists the configuration and restarts into station
    /// mode instead of joining while the setup SoftAP is still up.
    fn setup_deferred(&self) -> bool {
        false
    }

    /// Called after the `/setup` response has been flushed in deferred mode.
    fn restart(&mut self) -> Result<(), PlatformError> {
        Ok(())
    }

    /// Switch the shared UART0 between debug console and relay-only output.
    fn set_debug(&mut self, _enabled: bool) -> Result<(), PlatformError> {
        Ok(())
    }
}

/// Result of starting a nonblocking `/setup` request.
pub enum SetupBegin {
    /// A complete HTTP response has been written into the buffer; length is
    /// the number of bytes.
    Reply(usize),
    /// The station join is in progress; poll [`RelayApp::setup_poll`].
    JoinStarted,
}

pub struct RelayApp<P> {
    platform: P,
    uart_baud: u32,
    pending_drop_ap: bool,
    pending_restart: bool,
    pending_setup: Option<DeviceConfig>,
}

impl<P: Platform> RelayApp<P> {
    pub fn new(platform: P) -> Self {
        Self {
            platform,
            uart_baud: DEFAULT_UART_BAUD,
            pending_drop_ap: false,
            pending_restart: false,
            pending_setup: None,
        }
    }

    pub fn platform(&self) -> &P {
        &self.platform
    }

    pub fn platform_mut(&mut self) -> &mut P {
        &mut self.platform
    }

    /// Load a saved config at boot, applying its UART baud rate and returning
    /// the saved settings for the network backend.
    pub fn boot_config(&mut self) -> Result<Option<DeviceConfig>, PlatformError> {
        let mut buf = [0u8; MAX_CONFIG_BYTES];
        let Some(len) = self.platform.config_load(&mut buf)? else {
            return Ok(None);
        };
        let cfg = DeviceConfig::decode(&buf[..len]).map_err(|_| PlatformError::Storage)?;
        self.set_baud(cfg.uart_baud)?;
        Ok(Some(cfg))
    }

    /// Load a saved config at boot, applying its UART baud rate.
    pub fn boot(&mut self) -> Result<bool, PlatformError> {
        Ok(self.boot_config()?.is_some())
    }

    fn set_baud(&mut self, baud: u32) -> Result<(), PlatformError> {
        self.platform.set_uart_baud(baud)?;
        self.uart_baud = baud;
        Ok(())
    }

    /// Complete deferred work after the HTTP response has been flushed.
    pub fn after_response(&mut self) -> Result<(), PlatformError> {
        if self.pending_drop_ap {
            self.pending_drop_ap = false;
            self.platform.drop_softap()?;
        }
        if self.pending_restart {
            self.pending_restart = false;
            self.platform.restart()?;
        }
        Ok(())
    }

    fn deferred_setup(
        &mut self,
        input: &crate::json::SetupInput,
        baud: u32,
        out: &mut [u8],
    ) -> usize {
        let cfg = DeviceConfig {
            wifi_ssid: input.wifi_ssid.clone(),
            wifi_password: input.wifi_password.clone(),
            uart_baud: baud,
        };
        let mut encoded = [0u8; MAX_CONFIG_BYTES];
        let len = match cfg.encode(&mut encoded) {
            Ok(len) => len,
            Err(ConfigError::BufferTooSmall) => {
                return json_error_buf(out, 500, "config too large");
            }
            Err(ConfigError::Invalid) => {
                return json_error_buf(out, 500, "config encode failed");
            }
        };
        if self.platform.config_save(&encoded[..len]).is_err() {
            return json_error_buf(out, 503, "config save failed");
        }
        self.pending_restart = true;
        json_buf(out, 200, |j| j.push(b"{\"ok\":true,\"rebooting\":true}"))
    }

    /// Nonblocking `/setup` entry point used by the firmware event loop.
    /// Writes a complete HTTP response to `out` when it returns `Reply`.
    pub fn setup_begin(&mut self, body: &[u8], out: &mut [u8]) -> SetupBegin {
        let input = match parse_setup(body) {
            Ok(input) => input,
            Err(err) => {
                return SetupBegin::Reply(json_error_buf(out, 400, setup_error_message(err)));
            }
        };
        let baud = input.uart_baud.unwrap_or(self.uart_baud);
        if !valid_baud(baud) {
            return SetupBegin::Reply(json_error_buf(out, 400, "invalid uart_baud"));
        }
        if self.set_baud(baud).is_err() {
            return SetupBegin::Reply(json_error_buf(out, 503, "uart config failed"));
        }
        if self.platform.setup_deferred() {
            let len = self.deferred_setup(&input, baud, out);
            return SetupBegin::Reply(len);
        }
        if let Err(err) = self
            .platform
            .join_start(&input.wifi_ssid, &input.wifi_password)
        {
            return SetupBegin::Reply(json_error_buf(out, 503, err.message()));
        }
        self.pending_setup = Some(DeviceConfig {
            wifi_ssid: input.wifi_ssid,
            wifi_password: input.wifi_password,
            uart_baud: baud,
        });
        SetupBegin::JoinStarted
    }

    /// Poll an in-progress `/setup`. Returns `Some(len)` with a complete HTTP
    /// response written to `out` when the join has finished.
    pub fn setup_poll(&mut self, out: &mut [u8]) -> Option<usize> {
        self.pending_setup.as_ref()?;
        match self.platform.join_status()? {
            Err(err) => {
                self.pending_setup = None;
                Some(json_error_buf(out, 503, err.message()))
            }
            Ok(ip) => {
                let cfg = self.pending_setup.take()?;
                let mut encoded = [0u8; MAX_CONFIG_BYTES];
                let len = match cfg.encode(&mut encoded) {
                    Ok(len) => len,
                    Err(ConfigError::BufferTooSmall) => {
                        return Some(json_error_buf(out, 500, "config too large"));
                    }
                    Err(ConfigError::Invalid) => {
                        return Some(json_error_buf(out, 500, "config encode failed"));
                    }
                };
                if self.platform.config_save(&encoded[..len]).is_err() {
                    return Some(json_error_buf(out, 503, "config save failed"));
                }
                self.pending_drop_ap = true;
                Some(json_buf(out, 200, |j| {
                    j.push(b"{\"sta_ip\":")?;
                    j.push_ipv4(ip)?;
                    j.push(b"}")
                }))
            }
        }
    }

    pub fn setup_pending(&self) -> bool {
        self.pending_setup.is_some()
    }

    pub fn handle_request(
        &mut self,
        req: &Request<'_>,
        writer: &mut ResponseWriter<'_>,
    ) -> Result<(), HttpError> {
        let routes: [Route<Self>; 6] = [
            Route {
                method: Method::Get,
                path: "/status",
                handler: handle_status::<P>,
            },
            Route {
                method: Method::Post,
                path: "/setup",
                handler: handle_setup::<P>,
            },
            Route {
                method: Method::Post,
                path: "/setup/forget",
                handler: handle_forget::<P>,
            },
            Route {
                method: Method::Post,
                path: "/relay",
                handler: handle_relay::<P>,
            },
            Route {
                method: Method::Post,
                path: "/debug/on",
                handler: handle_debug_on::<P>,
            },
            Route {
                method: Method::Post,
                path: "/debug/off",
                handler: handle_debug_off::<P>,
            },
        ];
        dispatch(&routes, self, req, writer)
    }
}

fn setup_error_message(err: SetupJsonError) -> &'static str {
    match err {
        SetupJsonError::BadJson => "bad json",
        SetupJsonError::MissingSsid => "missing wifi_ssid",
        SetupJsonError::SsidTooLong => "wifi_ssid too long",
        SetupJsonError::PasswordTooLong => "wifi_password too long",
        SetupJsonError::InvalidBaud => "invalid uart_baud",
    }
}

fn with_json<F>(writer: &mut ResponseWriter<'_>, status: u16, build: F) -> Result<(), HttpError>
where
    F: FnOnce(&mut JsonWriter<'_>) -> Result<(), ()>,
{
    let mut buf = [0u8; 256];
    let len = {
        let mut j = JsonWriter::new(&mut buf);
        build(&mut j).map_err(|_| HttpError::BufferTooSmall)?;
        j.finish().len()
    };
    writer.json(status, &buf[..len])?;
    Ok(())
}

fn json_error(
    writer: &mut ResponseWriter<'_>,
    status: u16,
    message: &str,
) -> Result<(), HttpError> {
    with_json(writer, status, |j| {
        j.push(b"{\"error\":")?;
        j.push_quoted(message)?;
        j.push(b"}")
    })
}

fn json_buf(
    out: &mut [u8],
    status: u16,
    build: impl FnOnce(&mut JsonWriter<'_>) -> Result<(), ()>,
) -> usize {
    let mut body = [0u8; 256];
    let len = {
        let mut j = JsonWriter::new(&mut body);
        if build(&mut j).is_err() {
            return 0;
        }
        j.finish().len()
    };
    match write_response(out, status, "application/json", &body[..len]) {
        Ok(len) => len,
        Err(_) => 0,
    }
}

fn json_error_buf(out: &mut [u8], status: u16, message: &str) -> usize {
    json_buf(out, status, |j| {
        j.push(b"{\"error\":")?;
        j.push_quoted(message)?;
        j.push(b"}")
    })
}

fn handle_status<P: Platform>(
    app: &mut RelayApp<P>,
    _req: &Request<'_>,
    writer: &mut ResponseWriter<'_>,
) -> Result<(), HttpError> {
    let mode = match app.platform.wifi_mode() {
        Mode::Ap => "ap",
        Mode::Sta => "sta",
    };
    let ip = app.platform.sta_ip();
    let err = app.platform.sta_error();
    let baud = app.uart_baud;
    with_json(writer, 200, |j| {
        j.push(b"{\"mode\":")?;
        j.push_quoted(mode)?;
        j.push(b",\"ip\":")?;
        match ip {
            Some(ip) => j.push_ipv4(ip)?,
            None => j.push(b"null")?,
        }
        j.push(b",\"sta_error\":")?;
        match err {
            Some(err) => j.push_quoted(err)?,
            None => j.push(b"null")?,
        }
        j.push(b",\"uart_baud\":")?;
        j.push_u32(baud)?;
        j.push(b"}")
    })
}

fn handle_setup<P: Platform>(
    app: &mut RelayApp<P>,
    req: &Request<'_>,
    writer: &mut ResponseWriter<'_>,
) -> Result<(), HttpError> {
    let input = match parse_setup(req.body) {
        Ok(input) => input,
        Err(err) => return json_error(writer, 400, setup_error_message(err)),
    };
    let baud = input.uart_baud.unwrap_or(app.uart_baud);
    if !valid_baud(baud) {
        return json_error(writer, 400, "invalid uart_baud");
    }

    if app.set_baud(baud).is_err() {
        return json_error(writer, 503, "uart config failed");
    }

    if app.platform.setup_deferred() {
        let mut out = [0u8; 512];
        let len = app.deferred_setup(&input, baud, &mut out);
        return writer.respond_raw(&out[..len]);
    }

    if let Err(err) = app
        .platform
        .join_start(&input.wifi_ssid, &input.wifi_password)
    {
        return json_error(writer, 503, err.message());
    }
    let ip = match app.platform.join_status() {
        Some(Ok(ip)) => ip,
        Some(Err(err)) => return json_error(writer, 503, err.message()),
        None => return json_error(writer, 503, "join timeout"),
    };

    let cfg = DeviceConfig {
        wifi_ssid: input.wifi_ssid,
        wifi_password: input.wifi_password,
        uart_baud: baud,
    };
    let mut encoded = [0u8; MAX_CONFIG_BYTES];
    let len = match cfg.encode(&mut encoded) {
        Ok(len) => len,
        Err(ConfigError::BufferTooSmall) => return json_error(writer, 500, "config too large"),
        Err(ConfigError::Invalid) => return json_error(writer, 500, "config encode failed"),
    };
    if app.platform.config_save(&encoded[..len]).is_err() {
        return json_error(writer, 503, "config save failed");
    }
    app.pending_drop_ap = true;

    with_json(writer, 200, |j| {
        j.push(b"{\"sta_ip\":")?;
        j.push_ipv4(ip)?;
        j.push(b"}")
    })
}

fn handle_forget<P: Platform>(
    app: &mut RelayApp<P>,
    _req: &Request<'_>,
    writer: &mut ResponseWriter<'_>,
) -> Result<(), HttpError> {
    if app.platform.config_clear().is_err() {
        return json_error(writer, 503, "config clear failed");
    }
    if app.platform.start_softap().is_err() {
        return json_error(writer, 503, "softap start failed");
    }
    if app.set_baud(DEFAULT_UART_BAUD).is_err() {
        return json_error(writer, 503, "uart config failed");
    }
    writer.json(200, b"{\"ok\":true}")?;
    Ok(())
}

fn handle_relay<P: Platform>(
    app: &mut RelayApp<P>,
    req: &Request<'_>,
    writer: &mut ResponseWriter<'_>,
) -> Result<(), HttpError> {
    if app.platform.wifi_mode() != Mode::Sta {
        return json_error(writer, 503, "not on home network");
    }
    if req.body.len() > MAX_PAYLOAD {
        return json_error(writer, 413, "payload too large");
    }
    let mut frame = [0u8; MAX_FRAME];
    let frame_len = match encode_frame(req.body, &mut frame) {
        Ok(len) => len,
        Err(FrameError::PayloadTooLarge) => return json_error(writer, 413, "payload too large"),
        Err(_) => return json_error(writer, 500, "frame encode failed"),
    };
    if app.platform.relay_frame(&frame[..frame_len]).is_err() {
        return json_error(writer, 503, "uart relay failed");
    }
    let payload_len = req.body.len() as u32;
    with_json(writer, 200, |j| {
        j.push(b"{\"ok\":true,\"bytes\":")?;
        j.push_u32(payload_len)?;
        j.push(b"}")
    })
}

fn handle_debug_on<P: Platform>(
    app: &mut RelayApp<P>,
    _req: &Request<'_>,
    writer: &mut ResponseWriter<'_>,
) -> Result<(), HttpError> {
    if app.platform.set_debug(true).is_err() {
        return json_error(writer, 503, "debug switch failed");
    }
    with_json(writer, 200, |j| j.push(b"{\"debug\":true}"))
}

fn handle_debug_off<P: Platform>(
    app: &mut RelayApp<P>,
    _req: &Request<'_>,
    writer: &mut ResponseWriter<'_>,
) -> Result<(), HttpError> {
    if app.platform.set_debug(false).is_err() {
        return json_error(writer, 503, "debug switch failed");
    }
    with_json(writer, 200, |j| j.push(b"{\"debug\":false}"))
}
