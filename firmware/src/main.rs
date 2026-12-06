#![no_std]
#![no_main]
#![allow(async_fn_in_trait)]

mod ota;
mod ota_image;
mod render;
mod telemetry;
mod tracker;

use cyw43::JoinOptions;
use cyw43_pio::{PioSpi, DEFAULT_CLOCK_DIVIDER};
use embassy_executor::Spawner;
use embassy_net::udp::{PacketMetadata, UdpSocket};
use embassy_net::{Config, Stack, StackResources};
use embassy_rp::bind_interrupts;
use embassy_rp::clocks::RoscRng;
use core::cell::RefCell;
use embassy_rp::flash::{Blocking, Flash};
use embassy_rp::gpio::{Level, Output};
use embassy_rp::peripherals::{DMA_CH0, PIO0};
use embassy_rp::pio::{InterruptHandler, Pio};
use embassy_rp::watchdog::Watchdog;
use embassy_rp::pio_programs::ws2812::{PioWs2812, PioWs2812Program};
use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex, NoopRawMutex};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;
use core::fmt::Write as _;

use embassy_futures::select::{select3, select4, Either3, Either4};
use embassy_time::{Duration, Instant, Ticker, Timer};
use smart_leds::RGB8;
use static_cell::StaticCell;

use render::{Scene, Strip, MAX_BRIGHTNESS, NUM_LEDS};
use telemetry::{Frame, LED_TEST_PORT, MAX_PACKET_SIZE, UDP_PORT};

use {defmt_rtt as _, panic_probe as _};

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => InterruptHandler<PIO0>;
});

/// WiFi credentials, injected at build time by `build.rs` from the environment
/// or the git-ignored `firmware/wifi.env`.
const WIFI_NETWORK: &str = env!("WIFI_NETWORK");
const WIFI_PASSWORD: &str = env!("WIFI_PASSWORD");
/// With no packet for this long the radio goes back to power saving. The first
/// packet after that wakes it up again, at the cost of some extra latency.
const IDLE_POWER_SAVE_AFTER: Duration = Duration::from_secs(10);
/// Pause between failed WiFi join attempts.
const JOIN_RETRY_DELAY: Duration = Duration::from_secs(2);

/// If no frame arrives for this long, the strip goes back to the idle display.
const TELEMETRY_TIMEOUT: Duration = Duration::from_millis(1000);
/// The strip is redrawn this often, independent of how often frames arrive.
const RENDER_PERIOD: Duration = Duration::from_millis(10);
/// Time the strip stays on (and then off) while blinking the connection status.
const BLINK_HALF_PERIOD_MS: u32 = 500;
/// Colour of the LED lit via the LED test port. White, so it stands out.
const TEST_LED_COLOUR: RGB8 = RGB8::new(MAX_BRIGHTNESS, MAX_BRIGHTNESS, MAX_BRIGHTNESS);

/// Latest frame received over UDP. Only the newest matters, so a `Signal`
/// (which overwrites unread values) is used instead of a queue.
static FRAME: Signal<CriticalSectionRawMutex, Frame> = Signal::new();
/// Index of the LED to light, received on the LED test port.
static LED_TEST: Signal<CriticalSectionRawMutex, usize> = Signal::new();
/// Signalled for every packet received, so `wifi_task` can tell busy from idle.
static NET_ACTIVITY: Signal<CriticalSectionRawMutex, ()> = Signal::new();
/// Where the WiFi connection currently stands, shown on the strip.
static NET_STATUS: Signal<CriticalSectionRawMutex, NetStatus> = Signal::new();

/// Progress of the WiFi connection. Everything but `Ready` blinks the whole strip.
#[derive(Clone, Copy, PartialEq)]
enum NetStatus {
    /// Starting the WiFi chip (before the first join): magenta.
    Starting,
    /// Joining the access point: blue.
    Joining,
    /// Joined, waiting for an IP address from DHCP: yellow.
    WaitingForIp,
    /// The last join attempt failed (wrong SSID/password or out of range): red.
    JoinFailed,
    /// Connected with an IP address.
    Ready,
}

impl NetStatus {
    /// Blink colour while not ready. Every LED is lit, so keep it dim.
    fn colour(self) -> RGB8 {
        let dim = MAX_BRIGHTNESS / 4;
        match self {
            NetStatus::Starting => RGB8::new(dim, 0, dim),
            NetStatus::Joining => RGB8::new(0, 0, dim),
            NetStatus::WaitingForIp => RGB8::new(dim, dim, 0),
            NetStatus::JoinFailed | NetStatus::Ready => RGB8::new(dim, 0, 0),
        }
    }
}

