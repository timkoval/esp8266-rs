#![no_std]
//! Small bounded HTTP/1.1 request parser, response writer, and router.
//!
//! Supports the subset needed on a LAN control server: GET/POST, exact-path
//! routes, `Content-Length` bodies, and `Connection: close` responses. No
//! allocation, chunked encoding, multipart uploads, or keep-alive.

pub const MAX_HEADER_BYTES: usize = 1024;
pub const MAX_BODY_BYTES: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    Incomplete,
    BadRequest,
    UnsupportedMethod,
    HeaderTooLarge,
    BodyTooLarge,
    UnsupportedTransferEncoding,
    BadContentLength,
}

#[derive(Debug)]
pub struct Request<'a> {
    pub method: Method,
    pub path: &'a str,
    pub query: Option<&'a str>,
    headers: &'a [u8],
    pub body: &'a [u8],
}

impl<'a> Request<'a> {
    /// Parse one complete request. Returns `Incomplete` when the header
    /// terminator or declared body bytes are not yet present.
    pub fn parse(data: &'a [u8]) -> Result<Self, ParseError> {
        let header_end = match find_header_end(data) {
            Some(end) => end,
            None if data.len() > MAX_HEADER_BYTES => return Err(ParseError::HeaderTooLarge),
            None => return Err(ParseError::Incomplete),
        };
        if header_end > MAX_HEADER_BYTES {
            return Err(ParseError::HeaderTooLarge);
        }

        let head = &data[..header_end];
        let body_start = header_end + 4;
        let content_length = content_length(head)?;
        if content_length > MAX_BODY_BYTES {
            return Err(ParseError::BodyTooLarge);
        }
        let total = body_start
            .checked_add(content_length)
            .ok_or(ParseError::BadContentLength)?;
        if data.len() < total {
            return Err(ParseError::Incomplete);
        }

        let line_end = head
            .windows(2)
            .position(|w| w == b"\r\n")
            .unwrap_or(head.len());
        let request_line =
            core::str::from_utf8(&head[..line_end]).map_err(|_| ParseError::BadRequest)?;
        let mut parts = request_line.split_whitespace();
        let method = match parts.next() {
            Some("GET") => Method::Get,
            Some("POST") => Method::Post,
            Some(_) => return Err(ParseError::UnsupportedMethod),
            None => return Err(ParseError::BadRequest),
        };
        let target = parts.next().ok_or(ParseError::BadRequest)?;
        let version = parts.next().ok_or(ParseError::BadRequest)?;
        if parts.next().is_some() || !version.starts_with("HTTP/1.") {
            return Err(ParseError::BadRequest);
        }
        if !target.starts_with('/') {
            return Err(ParseError::BadRequest);
        }
        let (path, query) = match target.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (target, None),
        };

        let header_block_start = if line_end < head.len() {
            line_end + 2
        } else {
            head.len()
        };
        let headers = &head[header_block_start..];
        validate_headers(headers)?;

        Ok(Self {
            method,
            path,
            query,
            headers,
            body: &data[body_start..total],
        })
    }

    /// Case-insensitive header lookup, returning the trimmed value.
    pub fn header(&self, name: &str) -> Option<&'a str> {
        for line in self.headers.split(|&b| b == b'\n') {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            let colon = line.iter().position(|&b| b == b':')?;
            let key = core::str::from_utf8(&line[..colon]).ok()?;
            if key.eq_ignore_ascii_case(name) {
                return core::str::from_utf8(&line[colon + 1..]).ok().map(str::trim);
            }
        }
        None
    }
}

/// Return the total byte length of the first complete request in `buf`, or
/// `None` if more bytes are needed.
pub fn request_len(buf: &[u8]) -> Result<Option<usize>, ParseError> {
    let header_end = match find_header_end(buf) {
        Some(end) => end,
        None => {
            return if buf.len() > MAX_HEADER_BYTES {
                Err(ParseError::HeaderTooLarge)
            } else {
                Ok(None)
            };
        }
    };
    if header_end > MAX_HEADER_BYTES {
        return Err(ParseError::HeaderTooLarge);
    }
    let head = &buf[..header_end];
    let content_length = content_length(head)?;
    if content_length > MAX_BODY_BYTES {
        return Err(ParseError::BodyTooLarge);
    }
    let total = (header_end + 4)
        .checked_add(content_length)
        .ok_or(ParseError::BadContentLength)?;
    Ok(if buf.len() >= total {
        Some(total)
    } else {
        None
    })
}

fn find_header_end(data: &[u8]) -> Option<usize> {
    data.windows(4).position(|w| w == b"\r\n\r\n")
}

fn validate_headers(headers: &[u8]) -> Result<(), ParseError> {
    if headers.is_empty() {
        return Ok(());
    }
    for line in headers.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            return Err(ParseError::BadRequest);
        }
        let colon = line
            .iter()
            .position(|&b| b == b':')
            .ok_or(ParseError::BadRequest)?;
        if colon == 0 {
            return Err(ParseError::BadRequest);
        }
        for &b in &line[..colon] {
            if !(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
                return Err(ParseError::BadRequest);
            }
        }
    }
    Ok(())
}

