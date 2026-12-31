use std::fmt;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use protocol::{encode_message, Envelope, MAX_PAYLOAD};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
}

impl Endpoint {
    pub fn parse(input: &str) -> Result<Self, ApiError> {
        let input = input.trim();
        if input.is_empty() {
            return Err(ApiError::BadInput("empty host".to_string()));
        }
        if let Some((host, port)) = input.rsplit_once(':') {
            if host.is_empty() || port.is_empty() || port.contains(':') {
                return Err(ApiError::BadInput(format!("bad host: {input}")));
            }
            let port = port
                .parse::<u16>()
                .map_err(|_| ApiError::BadInput(format!("bad port: {port}")))?;
            Ok(Self {
                host: host.to_string(),
                port,
            })
        } else {
            Ok(Self {
                host: input.to_string(),
                port: 80,
            })
        }
    }

    pub fn display(&self) -> String {
        if self.port == 80 {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    pub fn with_ip_keep_port(&self, ip: &str) -> Self {
        Self {
            host: ip.to_string(),
            port: self.port,
        }
    }
}

#[derive(Debug)]
pub enum ApiError {
    BadInput(String),
    Transport(io::Error),
    BadResponse(String),
    Encode(String),
    Http { status: u16, message: String },
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::BadInput(msg) => write!(f, "bad input: {msg}"),
            ApiError::Transport(err) => write!(f, "connection error: {err}"),
            ApiError::BadResponse(msg) => write!(f, "bad response: {msg}"),
            ApiError::Encode(msg) => write!(f, "encode error: {msg}"),
            ApiError::Http { status, message } => write!(f, "HTTP {status}: {message}"),
        }
    }
}

impl std::error::Error for ApiError {}

impl From<io::Error> for ApiError {
    fn from(err: io::Error) -> Self {
        ApiError::Transport(err)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupResponse {
    pub sta_ip: Option<String>,
    pub rebooting: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusResponse {
    pub mode: String,
    pub ip: Option<String>,
    pub sta_error: Option<String>,
    pub uart_baud: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayResponse {
    pub bytes: u32,
}

struct HttpResponse {
    status: u16,
    body: Vec<u8>,
}

pub struct HttpClient {
    pub endpoint: Endpoint,
}

impl HttpClient {
    pub fn new(endpoint: Endpoint) -> Self {
        Self { endpoint }
    }

    pub fn setup(
        &self,
        ssid: &str,
        password: &str,
        baud: Option<u32>,
    ) -> Result<SetupResponse, ApiError> {
        let mut body = String::from("{");
        body.push_str("\"wifi_ssid\":");
        body.push_str(&json_string(ssid));
        body.push_str(",\"wifi_password\":");
        body.push_str(&json_string(password));
        if let Some(baud) = baud {
            body.push_str(&format!(",\"uart_baud\":{baud}"));
        }
        body.push('}');

        let response = self.request("POST", "/setup", body.as_bytes(), Some("application/json"))?;
        if response.status != 200 {
            return Err(self.http_error(response));
        }
        let text = String::from_utf8_lossy(&response.body);
        let sta_ip = parse_json_string(&text, "sta_ip");
        let rebooting = text.contains("\"rebooting\":true");
        if sta_ip.is_none() && !rebooting {
            return Err(ApiError::BadResponse("missing sta_ip".to_string()));
        }
        Ok(SetupResponse { sta_ip, rebooting })
    }

    pub fn status(&self) -> Result<StatusResponse, ApiError> {
        let response = self.request("GET", "/status", &[], None)?;
        if response.status != 200 {
            return Err(self.http_error(response));
        }
        let text = String::from_utf8_lossy(&response.body);
        let mode = parse_json_string(&text, "mode")
            .ok_or_else(|| ApiError::BadResponse("missing mode".to_string()))?;
        Ok(StatusResponse {
            mode,
            ip: parse_json_string(&text, "ip"),
            sta_error: parse_json_string(&text, "sta_error"),
            uart_baud: parse_json_u32(&text, "uart_baud"),
        })
    }

    pub fn forget(&self) -> Result<(), ApiError> {
        let response = self.request("POST", "/setup/forget", &[], None)?;
        if response.status != 200 {
            return Err(self.http_error(response));
        }
        Ok(())
    }

    pub fn relay(&self, envelope: &Envelope) -> Result<RelayResponse, ApiError> {
        let mut payload = [0u8; MAX_PAYLOAD];
        let len = encode_message(envelope, &mut payload)
            .map_err(|e| ApiError::Encode(format!("{e:?}")))?;
        self.relay_raw(&payload[..len])
    }

    pub fn relay_raw(&self, payload: &[u8]) -> Result<RelayResponse, ApiError> {
        let response = self.request("POST", "/relay", payload, Some("application/octet-stream"))?;
        if response.status != 200 {
            return Err(self.http_error(response));
        }
        let text = String::from_utf8_lossy(&response.body);
        let bytes = parse_json_u32(&text, "bytes")
            .ok_or_else(|| ApiError::BadResponse("missing bytes".to_string()))?;
        Ok(RelayResponse { bytes })
    }

    fn http_error(&self, response: HttpResponse) -> ApiError {
        let text = String::from_utf8_lossy(&response.body);
        let message = parse_json_string(&text, "error").unwrap_or_else(|| text.trim().to_string());
        ApiError::Http {
            status: response.status,
            message,
        }
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        body: &[u8],
        content_type: Option<&str>,
    ) -> Result<HttpResponse, ApiError> {
        let addr = (self.endpoint.host.as_str(), self.endpoint.port)
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| ApiError::BadInput("host did not resolve".to_string()))?;
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.set_write_timeout(Some(Duration::from_secs(3)))?;

        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Length: {}\r\n",
            self.endpoint.display(),
            body.len()
        );
        if let Some(ct) = content_type {
            head.push_str("Content-Type: ");
            head.push_str(ct);
            head.push_str("\r\n");
        }
        head.push_str("\r\n");
        stream.write_all(head.as_bytes())?;
        stream.write_all(body)?;
        stream.flush()?;

        let mut raw = Vec::new();
        stream.read_to_end(&mut raw)?;
        parse_http_response(&raw)
    }
}

fn parse_http_response(raw: &[u8]) -> Result<HttpResponse, ApiError> {
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| ApiError::BadResponse("missing header terminator".to_string()))?;
    let head = core::str::from_utf8(&raw[..sep])
        .map_err(|_| ApiError::BadResponse("non-utf8 headers".to_string()))?;
    let status_line = head.lines().next().unwrap_or("");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| ApiError::BadResponse("missing status code".to_string()))?;
    Ok(HttpResponse {
        status,
        body: raw[sep + 4..].to_vec(),
    })
}

fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn field_value<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\"");
    let start = json.find(&needle)?;
    let rest = json[start + needle.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    Some(rest)
}

fn parse_json_string(json: &str, key: &str) -> Option<String> {
    let value = field_value(json, key)?;
    if value.starts_with("null") {
        return None;
    }
    parse_quoted(value)
}

fn parse_quoted(value: &str) -> Option<String> {
    let mut chars = value.strip_prefix('"')?.chars();
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => {
                let esc = chars.next()?;
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'b' => out.push('\u{8}'),
                    'f' => out.push('\u{c}'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'u' => {
                        let mut code = 0u32;
                        for _ in 0..4 {
                            let digit = chars.next()?.to_digit(16)?;
                            code = (code << 4) | digit;
                        }
                        out.push(char::from_u32(code)?);
                    }
                    _ => return None,
                }
            }
            c => out.push(c),
        }
    }
    None
}

fn parse_json_u32(json: &str, key: &str) -> Option<u32> {
    let value = field_value(json, key)?;
    let digits: String = value.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_parsing() {
        assert_eq!(
            Endpoint::parse("192.168.4.1").unwrap(),
            Endpoint {
                host: "192.168.4.1".to_string(),
                port: 80
            }
        );
        assert_eq!(
            Endpoint::parse("127.0.0.1:8080").unwrap(),
            Endpoint {
                host: "127.0.0.1".to_string(),
                port: 8080
            }
        );
        assert_eq!(Endpoint::parse("host:8080").unwrap().display(), "host:8080");
        assert!(Endpoint::parse("").is_err());
        assert!(Endpoint::parse("host:bad").is_err());
    }

    #[test]
    fn json_helpers_round_trip() {
        let escaped = json_string("a\"b\\c\n");
        assert_eq!(escaped, "\"a\\\"b\\\\c\\n\"");
        let doc = "{\"sta_ip\":\"192.168.1.5\",\"sta_error\":null,\"uart_baud\":57600}";
        assert_eq!(parse_json_string(doc, "sta_ip").unwrap(), "192.168.1.5");
        assert_eq!(parse_json_string(doc, "sta_error"), None);
        assert_eq!(parse_json_u32(doc, "uart_baud"), Some(57600));
    }
}