/// Reset the board if this task stops running (the executor is stuck or a task never yields).
/// The bootloader starts the watchdog; during an update this is also what makes a hung new
/// image reset, and the bootloader then swaps the previous image back.
#[embassy_executor::task]
async fn watchdog_task(mut watchdog: Watchdog) -> ! {
    loop {
        watchdog.feed();
        Timer::after(Duration::from_secs(1)).await;
    }
}

/// Create a new instance of the CYW43 driver.
#[embassy_executor::task]
async fn cyw43_task(
    runner: cyw43::Runner<'static, Output<'static>, PioSpi<'static, PIO0, 0, DMA_CH0>>,
) -> ! {
    runner.run().await
}

/// Start the Network stack.
#[embassy_executor::task]
async fn net_task(mut runner: embassy_net::Runner<'static, cyw43::NetDriver<'static>>) -> ! {
    runner.run().await
}

/// Keep the board on the network: join (retrying), wait for an IP, then wait for
/// the link to drop and start over. The UDP sockets live on `stack`, so they keep
/// working across reconnects.
#[embassy_executor::task]
async fn wifi_task(mut control: cyw43::Control<'static>, stack: Stack<'static>) -> ! {
    loop {
        NET_STATUS.signal(NetStatus::Joining);
        while let Err(err) = control
            .join(WIFI_NETWORK, JoinOptions::new(WIFI_PASSWORD.as_bytes()))
            .await
        {
            defmt::warn!("Join failed with status={}", err.status);
            NET_STATUS.signal(NetStatus::JoinFailed);
            Timer::after(JOIN_RETRY_DELAY).await;
            NET_STATUS.signal(NetStatus::Joining);
        }

        defmt::info!("Waiting for link...");
        stack.wait_link_up().await;

        defmt::info!("Waiting for DHCP...");
        NET_STATUS.signal(NetStatus::WaitingForIp);
        stack.wait_config_up().await;

        defmt::info!("Stack is up!");
        if let Some(config) = stack.config_v4() {
            defmt::info!(
                "Send telemetry to {}:{}",
                config.address.address(),
                UDP_PORT
            );
            defmt::info!(
                "Light a single LED with: echo <index> | nc -u -w1 {} {}",
                config.address.address(),
                LED_TEST_PORT
            );
        }
        NET_STATUS.signal(NetStatus::Ready);

        // Full speed while packets flow, power saving once they stop. The radio
        // starts in power saving, so the first packet switches it to full speed.
        control
            .set_power_management(cyw43::PowerManagementMode::PowerSave)
            .await;
        let mut fast = false;
        loop {
            match select3(
                stack.wait_link_down(),
                NET_ACTIVITY.wait(),
                Timer::after(IDLE_POWER_SAVE_AFTER),
            )
            .await
            {
                Either3::First(()) => break,
                Either3::Second(()) if !fast => {
                    control
                        .set_power_management(cyw43::PowerManagementMode::Performance)
                        .await;
                    fast = true;
                    defmt::info!("Packets arriving: WiFi at full speed");
                }
                Either3::Second(()) => {}
                Either3::Third(()) if fast => {
                    control
                        .set_power_management(cyw43::PowerManagementMode::PowerSave)
                        .await;
                    fast = false;
                    defmt::info!("Idle: WiFi power saving");
                }
                Either3::Third(()) => {}
            }
        }
        defmt::warn!("WiFi link lost, rejoining");
        control.leave().await;
    }
}

/// Receive frames from SimHub and publish the latest one.
#[embassy_executor::task]
async fn udp_task(stack: Stack<'static>) -> ! {
    // Room for a burst: after a power-save wake-up the access point delivers
    // everything it held back at once.
    let mut rx_meta = [PacketMetadata::EMPTY; 16];
    let mut rx_buffer = [0u8; 2048];
    let mut tx_meta = [PacketMetadata::EMPTY; 1];
    let mut tx_buffer = [0u8; 16];
    let mut packet = [0u8; MAX_PACKET_SIZE];
    let mut last_seq: Option<u8> = None;

    let mut socket = UdpSocket::new(
        stack,
        &mut rx_meta,
        &mut rx_buffer,
        &mut tx_meta,
        &mut tx_buffer,
    );
    socket.bind(UDP_PORT).unwrap();
    defmt::info!("Listening for frames on UDP port {}", UDP_PORT);

    loop {
        let (len, _sender) = match socket.recv_from(&mut packet).await {
            Ok(received) => received,
            Err(_) => {
                // Packet was larger than our buffer, ignore it.
                defmt::warn!("Dropped oversized packet");
                continue;
            }
        };

        NET_ACTIVITY.signal(());
        let Some(frame) = Frame::decode(&packet[..len]) else {
            defmt::warn!("Ignoring undecodable packet of {} bytes", len);
            continue;
        };
        // Drop packets that arrive late and out of order. A big step backwards
        // means the sender restarted, so accept that.
        if let Some(last) = last_seq {
            let step = frame.seq.wrapping_sub(last) as i8;
            if step <= 0 && step > -32 {
                continue;
            }
        }
        last_seq = Some(frame.seq);
        FRAME.signal(frame);
    }
}

