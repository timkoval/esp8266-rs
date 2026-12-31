use heapless::String;

use crate::config::valid_baud;

pub struct JsonWriter<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl<'a> JsonWriter<'a> {
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, len: 0 }
    }

    pub fn finish(self) -> &'a [u8] {
        &self.buf[..self.len]
    }

    pub fn push(&mut self, bytes: &[u8]) -> Result<(), ()> {
        let end = self.len.checked_add(bytes.len()).ok_or(())?;
        if end > self.buf.len() {
            return Err(());
        }
        self.buf[self.len..end].copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }

    pub fn push_u32(&mut self, mut value: u32) -> Result<(), ()> {
        let mut digits = [0u8; 10];
        let mut i = digits.len();
        loop {
            i -= 1;
            digits[i] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        self.push(&digits[i..])
    }

    pub fn push_quoted(&mut self, value: &str) -> Result<(), ()> {
        self.push(b"\"")?;
        for ch in value.chars() {
            match ch {
                '"' => self.push(b"\\\"")?,
                '\\' => self.push(b"\\\\")?,
                '\n' => self.push(b"\\n")?,
                '\r' => self.push(b"\\r")?,
                '\t' => self.push(b"\\t")?,
                c if (c as u32) < 0x20 => {
                    const HEX: &[u8; 16] = b"0123456789abcdef";
                    let code = c as u32;
                    self.push(b"\\u00")?;
                    self.push(&[
                        HEX[((code >> 4) & 0xF) as usize],
                        HEX[(code & 0xF) as usize],
                    ])?;
                }
                c => {
                    let mut utf8 = [0u8; 4];
                    self.push(c.encode_utf8(&mut utf8).as_bytes())?;
                }
            }
        }
        self.push(b"\"")
    }

    pub fn push_ipv4(&mut self, ip: [u8; 4]) -> Result<(), ()> {
        self.push(b"\"")?;
        self.push_u32(ip[0] as u32)?;
        self.push(b".")?;
        self.push_u32(ip[1] as u32)?;
        self.push(b".")?;
        self.push_u32(ip[2] as u32)?;
        self.push(b".")?;
        self.push_u32(ip[3] as u32)?;
        self.push(b"\"")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupInput {
    pub wifi_ssid: String<32>,
    pub wifi_password: String<64>,
    pub uart_baud: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupJsonError {
    BadJson,
    MissingSsid,
    SsidTooLong,
    PasswordTooLong,
    InvalidBaud,
}

/// Parse the flat JSON object accepted by `POST /setup`.
pub fn parse_setup(body: &[u8]) -> Result<SetupInput, SetupJsonError> {
    let mut parser = Parser {
        input: body,
        pos: 0,
    };
    parser.skip_ws();
    parser.expect(b'{')?;

    let mut ssid: Option<String<32>> = None;
    let mut password: Option<String<64>> = None;
    let mut baud: Option<u32> = None;

    parser.skip_ws();
    if parser.peek() == Some(b'}') {
        parser.pos += 1;
        parser.skip_ws();
        if parser.pos != parser.input.len() {
            return Err(SetupJsonError::BadJson);
        }
        return Err(SetupJsonError::MissingSsid);
    }

    loop {
        parser.skip_ws();
        let mut key = [0u8; 32];
        let key_len = parser.parse_string(&mut key)?;
        let key = core::str::from_utf8(&key[..key_len]).map_err(|_| SetupJsonError::BadJson)?;
        parser.skip_ws();
        parser.expect(b':')?;
        parser.skip_ws();

        match key {
            "wifi_ssid" => {
                let mut raw = [0u8; 128];
                let len = parser.parse_string_bounded(&mut raw)?;
                let text =
                    core::str::from_utf8(&raw[..len]).map_err(|_| SetupJsonError::BadJson)?;
                let mut value = String::<32>::new();
                value
                    .push_str(text)
                    .map_err(|_| SetupJsonError::SsidTooLong)?;
                if value.is_empty() {
                    return Err(SetupJsonError::MissingSsid);
                }
                ssid = Some(value);
            }
            "wifi_password" => {
                let mut raw = [0u8; 128];
                let len = parser.parse_string_bounded(&mut raw)?;
                let text =
                    core::str::from_utf8(&raw[..len]).map_err(|_| SetupJsonError::BadJson)?;
                let mut value = String::<64>::new();
                value
                    .push_str(text)
                    .map_err(|_| SetupJsonError::PasswordTooLong)?;
                password = Some(value);
            }
            "uart_baud" => {
                let value = parser.parse_u32()?;
                if !valid_baud(value) {
                    return Err(SetupJsonError::InvalidBaud);
                }
                baud = Some(value);
            }
            _ => parser.skip_value()?,
        }

        parser.skip_ws();
        match parser.peek() {
            Some(b',') => {
                parser.pos += 1;
            }
            Some(b'}') => {
                parser.pos += 1;
                break;
            }
            _ => return Err(SetupJsonError::BadJson),
        }
    }

    parser.skip_ws();
    if parser.pos != parser.input.len() {
        return Err(SetupJsonError::BadJson);
    }

    let wifi_ssid = ssid.ok_or(SetupJsonError::MissingSsid)?;
    let wifi_password = password.unwrap_or_default();
    Ok(SetupInput {
        wifi_ssid,
        wifi_password,
        uart_baud: baud,
    })
}

struct Parser<'a> {
    input: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.input.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), SetupJsonError> {
        if self.peek() == Some(byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(SetupJsonError::BadJson)
        }
    }

    fn parse_string(&mut self, out: &mut [u8]) -> Result<usize, SetupJsonError> {
        let mut scratch = [0u8; 64];
        let len = self.parse_string_bounded(&mut scratch)?;
        if len > out.len() {
            return Err(SetupJsonError::BadJson);
        }
        out[..len].copy_from_slice(&scratch[..len]);
        Ok(len)
    }

    fn parse_string_bounded(&mut self, out: &mut [u8]) -> Result<usize, SetupJsonError> {
        self.expect(b'"')?;
        let mut len = 0;
        loop {
            let byte = self.peek().ok_or(SetupJsonError::BadJson)?;
            self.pos += 1;
            match byte {
                b'"' => return Ok(len),
                b'\\' => {
                    let esc = self.peek().ok_or(SetupJsonError::BadJson)?;
                    self.pos += 1;
                    match esc {
                        b'"' | b'\\' | b'/' => push_byte(out, &mut len, esc)?,
                        b'b' => push_byte(out, &mut len, 0x08)?,
                        b'f' => push_byte(out, &mut len, 0x0C)?,
                        b'n' => push_byte(out, &mut len, b'\n')?,
                        b'r' => push_byte(out, &mut len, b'\r')?,
                        b't' => push_byte(out, &mut len, b'\t')?,
                        b'u' => {
                            let ch = self.parse_unicode_escape()?;
                            let mut utf8 = [0u8; 4];
                            let encoded = ch.encode_utf8(&mut utf8).as_bytes();
                            for &b in encoded {
                                push_byte(out, &mut len, b)?;
                            }
                        }
                        _ => return Err(SetupJsonError::BadJson),
                    }
                }
                b if b < 0x20 => return Err(SetupJsonError::BadJson),
                b => push_byte(out, &mut len, b)?,
            }
        }
    }

    fn parse_unicode_escape(&mut self) -> Result<char, SetupJsonError> {
        let mut value = 0u32;
        for _ in 0..4 {
            let b = self.peek().ok_or(SetupJsonError::BadJson)?;
            self.pos += 1;
            let digit = match b {
                b'0'..=b'9' => (b - b'0') as u32,
                b'a'..=b'f' => (b - b'a' + 10) as u32,
                b'A'..=b'F' => (b - b'A' + 10) as u32,
                _ => return Err(SetupJsonError::BadJson),
            };
            value = (value << 4) | digit;
        }
        char::from_u32(value).ok_or(SetupJsonError::BadJson)
    }

    fn parse_u32(&mut self) -> Result<u32, SetupJsonError> {
        let start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if start == self.pos {
            return Err(SetupJsonError::BadJson);
        }
        let text = core::str::from_utf8(&self.input[start..self.pos])
            .map_err(|_| SetupJsonError::BadJson)?;
        text.parse::<u32>().map_err(|_| SetupJsonError::InvalidBaud)
    }

    fn skip_value(&mut self) -> Result<(), SetupJsonError> {
        match self.peek() {
            Some(b'"') => {
                let mut scratch = [0u8; 128];
                self.parse_string_bounded(&mut scratch)?;
                Ok(())
            }
            Some(b'0'..=b'9') | Some(b'-') => {
                while matches!(
                    self.peek(),
                    Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
                ) {
                    self.pos += 1;
                }
                Ok(())
            }
            Some(b't') => self.expect_literal(b"true"),
            Some(b'f') => self.expect_literal(b"false"),
            Some(b'n') => self.expect_literal(b"null"),
            _ => Err(SetupJsonError::BadJson),
        }
    }

    fn expect_literal(&mut self, literal: &[u8]) -> Result<(), SetupJsonError> {
        if self.input.get(self.pos..self.pos + literal.len()) == Some(literal) {
            self.pos += literal.len();
            Ok(())
        } else {
            Err(SetupJsonError::BadJson)
        }
    }
}

fn push_byte(out: &mut [u8], len: &mut usize, byte: u8) -> Result<(), SetupJsonError> {
    if *len >= out.len() {
        return Err(SetupJsonError::BadJson);
    }
    out[*len] = byte;
    *len += 1;
    Ok(())
}
