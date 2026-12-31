use esp8266_nonos_rt::partition_table;
use esp8266_nonos_sys::system;

#[test]
fn partition_table_matches_4m_layout() {
    let table = partition_table();
    assert_eq!(table.len(), 7);
    assert_eq!(table[0].r#type, system::SYSTEM_PARTITION_BOOTLOADER);
    assert_eq!(table[0].addr, 0);
    assert_eq!(table[1].r#type, system::SYSTEM_PARTITION_OTA_1);
    assert_eq!(table[1].addr, 0x1000);
    assert_eq!(table[2].r#type, system::SYSTEM_PARTITION_OTA_2);
    assert_eq!(table[2].addr, 0x101000);
    assert_eq!(table[3].r#type, system::SYSTEM_PARTITION_CUSTOMER_BEGIN);
    assert_eq!(table[3].addr, 0x3F8000);
    assert_eq!(table[4].r#type, system::SYSTEM_PARTITION_RF_CAL);
    assert_eq!(table[4].addr, 0x3FB000);
    assert_eq!(table[5].r#type, system::SYSTEM_PARTITION_PHY_DATA);
    assert_eq!(table[5].addr, 0x3FC000);
    assert_eq!(table[6].r#type, system::SYSTEM_PARTITION_SYSTEM_PARAMETER);
    assert_eq!(table[6].addr, 0x3FD000);
    assert_eq!(table[6].size, 0x3000);
}

