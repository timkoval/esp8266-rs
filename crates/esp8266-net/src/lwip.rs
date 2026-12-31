//! Minimal lwIP 1.4 ABI shim expected by the NONOS SDK blobs.
//!
//! The closed SDK archives were compiled against lwIP 1.4 structures and
//! symbols. These definitions match that layout and expose a frame queue that
//! the Rust smoltcp stack can drive instead of lwIP.

use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void};
use core::ptr::{null_mut, read};

pub type err_t = i8;
pub const ERR_OK: err_t = 0;
pub const ERR_MEM: err_t = -1;
pub const ERR_BUF: err_t = -2;
pub const ERR_ARG: err_t = -16;

pub const PBUF_TRANSPORT: u32 = 0;
pub const PBUF_IP: u32 = 1;
pub const PBUF_LINK: u32 = 2;
pub const PBUF_RAW: u32 = 3;
pub const PBUF_RAM: u32 = 0;

pub const NETIF_FLAG_UP: u8 = 0x01;
pub const NETIF_FLAG_BROADCAST: u8 = 0x02;
pub const NETIF_FLAG_LINK_UP: u8 = 0x04;
pub const NETIF_FLAG_ETHARP: u8 = 0x08;
pub const NETIF_FLAG_ETHERNET: u8 = 0x10;
pub const NETIF_FLAG_IGMP: u8 = 0x20;

const PBUF_SLOTS: usize = 10;
const PBUF_PAYLOAD_MAX: usize = 1600;
/// The SDK's lwIP reserves TX headroom before `payload` (36 bytes for
/// PBUF_RAW, growing for lower layers); the wifi driver writes its 802.11
/// header into that space in place, so our slot buffer must provide it.
const PBUF_HEADROOM: usize = 96;
const PBUF_BUF_SIZE: usize = PBUF_HEADROOM + PBUF_PAYLOAD_MAX;
const RX_SLOTS: usize = 6;

fn layer_headroom(layer: u32) -> usize {
    let raw = match layer {
        0 => 90, // PBUF_TRANSPORT
        1 => 70, // PBUF_IP
        2 => 50, // PBUF_LINK
        _ => 36, // PBUF_RAW
    };
    (raw + 3) & !3
}

struct SyncCell<T>(UnsafeCell<T>);
unsafe impl<T> Sync for SyncCell<T> {}

impl<T> SyncCell<T> {
    const fn new(value: T) -> Self {
        Self(UnsafeCell::new(value))
    }

    unsafe fn get(&self) -> *mut T {
        self.0.get()
    }
}

#[cfg(target_arch = "xtensa")]
unsafe fn log_line(tag: &[u8]) {
    if !crate::debug_logging() {
        return;
    }
    extern "C" {
        fn ets_printf(fmt: *const u8, ...) -> i32;
    }
    let _ = ets_printf(b"relay: %s\n\0".as_ptr(), tag.as_ptr());
}

#[cfg(target_arch = "xtensa")]
unsafe fn log_pair(tag: &[u8], a: u32, b: u32) {
    if !crate::debug_logging() {
        return;
    }
    extern "C" {
        fn ets_printf(fmt: *const u8, ...) -> i32;
    }
    let _ = ets_printf(b"relay: %s %u %x\n\0".as_ptr(), tag.as_ptr(), a, b);
}

#[cfg(not(target_arch = "xtensa"))]
unsafe fn log_line(_tag: &[u8]) {}

#[cfg(not(target_arch = "xtensa"))]
unsafe fn log_pair(_tag: &[u8], _a: u32, _b: u32) {}

#[cfg(target_arch = "xtensa")]
unsafe fn recycle_rx_eb(eb: *mut c_void) {
    if !eb.is_null() {
        extern "C" {
            fn system_pp_recycle_rx_pkt(p: *mut c_void);
        }
        system_pp_recycle_rx_pkt(eb);
    }
}

#[cfg(not(target_arch = "xtensa"))]
unsafe fn recycle_rx_eb(_eb: *mut c_void) {}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct pbuf {
    pub next: *mut pbuf,
    pub payload: *mut c_void,
    pub tot_len: u16,
    pub len: u16,
    pub type_: u8,
    pub flags: u8,
    pub ref_: u16,
    pub eb: *mut c_void,
}

