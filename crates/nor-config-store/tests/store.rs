use std::cell::RefCell;
use std::rc::Rc;

use embedded_storage::nor_flash::{
    ErrorType, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash,
};
use nor_config_store::{ConfigStore, Error, Loaded, HEADER_SIZE, MAX_PAYLOAD, RECORD_SIZE};

const SECTOR: usize = 4096;
const BASE: u32 = SECTOR as u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MockError {
    Injected,
    Bounds,
    Alignment,
    NotErased,
}

impl NorFlashError for MockError {
    fn kind(&self) -> NorFlashErrorKind {
        match self {
            MockError::Bounds => NorFlashErrorKind::OutOfBounds,
            MockError::Alignment => NorFlashErrorKind::NotAligned,
            MockError::Injected | MockError::NotErased => NorFlashErrorKind::Other,
        }
    }
}

struct Inner {
    mem: Vec<u8>,
    fail_after: Option<usize>,
    writes: usize,
    erases: usize,
}

#[derive(Clone)]
struct MemFlash {
    inner: Rc<RefCell<Inner>>,
}

impl MemFlash {
    fn new() -> Self {
        Self {
            inner: Rc::new(RefCell::new(Inner {
                mem: vec![0xFF; 3 * SECTOR],
                fail_after: None,
                writes: 0,
                erases: 0,
            })),
        }
    }

    fn fail_after(&self, bytes: usize) {
        self.inner.borrow_mut().fail_after = Some(bytes);
    }

    fn erases(&self) -> usize {
        self.inner.borrow().erases
    }

    fn writes(&self) -> usize {
        self.inner.borrow().writes
    }

    fn with_mem<T>(&self, f: impl FnOnce(&mut Vec<u8>) -> T) -> T {
        f(&mut self.inner.borrow_mut().mem)
    }

    fn check_bounds(inner: &Inner, offset: u32, len: usize) -> Result<usize, MockError> {
        let start = offset as usize;
        match start.checked_add(len) {
            Some(end) if end <= inner.mem.len() => Ok(start),
            _ => Err(MockError::Bounds),
        }
    }
}

impl ErrorType for MemFlash {
    type Error = MockError;
}

impl ReadNorFlash for MemFlash {
    const READ_SIZE: usize = 4;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        if offset as usize % Self::READ_SIZE != 0 || bytes.len() % Self::READ_SIZE != 0 {
            return Err(MockError::Alignment);
        }
        let inner = self.inner.borrow();
        let start = Self::check_bounds(&inner, offset, bytes.len())?;
        bytes.copy_from_slice(&inner.mem[start..start + bytes.len()]);
        Ok(())
    }

    fn capacity(&self) -> usize {
        self.inner.borrow().mem.len()
    }
}

impl NorFlash for MemFlash {
    const WRITE_SIZE: usize = 4;
    const ERASE_SIZE: usize = SECTOR;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        let start = from as usize;
        let end = to as usize;
        if start % SECTOR != 0 || end % SECTOR != 0 || start > end {
            return Err(MockError::Alignment);
        }
        let mut inner = self.inner.borrow_mut();
        Self::check_bounds(&inner, from, end - start)?;
        inner.erases += 1;

        let limit = inner.fail_after.take();
        let erase_len = limit.map_or(end - start, |n| n.min(end - start));
        for byte in &mut inner.mem[start..start + erase_len] {
            *byte = 0xFF;
        }
        if limit.is_some_and(|n| n < end - start) {
            return Err(MockError::Injected);
        }
        Ok(())
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        if offset as usize % Self::WRITE_SIZE != 0 || bytes.len() % Self::WRITE_SIZE != 0 {
            return Err(MockError::Alignment);
        }
        let mut inner = self.inner.borrow_mut();
        let start = Self::check_bounds(&inner, offset, bytes.len())?;
        for (dst, &src) in inner.mem[start..start + bytes.len()].iter().zip(bytes) {
            if *dst & src != src {
                return Err(MockError::NotErased);
            }
        }
        inner.writes += 1;

        let limit = inner.fail_after.take();
        let written = limit.map_or(bytes.len(), |n| n.min(bytes.len()));
        for (i, &byte) in bytes[..written].iter().enumerate() {
            inner.mem[start + i] &= byte;
        }
        if limit.is_some_and(|n| n < bytes.len()) {
            return Err(MockError::Injected);
        }
        Ok(())
    }
}

fn store() -> (MemFlash, ConfigStore<MemFlash>) {
    let flash = MemFlash::new();
    let store = ConfigStore::new(flash.clone(), BASE).unwrap();
    (flash, store)
}

#[test]
fn empty_store_loads_none() {
    let (_flash, mut store) = store();
    assert_eq!(store.load(&mut [0u8; MAX_PAYLOAD]).unwrap(), None);
}