fn content_length(head: &[u8]) -> Result<usize, ParseError> {
    let mut lines = head.split(|&b| b == b'\n');
    let _request_line = lines.next();
    let mut length = None;

    for raw in lines {
        let line = raw.strip_suffix(b"\r").unwrap_or(raw);
        if line.is_empty() {
            continue;
        }
        let colon = line
            .iter()
            .position(|&b| b == b':')
            .ok_or(ParseError::BadRequest)?;
        let name = core::str::from_utf8(&line[..colon]).map_err(|_| ParseError::BadRequest)?;
        let value = core::str::from_utf8(&line[colon + 1..])
            .map_err(|_| ParseError::BadRequest)?
            .trim();

        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(ParseError::UnsupportedTransferEncoding);
        }
        if name.eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return Err(ParseError::BadContentLength);
            }
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(ParseError::BadContentLength);
            }
            length = Some(
                value
                    .parse::<usize>()
                    .map_err(|_| ParseError::BadContentLength)?,
            );
        }
    }
    Ok(length.unwrap_or(0))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpError {
    BufferTooSmall,
    AlreadyResponded,
}

pub struct ResponseWriter<'a> {
    buf: &'a mut [u8],
    len: usize,
    responded: bool,
}

impl<'a> ResponseWriter<'a> {
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self {
            buf,
            len: 0,
            responded: false,
        }
    }

    pub fn responded(&self) -> bool {
        self.responded
    }

    pub fn bytes_written(&self) -> usize {
        self.len
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    pub fn respond(
        &mut self,
        status: u16,
        content_type: &str,
        body: &[u8],
    ) -> Result<usize, HttpError> {
        if self.responded {
            return Err(HttpError::AlreadyResponded);
        }
        let len = write_response(self.buf, status, content_type, body)?;
        self.len = len;
        self.responded = true;
        Ok(len)
    }

    pub fn json(&mut self, status: u16, body: &[u8]) -> Result<usize, HttpError> {
        self.respond(status, "application/json", body)
    }

    pub fn octet_stream(&mut self, status: u16, body: &[u8]) -> Result<usize, HttpError> {
        self.respond(status, "application/octet-stream", body)
    }

    pub fn text(&mut self, status: u16, body: &str) -> Result<usize, HttpError> {
        self.respond(status, "text/plain", body.as_bytes())
    }

    pub fn empty(&mut self, status: u16) -> Result<usize, HttpError> {
        self.respond(status, "text/plain", &[])
    }

    /// Copy a complete preformatted response into the buffer.
    pub fn respond_raw(&mut self, response: &[u8]) -> Result<(), HttpError> {
        if self.responded {
            return Err(HttpError::AlreadyResponded);
        }
        if response.len() > self.buf.len() {
            return Err(HttpError::BufferTooSmall);
        }
        self.buf[..response.len()].copy_from_slice(response);
        self.len = response.len();
        self.responded = true;
        Ok(())
    }
}

pub fn write_response(
    out: &mut [u8],
    status: u16,
    content_type: &str,
    body: &[u8],
) -> Result<usize, HttpError> {
    let mut w = BufWriter::new(out);
    w.push(b"HTTP/1.1 ")?;
    w.push_uint(status as u32)?;
    w.push(b" ")?;
    w.push(reason_phrase(status).as_bytes())?;
    w.push(b"\r\nContent-Type: ")?;
    w.push(content_type.as_bytes())?;
    w.push(b"\r\nContent-Length: ")?;
    w.push_uint(body.len() as u32)?;
    w.push(b"\r\nConnection: close\r\n\r\n")?;
    w.push(body)?;
    Ok(w.len)
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Unknown",
    }
}

struct BufWriter<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl<'a> BufWriter<'a> {
    fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, len: 0 }
    }

    fn push(&mut self, bytes: &[u8]) -> Result<(), HttpError> {
        let end = self
            .len
            .checked_add(bytes.len())
            .ok_or(HttpError::BufferTooSmall)?;
        if end > self.buf.len() {
            return Err(HttpError::BufferTooSmall);
        }
        self.buf[self.len..end].copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }

    fn push_uint(&mut self, mut value: u32) -> Result<(), HttpError> {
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
}

pub type Handler<C> = fn(&mut C, &Request<'_>, &mut ResponseWriter<'_>) -> Result<(), HttpError>;

pub struct Route<C> {
    pub method: Method,
    pub path: &'static str,
    pub handler: Handler<C>,
}

/// Dispatch by exact path and method. Writes 404, 405, or 500 when needed.
pub fn dispatch<C>(
    routes: &[Route<C>],
    ctx: &mut C,
    req: &Request<'_>,
    writer: &mut ResponseWriter<'_>,
) -> Result<(), HttpError> {
    let mut path_exists = false;
    for route in routes {
        if route.path != req.path {
            continue;
        }
        path_exists = true;
        if route.method != req.method {
            continue;
        }
        let result = (route.handler)(ctx, req, writer);
        if result.is_err() && !writer.responded() {
            let _ = writer.text(500, "internal error");
        }
        return result;
    }

    if path_exists {
        writer.text(405, "method not allowed")?;
    } else {
        writer.text(404, "not found")?;
    }
    Ok(())
}
