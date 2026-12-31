//! Global debug-output switch checked by all firmware log helpers.

static mut DEBUG_ENABLED: bool = false;

pub fn debug_enabled() -> bool {
    unsafe { DEBUG_ENABLED }
}

pub fn set_debug_enabled(enabled: bool) {
    unsafe { DEBUG_ENABLED = enabled };
}
