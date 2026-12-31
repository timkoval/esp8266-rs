use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::thread;

use protocol::{
    decode_frame, decode_message, encode_message, Command, Envelope, MAX_FRAME, MAX_PAYLOAD,
    PROTOCOL_VERSION,
};
use relay_core::Platform;
use sim::{SimPlatform, SimServer};

fn send(addr: SocketAddr, raw: &[u8]) -> Vec<u8> {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.write_all(raw).unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    response
}

fn serve_one_in_thread(mut server: SimServer) -> (SocketAddr, thread::JoinHandle<SimServer>) {
    let addr = server.local_addr().unwrap();
    let handle = thread::spawn(move || {
        server.serve_one().unwrap();
        server
    });
    (addr, handle)
}

fn body(response: &[u8]) -> &[u8] {
    let sep = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    &response[sep + 4..]
}

fn post(path: &str, body: &[u8]) -> Vec<u8> {
    let mut raw = format!(
        "POST {path} HTTP/1.1\r\nHost: sim\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    raw.extend_from_slice(body);
    raw
}

#[test]
fn end_to_end_setup_status_relay() {
    let server = SimServer::bind("127.0.0.1:0").unwrap();

    let (addr, handle) = serve_one_in_thread(server);
    let resp = send(
        addr,
        &post(
            "/setup",
            b"{\"wifi_ssid\":\"home\",\"wifi_password\":\"secret\",\"uart_baud\":115200}",
        ),
    );
    assert!(resp.starts_with(b"HTTP/1.1 200 OK"));
    assert_eq!(body(&resp), b"{\"sta_ip\":\"127.0.0.1\"}");
    let server = handle.join().unwrap();
    let saved = server.app().platform().saved_config().unwrap();
    assert_eq!(saved.wifi_ssid, "home");
    assert_eq!(saved.wifi_password, "secret");
    assert_eq!(saved.uart_baud, 115200);

    let (addr, handle) = serve_one_in_thread(server);
    let resp = send(addr, b"GET /status HTTP/1.1\r\nHost: sim\r\n\r\n");
    assert!(resp.starts_with(b"HTTP/1.1 200 OK"));
    assert_eq!(
        body(&resp),
        b"{\"mode\":\"sta\",\"ip\":\"127.0.0.1\",\"sta_error\":null,\"uart_baud\":115200}"
    );
    let server = handle.join().unwrap();

    let envelope = Envelope {
        version: PROTOCOL_VERSION,
        seq: 7,
        payload: Command::Ping,
    };
    let mut postcard = [0u8; MAX_PAYLOAD];
    let plen = encode_message(&envelope, &mut postcard).unwrap();

    let (addr, handle) = serve_one_in_thread(server);
    let resp = send(addr, &post("/relay", &postcard[..plen]));
    assert!(resp.starts_with(b"HTTP/1.1 200 OK"));
    assert_eq!(
        body(&resp),
        format!("{{\"ok\":true,\"bytes\":{plen}}}").as_bytes()
    );
    let server = handle.join().unwrap();

    let frames = server.app().platform().relayed_frames();
    assert_eq!(frames.len(), 1);
    let mut decoded = [0u8; MAX_FRAME];
    let n = decode_frame(&frames[0], &mut decoded).unwrap();
    assert_eq!(&decoded[..n], &postcard[..plen]);
    assert_eq!(decode_message(&decoded[..n]).unwrap(), envelope);
}

#[test]
fn errors_are_reported_as_http_statuses() {
    let server = SimServer::bind("127.0.0.1:0").unwrap();

    let (addr, handle) = serve_one_in_thread(server);
    let resp = send(addr, &post("/relay", b"abc"));
    assert!(resp.starts_with(b"HTTP/1.1 503 Service Unavailable"));
    assert_eq!(body(&resp), b"{\"error\":\"not on home network\"}");
    let server = handle.join().unwrap();

    let (addr, handle) = serve_one_in_thread(server);
    let resp = send(addr, b"GET /nope HTTP/1.1\r\nHost: sim\r\n\r\n");
    assert!(resp.starts_with(b"HTTP/1.1 404 Not Found"));
    let server = handle.join().unwrap();

    let (addr, handle) = serve_one_in_thread(server);
    let resp = send(
        addr,
        &post(
            "/setup",
            b"{\"wifi_ssid\":\"home\",\"wifi_password\":\"wrong\"}",
        ),
    );
    assert!(resp.starts_with(b"HTTP/1.1 503 Service Unavailable"));
    assert_eq!(body(&resp), b"{\"error\":\"wrong password\"}");
    let server = handle.join().unwrap();
    assert!(server.app().platform().saved_config().is_none());
}

#[test]
fn sim_platform_defaults_to_softap() {
    let mut platform = SimPlatform::new();
    assert_eq!(platform.wifi_mode(), relay_core::Mode::Ap);
    assert!(platform.sta_ip().is_none());
    assert_eq!(platform.take_relayed().len(), 0);
}