#[test]
fn save_and_load_round_trip() {
    let (_flash, mut store) = store();
    store.save(b"first").unwrap();

    let mut out = [0u8; MAX_PAYLOAD];
    let loaded = store.load(&mut out).unwrap().unwrap();
    assert_eq!(
        loaded,
        Loaded {
            len: 5,
            generation: 1
        }
    );
    assert_eq!(&out[..5], b"first");
}

#[test]
fn saves_alternate_sectors_and_newest_wins() {
    let (flash, mut store) = store();
    for i in 1..=5u8 {
        let payload = [i; 8];
        store.save(&payload).unwrap();
        let mut out = [0u8; MAX_PAYLOAD];
        let loaded = store.load(&mut out).unwrap().unwrap();
        assert_eq!(loaded.generation, i as u32);
        assert_eq!(&out[..8], &payload);
        assert_eq!(flash.erases(), i as usize);
        assert_eq!(flash.writes(), i as usize);
    }
    let base = BASE as usize;
    flash.with_mem(|mem| {
        assert_ne!(&mem[base..base + RECORD_SIZE], &[0xFF; RECORD_SIZE]);
        let other = base + SECTOR;
        assert_ne!(&mem[other..other + RECORD_SIZE], &[0xFF; RECORD_SIZE]);
    });
}

#[test]
fn torn_write_keeps_previous_record() {
    let (flash, mut store) = store();
    store.save(b"old").unwrap();
    flash.fail_after(10);
    assert_eq!(
        store.save(b"new").unwrap_err(),
        Error::Flash(MockError::Injected)
    );

    let mut out = [0u8; MAX_PAYLOAD];
    let loaded = store.load(&mut out).unwrap().unwrap();
    assert_eq!(loaded.generation, 1);
    assert_eq!(&out[..3], b"old");
}

#[test]
fn torn_erase_keeps_previous_record() {
    let (flash, mut store) = store();
    store.save(b"old").unwrap();
    flash.fail_after(100);
    assert_eq!(
        store.save(b"new").unwrap_err(),
        Error::Flash(MockError::Injected)
    );

    let mut out = [0u8; MAX_PAYLOAD];
    let loaded = store.load(&mut out).unwrap().unwrap();
    assert_eq!(loaded.generation, 1);
    assert_eq!(&out[..3], b"old");
}

#[test]
fn corrupt_newer_record_falls_back_to_previous() {
    let (flash, mut store) = store();
    store.save(b"old").unwrap();
    store.save(b"new").unwrap();

    let newer_sector = BASE as usize + SECTOR;
    flash.with_mem(|mem| mem[newer_sector + HEADER_SIZE] ^= 0x40);

    let mut out = [0u8; MAX_PAYLOAD];
    let loaded = store.load(&mut out).unwrap().unwrap();
    assert_eq!(loaded.generation, 1);
    assert_eq!(&out[..3], b"old");
}

#[test]
fn corrupt_only_record_loads_none() {
    let (flash, mut store) = store();
    store.save(b"only").unwrap();
    flash.with_mem(|mem| mem[BASE as usize] ^= 0x01);
    assert_eq!(store.load(&mut [0u8; MAX_PAYLOAD]).unwrap(), None);
}

#[test]
fn clear_erases_both_sectors() {
    let (flash, mut store) = store();
    store.save(b"old").unwrap();
    store.save(b"new").unwrap();
    store.clear().unwrap();
    assert_eq!(store.load(&mut [0u8; MAX_PAYLOAD]).unwrap(), None);
    flash.with_mem(|mem| {
        for sector in [BASE as usize, BASE as usize + SECTOR] {
            assert_eq!(&mem[sector..sector + RECORD_SIZE], &[0xFF; RECORD_SIZE]);
        }
    });
}

#[test]
fn oversized_payload_and_small_buffer_are_reported() {
    let (_flash, mut store) = store();
    assert_eq!(
        store.save(&[0u8; MAX_PAYLOAD + 1]).unwrap_err(),
        Error::PayloadTooLarge {
            len: MAX_PAYLOAD + 1,
            max: MAX_PAYLOAD
        }
    );

    store.save(b"payload").unwrap();
    let mut small = [0u8; 3];
    assert_eq!(
        store.load(&mut small).unwrap_err(),
        Error::BufferTooSmall { needed: 7 }
    );
}

#[test]
fn max_payload_round_trips() {
    let (_flash, mut store) = store();
    let payload: Vec<u8> = (0..MAX_PAYLOAD).map(|i| i as u8).collect();
    store.save(&payload).unwrap();
    let mut out = [0u8; MAX_PAYLOAD];
    let loaded = store.load(&mut out).unwrap().unwrap();
    assert_eq!(loaded.len, MAX_PAYLOAD);
    assert_eq!(&out[..], &payload[..]);
}

#[test]
fn geometry_is_checked() {
    let flash = MemFlash::new();
    assert_eq!(
        ConfigStore::new(flash.clone(), 1).err().unwrap(),
        Error::Geometry
    );
    flash.with_mem(|mem| mem.truncate(SECTOR));
    assert_eq!(
        ConfigStore::new(flash, BASE).err().unwrap(),
        Error::Geometry
    );
}
