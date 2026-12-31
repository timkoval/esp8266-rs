pub type SpiFlashOpResult = u32;

pub const SPI_FLASH_RESULT_OK: SpiFlashOpResult = 0;
pub const SPI_FLASH_RESULT_ERR: SpiFlashOpResult = 1;
pub const SPI_FLASH_RESULT_TIMEOUT: SpiFlashOpResult = 2;

extern "C" {
    pub fn spi_flash_get_id() -> u32;
    pub fn spi_flash_erase_sector(sec: u16) -> SpiFlashOpResult;
    pub fn spi_flash_write(des_addr: u32, src_addr: *const u32, size: u32) -> SpiFlashOpResult;
    pub fn spi_flash_read(src_addr: u32, des_addr: *mut u32, size: u32) -> SpiFlashOpResult;
    pub fn spi_flash_erase_protect_enable() -> bool;
    pub fn spi_flash_erase_protect_disable() -> bool;
}