/// Receive manual "light LED N" commands as ASCII text and reply with the result.
#[embassy_executor::task]
async fn led_test_task(stack: Stack<'static>) -> ! {
    let mut rx_meta = [PacketMetadata::EMPTY; 2];
    let mut rx_buffer = [0u8; 64];
    let mut tx_meta = [PacketMetadata::EMPTY; 2];
    let mut tx_buffer = [0u8; 128];
    let mut packet = [0u8; 16];

    let mut socket = UdpSocket::new(
        stack,
        &mut rx_meta,
        &mut rx_buffer,
        &mut tx_meta,
        &mut tx_buffer,
    );
    socket.bind(LED_TEST_PORT).unwrap();
    defmt::info!("Listening for LED test commands on UDP port {}", LED_TEST_PORT);

    loop {
        let (len, sender) = match socket.recv_from(&mut packet).await {
            Ok(received) => received,
            Err(_) => {
                defmt::warn!("Dropped oversized LED test packet");
                continue;
            }
        };

        NET_ACTIVITY.signal(());
        let index = core::str::from_utf8(&packet[..len])
            .ok()
            .and_then(|text| text.trim().parse::<usize>().ok());

        let mut reply: heapless::String<64> = heapless::String::new();
        // The reply always fits in 64 bytes, so the write cannot fail.
        let _ = match index {
            Some(index) if index < NUM_LEDS => {
                LED_TEST.signal(index);
                defmt::info!("LED test: lighting LED {}", index);
                writeln!(reply, "LED {} on", index)
            }
            Some(index) => {
                defmt::warn!("LED test: index {} out of range", index);
                writeln!(reply, "error: {} out of range, NUM_LEDS is {}", index, NUM_LEDS)
            }
            None => writeln!(reply, "error: send an LED index as text, e.g. 12"),
        };
        // Best effort: the command already took effect, a lost reply doesn't matter.
        let _ = socket.send_to(reply.as_bytes(), sender).await;
    }
}

/// What the LED strip is currently showing.
#[derive(Clone, Copy)]
enum Display {
    /// Blinking the whole strip in the colour of the connection status.
    Connecting(NetStatus),
    /// Frames are arriving: the scene decides what to draw.
    Live,
    /// Frames stopped: a single dim red LED at the start/finish line.
    Idle,
    /// A single LED chosen via the LED test port.
    TestLed(usize),
}

