use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

use micro_http_server::{request_len, write_response, ParseError, Request, ResponseWriter};
use protocol::decode_message_frame;
use relay_core::{
    DeviceConfig, JoinError, Mode, Platform, PlatformError, RelayApp, DEFAULT_UART_BAUD,
};

#[derive(Default)]
pub struct SimPlatform {
    config: Option<Vec<u8>>,
    mode: Option<Mode>,
    ip: Option<[u8; 4]>,
    baud: u32,
    relayed: Vec<Vec<u8>>,
}

impl SimPlatform {
    pub fn new() -> Self {
        Self {
            config: None,
            mode: Some(Mode::Ap),
            ip: None,
            baud: DEFAULT_UART_BAUD,
            relayed: Vec::new(),
        }
    }

    pub fn relayed_frames(&self) -> &[Vec<u8>] {
        &self.relayed
    }

    pub fn take_relayed(&mut self) -> Vec<Vec<u8>> {
        core::mem::take(&mut self.relayed)
    }

    pub fn saved_config(&self) -> Option<DeviceConfig> {
        self.config
            .as_deref()
            .and_then(|bytes| DeviceConfig::decode(bytes).ok())
    }
}

impl Platform for SimPlatform {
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
        self.mode.unwrap_or(Mode::Ap)
    }

    fn sta_ip(&self) -> Option<[u8; 4]> {
        self.ip
    }

    fn join_start(&mut self, ssid: &str, password: &str) -> Result<(), JoinError> {
        if ssid.is_empty() {
            return Err(JoinError::SsidNotFound);
        }
        if password == "wrong" {
            return Err(JoinError::WrongPassword);
        }
        self.mode = Some(Mode::Sta);
        self.ip = Some([127, 0, 0, 1]);
        Ok(())
    }

    fn join_status(&mut self) -> Option<Result<[u8; 4], JoinError>> {
        Some(self.ip.ok_or(JoinError::ConnectFailed))
    }

    fn drop_softap(&mut self) -> Result<(), PlatformError> {
        Ok(())
    }

    fn start_softap(&mut self) -> Result<(), PlatformError> {
        self.mode = Some(Mode::Ap);
        self.ip = None;
        Ok(())
    }

    fn set_uart_baud(&mut self, baud: u32) -> Result<(), PlatformError> {
        self.baud = baud;
        Ok(())
    }

    fn relay_frame(&mut self, frame: &[u8]) -> Result<(), PlatformError> {
        self.relayed.push(frame.to_vec());
        Ok(())
    }
}

pub struct SimServer {
    listener: TcpListener,
    app: RelayApp<SimPlatform>,
}

impl SimServer {
    pub fn bind(addr: &str) -> io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        let mut platform = SimPlatform::new();
        platform.baud = DEFAULT_UART_BAUD;
        let mut app = RelayApp::new(platform);
        let _ = app.boot();
        Ok(Self { listener, app })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    pub fn app(&self) -> &RelayApp<SimPlatform> {
        &self.app
    }

    pub fn drain_relayed(&mut self) -> Vec<Vec<u8>> {
        self.app.platform_mut().take_relayed()
    }

    pub fn serve_one(&mut self) -> io::Result<()> {
        let (mut stream, _) = self.listener.accept()?;
        self.handle_stream(&mut stream)
    }

    pub fn handle_stream(&mut self, stream: &mut TcpStream) -> io::Result<()> {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut buf = [0u8; 2048];
        let mut len = 0usize;

        loop {
            if len == buf.len() {
                write_simple(stream, 413, "payload too large")?;
                return Ok(());
            }
            let n = stream.read(&mut buf[len..])?;
            if n == 0 {
                return Ok(());
            }
            len += n;
            match request_len(&buf[..len]) {
                Ok(Some(_total)) => break,
                Ok(None) => continue,
                Err(err) => {
                    let message = match err {
                        ParseError::BodyTooLarge => "payload too large",
                        ParseError::HeaderTooLarge => "request headers too large",
                        _ => "bad request",
                    };
                    write_simple(stream, 400, message)?;
                    return Ok(());
                }
            }
        }

        let req = match Request::parse(&buf[..len]) {
            Ok(req) => req,
            Err(_) => {
                write_simple(stream, 400, "bad request")?;
                return Ok(());
            }
        };

        let mut out = [0u8; 4096];
        let result = {
            let mut writer = ResponseWriter::new(&mut out);
            self.app
                .handle_request(&req, &mut writer)
                .map(|_| writer.bytes_written())
        };

        match result {
            Ok(len) => {
                stream.write_all(&out[..len])?;
                stream.flush()?;
            }
            Err(_) => {
                write_simple(stream, 500, "internal error")?;
            }
        }
        let _ = stream.shutdown(Shutdown::Write);
        let _ = self.app.after_response();
        Ok(())
    }
}

fn write_simple(stream: &mut TcpStream, status: u16, message: &str) -> io::Result<()> {
    let mut buf = [0u8; 256];
    let n = write_response(&mut buf, status, "text/plain", message.as_bytes())
        .map_err(|_| io::Error::other("response buffer"))?;
    stream.write_all(&buf[..n])?;
    stream.flush()?;
    let _ = stream.shutdown(Shutdown::Write);
    Ok(())
}

pub fn describe_frame(frame: &[u8]) -> String {
    match decode_message_frame(frame) {
        Ok(envelope) => format!("{envelope:?}"),
        Err(_) => {
            let mut out = String::from("raw ");
            for byte in frame {
                out.push_str(&format!("{byte:02x} "));
            }
            out
        }
    }
}