impl pbuf {
    const EMPTY: Self = Self {
        next: null_mut(),
        payload: null_mut(),
        tot_len: 0,
        len: 0,
        type_: 0,
        flags: 0,
        ref_: 0,
        eb: null_mut(),
    };
}

#[derive(Clone, Copy)]
struct PbufSlot {
    pbuf: pbuf,
    buf: [u8; PBUF_BUF_SIZE],
    in_use: bool,
}

impl PbufSlot {
    const NEW: Self = Self {
        pbuf: pbuf::EMPTY,
        buf: [0; PBUF_BUF_SIZE],
        in_use: false,
    };
}

static PBUFS: SyncCell<[PbufSlot; PBUF_SLOTS]> = SyncCell::new([PbufSlot::NEW; PBUF_SLOTS]);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ip_addr {
    pub addr: u32,
}

pub type ip_addr_t = ip_addr;

pub type netif_init_fn = unsafe extern "C" fn(*mut netif) -> err_t;
pub type netif_input_fn = unsafe extern "C" fn(*mut pbuf, *mut netif) -> err_t;
pub type netif_output_fn = unsafe extern "C" fn(*mut netif, *mut pbuf, *mut ip_addr_t) -> err_t;
pub type netif_linkoutput_fn = unsafe extern "C" fn(*mut netif, *mut pbuf) -> err_t;
pub type dhcp_event_fn = unsafe extern "C" fn();
pub type netif_igmp_mac_filter_fn = unsafe extern "C" fn(*mut netif, *mut ip_addr_t, u8) -> err_t;

#[repr(C)]
pub struct netif {
    pub next: *mut netif,
    pub ip_addr: ip_addr_t,
    pub netmask: ip_addr_t,
    pub gw: ip_addr_t,
    pub input: Option<netif_input_fn>,
    pub output: Option<netif_output_fn>,
    pub linkoutput: Option<netif_linkoutput_fn>,
    pub state: *mut c_void,
    pub dhcp: *mut c_void,
    pub dhcps_pcb: *mut c_void,
    pub dhcp_event: Option<dhcp_event_fn>,
    pub hostname: *mut c_char,
    pub mtu: u16,
    pub hwaddr_len: u8,
    pub hwaddr: [u8; 6],
    pub flags: u8,
    pub name: [c_char; 2],
    pub num: u8,
    pub igmp_mac_filter: Option<netif_igmp_mac_filter_fn>,
}

#[cfg(target_pointer_width = "32")]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<pbuf>() == 20);
    assert!(offset_of!(pbuf, payload) == 4);
    assert!(offset_of!(pbuf, tot_len) == 8);
    assert!(offset_of!(pbuf, len) == 10);
    assert!(offset_of!(pbuf, type_) == 12);
    assert!(offset_of!(pbuf, flags) == 13);
    assert!(offset_of!(pbuf, ref_) == 14);
    assert!(offset_of!(pbuf, eb) == 16);

    assert!(size_of::<netif>() == 68);
    assert!(offset_of!(netif, ip_addr) == 4);
    assert!(offset_of!(netif, input) == 16);
    assert!(offset_of!(netif, output) == 20);
    assert!(offset_of!(netif, linkoutput) == 24);
    assert!(offset_of!(netif, state) == 28);
    assert!(offset_of!(netif, dhcp) == 32);
    assert!(offset_of!(netif, dhcps_pcb) == 36);
    assert!(offset_of!(netif, dhcp_event) == 40);
    assert!(offset_of!(netif, hostname) == 44);
    assert!(offset_of!(netif, mtu) == 48);
    assert!(offset_of!(netif, hwaddr_len) == 50);
    assert!(offset_of!(netif, hwaddr) == 51);
    assert!(offset_of!(netif, flags) == 57);
    assert!(offset_of!(netif, name) == 58);
    assert!(offset_of!(netif, num) == 60);
    assert!(offset_of!(netif, igmp_mac_filter) == 64);
};

#[no_mangle]
pub static mut netif_list: *mut netif = null_mut();
#[no_mangle]
pub static mut netif_default: *mut netif = null_mut();

#[repr(C)]
pub struct eth_addr {
    pub addr: [u8; 6],
}