/// Drive the LED strip: connection status blink, live scene, idle, or a test LED.
///
/// The strip is redrawn on a fixed clock. Frames only update the scene's state,
/// so the motion stays smooth however unevenly they arrive.
#[embassy_executor::task]
async fn led_task(mut leds: PioWs2812<'static, PIO0, 1, NUM_LEDS>) -> ! {
    let mut strip: Strip = [RGB8::default(); NUM_LEDS];
    let mut scene = Scene::new();
    let mut display = Display::Connecting(NetStatus::Starting);
    let mut ticker = Ticker::every(RENDER_PERIOD);
    let mut last_tick = Instant::now();
    let mut last_frame = Instant::now();

    loop {
        match select4(FRAME.wait(), LED_TEST.wait(), NET_STATUS.wait(), ticker.next()).await {
            Either4::First(frame) => {
                let now = Instant::now();
                scene.apply(&frame, now.as_millis() as u32);
                last_frame = now;
                display = Display::Live;
            }
            Either4::Second(index) => display = Display::TestLed(index),
            // Connected: leave the status blink, but don't interrupt a live display.
            Either4::Third(NetStatus::Ready) => {
                if let Display::Connecting(_) = display {
                    display = Display::Idle;
                }
            }
            // Connection lost or failed: show it, even over a stale display.
            Either4::Third(status) => display = Display::Connecting(status),
            Either4::Fourth(()) => {
                let now = Instant::now();
                let dt_s = (now - last_tick).as_micros() as f32 / 1_000_000.0;
                last_tick = now;
                let now_ms = now.as_millis() as u32;
                if matches!(display, Display::Live) && now - last_frame > TELEMETRY_TIMEOUT {
                    display = Display::Idle;
                }

                strip.fill(RGB8::default());
                match display {
                    Display::Connecting(status) => {
                        if (now_ms / BLINK_HALF_PERIOD_MS) % 2 == 0 {
                            strip.fill(status.colour());
                        }
                    }
                    Display::Live => {
                        scene.step(dt_s);
                        scene.draw(&mut strip, now_ms);
                    }
                    Display::Idle => strip[0] = RGB8::new(MAX_BRIGHTNESS / 4, 0, 0),
                    Display::TestLed(index) => strip[index] = TEST_LED_COLOUR,
                }
                leds.write(&strip).await;
            }
        }
    }
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    defmt::info!("Booting up!");

    let peripherals = embassy_rp::init(Default::default());
    defmt::debug!("Peripherals initialised successfully.");

    // The bootloader leaves its watchdog running: take it over right away.
    let mut watchdog = Watchdog::new(peripherals.WATCHDOG);
    watchdog.start(Duration::from_secs(8));
    spawner.spawn(watchdog_task(watchdog)).unwrap();

    static FLASH: StaticCell<ota::SharedFlash> = StaticCell::new();
    let flash = FLASH.init(Mutex::<NoopRawMutex, _>::new(RefCell::new(
        Flash::<_, Blocking, { ota::FLASH_SIZE }>::new_blocking(peripherals.FLASH),
    )));

    let fw = include_bytes!("../cyw43-firmware/43439A0.bin");
    let clm = include_bytes!("../cyw43-firmware/43439A0_clm.bin");
    // To make flashing faster for development, you may want to flash the firmwares independently
    // at hardcoded addresses, instead of baking them into the program with `include_bytes!`:
    //     probe-rs download 43439A0.bin --binary-format bin --chip RP2040 --base-address 0x10100000
    //     probe-rs download 43439A0_clm.bin --binary-format bin --chip RP2040 --base-address 0x10140000
    //let fw = unsafe { core::slice::from_raw_parts(0x10100000 as *const u8, 230321) };
    //let clm = unsafe { core::slice::from_raw_parts(0x10140000 as *const u8, 4752) };

    // LED strip on state machine 1 of PIO0 (state machine 0 is used by the Wi-Fi chip), with its own DMA channel.
    let mut pio0 = Pio::new(peripherals.PIO0, Irqs);
    let ws2812_program = PioWs2812Program::new(&mut pio0.common);
    let mut leds = PioWs2812::<_, 1, NUM_LEDS>::new(
        &mut pio0.common,
        pio0.sm1,
        peripherals.DMA_CH1,
        peripherals.PIN_10,
        &ws2812_program,
    );
    let mut frame = [RGB8::default(); NUM_LEDS];
    frame.fill(NetStatus::Starting.colour());
    leds.write(&frame).await;
    spawner.spawn(led_task(leds)).unwrap();

    let pwr = Output::new(peripherals.PIN_23, Level::Low);
    let cs = Output::new(peripherals.PIN_25, Level::High);
    let spi = PioSpi::new(
        &mut pio0.common,
        pio0.sm0, // Here we are using sm0 from PIO0. Remember, there are 4sm per PIO, and 2 PIOs (PIO0 and PIO1)
        DEFAULT_CLOCK_DIVIDER,
        pio0.irq0,
        cs,
        peripherals.PIN_24,
        peripherals.PIN_29,
        peripherals.DMA_CH0,
    );

    // Start the networking driver.
    static STATE: StaticCell<cyw43::State> = StaticCell::new();
    let state = STATE.init(cyw43::State::new());
    let (net_device, mut control, runner) = cyw43::new(state, pwr, spi, fw).await;
    spawner.spawn(cyw43_task(runner)).unwrap();

    control.init(clm).await;

    let config = Config::dhcpv4(Default::default());
    // Use static IP configuration instead of DHCP
    //let config = embassy_net::Config::ipv4_static(embassy_net::StaticConfigV4 {
    //    address: Ipv4Cidr::new(Ipv4Address::new(192, 168, 69, 2), 24),
    //    dns_servers: Vec::new(),
    //    gateway: Some(Ipv4Address::new(192, 168, 69, 1)),
    //});

    // Generate random seed
    let mut rng = RoscRng;
    let seed = rng.next_u64();

    // Init network stack
    static RESOURCES: StaticCell<StackResources<6>> = StaticCell::new();
    let (stack, runner) = embassy_net::new(
        net_device,
        config,
        RESOURCES.init(StackResources::new()),
        seed,
    );

    spawner.spawn(net_task(runner)).unwrap();

    // The sockets only need the stack, not a connection, so start them now and
    // let `wifi_task` bring the network up (and back up after a drop).
    spawner.spawn(udp_task(stack)).unwrap();
    spawner.spawn(led_test_task(stack)).unwrap();
    spawner.spawn(ota::ota_task(stack, flash)).unwrap();
    spawner.spawn(wifi_task(control, stack)).unwrap();
}
