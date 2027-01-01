# esp8266-rs

Bare-metal Rust firmware and supporting crates for an ESP8266 (ESP-12F, 4 MB)
that joins a home Wi-Fi network, serves a small HTTP API, and relays payloads
over UART to another microcontroller.

The ESP8266 Wi-Fi stack, RF/PHY calibration, bootloader and the ETS runtime
scheduler come from Espressif's NONOS SDK 3.0.5 archives. Everything else —
the lwIP replacement, HTTP server, Wi-Fi mode control, networking stack,
config store, protocol framing, UART drivers and the TUI client — is Rust in
this workspace.

## What works

Verified on an ESP-12F board:

- **Provisioning SoftAP** `esp-relay-setup` at `192.168.4.1`, open Wi-Fi, with
  our own smoltcp DHCP server.
- **`POST /setup`** validates the credentials, stores them in flash, replies
  `{"ok":true,"rebooting":true}`, then reboots into station mode.
- **Station mode**: joins the saved 2.4 GHz WPA/WPA2 network with our smoltcp
  DHCP client, serves HTTP on the home LAN (~2 s join time).
- **Relay**: `POST /relay` encodes the request body into a COBS + CRC-16 frame
  and writes it to UART1 TX on GPIO2 and (in relay-only mode) to UART0 TX.
- **Debug switch**: `/debug/on` and `/debug/off` switch UART0 between a
  74880-baud debug console and the 57600-baud relay-only stream. Debug is
  **off by default at boot**.
- **Config persistence** in a dual-record, CRC-protected flash store, safe
  against torn writes.

Not implemented yet (see [docs/hardware-status.md](docs/hardware-status.md)):

- OTA updater (`POST /ota` + TUI `--ota`). The flash layout is already
  OTA-ready (two equal slots in flash map 6).
- Automatic fallback to the setup SoftAP if the saved home network cannot be
  joined at boot.
- Persisting the debug switch across reboots.
- Authentication for HTTP endpoints (plain LAN HTTP).

## How it fits together

```
 TUI / curl ──HTTP──> ESP8266 (station on home LAN, smoltcp + HTTP server)
                         │
                         ├── UART1 TX  GPIO2  @ 57600   relay frames only
                         └── UART0 TX  GPIO1  @ 57600   relay frames (debug off)
                                            @ 74880   debug console (/debug/on)
```

### Provisioning flow

1. Board boots without a saved config and starts the open SoftAP
   `esp-relay-setup` (`192.168.4.1`).
2. Client joins that AP and sends `POST /setup` with the home credentials.
3. Firmware saves the config and reboots into station mode. Joining happens
   with the SoftAP off, avoiding ESP8266 AP+STA channel-switch conflicts.
4. On the home LAN the board runs its DHCP client and serves the same HTTP API
   at its station IP; when debug is enabled it logs `relay: sta ip a.b.c.d`
   (see the debug switch below).

To re-provision, connect to `esp-relay-setup` (or call `/setup/forget` on the
LAN) and POST `/setup` again.

## HTTP API

All JSON responses have `Content-Type: application/json`.

| Method | Path | Request | Response |
|---|---|---|---|
| GET | `/status` | — | `{"mode":"sta","ip":"192.168.1.216","sta_error":null,"uart_baud":57600}` |
| POST | `/setup` | `{"wifi_ssid":"...","wifi_password":"...","uart_baud":57600}` | Firmware: `{"ok":true,"rebooting":true}` then restart. Simulator/mock: `{"sta_ip":"..."}`. |
| POST | `/setup/forget` | — | `{"ok":true}`; clears config, starts the SoftAP, baud back to 57600 |
| POST | `/relay` | raw body, ≤ 256 bytes | `{"ok":true,"bytes":N}`; `503` unless the station is joined |
| POST | `/debug/on` | — | `{"debug":true}` (UART0 → 74880 debug console) |
| POST | `/debug/off` | — | `{"debug":false}` (UART0 → 57600 relay-only stream) |

`uart_baud` is optional and defaults to 57600; allowed values are
9600–115200. Errors use `{"error":"..."}` with 4xx/5xx.

## Relay wire format

