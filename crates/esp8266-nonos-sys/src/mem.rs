//! NONOS SDK heap allocator declarations (`include/mem.h`).

use core::ffi::{c_char, c_void};

extern "C" {
    pub fn pvPortMalloc(sz: usize, file: *const c_char, line: u32, iram: bool) -> *mut c_void;
    pub fn vPortFree(ptr: *mut c_void, file: *const c_char, line: u32);
    pub fn pvPortZalloc(sz: usize, file: *const c_char, line: u32) -> *mut c_void;
    pub fn pvPortRealloc(
        ptr: *mut c_void,
        size: usize,
        file: *const c_char,
        line: u32,
    ) -> *mut c_void;
    pub fn xPortWantedSizeAlign(size: usize) -> usize;
    pub fn xPortGetFreeHeapSize() -> usize;
}