#[no_mangle]
pub static ethbroadcast: eth_addr = eth_addr { addr: [0xff; 6] };
#[no_mangle]
pub static ethzero: eth_addr = eth_addr { addr: [0; 6] };

struct RxRing {
    slots: [*mut pbuf; RX_SLOTS],
    read: usize,
    write: usize,
    count: usize,
}

impl RxRing {
    const NEW: Self = Self {
        slots: [null_mut(); RX_SLOTS],
        read: 0,
        write: 0,
        count: 0,
    };
}

static RX_RING: SyncCell<RxRing> = SyncCell::new(RxRing::NEW);
static ACTIVE_NETIF: SyncCell<*mut netif> = SyncCell::new(null_mut());
static DHCP_CLIENT_ACTIVE: SyncCell<bool> = SyncCell::new(false);
static DHCP_SERVER_ACTIVE: SyncCell<bool> = SyncCell::new(false);
static NETIF_NUM: SyncCell<u8> = SyncCell::new(0);

fn slots_mut() -> &'static mut [PbufSlot; PBUF_SLOTS] {
    unsafe { &mut *PBUFS.get() }
}

fn slot_for(p: *mut pbuf) -> Option<&'static mut PbufSlot> {
    let slots = slots_mut();
    for slot in slots.iter_mut() {
        if core::ptr::addr_of_mut!(slot.pbuf) == p {
            return Some(slot);
        }
    }
    None
}

/// Pop a received Ethernet frame for the smoltcp stack.
pub fn next_rx_frame(out: &mut [u8]) -> Option<usize> {
    unsafe {
        let p = {
            let ring = &mut *RX_RING.get();
            if ring.count == 0 {
                return None;
            }
            let p = ring.slots[ring.read];
            ring.slots[ring.read] = null_mut();
            ring.read = (ring.read + 1) % RX_SLOTS;
            ring.count -= 1;
            p
        };
        if p.is_null() {
            return None;
        }
        let total = (*p).tot_len as usize;
        if total > out.len() {
            pbuf_free(p);
            return None;
        }
        let mut off = 0usize;
        let mut cur = p;
        while !cur.is_null() {
            let len = (*cur).len as usize;
            if off + len > out.len() {
                break;
            }
            let payload = core::slice::from_raw_parts((*cur).payload as *const u8, len);
            out[off..off + len].copy_from_slice(payload);
            off += len;
            cur = (*cur).next;
        }
        pbuf_free(p);
        if off == total {
            Some(total)
        } else {
            None
        }
    }
}

pub fn rx_pending() -> bool {
    unsafe { (*RX_RING.get()).count != 0 }
}

pub fn dhcp_client_active() -> bool {
    unsafe { *DHCP_CLIENT_ACTIVE.get() }
}

pub fn dhcp_server_active() -> bool {
    unsafe { *DHCP_SERVER_ACTIVE.get() }
}

/// Set the netif used by [`tx_frame`].
///
/// # Safety
/// `netif` must be a valid pointer produced by `netif_add` / the SDK.
pub unsafe fn set_active_netif(netif: *mut netif) {
    *ACTIVE_NETIF.get() = netif;
}

/// Transmit an Ethernet frame through the active netif's `linkoutput`.
pub fn tx_frame(frame: &[u8]) -> bool {
    unsafe {
        let mut netif = *ACTIVE_NETIF.get();
        if netif.is_null() {
            netif = netif_default;
        }
        if netif.is_null() {
            netif = netif_list;
        }
        tx_frame_on(netif, frame)
    }
}

/// Transmit an Ethernet frame through a specific netif.
///
/// # Safety
/// `netif` must be a valid pointer.
pub unsafe fn tx_frame_on(netif: *mut netif, frame: &[u8]) -> bool {
    if netif.is_null() || frame.len() > PBUF_PAYLOAD_MAX {
        return false;
    }
    let p = pbuf_alloc(PBUF_RAW, frame.len() as u16, PBUF_RAM);
    if p.is_null() {
        return false;
    }
    let payload = core::slice::from_raw_parts_mut((*p).payload as *mut u8, frame.len());
    payload.copy_from_slice(frame);
    let result = match (*netif).linkoutput {
        Some(linkoutput) => linkoutput(netif, p),
        None => ERR_ARG,
    };
    if result == ERR_OK {
        pbuf_free(p);
    } else if let Some(slot) = slot_for(p) {
        // The SDK may have taken a reference before failing; reclaim the slot.
        let eb = slot.pbuf.eb;
        let ptype = slot.pbuf.type_;
        slot.pbuf.ref_ = 0;
        slot.pbuf.next = null_mut();
        slot.pbuf.eb = null_mut();
        slot.in_use = false;
        if matches!(ptype, 1 | 2 | 4) {
            recycle_rx_eb(eb);
        }
    }
    result == ERR_OK
}