`POST /relay` takes the raw request body as the payload. The firmware wraps it
as:

```
COBS(payload || CRC16-XMODEM(payload) little-endian) || 0x00
```

- Maximum payload: 256 bytes; maximum frame: 264 bytes.
- COBS guarantees only the final `0x00` delimiter is zero, so receivers split
  on `0x00` and discard the delimiter.
- The workspace `crates/protocol` crate provides `FrameDecoder`, `encode_frame`
  and `decode_frame`; a corrupt frame (e.g., boot noise on UART0) is rejected
  by the CRC and the decoder resynchronizes on the next delimiter.

The TUI wraps commands in a `postcard` envelope before POSTing:

```rust
Envelope { version: 1, seq: u16, payload: Command }
Command::{
    Ping,
    SetPin { pin, high },
    SetPwm { pin, duty },
    Text(heapless::String<64>),
    RawBytes(heapless::Vec<u8, 128>),
    Slides { slides: heapless::Vec<Slide, 6>, repeat: bool },
}
struct Slide { top: heapless::String<16>, bottom: heapless::String<16>, hold_ms: u16 }
```

`Slides` lets the sender define arbitrary centered two-line frames and their
hold times; the receiver runs the sequence without firmware changes. The ESP
relay forwards these postcard bytes unchanged, so adding slide content needs
no ESP reflash. Example:

```sh
# One pass: Happy New Year (3 s), then Elina stays.
cargo run -p tui -- --host 192.168.1.216 --slides '*Happy New Year*|2027|3000;Elina|2027|3000'

# Host-side repeat: resend the same postcard 10 times, one sequence duration
# (sum of hold times = 6 s) apart, then stop. Works with existing firmware.
cargo run -p tui -- --host 192.168.1.216 --slides '*Happy New Year*|2027|3000;Elina|2027|3000' --repeat 10

# Or let the Uno loop the postcard forever (repeat=true in the payload).
cargo run -p tui -- --host 192.168.1.216 --slides '*Happy New Year*|2027|3000;Elina|2027|3000' --loop
```

`--repeat N` is purely sender-side: it sends the same envelope N times,
spaced by the slide sequence duration (`--interval MS` overrides the gap).
`--loop` sets the postcard's `repeat` flag so the Uno loops on its own.

`--text "HELLO"` therefore arrives as `01 <seq> 03 08 "HELLO" <crc16> 0x00`
inside the COBS frame, not as JSON. If the receiver only needs text, POST raw
bytes instead:

```sh
curl -s -X POST --data-binary 'hello' http://192.168.1.216/relay
```

## Hardware and wiring

ESP-12F, 4 MB flash, DIO 40 MHz:

| Signal | Pin | Use |
|---|---|---|
| UART0 TX / RX | GPIO1 / GPIO3 | USB-serial (Keel monitor, esptool). At boot: 74880 console; relay-only 57600 when debug is off |
| UART1 TX | GPIO2 (D4 / IO2) | Dedicated relay output, 57600 8N1, always active from boot, no debug text |
| Power | 3.3 V, GND | Common ground with the UART receiver; 3.3 V TTL levels |

Flash layout (map 6, 1024+1024 KB OTA):

| Offset | Size | Contents |
|---|---|---|
| `0x000000` | 4 KB | `boot_v1.7.bin` bootloader |
| `0x001000` | 896 KB | `OTA_1` — current app image (`build/app.bin`) |
| `0x101000` | 896 KB | `OTA_2` — inactive slot reserved for future OTA |
| `0x3F8000` | 8 KB | Config store records (`CUSTOMER_BEGIN`) |
| `0x3FB000` | 4 KB | RF calibration (`boot_v1.7` uses when valid — never erase) |
| `0x3FC000` | 4 KB | PHY init data |
| `0x3FD000` | 12 KB | SDK system parameters |

Both OTA slots map to the same XIP address (`0x40201010`), so one image runs
from either slot. An app image is ~291 KB.

## Debug switch and console

- Debug is **off at boot**: `quiet_boot()` runs in `user_init()`, installs a
  no-op `ets_install_putc1` driver, disables `os_printf`, and sets UART0 to
  57600. Relay frames therefore reach UART0 with no debug text mixed in.
