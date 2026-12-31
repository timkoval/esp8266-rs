//! UART1 transmit on GPIO2 (relay link) and UART0 transmit (shared console).

/// UART0 register block: 0x60000000 (GPIO1 TX / GPIO3 RX, USB-serial bridge).
const UART0_BASE: usize = 0x6000_0000;
/// UART1 register block: 0x60000000 + 1 * 0xf00.
const UART1_BASE: usize = 0x6000_0F00;
const UART_FIFO: *mut u32 = UART1_BASE as *mut u32;
const UART_STATUS: *const u32 = (UART1_BASE + 0x1c) as *const u32;
const UART_CONF0: *mut u32 = (UART1_BASE + 0x20) as *mut u32;
const TXFIFO_CNT_SHIFT: u32 = 16;
const TXFIFO_CNT_MASK: u32 = 0xff;

/// IO_MUX GPIO2 register (PERIPHS_IO_MUX + 0x38).
const GPIO2_IO_MUX: *mut u32 = 0x6000_0838 as *mut u32;
const IO_MUX_FUNC_MASK: u32 = 0x13 << 4;
const FUNC_U1TXD_BK: u32 = 2;

extern "C" {
    fn uart_div_modify(uart_no: u8, div_latch_value: u32);
}

unsafe fn write_bytes(base: usize, bytes: &[u8]) {
    let fifo = base as *mut u32;
    let status = (base + 0x1c) as *const u32;
    for &byte in bytes {
        for _ in 0..10_000 {
            let count = (status.read_volatile() >> TXFIFO_CNT_SHIFT) & TXFIFO_CNT_MASK;
            if count < 127 {
                break;
            }
            core::hint::spin_loop();
        }
        fifo.write_volatile(byte as u32);
    }
}

/// UART0 transmit, shared with the SDK console on the USB-serial bridge.
pub struct Uart0;

impl Uart0 {
    pub fn new() -> Self {
        Self
    }

    pub fn set_baud(&mut self, baud: u32) {
        let div = 80_000_000u32 / baud.max(1);
        unsafe { uart_div_modify(0, div) };
    }

    pub fn write(&mut self, bytes: &[u8]) {
        unsafe { write_bytes(UART0_BASE, bytes) };
    }
}

impl Default for Uart0 {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Uart1;

impl Uart1 {
    pub fn new() -> Self {
        unsafe {
            // Route UART1 TX to GPIO2 (PERIPHS_IO_MUX_GPIO2_U, FUNC_U1TXD_BK).
            let mux = GPIO2_IO_MUX.read_volatile();
            let func = (((FUNC_U1TXD_BK & 4) << 2) | (FUNC_U1TXD_BK & 3)) << 4;
            GPIO2_IO_MUX.write_volatile((mux & !IO_MUX_FUNC_MASK) | func);

            // 8 data bits, 1 stop bit, no parity.
            UART_CONF0.write_volatile((1 << 4) | (3 << 2));
            let conf = UART_CONF0.read_volatile();
            UART_CONF0.write_volatile(conf | (1 << 17) | (1 << 18));
            UART_CONF0.write_volatile(conf & !((1 << 17) | (1 << 18)));
        }
        Self
    }

    pub fn set_baud(&mut self, baud: u32) {
        let div = 80_000_000u32 / baud.max(1);
        unsafe { uart_div_modify(1, div) };
    }

    pub fn write_byte(&mut self, byte: u8) {
        self.write(&[byte]);
    }

    /// Register snapshot for diagnostics: (io_mux, conf0, clkdiv, status).
    pub fn debug_regs(&self) -> (u32, u32, u32, u32) {
        const CLKDIV: *const u32 = (UART1_BASE + 0x14) as *const u32;
        unsafe {
            (
                GPIO2_IO_MUX.read_volatile(),
                UART_CONF0.read_volatile(),
                CLKDIV.read_volatile(),
                UART_STATUS.read_volatile(),
            )
        }
    }

    pub fn status(&self) -> u32 {
        unsafe { UART_STATUS.read_volatile() }
    }

    pub fn write(&mut self, bytes: &[u8]) {
        unsafe { write_bytes(UART1_BASE, bytes) };
    }
}

impl Default for Uart1 {
    fn default() -> Self {
        Self::new()
    }
}
