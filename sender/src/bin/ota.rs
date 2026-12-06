//! Push a new application image to the Pico over WiFi.
//!
//! Usage: ota <pico-ip> <app.bin> [--token SECRET]
//!
//! The secret defaults to `OTA_TOKEN` from the environment or from `firmware/wifi.env`
//! (the same value the firmware was built with). `scripts/ota.sh` builds the image and calls this.

// The format lives in one place, shared with the firmware.
#[path = "../../../firmware/src/ota_image.rs"]
mod ota_image;

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::exit;
use std::time::Duration;

use ota_image::{pad_token, Crc32, Header, OTA_PORT};

fn token_from_wifi_env() -> Option<String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../firmware/wifi.env");
    let text = std::fs::read_to_string(path).ok()?;
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "OTA_TOKEN").then(|| value.trim().trim_matches('"').to_string())
    })
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    exit(1);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (host, path) = match (args.next(), args.next()) {
        (Some(h), Some(p)) => (h, p),
        _ => fail("usage: ota <pico-ip> <app.bin> [--token SECRET]"),
    };
    let mut token = std::env::var("OTA_TOKEN").ok().or_else(token_from_wifi_env);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--token" => token = args.next(),
            other => fail(&format!("unknown option {other}")),
        }
    }
    let token = token.unwrap_or_else(|| fail("no token: set OTA_TOKEN, add it to firmware/wifi.env, or pass --token"));
    let token = pad_token(token.as_bytes()).unwrap_or_else(|| fail("the token must be 1 to 32 bytes"));

    let image = std::fs::read(&path).unwrap_or_else(|e| fail(&format!("cannot read {path}: {e}")));
    let mut crc = Crc32::new();
    crc.update(&image);
    let header = Header { len: image.len() as u32, crc: crc.finish(), token };

    let addr = (host.as_str(), OTA_PORT)
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .unwrap_or_else(|| fail(&format!("cannot resolve {host}")));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))
        .unwrap_or_else(|e| fail(&format!("cannot connect to {addr}: {e} (is the board on the network and running the OTA firmware?)")));
    // Erasing flash pauses the board for a moment: allow for that.
    stream.set_write_timeout(Some(Duration::from_secs(20))).ok();
    stream.set_read_timeout(Some(Duration::from_secs(30))).ok();

    println!("Sending {} ({} bytes) to {addr}", path, image.len());
    stream.write_all(&header.encode()).unwrap_or_else(|e| fail(&format!("send failed: {e}")));
    let mut sent = 0;
    for chunk in image.chunks(4096) {
        stream.write_all(chunk).unwrap_or_else(|e| fail(&format!("send failed after {sent} bytes: {e}")));
        sent += chunk.len();
        print!("\r{:>3}%", sent * 100 / image.len());
        std::io::stdout().flush().ok();
    }
    println!();

    let mut reply = String::new();
    stream.read_to_string(&mut reply).ok();
    let reply = reply.trim();
    if reply.is_empty() {
        fail("no reply from the board");
    }
    println!("Board: {reply}");
    if !reply.starts_with("ok") {
        exit(1);
    }
    println!("The board is installing the update (about 20 s); the strip shows the status colours again once it is back.");
}
