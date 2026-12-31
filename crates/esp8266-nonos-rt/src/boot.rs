use esp8266_nonos_sys::system::{self, partition_item_t};

pub type PartitionItem = partition_item_t;

/// 4 MB ESP-12F partition table for OTA map 6 (`4MB-c1`, 1024+1024).
///
/// Matches the official SDK examples: RF_CAL at 0x3FB000, PHY_DATA at
/// 0x3FC000, system parameters from 0x3FD000, OTA_2 at 0x101000.
pub const fn partition_table() -> [PartitionItem; 7] {
    [
        PartitionItem {
            r#type: system::SYSTEM_PARTITION_BOOTLOADER,
            addr: 0x000000,
            size: 0x001000,
        },
        PartitionItem {
            r#type: system::SYSTEM_PARTITION_OTA_1,
            addr: 0x001000,
            size: 0x0E0000,
        },
        PartitionItem {
            r#type: system::SYSTEM_PARTITION_OTA_2,
            addr: 0x101000,
            size: 0x0E0000,
        },
        PartitionItem {
            r#type: system::SYSTEM_PARTITION_CUSTOMER_BEGIN,
            addr: 0x3F8000,
            size: 0x002000,
        },
        PartitionItem {
            r#type: system::SYSTEM_PARTITION_RF_CAL,
            addr: 0x3FB000,
            size: 0x001000,
        },
        PartitionItem {
            r#type: system::SYSTEM_PARTITION_PHY_DATA,
            addr: 0x3FC000,
            size: 0x001000,
        },
        PartitionItem {
            r#type: system::SYSTEM_PARTITION_SYSTEM_PARAMETER,
            addr: 0x3FD000,
            size: 0x003000,
        },
    ]
}

extern "C" {
    fn system_get_flash_size_map() -> u8;
}

/// Register the SDK 3.0.5 system partition table. Call from `user_pre_init`.
pub fn register_partitions() -> bool {
    let table = partition_table();
    unsafe {
        system::system_partition_table_regist(
            table.as_ptr(),
            table.len() as u32,
            system_get_flash_size_map() as u32,
        )
    }
}

/// Register a callback fired once SDK startup is complete.
pub fn on_init_done(callback: unsafe extern "C" fn()) {
    unsafe { system::system_init_done_cb(Some(callback)) };
}