#[no_mangle]
pub unsafe extern "C" fn pbuf_alloc(layer: u32, length: u16, ptype: u32) -> *mut pbuf {
    let _ = layer;
    let len = length as usize;
    let offset = layer_headroom(layer);
    if len > PBUF_PAYLOAD_MAX || offset + len > PBUF_BUF_SIZE {
        log_pair(b"pbuf too big\0", len as u32, ptype);
        return null_mut();
    }
    for i in 0..PBUF_SLOTS {
        let slot = &mut slots_mut()[i];
        if slot.in_use {
            continue;
        }
        slot.in_use = true;
        let p = &mut slot.pbuf;
        p.next = null_mut();
        p.payload = slot.buf.as_mut_ptr().add(offset) as *mut c_void;
        p.tot_len = length;
        p.len = length;
        p.type_ = ptype as u8;
        p.flags = 0;
        p.ref_ = 1;
        p.eb = null_mut();
        return p as *mut pbuf;
    }
    log_pair(b"pbuf exhausted\0", len as u32, ptype);
    null_mut()
}

#[no_mangle]
pub unsafe extern "C" fn pbuf_free(p: *mut pbuf) -> u8 {
    let mut freed = 0u8;
    let mut current = p;
    while !current.is_null() {
        let Some(slot) = slot_for(current) else {
            log_pair(b"pfree bad\0", current as u32, p as u32);
            break;
        };
        let next = (*current).next;
        if slot.pbuf.ref_ == 0 {
            log_pair(b"pfree zero\0", current as u32, p as u32);
            break;
        }
        if slot.pbuf.ref_ > 1 {
            slot.pbuf.ref_ -= 1;
        } else {
            let eb = slot.pbuf.eb;
            let ptype = slot.pbuf.type_;
            slot.pbuf.ref_ = 0;
            slot.pbuf.next = null_mut();
            slot.pbuf.eb = null_mut();
            slot.in_use = false;
            freed = freed.saturating_add(1);
            // Stock lwIP recycles the wifi RX packet for ROM/REF/ESF_RX
            // pbufs; PBUF_RAM carries an esf_buf in `eb` and must not.
            if matches!(ptype, 1 | 2 | 4) {
                recycle_rx_eb(eb);
            }
        }
        current = next;
    }
    freed
}

#[no_mangle]
pub unsafe extern "C" fn pbuf_ref(p: *mut pbuf) {
    if !p.is_null() && slot_for(p).is_some() {
        (*p).ref_ = (*p).ref_.saturating_add(1);
    }
}

#[no_mangle]
pub unsafe extern "C" fn pbuf_copy(to: *mut pbuf, from: *mut pbuf) -> err_t {
    if to.is_null() || from.is_null() {
        return ERR_ARG;
    }
    if (*to).tot_len < (*from).tot_len {
        return ERR_BUF;
    }
    let mut dst_off = 0usize;
    let mut cur = from;
    while !cur.is_null() {
        let len = (*cur).len as usize;
        let payload = core::slice::from_raw_parts((*cur).payload as *const u8, len);
        let dst = core::slice::from_raw_parts_mut((*to).payload as *mut u8, (*to).len as usize);
        if dst_off + len > dst.len() {
            return ERR_MEM;
        }
        dst[dst_off..dst_off + len].copy_from_slice(payload);
        dst_off += len;
        cur = (*cur).next;
    }
    ERR_OK
}

