use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heapless::{String as HString, Vec as HVec};
use protocol::{Command, Envelope, Slide, MAX_SLIDES, MAX_SLIDE_LINE, PROTOCOL_VERSION};

use crate::client::{ApiError, Endpoint, HttpClient, StatusResponse};

pub const DEFAULT_SOFTAP_HOST: &str = "192.168.4.1";

pub const COMMAND_KINDS: [&str; 6] = ["Ping", "SetPin", "SetPwm", "Text", "RawBytes", "Slides"];

pub const DEFAULT_SLIDE_HOLD_MS: u16 = 3000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Main,
    Setup,
}

pub struct SetupForm {
    pub host: String,
    pub ssid: String,
    pub password: String,
    pub baud: String,
    pub focus: usize,
    pub message: String,
    pub busy: bool,
}

pub struct MainForm {
    pub host: String,
    pub kind: usize,
    pub pin: String,
    pub high: String,
    pub duty: String,
    pub text: String,
    pub raw_hex: String,
    pub slides: String,
    pub repeat: String,
    pub focus: usize,
    pub status: Option<StatusResponse>,
    pub status_error: Option<String>,
    pub log: Vec<String>,
    pub seq: u16,
}

impl MainForm {
    fn new(host: String) -> Self {
        Self {
            host,
            kind: 0,
            pin: "13".to_string(),
            high: "true".to_string(),
            duty: "128".to_string(),
            text: String::new(),
            raw_hex: String::new(),
            slides: String::new(),
            repeat: "false".to_string(),
            focus: 0,
            status: None,
            status_error: None,
            log: Vec::new(),
            seq: 1,
        }
    }

    pub fn field_count(&self) -> usize {
        match self.kind {
            1 => 4,
            2 => 4,
            3 => 3,
            4 => 3,
            5 => 4,
            _ => 2,
        }
    }

    fn clamp_focus(&mut self) {
        let max = self.field_count() - 1;
        if self.focus > max {
            self.focus = max;
        }
    }

    fn push_log(&mut self, line: String) {
        self.log.push(line);
        if self.log.len() > 200 {
            self.log.drain(0..self.log.len() - 200);
        }
    }
}

pub struct App {
    pub screen: Screen,
    pub main: MainForm,
    pub setup: SetupForm,
    pub quit: bool,
}

impl App {
    pub fn new(host: Option<&str>, start_setup: bool) -> Self {
        let host = host
            .map(|s| s.to_string())
            .unwrap_or_else(|| DEFAULT_SOFTAP_HOST.to_string());
        let mut app = Self {
            screen: if start_setup {
                Screen::Setup
            } else {
                Screen::Main
            },
            main: MainForm::new(host.clone()),
            setup: SetupForm {
                host: DEFAULT_SOFTAP_HOST.to_string(),
                ssid: String::new(),
                password: String::new(),
                baud: "57600".to_string(),
                focus: 0,
                message: String::new(),
                busy: false,
            },
            quit: false,
        };
        if !start_setup {
            app.refresh_status();
        }
        app
    }

    pub fn refresh_status(&mut self) {
        let endpoint = match Endpoint::parse(&self.main.host) {
            Ok(ep) => ep,
            Err(err) => {
                self.main.status_error = Some(err.to_string());
                return;
            }
        };
        let client = HttpClient::new(endpoint);
        match client.status() {
            Ok(status) => {
                self.main.push_log(format!(
                    "status: mode={} ip={:?} baud={:?}",
                    status.mode, status.ip, status.uart_baud
                ));
                self.main.status = Some(status);
                self.main.status_error = None;
            }
            Err(err) => {
                self.main.push_log(format!("status failed: {err}"));
                self.main.status = None;
                self.main.status_error = Some(err.to_string());
            }
        }
    }

