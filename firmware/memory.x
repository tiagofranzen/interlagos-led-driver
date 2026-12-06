/* Flash layout with the bootloader (see ../bootloader/memory.x, which must agree):
 *
 *   0x10000000  BOOT2              256 B   second stage boot loader (the bootloader's)
 *   0x10000100  bootloader        ~24 KB
 *   0x10006000  BOOTLOADER_STATE    4 KB   swap progress, written by the bootloader
 *   0x10007000  FLASH (active)    640 KB   the running application, linked here
 *   0x100A7000  DFU               644 KB   spare copy: the update is written here, then swapped in
 *
 * The spare slot is one erase sector bigger than the active one: the bootloader
 * needs it for the swap. Flash is 2 MB, so there is room to grow (about 900 KB left).
 */
MEMORY {
    BOOT2            : ORIGIN = 0x10000000, LENGTH = 0x100
    BOOTLOADER_STATE : ORIGIN = 0x10006000, LENGTH = 4K
    FLASH            : ORIGIN = 0x10007000, LENGTH = 640K
    DFU              : ORIGIN = 0x100A7000, LENGTH = 644K
    RAM              : ORIGIN = 0x20000000, LENGTH = 264K
}

/* Offsets from the start of flash, as embassy-boot expects. */
__bootloader_state_start = ORIGIN(BOOTLOADER_STATE) - ORIGIN(BOOT2);
__bootloader_state_end = ORIGIN(BOOTLOADER_STATE) + LENGTH(BOOTLOADER_STATE) - ORIGIN(BOOT2);

__bootloader_dfu_start = ORIGIN(DFU) - ORIGIN(BOOT2);
__bootloader_dfu_end = ORIGIN(DFU) + LENGTH(DFU) - ORIGIN(BOOT2);

/* Addresses of the active slot, for checking an incoming image (src/ota.rs). */
__ota_active_start = ORIGIN(FLASH);
__ota_active_end = ORIGIN(FLASH) + LENGTH(FLASH);
