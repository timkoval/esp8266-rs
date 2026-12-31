use std::thread;

use heapless::{String, Vec as HVec};
use protocol::{decode_frame, decode_message, Command, Envelope, MAX_FRAME, PROTOCOL_VERSION};
use sim::SimServer;
use tui::client::{ApiError, Endpoint, HttpClient};

fn serve_n(mut server: SimServer, n: usize) -> thread::JoinHandle<SimServer> {
    thread::spawn(move || {
        for _ in 0..n {
            server.serve_one().unwrap();
        }
        server
    })
}

#[test]
fn setup_status_relay_through_sim() {
    let server = SimServer::bind("127.0.0.1:0").unwrap();
    let addr = server.local_addr().unwrap();
    let handle = serve_n(server, 3);
    let client = HttpClient::new(Endpoint {
        host: "127.0.0.1".to_string(),
        port: addr.port(),
    });

    let setup = client.setup("home", "secret", Some(115200)).unwrap();
    assert_eq!(setup.sta_ip.as_deref(), Some("127.0.0.1"));

    let status = client.status().unwrap();
    assert_eq!(status.mode, "sta");
    assert_eq!(status.ip.as_deref(), Some("127.0.0.1"));
    assert_eq!(status.sta_error, None);
    assert_eq!(status.uart_baud, Some(115200));

    let mut raw = HVec::<u8, 128>::new();
    raw.extend_from_slice(&[0, 1, 0xFE]).unwrap();
    let envelope = Envelope {
        version: PROTOCOL_VERSION,
        seq: 42,
        payload: Command::RawBytes(raw),
    };
    let sent = client.relay(&envelope).unwrap();
    assert_eq!(sent.bytes, 7);

    let server = handle.join().unwrap();
    let saved = server.app().platform().saved_config().unwrap();
    assert_eq!(saved.wifi_ssid, "home");
    assert_eq!(saved.wifi_password, "secret");

    let frames = server.app().platform().relayed_frames();
    assert_eq!(frames.len(), 1);
    let mut decoded = [0u8; MAX_FRAME];
    let n = decode_frame(&frames[0], &mut decoded).unwrap();
    assert_eq!(decode_message(&decoded[..n]).unwrap(), envelope);
}

#[test]
fn http_error_exposes_server_message() {
    let server = SimServer::bind("127.0.0.1:0").unwrap();
    let addr = server.local_addr().unwrap();
    let handle = serve_n(server, 1);
    let client = HttpClient::new(Endpoint {
        host: "127.0.0.1".to_string(),
        port: addr.port(),
    });

    let err = client.setup("home", "wrong", None).unwrap_err();
    match err {
        ApiError::Http { status, message } => {
            assert_eq!(status, 503);
            assert_eq!(message, "wrong password");
        }
        other => panic!("unexpected error: {other:?}"),
    }
    let _ = handle.join().unwrap();
}

#[test]
fn text_command_builds_heapless_string() {
    let mut text = String::<64>::new();
    text.push_str("hello").unwrap();
    let env = Envelope {
        version: PROTOCOL_VERSION,
        seq: 1,
        payload: Command::Text(text),
    };
    assert_eq!(env.payload, Command::Text("hello".try_into().unwrap()));
}