    pub fn send_current(&mut self) {
        let command = match build_command(&self.main) {
            Ok(command) => command,
            Err(err) => {
                self.main.push_log(format!("send error: {err}"));
                return;
            }
        };
        let endpoint = match Endpoint::parse(&self.main.host) {
            Ok(ep) => ep,
            Err(err) => {
                self.main.push_log(format!("send error: {err}"));
                return;
            }
        };
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            seq: self.main.seq,
            payload: command,
        };
        let client = HttpClient::new(endpoint);
        match client.relay(&envelope) {
            Ok(result) => {
                self.main.seq = self.main.seq.wrapping_add(1);
                self.main.push_log(format!(
                    "sent seq={} {} -> {} bytes",
                    envelope.seq, COMMAND_KINDS[self.main.kind], result.bytes
                ));
            }
            Err(err) => {
                self.main.push_log(format!("send failed: {err}"));
            }
        }
    }

    pub fn submit_setup(&mut self) {
        let endpoint = match Endpoint::parse(&self.setup.host) {
            Ok(ep) => ep,
            Err(err) => {
                self.setup.message = format!("setup error: {err}");
                return;
            }
        };
        let baud = if self.setup.baud.trim().is_empty() {
            None
        } else {
            match self.setup.baud.trim().parse::<u32>() {
                Ok(value) => Some(value),
                Err(_) => {
                    self.setup.message = "setup error: invalid baud rate".to_string();
                    return;
                }
            }
        };
        self.setup.busy = true;
        let client = HttpClient::new(endpoint.clone());
        match client.setup(&self.setup.ssid, &self.setup.password, baud) {
            Ok(response) => {
                self.setup.busy = false;
                if let Some(ip) = response.sta_ip.as_deref() {
                    self.setup.message = format!("Setup OK: station IP {ip}");
                    let next_host = endpoint.with_ip_keep_port(ip).display();
                    self.main.host = next_host;
                    self.main
                        .push_log(format!("setup OK: {} now at {}", self.setup.ssid, ip));
                    self.screen = Screen::Main;
                    self.refresh_status();
                } else {
                    self.setup.message = format!(
                        "Setup OK: {} is restarting into station mode; IP appears in serial log (sta ip)",
                        self.setup.ssid
                    );
                    self.main.push_log(format!(
                        "setup OK: {} saved, device restarting; check serial monitor for its IP",
                        self.setup.ssid
                    ));
                }
            }
            Err(err) => {
                self.setup.busy = false;
                self.setup.message = format!("setup failed: {err}");
            }
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('c') => {
                    self.quit = true;
                    return;
                }
                KeyCode::Char('r') if self.screen == Screen::Main => {
                    self.refresh_status();
                    return;
                }
                KeyCode::Char('s') if self.screen == Screen::Main => {
                    self.send_current();
                    return;
                }
                KeyCode::Char('o') => {
                    self.screen = match self.screen {
                        Screen::Main => Screen::Setup,
                        Screen::Setup => Screen::Main,
                    };
                    return;
                }
                _ => {}
            }
        }
        match self.screen {
            Screen::Setup => self.setup_key(key),
            Screen::Main => self.main_key(key),
        }
    }

    fn setup_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Tab | KeyCode::Down => {
                self.setup.focus = (self.setup.focus + 1) % 4;
            }
            KeyCode::BackTab | KeyCode::Up => {
                self.setup.focus = (self.setup.focus + 3) % 4;
            }
            KeyCode::Esc => {
                self.screen = Screen::Main;
            }
            KeyCode::Enter => {
                if !self.setup.busy {
                    self.submit_setup();
                }
            }
            KeyCode::Backspace => {
                let field = setup_field(&mut self.setup);
                field.pop();
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::ALT) => {
                if self.setup.focus == 3 && !c.is_ascii_digit() {
                    return;
                }
                let field = setup_field(&mut self.setup);
                field.push(c);
            }
            _ => {}
        }
    }

    fn main_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Tab | KeyCode::Down => {
                self.main.focus = (self.main.focus + 1) % self.main.field_count();
            }
            KeyCode::BackTab | KeyCode::Up => {
                let count = self.main.field_count();
                self.main.focus = (self.main.focus + count - 1) % count;
            }
            KeyCode::Left | KeyCode::Right if self.main.focus == 1 => {
                let count = COMMAND_KINDS.len();
                if key.code == KeyCode::Right {
                    self.main.kind = (self.main.kind + 1) % count;
                } else {
                    self.main.kind = (self.main.kind + count - 1) % count;
                }
                self.main.clamp_focus();
            }
            KeyCode::Enter => {
                self.send_current();
            }
            KeyCode::Backspace if self.main.focus != 1 => {
                let field = main_field(&mut self.main);
                if let Some(field) = field {
                    field.pop();
                }
            }
            KeyCode::Char(c) if self.main.focus != 1 => {
                if key.modifiers.contains(KeyModifiers::ALT) {
                    return;
                }
                if self.main.focus == 2
                    && self.main.kind == 4
                    && !(c.is_ascii_hexdigit() || c == ' ')
                {
                    return;
                }
                if let Some(field) = main_field(&mut self.main) {
                    field.push(c);
                }
            }
            _ => {}
        }
    }

    pub fn help_text(&self) -> &'static str {
        match self.screen {
            Screen::Setup => {
                "Tab/Up/Down: field  Enter: run setup  Ctrl+O/Esc: main  Ctrl+C: quit"
            }
            Screen::Main => {
                "Tab/Up/Down: field  Enter or Ctrl+S: send  Left/Right: command  Ctrl+R: status  Ctrl+O: setup  Ctrl+C: quit"
            }
        }
    }
}

fn setup_field(setup: &mut SetupForm) -> &mut String {
    match setup.focus {
        0 => &mut setup.host,
        1 => &mut setup.ssid,
        2 => &mut setup.password,
        _ => &mut setup.baud,
    }
}

