use core::ffi::c_void;

pub type ETSSignal = u32;
pub type ETSParam = u32;
pub type ETSTimerFunc = unsafe extern "C" fn(*mut c_void);
pub type ETSTask = Option<unsafe extern "C" fn(*mut ETSEvent)>;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ETSEvent {
    pub sig: ETSSignal,
    pub par: ETSParam,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ETSTimer {
    pub timer_next: *mut ETSTimer,
    pub timer_expire: u32,
    pub timer_period: u32,
    pub timer_func: Option<ETSTimerFunc>,
    pub timer_arg: *mut c_void,
}

const _: () = assert!(core::mem::size_of::<ETSEvent>() == 8);

#[cfg(target_pointer_width = "32")]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<ETSTimer>() == 20);
    assert!(offset_of!(ETSTimer, timer_next) == 0);
    assert!(offset_of!(ETSTimer, timer_expire) == 4);
    assert!(offset_of!(ETSTimer, timer_period) == 8);
    assert!(offset_of!(ETSTimer, timer_func) == 12);
    assert!(offset_of!(ETSTimer, timer_arg) == 16);
};

extern "C" {
    pub fn ets_intr_lock();
    pub fn ets_intr_unlock();
    pub fn ets_delay_us(us: u32);
    pub fn ets_isr_mask(intr: i32);
    pub fn ets_isr_unmask(intr: i32);
    pub fn ets_timer_setfn(t: *mut ETSTimer, func: Option<ETSTimerFunc>, arg: *mut c_void);
    pub fn ets_timer_arm_new(t: *mut ETSTimer, ms: i32, repeat: i32, is_ms_timer: i32);
    pub fn ets_timer_disarm(t: *mut ETSTimer);
    pub fn ets_task(task: ETSTask, prio: u8, queue: *mut ETSEvent, qlen: u8) -> bool;
    pub fn ets_post(prio: u8, sig: ETSSignal, par: ETSParam) -> bool;
}

pub type putc1_fn = unsafe extern "C" fn(c: u8);

extern "C" {
    pub fn ets_install_putc1(p: Option<putc1_fn>);
    /// Installs the ROM UART putc1 driver and returns its address.
    pub fn ets_install_uart_printf() -> usize;
}
