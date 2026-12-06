//! Bootloader. Runs first after every reset.
//!
//! * If an update was scheduled (`mark_updated` by the application), swap the
//!   running image and the spare image, one erase sector at a time, so a power
//!   cut in the middle can be resumed.
//! * If the application after a swap never called `mark_booted`, swap back: a bad
//!   image gets one boot, not a bricked board.
//! * Then start the application in the active slot.
//!
//! The watchdog is fed while flash is being touched and left running for the
//! application, which takes it over (a hung new image resets and is rolled back).
#![no_std]
#![no_main]

use core::cell::RefCell;

use cortex_m_rt::{entry, exception};
use embassy_boot_rp::*;
use embassy_futures::block_on;
use embassy_rp::bind_interrupts;
use embassy_rp::peripherals::PIO0;
use embassy_rp::pio::{InterruptHandler, Pio};
use embassy_rp::pio_programs::ws2812::{PioWs2812, PioWs2812Program};
use embassy_sync::blocking_mutex::Mutex;
use embassy_time::Duration;
use smart_leds::RGB8;

const FLASH_SIZE: usize = 2 * 1024 * 1024;
/// Same strip as the application: 31 pixels on GPIO 10.
const NUM_LEDS: usize = 31;
/// Roughly 0.4 s at 125 MHz: how long each stage colour stays on.
const STAGE_CYCLES: u32 = 50_000_000;

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => InterruptHandler<PIO0>;
});

#[entry]
fn main() -> ! {
    let p = embassy_rp::init(Default::default());

    // The strip shows how far the bootloader got (dim, whole strip, 0.4 s each):
    //   red   started (stays on while an update is being swapped in, about 20 s)
    //   green flash checked, any swap or rollback finished
    //   blue  about to start the application
    // Nothing at all means it never got this far; the application takes over right after.
    let mut pio = Pio::new(p.PIO0, Irqs);
    let program = PioWs2812Program::new(&mut pio.common);
    let mut strip = PioWs2812::<_, 0, NUM_LEDS>::new(&mut pio.common, pio.sm0, p.DMA_CH0, p.PIN_10, &program);
    let mut show_frame = |frame: &[RGB8; NUM_LEDS]| {
        block_on(strip.write(frame));
        cortex_m::asm::delay(STAGE_CYCLES);
    };
    show_frame(&[RGB8::new(10, 0, 0); NUM_LEDS]);

    let flash = WatchdogFlash::<FLASH_SIZE>::start(p.FLASH, p.WATCHDOG, Duration::from_secs(8));
    let flash = Mutex::new(RefCell::new(flash));

    let config = BootLoaderConfig::from_linkerfile_blocking(&flash, &flash, &flash);
    let active_offset = config.active.offset();
    let bootloader: BootLoader = BootLoader::prepare(config);

    show_frame(&[RGB8::new(0, 10, 0); NUM_LEDS]);
    show_frame(&[RGB8::new(0, 0, 10); NUM_LEDS]);
    unsafe { bootloader.load(embassy_rp::flash::FLASH_BASE as u32 + active_offset) }
}

#[no_mangle]
#[cfg_attr(target_os = "none", link_section = ".HardFault.user")]
unsafe extern "C" fn HardFault() {
    cortex_m::peripheral::SCB::sys_reset();
}

#[exception]
unsafe fn DefaultHandler(_: i16) -> ! {
    cortex_m::peripheral::SCB::sys_reset();
}

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    // Reset rather than hang: the watchdog would do it anyway, this is quicker.
    cortex_m::peripheral::SCB::sys_reset();
}