fn main_field(main: &mut MainForm) -> Option<&mut String> {
    match (main.focus, main.kind) {
        (0, _) => Some(&mut main.host),
        (1, _) => None,
        (2, 1 | 2) => Some(&mut main.pin),
        (3, 1) => Some(&mut main.high),
        (3, 2) => Some(&mut main.duty),
        (2, 3) => Some(&mut main.text),
        (2, 4) => Some(&mut main.raw_hex),
        (2, 5) => Some(&mut main.slides),
        (3, 5) => Some(&mut main.repeat),
        _ => None,
    }
}

fn build_command(main: &MainForm) -> Result<Command, String> {
    match main.kind {
        0 => Ok(Command::Ping),
        1 => {
            let pin = parse_u8(&main.pin).ok_or("pin must be 0..255")?;
            let high = match main.high.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "on" | "high" | "yes" => true,
                "false" | "0" | "off" | "low" | "no" => false,
                _ => return Err("high must be true/false".to_string()),
            };
            Ok(Command::SetPin { pin, high })
        }
        2 => {
            let pin = parse_u8(&main.pin).ok_or("pin must be 0..255")?;
            let duty = parse_u8(&main.duty).ok_or("duty must be 0..255")?;
            Ok(Command::SetPwm { pin, duty })
        }
        3 => {
            let mut value = HString::<64>::new();
            value
                .push_str(&main.text)
                .map_err(|_| "text is longer than 64 bytes".to_string())?;
            Ok(Command::Text(value))
        }
        4 => {
            let raw = parse_hex_vec(&main.raw_hex)?;
            Ok(Command::RawBytes(raw))
        }
        5 => {
            let repeat = match main.repeat.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "on" | "yes" | "loop" | "forever" => true,
                "false" | "0" | "off" | "no" | "" => false,
                _ => return Err("repeat must be true/false".to_string()),
            };
            let slides = parse_slides_script(&main.slides)?;
            Ok(Command::Slides { slides, repeat })
        }
        _ => Err("unknown command".to_string()),
    }
}

fn parse_u8(text: &str) -> Option<u8> {
    text.trim().parse::<u8>().ok()
}

/// Parse `TOP|BOTTOM|HOLD_MS;...` into up to `MAX_SLIDES` centered slides.
///
/// `HOLD_MS` is optional and defaults to 3000 ms; `0` also selects the default.
/// Each line is limited to 16 bytes because the LCD has 16 columns.
pub fn parse_slides_script(input: &str) -> Result<HVec<Slide, MAX_SLIDES>, String> {
    let mut slides = HVec::<Slide, MAX_SLIDES>::new();
    for raw_frame in input.split(';') {
        let frame = raw_frame.trim();
        if frame.is_empty() {
            continue;
        }
        let parts: std::vec::Vec<&str> = frame.split('|').map(str::trim).collect();
        if parts.len() != 2 && parts.len() != 3 {
            return Err(format!(
                "slide '{frame}' must be TOP|BOTTOM or TOP|BOTTOM|HOLD_MS"
            ));
        }
        let top = parts[0];
        let bottom = parts[1];
        if top.len() > MAX_SLIDE_LINE || bottom.len() > MAX_SLIDE_LINE {
            return Err(format!(
                "slide lines must be <= {MAX_SLIDE_LINE} bytes: '{frame}'"
            ));
        }
        let hold_ms = match parts.get(2).map(|s| s.trim()) {
            Some(raw) if !raw.is_empty() => {
                let value = raw
                    .parse::<u16>()
                    .map_err(|_| format!("bad slide hold time '{raw}' (0..65535 ms)"))?;
                if value == 0 {
                    DEFAULT_SLIDE_HOLD_MS
                } else {
                    value
                }
            }
            _ => DEFAULT_SLIDE_HOLD_MS,
        };
        let mut top_s = HString::<MAX_SLIDE_LINE>::new();
        top_s
            .push_str(top)
            .map_err(|_| "slide top line is too long".to_string())?;
        let mut bottom_s = HString::<MAX_SLIDE_LINE>::new();
        bottom_s
            .push_str(bottom)
            .map_err(|_| "slide bottom line is too long".to_string())?;
        slides
            .push(Slide {
                top: top_s,
                bottom: bottom_s,
                hold_ms,
            })
            .map_err(|_| format!("too many slides (max {MAX_SLIDES})"))?;
    }
    if slides.is_empty() {
        return Err("slides script has no frames".to_string());
    }
    Ok(slides)
}

