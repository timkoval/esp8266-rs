# Hardware status and open items

## Verified on ESP-12F (4 MB, DIO 40 MHz, map 6)

- Boot chain: `boot_v1.7.bin` at `0x0` -> app image at `0x1000` (`OTA_1`).
  Partition table registered in `user_pre_init()` (7 entries, map 6).
- Boot logs over UART0 (74880), SoftAP `esp-relay-setup`, DHCP via smoltcp.
- `POST /status`, `/relay`, `/setup`, `/setup/forget` over HTTP on both the
  setup AP and the home LAN.
- `/setup`: validate + save config, reply `{"ok":true,"rebooting":true}`,
  reboot into station mode; joins a WPA2 2.4 GHz network in ~2 s; smoltcp DHCP
  client retry interval shortened to 500 ms.
- Relay: `/relay` bodies are COBS + CRC-16/XMODEM framed to UART1 (GPIO2,
  `0x60000F00`, `FUNC_U1TXD_BK`) at 57600; verified decoding on a second host.
- Shared UART0 relay stream with `/debug/on` (74880 console) and `/debug/off`
  (57600 relay-only). Debug defaults to off after boot via `quiet_boot()`.
- Config persistence in `nor-config-store` sectors `0x3F8000`/`0x3F9000`.

## Bring-up findings worth keeping in mind

1. **Stack during SDK init.** `user_local_init` -> `user_init` / `init_done`
   runs inside `user_start`'s 5.4 KB stack frame. Keep those callbacks tiny;
   build `DevicePlatform`, `NetStack` and smoltcp inside the loop task.
2. **Cooperative ETS scheduler.** Blocking inside a task starves Wi-Fi tasks
   (association/scanning only advanced after the join loop returned) and the
   soft watchdog resets the chip if not fed. `/setup` now saves + reboots
   instead of joining under an AP+STA SoftAP client, which also avoids
   station deauth when switching to the home AP channel.
3. **SDK lwIP ABI.** `pbuf_alloc` must reserve 36 bytes of headroom for
   `PBUF_RAW` (the Wi-Fi TX path writes the 802.11 header before `payload`);
   `pbuf_free` decrements refcounts, stops at zero, and calls
   `system_pp_recycle_rx_pkt(p->eb)` only for ROM/REF/ESF_RX pbuf types.
   `netif_add` must not clear `linkoutput`/`output` set by `eagle_lwip_if_alloc`.
4. **SDK direct prints.** `system_set_os_print(0)` does not silence SDK code
   that calls ROM `ets_printf` directly (libpp/libmain). Relay-only mode
   installs an `ets_install_putc1` sink as well.
5. **UART register map.** UART1 base is `0x60000F00`; `0x60000300` is GPIO.
   GPIO2 needs `PERIPHS_IO_MUX_GPIO2_U` (`0x60000838`) function 2.
6. **Boot noise on UART0.** ROM/SDK lines printed before `user_init()` run at
   74880. Receivers at 57600 see a short noise prefix; the `FrameDecoder`
   rejects invalid frames via CRC. UART1/GPIO2 has no such noise.

## Open items

- OTA updater (`POST /ota`, TUI `--ota`): slots are ready, but the streaming
  flash writer, image validation, `system_upgrade_*` flag handling and
  rollback counter still need to be implemented (see
  `esp8266-bare-metal-ota-plan.md` in the agent plans directory).
- Fallback to the setup SoftAP when the saved home network cannot be joined
  at boot (the board currently stays in station mode with no IP).
- Optional persistence of the debug switch (currently runtime-only).
- HTTP authentication / TLS for LAN exposure beyond a trusted home network.
- Re-test `/setup/forget` on hardware if used to reprovision from station mode.