- `POST /debug/on` restores the ROM UART putc1 driver, re-enables logging and
  switches UART0 to 74880; `POST /debug/off` reverses it. The setting is not
  persisted: every reboot starts in relay-only mode.
- Some ROM/SDK boot messages are printed at 74880 before `user_init()` runs;
  when monitoring UART0 at 57600 they appear as a short noise burst before
  the first frames. UART1 on GPIO2 never carries boot output.
- The ESP's USB-serial (Keel) is UART0; the relay link is UART1 on GPIO2.
  Both get relay frames; only UART0 carries console/debug output.

## Repository layout

| Path | Purpose |
|---|---|
| `crates/esp8266-nonos-sys` | Hand-written FFI for NONOS SDK 3.0.5 types/symbols, console flag, FFI ABI assertions |
| `crates/esp8266-nonos-rt` | Boot partition registration, `SdkAllocator` over `pvPortMalloc`, `SdkFlash`, UART0/UART1 register drivers |
| `crates/esp8266-wifi` | Safe station/SoftAP controller with mode tracking and mockable `Radio` backend |
| `crates/esp8266-net` | smoltcp stack, DHCP client/server, lwIP 1.4 ABI shim (`pbuf`, `netif`, `ethernet_input`) |
| `crates/nor-config-store` | Dual-sector CRC-32 config store robust against torn writes/erases |
| `crates/micro-http-server` | Bounded `no_std` HTTP/1.1 parser, response writer, router |
| `crates/protocol` | postcard `Envelope` schema, COBS + CRC-16/XMODEM framing, `FrameDecoder` |
| `crates/relay-core` | Platform-independent HTTP API, setup/config/relay routes |
| `crates/sim` | Host simulator with a virtual UART log |
| `crates/tui` | ratatui client: interactive UI plus `--status/--ping/--text/--slides/--setup-device` (and sender-side `--repeat N`) |
| `firmware/esp8266-wifi-relay` | Product firmware binary, linker script, boot glue, event loop |
| `tools/esp-remote-flash.py` | Standalone remote flashing helper (alternative to Keel) |
| `docs/sdk-305-abi.md` | Verified struct sizes/offsets for the hand-written SDK bindings |
| `docs/hardware-status.md` | Bring-up status, implementation notes, open items |

## Building

Host crates and tests need only a recent Rust toolchain:

```sh
cargo test --workspace --exclude esp8266-wifi-relay
```

The firmware needs:

- an Xtensa Rust toolchain providing `xtensa-esp8266-none-elf` with
  `rust-src` (developed with the `esp-rs/rust` 1.94.0.2 fork),
- `xtensa-lx106-elf-gcc`/binutils (from the PlatformIO Xtensa toolchain) as
  the linker,
- an ESP8266 NONOS SDK 3.0.5 tree (`ESP8266_NONOS_SDK_DIR`) for headers,
  `ld/eagle.rom.addr.v6.ld` and the SDK archives,
- `esptool` for `elf2image`/flashing.

```sh
export PATH="$HOME/.local/esp-rs-1.94/bin:$HOME/.platformio/packages/toolchain-xtensa/bin:$PATH"
export ESP8266_NONOS_SDK_DIR="$HOME/git-local/esp8266-nonos-sdk"
export ESP8266_LWIP_LIB=none
export CARGO_TARGET_XTENSA_ESP8266_NONE_ELF_RUSTFLAGS="\
  -C panic=abort -C debuginfo=0 -C opt-level=s \
  -C link-arg=-nostartfiles \
  -C link-arg=-L$ESP8266_NONOS_SDK_DIR/ld \
  -C link-arg=-Tfirmware/esp8266-wifi-relay/ld/esp8266-nonos-ota.ld"

cargo build -p esp8266-wifi-relay --bin esp8266-wifi-relay \
  --features firmware --target xtensa-esp8266-none-elf \
  -Zbuild-std=core,alloc --release

esptool --chip esp8266 elf2image --version 2 \
  --flash-mode dio --flash-freq 40m --flash-size 4MB-c1 \
  -o build/app.bin \
  target/xtensa-esp8266-none-elf/release/esp8266-wifi-relay
```

