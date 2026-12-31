use core::slice;
use embedded_storage::nor_flash::{
    ErrorType, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash,
};
use esp8266_nonos_sys::ets::{ets_intr_lock, ets_intr_unlock};
use esp8266_nonos_sys::flash as sdk;

pub const SECTOR_SIZE: usize = 4096;
const PAGE_SIZE: usize = 256;
const CHUNK_WORDS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashError {
    SdkError,
    Bounds,
    Alignment,
}

impl NorFlashError for FlashError {
    fn kind(&self) -> NorFlashErrorKind {
        match self {
            FlashError::Bounds => NorFlashErrorKind::OutOfBounds,
            FlashError::Alignment => NorFlashErrorKind::NotAligned,
            FlashError::SdkError => NorFlashErrorKind::Other,
        }
    }
}

pub struct SdkFlash {
    base: u32,
    size: u32,
}

impl SdkFlash {
    pub const fn new(base: u32, size: u32) -> Self {
        Self { base, size }
    }

    fn check(&self, offset: u32, len: usize, align: usize) -> Result<(), FlashError> {
        if offset as usize % align != 0 || len % align != 0 {
            return Err(FlashError::Alignment);
        }
        let end = (offset as usize)
            .checked_add(len)
            .ok_or(FlashError::Bounds)?;
        if end > self.size as usize {
            return Err(FlashError::Bounds);
        }
        Ok(())
    }
}

impl ErrorType for SdkFlash {
    type Error = FlashError;
}

impl ReadNorFlash for SdkFlash {
    const READ_SIZE: usize = 4;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        self.check(offset, bytes.len(), 4)?;
        let mut buf = [0u32; CHUNK_WORDS];
        let mut done = 0usize;
        while done < bytes.len() {
            let chunk = (bytes.len() - done).min(CHUNK_WORDS * 4);
            let dst = unsafe { slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, chunk) };
            let result = unsafe {
                sdk::spi_flash_read(
                    self.base + offset + done as u32,
                    dst.as_mut_ptr() as *mut u32,
                    chunk as u32,
                )
            };
            if result != sdk::SPI_FLASH_RESULT_OK {
                return Err(FlashError::SdkError);
            }
            bytes[done..done + chunk].copy_from_slice(dst);
            done += chunk;
        }
        Ok(())
    }

    fn capacity(&self) -> usize {
        self.size as usize
    }
}

impl NorFlash for SdkFlash {
    const WRITE_SIZE: usize = 4;
    const ERASE_SIZE: usize = SECTOR_SIZE;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        if from as usize % SECTOR_SIZE != 0 || to as usize % SECTOR_SIZE != 0 || from > to {
            return Err(FlashError::Alignment);
        }
        if to > self.size {
            return Err(FlashError::Bounds);
        }
        let mut sector = (self.base + from) / SECTOR_SIZE as u32;
        let end_sector = (self.base + to) / SECTOR_SIZE as u32;
        while sector < end_sector {
            let result = unsafe {
                ets_intr_lock();
                let result = sdk::spi_flash_erase_sector(sector as u16);
                ets_intr_unlock();
                result
            };
            if result != sdk::SPI_FLASH_RESULT_OK {
                return Err(FlashError::SdkError);
            }
            sector += 1;
        }
        Ok(())
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        self.check(offset, bytes.len(), 4)?;
        let mut buf = [0u32; CHUNK_WORDS];
        let mut done = 0usize;
        while done < bytes.len() {
            let addr = self.base + offset + done as u32;
            let page_left = PAGE_SIZE - (addr as usize % PAGE_SIZE);
            let chunk = (bytes.len() - done).min(CHUNK_WORDS * 4).min(page_left);
            if chunk % 4 != 0 {
                return Err(FlashError::Alignment);
            }
            let src = unsafe { slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, chunk) };
            src.copy_from_slice(&bytes[done..done + chunk]);
            let result = unsafe {
                ets_intr_lock();
                let result = sdk::spi_flash_write(addr, src.as_ptr() as *const u32, chunk as u32);
                ets_intr_unlock();
                result
            };
            if result != sdk::SPI_FLASH_RESULT_OK {
                return Err(FlashError::SdkError);
            }
            done += chunk;
        }
        Ok(())
    }
}