#[no_mangle]
pub unsafe extern "C" fn ethernet_input(p: *mut pbuf, _netif: *mut netif) -> err_t {
    if p.is_null() {
        return ERR_ARG;
    }
    let total = (*p).tot_len as u32;
    let first_len = (*p).len as usize;
    let mut ethertype = 0u32;
    if first_len >= 14 && !(*p).payload.is_null() {
        let bytes = core::slice::from_raw_parts((*p).payload as *const u8, 14);
        ethertype = u16::from_be_bytes([bytes[12], bytes[13]]) as u32;
    }
    let _ = (total, ethertype);
    let queued = {
        let ring = &mut *RX_RING.get();
        if ring.count < RX_SLOTS {
            ring.slots[ring.write] = p;
            ring.write = (ring.write + 1) % RX_SLOTS;
            ring.count += 1;
            true
        } else {
            false
        }
    };
    if !queued {
        pbuf_free(p);
    }
    ERR_OK
}

#[no_mangle]
pub unsafe extern "C" fn netif_add(
    netif: *mut netif,
    ipaddr: *mut ip_addr_t,
    netmask: *mut ip_addr_t,
    gw: *mut ip_addr_t,
    state: *mut c_void,
    init: Option<netif_init_fn>,
    input: Option<netif_input_fn>,
) -> *mut netif {
    if netif.is_null() {
        return null_mut();
    }
    let n = &mut *netif;
    n.ip_addr = ip_addr { addr: 0 };
    n.netmask = ip_addr { addr: 0 };
    n.gw = ip_addr { addr: 0 };
    n.flags = 0;
    n.dhcp = null_mut();
    n.dhcps_pcb = null_mut();
    n.igmp_mac_filter = None;
    n.state = state;
    n.input = input;
    n.dhcp_event = None;
    n.hostname = null_mut();
    n.next = null_mut();
    n.dhcp = null_mut();
    n.num = *NETIF_NUM.get();
    *NETIF_NUM.get() = (*NETIF_NUM.get()).wrapping_add(1);

    netif_set_addr(netif, ipaddr, netmask, gw);

    if let Some(init_fn) = init {
        if init_fn(netif) != ERR_OK {
            return null_mut();
        }
    }

    n.next = netif_list;
    netif_list = netif;
    netif
}

#[no_mangle]
pub unsafe extern "C" fn netif_remove(netif: *mut netif) {
    if netif.is_null() {
        return;
    }
    netif_set_down(netif);
    if netif_list == netif {
        netif_list = (*netif).next;
    } else {
        let mut cur = netif_list;
        while !cur.is_null() {
            if (*cur).next == netif {
                (*cur).next = (*netif).next;
                break;
            }
            cur = (*cur).next;
        }
    }
    if netif_default == netif {
        netif_default = null_mut();
    }
}

#[no_mangle]
pub unsafe extern "C" fn netif_set_addr(
    netif: *mut netif,
    ipaddr: *mut ip_addr_t,
    netmask: *mut ip_addr_t,
    gw: *mut ip_addr_t,
) {
    if netif.is_null() {
        return;
    }
    if !ipaddr.is_null() {
        (*netif).ip_addr = read(ipaddr);
    }
    if !netmask.is_null() {
        (*netif).netmask = read(netmask);
    }
    if !gw.is_null() {
        (*netif).gw = read(gw);
    }
}

#[no_mangle]
pub unsafe extern "C" fn netif_set_default(netif: *mut netif) {
    netif_default = netif;
}

#[no_mangle]
pub unsafe extern "C" fn netif_set_up(netif: *mut netif) {
    if !netif.is_null() {
        (*netif).flags |= NETIF_FLAG_UP;
    }
}

#[no_mangle]
pub unsafe extern "C" fn netif_set_down(netif: *mut netif) {
    if !netif.is_null() {
        (*netif).flags &= !NETIF_FLAG_UP;
    }
}

#[no_mangle]
pub unsafe extern "C" fn etharp_output(
    netif: *mut netif,
    p: *mut pbuf,
    _ipaddr: *mut ip_addr_t,
) -> err_t {
    if netif.is_null() || p.is_null() {
        return ERR_ARG;
    }
    match (*netif).linkoutput {
        Some(linkoutput) => linkoutput(netif, p),
        None => ERR_ARG,
    }
}