`ESP8266_LWIP_LIB=none` is used because the official lwIP archive is replaced
by `esp8266-net::lwip` + smoltcp. The linker script keeps Rust `.text.*` in
flash (`.irom0.text`), ROM helper assignments strong (so SDK startup does not
jump into uncached flash), and Rust `.rodata` in DRAM.

### Flashing

The app image is a 4 MB map-6 image written to `OTA_1` at `0x1000`:

```sh
esptool --chip esp8266 --port /dev/ttyUSB0 --baud 460800 \
  write-flash --flash-mode dio --flash-freq 40m --flash-size 4MB-c1 \
  0x1000 build/app.bin
```

A first-time board also needs `boot_v1.7.bin` at `0x0` and the SDK init/blank
system parameter sectors (`0x3FD000`). The Keel remote TUI's ESP8266 firmware
profiles provide both `app` and `full` layouts (and serial monitor capture);
never erase the RF calibration sector at `0x3FB000`.

On reset the UART0 baud is 115200 for the ROM bootloader (esptool), then the
application runs.

## Building notes and invariants

These are the non-obvious constraints baked into the firmware (see
`docs/hardware-status.md` for more):

- **Stack during SDK init is tiny.** `user_init()` runs inside `user_start()`'s
  5.4 KB stack frame; frame exceeds ~8 KB will overwrite ROM data. `user_init`
  therefore only registers the event task and `init_done` callback. `init_done`
  only posts an event; `DevicePlatform::new()` and all large locals run inside
  the loop task after `user_start()` has returned.
- **The ETS scheduler is cooperative.** Never block inside a task callback:
  `loop_task` returns after every step and calls `system_soft_wdt_feed()`.
  `/setup` is nonblocking (save + reboot); nothing spins for seconds.
- **lwIP is ours.** The SDK's `eagle_lwip_if` still calls `netif_add` and
  `netif->input`; our shim preserves `linkoutput`/`output` set by the SDK,
  supplies `pbuf_alloc` slots with lwIP-compatible headroom (36 bytes for
  `PBUF_RAW` — the Wi-Fi driver writes the 802.11 header before `payload`),
  and recycles RX buffers with `system_pp_recycle_rx_pkt`.
- **Two interface MACs.** The station and SoftAP MACs differ; smoltcp is
  configured with the active one and receives frames addressed to either
  while in AP+STA.
- **UART1 is at `0x60000F00`, not `0x60000300`** (that is the GPIO block), and
  GPIO2 must be muxed to `FUNC_U1TXD_BK` via `PERIPHS_IO_MUX_GPIO2_U`
  (`0x60000838`).
- **SDK prints bypass `system_set_os_print(0)`** when they call ROM
  `ets_printf` directly; relay-only mode also installs an `ets_install_putc1`
  sink so no SDK text enters the binary stream.

## Host simulator and TUI client

```sh
cargo run -p sim -- --listen 127.0.0.1:8080
cargo run -p tui -- --host 127.0.0.1:8080 --setup-device home secret 115200
cargo run -p tui -- --host 127.0.0.1:8080 --status
cargo run -p tui -- --host 127.0.0.1:8080 --ping
cargo run -p tui -- --host 127.0.0.1:8080 --text "hello"
cargo run -p tui -- --host 127.0.0.1:8080 --slides 'TOP|BOTTOM|3000;NEXT|BOTTOM|3000' [--loop | --repeat N [--interval MS]]
```

On real hardware use `--host 192.168.1.216` (the station IP logged at join).
Without arguments the TUI runs interactively (`Ctrl+C` quit, `Ctrl+O` setup
screen, `Ctrl+R` status, `Ctrl+S`/Enter send, arrows move, Left/Right change
command type).

## Tests

```sh
cargo test --workspace --exclude esp8266-wifi-relay
```

Covers SDK struct ABI assertions, lwIP shim pbuf/netif lifecycle, smoltcp
DHCP + HTTP over Ethernet frames, COBS/CRC framing, postcard messages, config
store torn-write safety, HTTP parsing and routing, setup/status/relay API
flows, and the TUI HTTP client.

## License

MIT OR Apache-2.0.
