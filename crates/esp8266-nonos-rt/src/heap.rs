use core::alloc::{GlobalAlloc, Layout};
use core::ffi::c_char;
use core::ptr;

use esp8266_nonos_sys::mem;

/// Bridges Rust's global allocator to the SDK's `mem_manager.o` heap
/// (`pvPortMalloc`/`vPortFree`) with alignment headers for Rust layouts.
pub struct SdkAllocator;

const HEADER: usize = 8;

unsafe impl GlobalAlloc for SdkAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let align = layout.align().max(HEADER);
        let Some(total) = layout
            .size()
            .checked_add(align)
            .and_then(|v| v.checked_add(HEADER))
        else {
            return ptr::null_mut();
        };
        let raw = mem::pvPortMalloc(total, ptr::null::<c_char>(), 0, false) as *mut u8;
        if raw.is_null() {
            return ptr::null_mut();
        }
        let aligned = ((raw as usize + HEADER + align - 1) & !(align - 1)) as *mut u8;
        ptr::write(aligned.sub(HEADER) as *mut *mut u8, raw);
        aligned
    }

    unsafe fn dealloc(&self, ptr: *mut u8, _layout: Layout) {
        if ptr.is_null() {
            return;
        }
        let raw = ptr::read(ptr.sub(HEADER) as *const *mut u8);
        mem::vPortFree(raw as *mut core::ffi::c_void, ptr::null::<c_char>(), 0);
    }
}
