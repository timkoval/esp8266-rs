use heapless::{String, Vec};
use protocol::{
    decode_frame, decode_message, decode_message_frame, encode_frame, encode_message,
    encode_message_frame, Command, Envelope, FrameDecoder, ProtocolError, MAX_FRAME, MAX_PAYLOAD,
    PROTOCOL_VERSION,
};

fn text(value: &str) -> String<64> {
    let mut s = String::new();
    s.push_str(value).unwrap();
    s
}

fn envelopes() -> Vec<Envelope, 5> {
    let mut raw = Vec::new();
    raw.extend_from_slice(&[0, 1, 2, 0xFF]).unwrap();
    let mut v = Vec::new();
    v.push(Envelope {
        version: PROTOCOL_VERSION,
        seq: 1,
        payload: Command::Ping,
    })
    .unwrap();
    v.push(Envelope {
        version: PROTOCOL_VERSION,
        seq: 2,
        payload: Command::SetPin { pin: 5, high: true },
    })
    .unwrap();
    v.push(Envelope {
        version: PROTOCOL_VERSION,
        seq: 3,
        payload: Command::SetPwm { pin: 4, duty: 128 },
    })
    .unwrap();
    v.push(Envelope {
        version: PROTOCOL_VERSION,
        seq: 4,
        payload: Command::Text(text("hello relay")),
    })
    .unwrap();
    v.push(Envelope {
        version: PROTOCOL_VERSION,
        seq: 5,
        payload: Command::RawBytes(raw),
    })
    .unwrap();
    v
}

#[test]
fn postcard_messages_round_trip() {
    for env in envelopes() {
        let mut buf = [0u8; MAX_PAYLOAD];
        let len = encode_message(&env, &mut buf).unwrap();
        let decoded = decode_message(&buf[..len]).unwrap();
        assert_eq!(decoded, env);
    }
}

#[test]
fn framed_messages_round_trip() {
    for env in envelopes() {
        let mut frame = [0u8; MAX_FRAME];
        let len = encode_message_frame(&env, &mut frame).unwrap();
        assert_eq!(frame[len - 1], 0);

        let decoded = decode_message_frame(&frame[..len]).unwrap();
        assert_eq!(decoded, env);
    }
}

#[test]
fn streaming_decode_matches_message() {
    let env = envelopes().pop().unwrap();
    let mut frame = [0u8; MAX_FRAME];
    let len = encode_message_frame(&env, &mut frame).unwrap();

    let mut decoder = FrameDecoder::new();
    let mut payload = [0u8; MAX_PAYLOAD];
    let mut decoded = None;
    for &byte in &frame[..len] {
        if let Some(plen) = decoder.feed(byte, &mut payload).unwrap() {
            decoded = Some(decode_message(&payload[..plen]).unwrap());
        }
    }
    assert_eq!(decoded.unwrap(), env);
}

#[test]
fn wrong_version_is_rejected() {
    let env = Envelope {
        version: 0,
        seq: 9,
        payload: Command::Ping,
    };
    let mut buf = [0u8; MAX_PAYLOAD];
    let len = encode_message(&env, &mut buf).unwrap();
    match decode_message(&buf[..len]) {
        Err(ProtocolError::VersionMismatch { got, expected }) => {
            assert_eq!(got, 0);
            assert_eq!(expected, PROTOCOL_VERSION);
        }
        other => panic!("unexpected result: {:?}", other),
    }
}

#[test]
fn raw_and_text_limits_fit_frame() {
    let mut raw = Vec::<u8, 128>::new();
    raw.resize(128, 0x5A).unwrap();
    let env = Envelope {
        version: PROTOCOL_VERSION,
        seq: u16::MAX,
        payload: Command::RawBytes(raw),
    };
    let mut frame = [0u8; MAX_FRAME];
    let len = encode_message_frame(&env, &mut frame).unwrap();
    let mut out = [0u8; MAX_FRAME];
    let flen = decode_frame(&frame[..len], &mut out).unwrap();
    assert_eq!(decode_message(&out[..flen]).unwrap(), env);

    let long = "x".repeat(64);
    let env = Envelope {
        version: PROTOCOL_VERSION,
        seq: 1,
        payload: Command::Text(text(&long)),
    };
    let encoded = encode_message_frame(&env, &mut frame).unwrap();
    assert_eq!(decode_message_frame(&frame[..encoded]).unwrap(), env);

    let empty_len = encode_frame(&[], &mut frame).unwrap();
    let mut out = [0u8; MAX_PAYLOAD];
    assert_eq!(decode_frame(&frame[..empty_len], &mut out).unwrap(), 0);
}
