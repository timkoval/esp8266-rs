#![no_std]
//! Power-loss-safe store for one small configuration record in NOR flash.
//!
//! The store reserves two adjacent erase sectors. A record occupies the first
//! [`RECORD_SIZE`] bytes of a sector. Saves alternate between the sectors and
//! carry a generation counter plus CRC-32, so a torn erase or write leaves the
//! previous record intact and a reboot picks the newest valid record.

use embedded_storage::nor_flash::NorFlash;

/// Bytes in a record slot, including the 16-byte header and padding.
pub const RECORD_SIZE: usize = 256;
/// Bytes reserved for the record header.
pub const HEADER_SIZE: usize = 16;
/// Largest payload that fits in one record.
pub const MAX_PAYLOAD: usize = RECORD_SIZE - HEADER_SIZE;

const MAGIC: [u8; 4] = *b"E826";
const FORMAT_VERSION: u8 = 1;

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Flash(E),
    PayloadTooLarge { len: usize, max: usize },
    BufferTooSmall { needed: usize },
    Geometry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loaded {
    pub len: usize,
    pub generation: u32,
}

pub struct ConfigStore<F> {
    flash: F,
    sector_addr: u32,
    sector_size: u32,
}

impl<F> ConfigStore<F>
where
    F: NorFlash,
{
    /// Create a store over two adjacent erase sectors starting at `base_addr`.
    pub fn new(flash: F, base_addr: u32) -> Result<Self, Error<F::Error>> {
        let erase_size = F::ERASE_SIZE;
        let read_size = F::READ_SIZE;
        let write_size = F::WRITE_SIZE;

        let two_sectors = erase_size.checked_mul(2);
        let end = (base_addr as usize).checked_add(two_sectors.unwrap_or(0));
        if erase_size < RECORD_SIZE
            || read_size == 0
            || write_size == 0
            || RECORD_SIZE % read_size != 0
            || RECORD_SIZE % write_size != 0
            || base_addr as usize % erase_size != 0
            || two_sectors.is_none()
            || end.map_or(true, |end| end > flash.capacity())
        {
            return Err(Error::Geometry);
        }

        Ok(Self {
            flash,
            sector_addr: base_addr,
            sector_size: erase_size as u32,
        })
    }

    /// Load the newest valid payload into `out`.
    pub fn load(&mut self, out: &mut [u8]) -> Result<Option<Loaded>, Error<F::Error>> {
        let sectors = [self.sector_addr, self.sector_addr + self.sector_size];
        let mut newest: Option<(u32, u32, usize)> = None;

        for addr in sectors {
            if let Some((generation, len)) = self.scan_sector(addr)? {
                let replace = match newest {
                    Some((seq, _, _)) => is_newer(generation, seq),
                    None => true,
                };
                if replace {
                    newest = Some((generation, addr, len));
                }
            }
        }

        let Some((generation, addr, len)) = newest else {
            return Ok(None);
        };
        if out.len() < len {
            return Err(Error::BufferTooSmall { needed: len });
        }

        let mut record = [0u8; RECORD_SIZE];
        self.flash.read(addr, &mut record).map_err(Error::Flash)?;
        out[..len].copy_from_slice(&record[HEADER_SIZE..HEADER_SIZE + len]);
        Ok(Some(Loaded { len, generation }))
    }

    /// Write `payload` as the next generation in the inactive sector.
    pub fn save(&mut self, payload: &[u8]) -> Result<(), Error<F::Error>> {
        if payload.len() > MAX_PAYLOAD {
            return Err(Error::PayloadTooLarge {
                len: payload.len(),
                max: MAX_PAYLOAD,
            });
        }

        let s0 = self.sector_addr;
        let s1 = self.sector_addr + self.sector_size;
        let r0 = self.scan_sector(s0)?;
        let r1 = self.scan_sector(s1)?;

        let (generation, target) = match (r0, r1) {
            (None, None) => (1, s0),
            (Some((seq, _)), None) => (seq.wrapping_add(1), s1),
            (None, Some((seq, _))) => (seq.wrapping_add(1), s0),
            (Some((a, _)), Some((b, _))) => {
                if is_newer(a, b) {
                    (a.wrapping_add(1), s1)
                } else {
                    (b.wrapping_add(1), s0)
                }
            }
        };

        let mut record = [0u8; RECORD_SIZE];
        record[0..4].copy_from_slice(&MAGIC);
        record[4] = FORMAT_VERSION;
        record[6..8].copy_from_slice(&(payload.len() as u16).to_le_bytes());
        record[8..12].copy_from_slice(&generation.to_le_bytes());
        record[HEADER_SIZE..HEADER_SIZE + payload.len()].copy_from_slice(payload);
        let crc = crc32(
            &record[..12],
            &record[HEADER_SIZE..HEADER_SIZE + payload.len()],
        );
        record[12..16].copy_from_slice(&crc.to_le_bytes());

        self.flash
            .erase(target, target + self.sector_size)
            .map_err(Error::Flash)?;
        self.flash.write(target, &record).map_err(Error::Flash)?;
        Ok(())
    }

    /// Erase both sectors.
    pub fn clear(&mut self) -> Result<(), Error<F::Error>> {
        let s0 = self.sector_addr;
        let s1 = self.sector_addr + self.sector_size;
        self.flash
            .erase(s0, s0 + self.sector_size)
            .map_err(Error::Flash)?;
        self.flash
            .erase(s1, s1 + self.sector_size)
            .map_err(Error::Flash)?;
        Ok(())
    }

    fn scan_sector(&mut self, addr: u32) -> Result<Option<(u32, usize)>, Error<F::Error>> {
        let mut record = [0u8; RECORD_SIZE];
        self.flash.read(addr, &mut record).map_err(Error::Flash)?;

        if record[0..4] != MAGIC || record[4] != FORMAT_VERSION || record[5] != 0 {
            return Ok(None);
        }
        let len = u16::from_le_bytes([record[6], record[7]]) as usize;
        if len > MAX_PAYLOAD {
            return Ok(None);
        }
        let generation = u32::from_le_bytes([record[8], record[9], record[10], record[11]]);
        let stored_crc = u32::from_le_bytes([record[12], record[13], record[14], record[15]]);
        let computed_crc = crc32(&record[..12], &record[HEADER_SIZE..HEADER_SIZE + len]);
        if stored_crc != computed_crc {
            return Ok(None);
        }
        Ok(Some((generation, len)))
    }
}

fn is_newer(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) > 0
}

fn crc32(header: &[u8], payload: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in header.iter().chain(payload.iter()) {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_known_vector() {
        assert_eq!(crc32(b"123456789", &[]), 0xCBF4_3926);
    }

    #[test]
    fn generation_compare_handles_wrap() {
        assert!(is_newer(1, 0));
        assert!(!is_newer(0, 1));
        assert!(is_newer(0, u32::MAX));
        assert!(!is_newer(u32::MAX, 0));
    }
}
