use micro_http_server::{
    dispatch, request_len, write_response, HttpError, Method, ParseError, Request, ResponseWriter,
    Route, MAX_BODY_BYTES, MAX_HEADER_BYTES,
};

#[test]
fn parses_get_with_query() {
    let raw = b"GET /status?x=1 HTTP/1.1\r\nHost: esp\r\n\r\n";
    let req = Request::parse(raw).unwrap();
    assert_eq!(req.method, Method::Get);
    assert_eq!(req.path, "/status");
    assert_eq!(req.query, Some("x=1"));
    assert_eq!(req.body, b"");
    assert_eq!(req.header("host"), Some("esp"));
}

#[test]
fn parses_post_with_body_and_case_insensitive_headers() {
    let raw = b"POST /relay HTTP/1.1\r\ncontent-length: 5\r\nContent-Type: application/octet-stream\r\n\r\nhello";
    let req = Request::parse(raw).unwrap();
    assert_eq!(req.method, Method::Post);
    assert_eq!(req.path, "/relay");
    assert_eq!(req.body, b"hello");
    assert_eq!(req.header("CONTENT-type"), Some("application/octet-stream"));
}

#[test]
fn reports_missing_body_as_incomplete() {
    let raw = b"POST /relay HTTP/1.1\r\nContent-Length: 10\r\n\r\nabc";
    assert_eq!(Request::parse(raw).unwrap_err(), ParseError::Incomplete);
    assert_eq!(request_len(raw), Ok(None));
    assert_eq!(
        Request::parse(&raw[..20]).unwrap_err(),
        ParseError::Incomplete
    );
}

#[test]
fn request_len_finds_full_request_boundary() {
    let raw = b"POST /x HTTP/1.1\r\nContent-Length: 3\r\n\r\nabcdef";
    assert_eq!(request_len(raw), Ok(Some(raw.len() - 3)));
}

#[test]
fn rejects_bad_requests_and_oversized_inputs() {
    assert_eq!(
        Request::parse(b"HEAD / HTTP/1.1\r\n\r\n").unwrap_err(),
        ParseError::UnsupportedMethod
    );
    assert_eq!(
        Request::parse(b"GET nope HTTP/1.1\r\n\r\n").unwrap_err(),
        ParseError::BadRequest
    );
    assert_eq!(
        Request::parse(b"GET HTTP/1.1\r\n\r\n").unwrap_err(),
        ParseError::BadRequest
    );
    let too_big_header = [b'a'; MAX_HEADER_BYTES + 1];
    assert_eq!(
        request_len(&too_big_header),
        Err(ParseError::HeaderTooLarge)
    );

    let mut big = std::vec![0u8; MAX_BODY_BYTES + 1];
    let head = format!("POST /x HTTP/1.1\r\nContent-Length: {}\r\n\r\n", big.len());
    big.splice(0..0, head.bytes());
    assert_eq!(Request::parse(&big).unwrap_err(), ParseError::BodyTooLarge);

    assert_eq!(
        Request::parse(b"POST /x HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap_err(),
        ParseError::UnsupportedTransferEncoding
    );
    assert_eq!(
        Request::parse(b"POST /x HTTP/1.1\r\nContent-Length: nope\r\n\r\n").unwrap_err(),
        ParseError::BadContentLength
    );
}

#[test]
fn writes_response_with_correct_length() {
    let mut buf = [0u8; 256];
    let n = write_response(&mut buf, 200, "application/json", b"{\"ok\":true}").unwrap();
    let response = core::str::from_utf8(&buf[..n]).unwrap();
    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(response.contains("Content-Type: application/json\r\n"));
    assert!(response.contains("Content-Length: 11\r\n"));
    assert!(response.contains("Connection: close\r\n\r\n"));
    assert!(response.ends_with("{\"ok\":true}"));
}

fn status_handler(
    _ctx: &mut (),
    req: &Request<'_>,
    w: &mut ResponseWriter<'_>,
) -> Result<(), HttpError> {
    if req.path == "/status" {
        w.json(200, b"{\"mode\":\"sta\"}")?;
    } else {
        w.octet_stream(200, req.body)?;
    }
    Ok(())
}

fn failing_handler(
    _ctx: &mut (),
    _req: &Request<'_>,
    _w: &mut ResponseWriter<'_>,
) -> Result<(), HttpError> {
    Err(HttpError::BufferTooSmall)
}

#[test]
fn dispatches_routes_and_errors() {
    let routes = [
        Route {
            method: Method::Get,
            path: "/status",
            handler: status_handler,
        },
        Route {
            method: Method::Post,
            path: "/relay",
            handler: status_handler,
        },
        Route {
            method: Method::Post,
            path: "/boom",
            handler: failing_handler,
        },
    ];

    let mut out = [0u8; 256];
    let req = Request::parse(b"GET /status HTTP/1.1\r\n\r\n").unwrap();
    let mut w = ResponseWriter::new(&mut out);
    dispatch(&routes, &mut (), &req, &mut w).unwrap();
    assert!(w.as_bytes().starts_with(b"HTTP/1.1 200 OK"));

    let mut out = [0u8; 256];
    let req = Request::parse(b"POST /relay HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc").unwrap();
    let mut w = ResponseWriter::new(&mut out);
    dispatch(&routes, &mut (), &req, &mut w).unwrap();
    assert!(w.as_bytes().ends_with(b"\r\n\r\nabc"));

    let mut out = [0u8; 256];
    let req = Request::parse(b"GET /missing HTTP/1.1\r\n\r\n").unwrap();
    let mut w = ResponseWriter::new(&mut out);
    dispatch(&routes, &mut (), &req, &mut w).unwrap();
    assert!(w.as_bytes().starts_with(b"HTTP/1.1 404 Not Found"));

    let mut out = [0u8; 256];
    let req = Request::parse(b"GET /relay HTTP/1.1\r\n\r\n").unwrap();
    let mut w = ResponseWriter::new(&mut out);
    dispatch(&routes, &mut (), &req, &mut w).unwrap();
    assert!(w.as_bytes().starts_with(b"HTTP/1.1 405 Method Not Allowed"));

    let mut out = [0u8; 256];
    let req = Request::parse(b"POST /boom HTTP/1.1\r\nContent-Length: 0\r\n\r\n").unwrap();
    let mut w = ResponseWriter::new(&mut out);
    assert_eq!(
        dispatch(&routes, &mut (), &req, &mut w),
        Err(HttpError::BufferTooSmall)
    );
    assert!(w
        .as_bytes()
        .starts_with(b"HTTP/1.1 500 Internal Server Error"));
}

#[test]
fn response_buffer_too_small() {
    let mut out = [0u8; 10];
    assert_eq!(
        write_response(&mut out, 200, "text/plain", b"hello"),
        Err(HttpError::BufferTooSmall)
    );
}
