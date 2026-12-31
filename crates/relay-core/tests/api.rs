use micro_http_server::{Request, ResponseWriter};
use protocol::{decode_frame, MAX_FRAME};
use relay_core::{
    parse_setup, DeviceConfig, JoinError, Mode, Platform, PlatformError, RelayApp, SetupJsonError,
    DEFAULT_UART_BAUD,
};

struct MockPlatform {
    config: Option<Vec<u8>>,
    mode: Mode,
    ip: Option<[u8; 4]>,
    join_result: Result<[u8; 4], JoinError>,
    join_calls: usize,
    dropped_ap: usize,
    started_ap: usize,
    baud: u32,
    relayed: Vec<Vec<u8>>,
    relay_error: bool,
}

impl MockPlatform {
    fn new() -> Self {
        Self {
            config: None,
            mode: Mode::Ap,
            ip: None,
            join_result: Ok([192, 168, 1, 50]),
            join_calls: 0,
            dropped_ap: 0,
            started_ap: 0,
            baud: DEFAULT_UART_BAUD,
            relayed: Vec::new(),
            relay_error: false,
        }
    }
}

impl Platform for MockPlatform {
    fn config_load(&mut self, out: &mut [u8]) -> Result<Option<usize>, PlatformError> {
        match &self.config {
            Some(bytes) => {
                if bytes.len() > out.len() {
                    return Err(PlatformError::Storage);
                }
                out[..bytes.len()].copy_from_slice(bytes);
                Ok(Some(bytes.len()))
            }
            None => Ok(None),
        }
    }

    fn config_save(&mut self, bytes: &[u8]) -> Result<(), PlatformError> {
        self.config = Some(bytes.to_vec());
        Ok(())
    }

    fn config_clear(&mut self) -> Result<(), PlatformError> {
        self.config = None;
        Ok(())
    }

    fn wifi_mode(&self) -> Mode {
        self.mode
    }

    fn sta_ip(&self) -> Option<[u8; 4]> {
        self.ip
    }

    fn join_start(&mut self, _ssid: &str, _password: &str) -> Result<(), JoinError> {
        self.join_calls += 1;
        Ok(())
    }

    fn join_status(&mut self) -> Option<Result<[u8; 4], JoinError>> {
        let result = self.join_result.map(|ip| {
            self.mode = Mode::Sta;
            self.ip = Some(ip);
            ip
        });
        Some(result)
    }

    fn drop_softap(&mut self) -> Result<(), PlatformError> {
        self.dropped_ap += 1;
        Ok(())
    }

    fn start_softap(&mut self) -> Result<(), PlatformError> {
        self.started_ap += 1;
        self.mode = Mode::Ap;
        self.ip = None;
        Ok(())
    }

    fn set_uart_baud(&mut self, baud: u32) -> Result<(), PlatformError> {
        self.baud = baud;
        Ok(())
    }

    fn relay_frame(&mut self, frame: &[u8]) -> Result<(), PlatformError> {
        if self.relay_error {
            return Err(PlatformError::Uart);
        }
        self.relayed.push(frame.to_vec());
        Ok(())
    }
}

fn request(app: &mut RelayApp<MockPlatform>, raw: &[u8]) -> Vec<u8> {
    let req = Request::parse(raw).unwrap();
    let mut buf = [0u8; 1024];
    let n = {
        let mut writer = ResponseWriter::new(&mut buf);
        app.handle_request(&req, &mut writer).unwrap();
        writer.bytes_written()
    };
    let response = buf[..n].to_vec();
    app.after_response().unwrap();
    response
}

fn body(response: &[u8]) -> &[u8] {
    let sep = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    &response[sep + 4..]
}

