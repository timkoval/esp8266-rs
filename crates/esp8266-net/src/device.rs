use alloc::boxed::Box;
use alloc::vec;
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::time::Instant;

pub const MAX_FRAME: usize = 1600;

/// Raw Ethernet frame source and sink. Frames are complete Ethernet frames
/// without a length prefix or FCS.
pub trait FrameIo {
    fn receive(&mut self, buf: &mut [u8]) -> Option<usize>;
    fn transmit(&mut self, frame: &[u8]);
}

/// smoltcp device adapter around a [`FrameIo`].
pub struct IoDevice<I> {
    io: I,
    rx_buf: Box<[u8]>,
    tx_buf: Box<[u8]>,
}

impl<I: FrameIo> IoDevice<I> {
    pub fn new(io: I) -> Self {
        Self {
            io,
            rx_buf: vec![0u8; MAX_FRAME].into_boxed_slice(),
            tx_buf: vec![0u8; MAX_FRAME].into_boxed_slice(),
        }
    }

    pub fn into_inner(self) -> I {
        self.io
    }

    pub fn io(&self) -> &I {
        &self.io
    }

    pub fn io_mut(&mut self) -> &mut I {
        &mut self.io
    }
}

pub struct Rx<'a> {
    buf: &'a [u8],
}

impl RxToken for Rx<'_> {
    fn consume<R, F>(self, f: F) -> R
    where
        F: FnOnce(&[u8]) -> R,
    {
        f(self.buf)
    }
}

pub struct Tx<'a, I: FrameIo> {
    io: &'a mut I,
    buf: &'a mut [u8],
}

impl<I: FrameIo> TxToken for Tx<'_, I> {
    fn consume<R, F>(self, len: usize, f: F) -> R
    where
        F: FnOnce(&mut [u8]) -> R,
    {
        let len = len.min(self.buf.len());
        let result = f(&mut self.buf[..len]);
        self.io.transmit(&self.buf[..len]);
        result
    }
}

impl<I: FrameIo> Device for IoDevice<I> {
    type RxToken<'a>
        = Rx<'a>
    where
        Self: 'a;
    type TxToken<'a>
        = Tx<'a, I>
    where
        Self: 'a;

    fn receive(&mut self, _timestamp: Instant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        let len = self.io.receive(&mut self.rx_buf[..])?;
        Some((
            Rx {
                buf: &self.rx_buf[..len],
            },
            Tx {
                io: &mut self.io,
                buf: &mut self.tx_buf[..],
            },
        ))
    }

    fn transmit(&mut self, _timestamp: Instant) -> Option<Self::TxToken<'_>> {
        Some(Tx {
            io: &mut self.io,
            buf: &mut self.tx_buf[..],
        })
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ethernet;
        caps.max_transmission_unit = 1514;
        caps.max_burst_size = Some(1);
        caps
    }
}