pub fn parse_hex_vec(text: &str) -> Result<HVec<u8, 128>, String> {
    let mut digits = [0u8; 256];
    let mut count = 0;
    for byte in text.bytes() {
        if byte == b' ' || byte == b'\t' || byte == b'\n' {
            continue;
        }
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => return Err("raw bytes must be hex digits and spaces".to_string()),
        };
        if count >= digits.len() {
            return Err("raw payload is too long".to_string());
        }
        digits[count] = digit;
        count += 1;
    }
    if count % 2 != 0 {
        return Err("raw bytes need an even number of hex digits".to_string());
    }
    let mut out = HVec::<u8, 128>::new();
    for pair in digits[..count].chunks(2) {
        out.push((pair[0] << 4) | pair[1])
            .map_err(|_| "raw payload is too large".to_string())?;
    }
    Ok(out)
}

pub fn api_error_status(err: &ApiError) -> Option<u16> {
    match err {
        ApiError::Http { status, .. } => Some(*status),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Endpoint;

    #[test]
    fn parses_hex_payloads() {
        let bytes = parse_hex_vec("00 ff 7f").unwrap();
        assert_eq!(&bytes[..], &[0x00, 0xFF, 0x7F]);
        assert_eq!(&parse_hex_vec("00ff").unwrap()[..], &[0x00, 0xFF]);
        assert!(parse_hex_vec("0").is_err());
        assert!(parse_hex_vec("zz").is_err());
        let too_long = "00 ".repeat(129);
        assert!(parse_hex_vec(&too_long).is_err());
    }

    #[test]
    fn builds_commands_from_form() {
        let mut form = MainForm::new("192.168.4.1".to_string());
        form.kind = 1;
        form.pin = "5".to_string();
        form.high = "off".to_string();
        assert_eq!(
            build_command(&form).unwrap(),
            Command::SetPin {
                pin: 5,
                high: false
            }
        );

        form.kind = 3;
        form.text = "hi".to_string();
        let mut expected = HString::<64>::new();
        expected.push_str("hi").unwrap();
        assert_eq!(build_command(&form).unwrap(), Command::Text(expected));

        form.kind = 4;
        form.raw_hex = "01 02".to_string();
        let bytes = parse_hex_vec("01 02").unwrap();
        assert_eq!(build_command(&form).unwrap(), Command::RawBytes(bytes));

        form.kind = 5;
        form.slides = "*Happy New Year*|2027|2500;Elina|2027".to_string();
        form.repeat = "true".to_string();
        let slides = parse_slides_script(&form.slides).unwrap();
        assert_eq!(slides.len(), 2);
        assert_eq!(slides[0].hold_ms, 2500);
        assert_eq!(slides[1].hold_ms, DEFAULT_SLIDE_HOLD_MS);
        assert_eq!(
            build_command(&form).unwrap(),
            Command::Slides {
                slides,
                repeat: true
            }
        );
    }

    #[test]
    fn parses_slide_scripts_and_rejects_bad_input() {
        let slides = parse_slides_script("Top|Bottom|1500; Second | Third ").unwrap();
        assert_eq!(slides.len(), 2);
        assert_eq!(&slides[0].top[..], "Top");
        assert_eq!(&slides[0].bottom[..], "Bottom");
        assert_eq!(slides[0].hold_ms, 1500);
        assert_eq!(&slides[1].top[..], "Second");
        assert_eq!(&slides[1].bottom[..], "Third");
        assert_eq!(slides[1].hold_ms, DEFAULT_SLIDE_HOLD_MS);

        assert!(parse_slides_script("").is_err());
        assert!(parse_slides_script("only one field").is_err());
        assert!(parse_slides_script("a|b|c|d").is_err());
        assert!(parse_slides_script("a|b|notanumber").is_err());
        assert!(parse_slides_script("0123456789ABCDEFG|b").is_err());
        let seven = "a|b;".repeat(7);
        assert!(parse_slides_script(&seven).is_err());
    }

    #[test]
    fn setup_success_switches_to_main_with_sta_ip() {
        let server = sim::SimServer::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let mut server = server;
            server.serve_one().unwrap();
            server.serve_one().unwrap();
            server
        });

        let mut app = App::new(None, true);
        app.setup.host = format!("127.0.0.1:{}", addr.port());
        app.setup.ssid = "home".to_string();
        app.setup.password = "secret".to_string();
        app.setup.baud = "115200".to_string();
        app.submit_setup();
        assert_eq!(app.screen, Screen::Main);
        assert_eq!(app.main.host, format!("127.0.0.1:{}", addr.port()));
        let status = app.main.status.as_ref().unwrap();
        assert_eq!(status.mode, "sta");

        let _server = handle.join().unwrap();
    }

    #[test]
    fn endpoint_helper_keeps_port() {
        let ep = Endpoint::parse("192.168.4.1:8080").unwrap();
        let next = ep.with_ip_keep_port("10.0.0.5");
        assert_eq!(next.display(), "10.0.0.5:8080");
    }
}