fn post(path: &str, body: &[u8]) -> Vec<u8> {
    let mut raw = format!(
        "POST {path} HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    raw.extend_from_slice(body);
    raw
}

fn get(path: &str) -> Vec<u8> {
    format!("GET {path} HTTP/1.1\r\n\r\n").into_bytes()
}

#[test]
fn setup_status_relay_flow() {
    let mut app = RelayApp::new(MockPlatform::new());
    assert!(!app.boot().unwrap());

    let setup =
        b"{\"wifi_ssid\":\"home-ssid\",\"wifi_password\":\"home-password\",\"uart_baud\":115200}";
    let resp = request(&mut app, &post("/setup", setup));
    assert!(
        resp.starts_with(b"HTTP/1.1 200 OK"),
        "{:?}",
        String::from_utf8_lossy(&resp)
    );
    assert_eq!(body(&resp), b"{\"sta_ip\":\"192.168.1.50\"}");
    assert_eq!(app.platform().join_calls, 1);
    assert_eq!(app.platform().dropped_ap, 1);
    assert_eq!(app.platform().baud, 115200);

    let saved = app.platform().config.clone().unwrap();
    let cfg = DeviceConfig::decode(&saved).unwrap();
    assert_eq!(cfg.wifi_ssid, "home-ssid");
    assert_eq!(cfg.wifi_password, "home-password");
    assert_eq!(cfg.uart_baud, 115200);

    let resp = request(&mut app, &get("/status"));
    assert!(resp.starts_with(b"HTTP/1.1 200 OK"));
    assert_eq!(
        body(&resp),
        b"{\"mode\":\"sta\",\"ip\":\"192.168.1.50\",\"sta_error\":null,\"uart_baud\":115200}"
    );

    let payload = [0x01, 0x02, 0x00, 0xFE, 0x7F];
    let resp = request(&mut app, &post("/relay", &payload));
    assert!(resp.starts_with(b"HTTP/1.1 200 OK"));
    assert_eq!(body(&resp), b"{\"ok\":true,\"bytes\":5}");
    assert_eq!(app.platform().relayed.len(), 1);

    let mut decoded = [0u8; MAX_FRAME];
    let n = decode_frame(&app.platform().relayed[0], &mut decoded).unwrap();
    assert_eq!(&decoded[..n], &payload);
}

#[test]
fn setup_join_failure_leaves_config_untouched() {
    let mut platform = MockPlatform::new();
    platform.join_result = Err(JoinError::WrongPassword);
    let mut app = RelayApp::new(platform);

    let resp = request(
        &mut app,
        &post(
            "/setup",
            b"{\"wifi_ssid\":\"home\",\"wifi_password\":\"wrong\"}",
        ),
    );
    assert!(resp.starts_with(b"HTTP/1.1 503 Service Unavailable"));
    assert_eq!(body(&resp), b"{\"error\":\"wrong password\"}");
    assert!(app.platform().config.is_none());
    assert_eq!(app.platform().mode, Mode::Ap);
    assert_eq!(app.platform().dropped_ap, 0);
}

#[test]
fn setup_rejects_bad_input() {
    let mut app = RelayApp::new(MockPlatform::new());

    let resp = request(&mut app, &post("/setup", b"{not json}"));
    assert!(resp.starts_with(b"HTTP/1.1 400 Bad Request"));

    let resp = request(&mut app, &post("/setup", b"{\"wifi_password\":\"x\"}"));
    assert_eq!(body(&resp), b"{\"error\":\"missing wifi_ssid\"}");

    let long_ssid = "s".repeat(33);
    let json = format!("{{\"wifi_ssid\":\"{long_ssid}\"}}");
    let resp = request(&mut app, &post("/setup", json.as_bytes()));
    assert!(resp.starts_with(b"HTTP/1.1 400 Bad Request"));
    assert_eq!(body(&resp), b"{\"error\":\"wifi_ssid too long\"}");

    let resp = request(
        &mut app,
        &post("/setup", b"{\"wifi_ssid\":\"home\",\"uart_baud\":123}"),
    );
    assert!(resp.starts_with(b"HTTP/1.1 400 Bad Request"));
    assert_eq!(body(&resp), b"{\"error\":\"invalid uart_baud\"}");
    assert_eq!(app.platform().join_calls, 0);
}

#[test]
fn relay_requires_station_mode() {
    let mut app = RelayApp::new(MockPlatform::new());
    let resp = request(&mut app, &post("/relay", b"abc"));
    assert!(resp.starts_with(b"HTTP/1.1 503 Service Unavailable"));
    assert_eq!(body(&resp), b"{\"error\":\"not on home network\"}");

    let mut platform = MockPlatform::new();
    platform.mode = Mode::Sta;
    platform.ip = Some([10, 0, 0, 2]);
    let mut app = RelayApp::new(platform);
    let resp = request(&mut app, &post("/relay", &[0u8; 257]));
    assert!(resp.starts_with(b"HTTP/1.1 413 Payload Too Large"));
}

#[test]
fn forget_clears_config_and_restarts_softap() {
    let mut app = RelayApp::new(MockPlatform::new());
    let _ = request(
        &mut app,
        &post(
            "/setup",
            b"{\"wifi_ssid\":\"home\",\"wifi_password\":\"pw\",\"uart_baud\":9600}",
        ),
    );
    assert_eq!(app.platform().mode, Mode::Sta);

    let resp = request(&mut app, &post("/setup/forget", b""));
    assert!(resp.starts_with(b"HTTP/1.1 200 OK"));
    assert_eq!(body(&resp), b"{\"ok\":true}");
    assert!(app.platform().config.is_none());
    assert_eq!(app.platform().mode, Mode::Ap);
    assert_eq!(app.platform().started_ap, 1);
    assert_eq!(app.platform().baud, DEFAULT_UART_BAUD);
}

#[test]
fn boot_restores_baud_from_saved_config() {
    let mut platform = MockPlatform::new();
    let cfg = DeviceConfig {
        wifi_ssid: "home".try_into().unwrap(),
        wifi_password: "password".try_into().unwrap(),
        uart_baud: 38400,
    };
    let mut raw = [0u8; 128];
    let len = cfg.encode(&mut raw).unwrap();
    platform.config = Some(raw[..len].to_vec());
    let mut app = RelayApp::new(platform);
    assert!(app.boot().unwrap());
    assert_eq!(app.platform().baud, 38400);
}

#[test]
fn parses_setup_json_details() {
    let input = parse_setup(
        b"{\"wifi_ssid\":\"caf\\u00e9\",\"wifi_password\":\"p\\\\w\",\"uart_baud\":57600,\"extra\":true}",
    )
    .unwrap();
    assert_eq!(input.wifi_ssid, "café");
    assert_eq!(input.wifi_password, "p\\w");
    assert_eq!(input.uart_baud, Some(57600));

    assert_eq!(
        parse_setup(b"{\"wifi_ssid\":\"x\",\"uart_baud\":57600} trailing").unwrap_err(),
        SetupJsonError::BadJson
    );
    assert_eq!(
        parse_setup(b"{\"wifi_ssid\":\"x\",\"uart_baud\":1200}").unwrap_err(),
        SetupJsonError::InvalidBaud
    );
}
