use crate::ets::{ETSEvent, ETSTask};

pub type init_done_cb_t = Option<unsafe extern "C" fn()>;
pub type partition_type_t = u32;

pub const REASON_DEFAULT_RST: u32 = 0;
pub const REASON_WDT_RST: u32 = 1;
pub const REASON_EXCEPTION_RST: u32 = 2;
pub const REASON_SOFT_WDT_RST: u32 = 3;
pub const REASON_SOFT_RESTART: u32 = 4;
pub const REASON_DEEP_SLEEP_AWAKE: u32 = 5;
pub const REASON_EXT_SYS_RST: u32 = 6;

pub const SYSTEM_PARTITION_INVALID: partition_type_t = 0;
pub const SYSTEM_PARTITION_BOOTLOADER: partition_type_t = 1;
pub const SYSTEM_PARTITION_OTA_1: partition_type_t = 2;
pub const SYSTEM_PARTITION_OTA_2: partition_type_t = 3;
pub const SYSTEM_PARTITION_RF_CAL: partition_type_t = 4;
pub const SYSTEM_PARTITION_PHY_DATA: partition_type_t = 5;
pub const SYSTEM_PARTITION_SYSTEM_PARAMETER: partition_type_t = 6;
pub const SYSTEM_PARTITION_AT_PARAMETER: partition_type_t = 7;
pub const SYSTEM_PARTITION_SSL_CLIENT_CERT_PRIVKEY: partition_type_t = 8;
pub const SYSTEM_PARTITION_SSL_CLIENT_CA: partition_type_t = 9;
pub const SYSTEM_PARTITION_SSL_SERVER_CERT_PRIVKEY: partition_type_t = 10;
pub const SYSTEM_PARTITION_SSL_SERVER_CA: partition_type_t = 11;
pub const SYSTEM_PARTITION_WPA2_ENTERPRISE_CERT_PRIVKEY: partition_type_t = 12;
pub const SYSTEM_PARTITION_WPA2_ENTERPRISE_CA: partition_type_t = 13;
pub const SYSTEM_PARTITION_CUSTOMER_BEGIN: partition_type_t = 100;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct rst_info {
    pub reason: u32,
    pub exccause: u32,
    pub epc1: u32,
    pub epc2: u32,
    pub epc3: u32,
    pub excvaddr: u32,
    pub depc: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct partition_item_t {
    pub r#type: partition_type_t,
    pub addr: u32,
    pub size: u32,
}

const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<rst_info>() == 28);
    assert!(offset_of!(rst_info, depc) == 24);
    assert!(size_of::<partition_item_t>() == 12);
    assert!(offset_of!(partition_item_t, addr) == 4);
    assert!(offset_of!(partition_item_t, size) == 8);
};

extern "C" {
    pub fn system_restart();
    pub fn system_restore();
    pub fn system_get_time() -> u32;
    pub fn system_get_free_heap_size() -> u32;
    pub fn system_get_chip_id() -> u32;
    pub fn system_get_rst_info() -> *const rst_info;
    pub fn system_soft_wdt_feed();
    pub fn system_init_done_cb(cb: init_done_cb_t);
    pub fn system_deep_sleep_set_option(option: u8) -> bool;
    pub fn system_deep_sleep(time_in_us: u64) -> bool;
    pub fn system_os_task(task: ETSTask, prio: u8, queue: *mut ETSEvent, qlen: u8) -> bool;
    pub fn system_os_post(prio: u8, sig: u32, par: u32) -> bool;
    pub fn system_partition_table_regist(
        partition_table: *const partition_item_t,
        partition_num: u32,
        map: u32,
    ) -> bool;
    pub fn system_partition_get_ota_partition_size() -> u32;
    pub fn system_partition_get_item(
        r#type: partition_type_t,
        partition_item: *mut partition_item_t,
    ) -> bool;
    pub fn system_print_meminfo();
    pub fn system_get_os_print() -> u8;
    pub fn system_set_os_print(onoff: u8);
}
