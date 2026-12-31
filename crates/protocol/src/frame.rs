pub const MAX_PAYLOAD: usize = 256;
pub const MAX_FRAME: usize = 264;

const CRC_LEN: usize = 2;
const MAX_COBS_INPUT: usize = MAX_PAYLOAD + CRC_LEN;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    PayloadTooLarge,
    BufferTooSmall,
    Corrupt,
}

pub fn crc16_xmodem(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in data {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// Write `COBS(payload || crc16_le) || 0x00`.
pub fn encode_frame(payload: &[u8], out: &mut [u8]) -> Result<usize, FrameError> {
    if payload.len() > MAX_PAYLOAD {
        return Err(FrameError::PayloadTooLarge);
    }

    let mut input = [0u8; MAX_COBS_INPUT];
    input[..payload.len()].copy_from_slice(payload);
    let crc = crc16_xmodem(payload);
    let len = payload.len();
    input[len..len + CRC_LEN].copy_from_slice(&crc.to_le_bytes());

    let body = len + CRC_LEN;
    let encoded_len = cobs_encoded_len(body);
    if out.len() < encoded_len + 1 {
        return Err(FrameError::BufferTooSmall);
    }
    let written = cobs_encode(&input[..body], &mut out[..encoded_len]);
    out[written] = 0;
    Ok(written + 1)
}

/// Decode a COBS frame. A trailing `0x00` delimiter is optional.
pub fn decode_frame(frame: &[u8], out: &mut [u8]) -> Result<usize, FrameError> {
    let frame = match frame.split_last() {
        Some((0, rest)) => rest,
        _ => frame,
    };
    if frame.is_empty() || frame.len() > MAX_FRAME {
        return Err(FrameError::Corrupt);
    }

    let mut decoded = [0u8; MAX_COBS_INPUT];
    let len = cobs_decode(frame, &mut decoded)?;
    if len < CRC_LEN {
        return Err(FrameError::Corrupt);
    }

    let payload_len = len - CRC_LEN;
    let expected = u16::from_le_bytes([decoded[payload_len], decoded[payload_len + 1]]);
    if crc16_xmodem(&decoded[..payload_len]) != expected {
        return Err(FrameError::Corrupt);
    }
    if out.len() < payload_len {
        return Err(FrameError::BufferTooSmall);
    }
    out[..payload_len].copy_from_slice(&decoded[..payload_len]);
    Ok(payload_len)
}

/// Streaming decoder for UART bytes. Drop bytes until a delimiter on overflow
/// or corruption so the next frame resynchronizes.
pub struct FrameDecoder {
    buf: [u8; MAX_FRAME],
    len: usize,
    overflow: bool,
}

impl FrameDecoder {
    pub const fn new() -> Self {
        Self {
            buf: [0; MAX_FRAME],
            len: 0,
            overflow: false,
        }
    }

    pub fn reset(&mut self) {
        self.len = 0;
        self.overflow = false;
    }

    pub fn feed(&mut self, byte: u8, out: &mut [u8]) -> Result<Option<usize>, FrameError> {
        if byte != 0 {
            if self.len < self.buf.len() {
                self.buf[self.len] = byte;
                self.len += 1;
            } else {
                self.overflow = true;
            }
            return Ok(None);
        }

        if self.overflow || self.len == 0 {
            self.reset();
            return Ok(None);
        }

        let len = self.len;
        let result = decode_frame(&self.buf[..len], out);
        self.reset();
        result.map(Some)
    }
}

impl Default for FrameDecoder {
    fn default() -> Self {
        Self::new()
    }
}

fn cobs_encoded_len(len: usize) -> usize {
    len + len / 254 + 1
}

fn cobs_encode(input: &[u8], out: &mut [u8]) -> usize {
    let mut write = 0;
    let mut code_pos = 0;
    let mut code = 1u8;
    write += 1;

    for &byte in input {
        if byte == 0 {
            out[code_pos] = code;
            code_pos = write;
            write += 1;
            code = 1;
        } else {
            out[write] = byte;
            write += 1;
            code = code.wrapping_add(1);
            if code == 0xFF {
                out[code_pos] = code;
                code_pos = write;
                write += 1;
                code = 1;
            }
        }
    }
    out[code_pos] = code;
    write
}

fn cobs_decode(input: &[u8], out: &mut [u8]) -> Result<usize, FrameError> {
    let mut read = 0;
    let mut write = 0;

    while read < input.len() {
        let code = input[read];
        if code == 0 {
            return Err(FrameError::Corrupt);
        }
        read += 1;
        let count = code as usize - 1;
        if read + count > input.len() {
            return Err(FrameError::Corrupt);
        }
        if write + count > out.len() {
            return Err(FrameError::Corrupt);
        }
        out[write..write + count].copy_from_slice(&input[read..read + count]);
        write += count;
        read += count;
        if code != 0xFF && read < input.len() {
            if write >= out.len() {
                return Err(FrameError::Corrupt);
            }
            out[write] = 0;
            write += 1;
        }
    }
    Ok(write)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc16_known_vector() {
        assert_eq!(crc16_xmodem(b"123456789"), 0x31C3);
    }

    #[test]
    fn roundtrip_various_payloads() {
        let payloads: [&[u8]; 4] = [b"", b"a", b"hello\x00world", &[0xA5; 200]];
        for payload in payloads {
            let mut frame = [0u8; MAX_FRAME];
            let n = encode_frame(payload, &mut frame).unwrap();
            assert_eq!(frame[n - 1], 0);
            assert_eq!(frame[..n - 1].iter().filter(|&&b| b == 0).count(), 0);

            let mut out = [0u8; MAX_PAYLOAD];
            let m = decode_frame(&frame[..n], &mut out).unwrap();
            assert_eq!(&out[..m], payload);
        }
    }

    #[test]
    fn rejects_bad_crc_and_garbage() {
        let mut frame = [0u8; MAX_FRAME];
        let n = encode_frame(b"payload", &mut frame).unwrap();
        frame[n / 2] ^= 0x01;
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(
            decode_frame(&frame[..n], &mut out),
            Err(FrameError::Corrupt)
        );
    }

    #[test]
    fn stream_decoder_handles_chunking_and_noise() {
        let mut frame1 = [0u8; MAX_FRAME];
        let n1 = encode_frame(b"first", &mut frame1).unwrap();
        let mut frame2 = [0u8; MAX_FRAME];
        let n2 = encode_frame(b"second", &mut frame2).unwrap();

        let mut decoder = FrameDecoder::new();
        let mut out = [0u8; MAX_PAYLOAD];

        // Leading noise including a partial frame, followed by a complete frame,
        // then a garbage frame before a valid one.
        let mut stream: [u8; 600] = [0; 600];
        let mut pos = 0;
        for &b in b"\x01\x02\x03\x00" {
            stream[pos] = b;
            pos += 1;
        }
        for &b in &frame1[..n1] {
            stream[pos] = b;
            pos += 1;
        }
        for &b in b"\x04\x05garbage\x00" {
            stream[pos] = b;
            pos += 1;
        }
        for &b in &frame2[..n2] {
            stream[pos] = b;
            pos += 1;
        }

        let mut decoded = alloc_vec();
        for &b in &stream[..pos] {
            match decoder.feed(b, &mut out) {
                Ok(Some(len)) => decoded.push(out[..len].to_vec()),
                Ok(None) => {}
                Err(_) => {}
            }
        }
        assert_eq!(decoded, vec![b"first".to_vec(), b"second".to_vec()]);
    }

    #[test]
    fn payload_and_buffer_limits() {
        let mut out = [0u8; MAX_FRAME];
        assert_eq!(
            encode_frame(&[0u8; MAX_PAYLOAD + 1], &mut out),
            Err(FrameError::PayloadTooLarge)
        );
        let big = [0x00u8; MAX_PAYLOAD];
        let mut tiny = [0u8; 4];
        assert_eq!(
            encode_frame(&big, &mut tiny),
            Err(FrameError::BufferTooSmall)
        );
        let mut small_out = [0u8; 2];
        let mut frame = [0u8; MAX_FRAME];
        let n = encode_frame(b"abc", &mut frame).unwrap();
        assert_eq!(
            decode_frame(&frame[..n], &mut small_out),
            Err(FrameError::BufferTooSmall)
        );
    }

    extern crate std;
    use std::vec;
    use std::vec::Vec;

    fn alloc_vec() -> Vec<Vec<u8>> {
        Vec::new()
    }
}