#[no_mangle]
pub unsafe extern "C" fn dhcp_start(netif: *mut netif) -> err_t {
    if netif.is_null() {
        return ERR_ARG;
    }
    *DHCP_CLIENT_ACTIVE.get() = true;
    (*netif).dhcp = 1 as *mut c_void;
    ERR_OK
}

#[no_mangle]
pub unsafe extern "C" fn dhcp_stop(netif: *mut netif) {
    *DHCP_CLIENT_ACTIVE.get() = false;
    if !netif.is_null() {
        (*netif).dhcp = null_mut();
    }
}

#[no_mangle]
pub unsafe extern "C" fn dhcp_release(netif: *mut netif) -> err_t {
    if !netif.is_null() {
        (*netif).ip_addr = ip_addr { addr: 0 };
    }
    ERR_OK
}

#[no_mangle]
pub unsafe extern "C" fn dhcp_cleanup(netif: *mut netif) {
    dhcp_stop(netif);
}

#[no_mangle]
pub unsafe extern "C" fn dhcps_start(_info: *mut c_void) {
    *DHCP_SERVER_ACTIVE.get() = true;
}

#[no_mangle]
pub unsafe extern "C" fn dhcps_stop() {
    *DHCP_SERVER_ACTIVE.get() = false;
}

#[no_mangle]
pub unsafe extern "C" fn lwip_init() {}

#[no_mangle]
pub unsafe extern "C" fn sys_check_timeouts() {}

#[no_mangle]
pub unsafe extern "C" fn espconn_init() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbuf_pool_round_trip() {
        unsafe {
            let p = pbuf_alloc(PBUF_RAW, 5, PBUF_RAM);
            assert!(!p.is_null());
            assert_eq!((*p).len, 5);
            assert_eq!((*p).tot_len, 5);
            let payload = core::slice::from_raw_parts_mut((*p).payload as *mut u8, 5);
            payload.copy_from_slice(b"hello");
            pbuf_ref(p);
            assert_eq!(pbuf_free(p), 0);
            assert_eq!(pbuf_free(p), 1);
            assert!(pbuf_alloc(PBUF_RAW, PBUF_PAYLOAD_MAX as u16 + 1, PBUF_RAM).is_null());
        }
    }

    #[test]
    fn rx_queue_forwards_frames() {
        unsafe {
            let p = pbuf_alloc(PBUF_RAW, 4, PBUF_RAM);
            let payload = core::slice::from_raw_parts_mut((*p).payload as *mut u8, 4);
            payload.copy_from_slice(b"abcd");
            assert_eq!(ethernet_input(p, null_mut()), ERR_OK);
            let mut out = [0u8; 8];
            let len = next_rx_frame(&mut out).unwrap();
            assert_eq!(&out[..len], b"abcd");
            assert!(!rx_pending());
        }
    }

    #[test]
    fn pbuf_copy_copies_payload() {
        unsafe {
            let from = pbuf_alloc(PBUF_RAW, 4, PBUF_RAM);
            let to = pbuf_alloc(PBUF_RAW, 4, PBUF_RAM);
            let src = core::slice::from_raw_parts_mut((*from).payload as *mut u8, 4);
            src.copy_from_slice(b"wxyz");
            assert_eq!(pbuf_copy(to, from), ERR_OK);
            let dst = core::slice::from_raw_parts((*to).payload as *const u8, 4);
            assert_eq!(dst, b"wxyz");
            pbuf_free(from);
            pbuf_free(to);
        }
    }

    static TX_CAPTURED: SyncCell<usize> = SyncCell::new(0);

    unsafe extern "C" fn capture_linkoutput(_netif: *mut netif, p: *mut pbuf) -> err_t {
        *TX_CAPTURED.get() = (*p).len as usize;
        ERR_OK
    }

    #[test]
    fn tx_frame_uses_linkoutput() {
        unsafe {
            let mut n = core::mem::zeroed::<netif>();
            n.linkoutput = Some(capture_linkoutput);
            *TX_CAPTURED.get() = 0;
            assert!(tx_frame_on(&mut n as *mut netif, b"0123456789"));
            assert_eq!(*TX_CAPTURED.get(), 10);
            assert!(!pbuf_alloc(PBUF_RAW, 1, PBUF_RAM).is_null());
        }
    }
}
