//! Over-the-air updates.
//!
//! The Pico runs behind a bootloader (`../bootloader`) that keeps two copies of the
//! application: the running one and a spare. This task receives a new image over
//! TCP (format in `ota_image.rs`), writes it into the spare slot, marks it for
//! installation and resets. The bootloader swaps the copies at the next start. The
//! swap takes about 20 seconds with the strip showing the idle display.
//!
//! The new image gets one chance: it must bring the network up, which is when it
//! calls `mark_booted`. If it crashes, hangs (the watchdog resets it) or cannot
//! join WiFi, the next reset makes the bootloader swap the previous image back.
//! Only a sender that knows `OTA_TOKEN` (set at build time, like the WiFi
//! password) is accepted.

use core::cell::RefCell;

use embassy_boot_rp::{AlignedBuffer, BlockingFirmwareUpdater, FirmwareUpdaterConfig};
use embassy_net::tcp::TcpSocket;
use embassy_net::Stack;
use embassy_rp::flash::{Blocking, Flash, ERASE_SIZE};
use embassy_rp::peripherals::FLASH;
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_time::{Duration, Timer};

use crate::ota_image::{
    check_vectors, pad_token, token_matches, Crc32, Header, HEADER_LEN, OTA_PORT, TOKEN_LEN,
};

pub const FLASH_SIZE: usize = 2 * 1024 * 1024;
pub type SharedFlash = Mutex<NoopRawMutex, RefCell<Flash<'static, FLASH, Blocking, FLASH_SIZE>>>;

/// Shared secret, injected at build time by `build.rs`.
const TOKEN: &str = env!("OTA_TOKEN");
/// How long a stalled upload may block the next one.
const SOCKET_TIMEOUT: Duration = Duration::from_secs(10);

unsafe extern "C" {
    static __bootloader_dfu_start: u32;
    static __bootloader_dfu_end: u32;
    static __ota_active_start: u32;
    static __ota_active_end: u32;
}

/// Addresses the linker script reserved: (active start, active end, largest image).
fn slots() -> (u32, u32, u32) {
    unsafe {
        let dfu = (&__bootloader_dfu_end as *const u32 as u32) - (&__bootloader_dfu_start as *const u32 as u32);
        (
            &__ota_active_start as *const u32 as u32,
            &__ota_active_end as *const u32 as u32,
            // One sector of the spare slot is the bootloader's swap scratch.
            dfu - ERASE_SIZE as u32,
        )
    }
}

#[embassy_executor::task]
pub async fn ota_task(stack: Stack<'static>, flash: &'static SharedFlash) -> ! {
    let config = FirmwareUpdaterConfig::from_linkerfile_blocking(flash, flash);
    let mut aligned = AlignedBuffer([0u8; 1]);
    let mut updater = BlockingFirmwareUpdater::new(config, &mut aligned.0);

    stack.wait_config_up().await;
    // The network works, so this image is good: keep it. Without this the
    // bootloader would roll back to the previous image at the next reset.
    match updater.mark_booted() {
        Ok(()) => defmt::info!("Image confirmed"),
        Err(_) => defmt::warn!("Could not confirm the image"),
    }

    let token = pad_token(TOKEN.as_bytes()).expect("OTA_TOKEN is checked by build.rs");
    let mut rx = [0u8; 1024];
    let mut tx = [0u8; 128];
    let mut chunk = [0u8; ERASE_SIZE];
    defmt::info!("Listening for updates on TCP port {}", OTA_PORT);

    loop {
        let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
        socket.set_timeout(Some(SOCKET_TIMEOUT));
        if socket.accept(OTA_PORT).await.is_err() {
            continue;
        }
        let result = receive(&mut socket, &mut updater, &token, &mut chunk).await;
        let reply: &[u8] = match result {
            Ok(()) => b"ok: installing, the board restarts now\n",
            Err(message) => {
                defmt::warn!("Update refused: {}", message);
                // The message is a static str: send it as text.
                let _ = write_all(&mut socket, b"error: ").await;
                let _ = write_all(&mut socket, message.as_bytes()).await;
                b"\n"
            }
        };
        let _ = write_all(&mut socket, reply).await;
        let _ = socket.flush().await;
        if result.is_ok() {
            // Let the reply leave before the reset.
            Timer::after(Duration::from_millis(500)).await;
            cortex_m::peripheral::SCB::sys_reset();
        }
        socket.abort();
        let _ = socket.flush().await;
    }
}

async fn receive(
    socket: &mut TcpSocket<'_>,
    updater: &mut BlockingFirmwareUpdater<'_, impl embedded_storage::nor_flash::NorFlash, impl embedded_storage::nor_flash::NorFlash>,
    token: &[u8; TOKEN_LEN],
    chunk: &mut [u8; ERASE_SIZE],
) -> Result<(), &'static str> {
    let (active_start, active_end, max_len) = slots();

    let mut head = [0u8; HEADER_LEN];
    read_exact(socket, &mut head).await?;
    let header = Header::parse(&head, max_len)?;
    if !token_matches(&header.token, token) {
        return Err("wrong token");
    }
    defmt::info!("Receiving an update of {} bytes", header.len);

    let len = header.len as usize;
    let mut offset = 0;
    let mut crc = Crc32::new();
    while offset < len {
        let want = core::cmp::min(chunk.len(), len - offset);
        read_exact(socket, &mut chunk[..want]).await?;
        if offset == 0 {
            // Nothing has been erased yet: a wrong file costs nothing.
            check_vectors(&chunk[..want], active_start, active_end)?;
        }
        crc.update(&chunk[..want]);
        updater.write_firmware(offset, &chunk[..want]).map_err(|_| "writing flash failed")?;
        offset += want;
    }
    if crc.finish() != header.crc {
        return Err("checksum mismatch, update dropped");
    }
    updater.mark_updated().map_err(|_| "could not schedule the update")?;
    Ok(())
}

async fn read_exact(socket: &mut TcpSocket<'_>, buf: &mut [u8]) -> Result<(), &'static str> {
    let mut filled = 0;
    while filled < buf.len() {
        match socket.read(&mut buf[filled..]).await {
            Ok(0) | Err(_) => return Err("connection lost during the upload"),
            Ok(n) => filled += n,
        }
    }
    Ok(())
}

async fn write_all(socket: &mut TcpSocket<'_>, mut data: &[u8]) -> Result<(), ()> {
    while !data.is_empty() {
        match socket.write(data).await {
            Ok(0) | Err(_) => return Err(()),
            Ok(n) => data = &data[n..],
        }
    }
    Ok(())
}
