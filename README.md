# Taho — UEFI Boot Manager

**From-scratch UEFI boot manager. Zero dependencies. No OS required.**

Taho is a complete UEFI application written in pure `no_std` Rust — it talks
to the firmware directly through raw EFI System Table / Boot Services /
Runtime Services bindings. No `uefi-rs`, no `std`, no external crates.

![stack](https://img.shields.io/badge/stack-Rust%20no__std%20%2B%20raw%20UEFI-orange)

## Features

- **Real boot entries** — reads `Boot####` UEFI variables (Windows Boot
  Manager, Linux shim, USB entries, …) *and* scans the EFI System Partition
  for `*.efi` files as fallback entries.
- **Real boot chain** — `LoadImage` / `StartImage` with device paths parsed
  from the firmware itself; tries every device-path instance and both boot
  policies.
- **Glass-morphism UI** — animated aurora background, particles, frosted-glass
  panels with a real backdrop blur, glowing selection, custom 8×8 bitmap font.
- **3 themes** — Nebula / Ember / Aurora (press `T` to cycle, persisted).
- **Keyboard + mouse** — arrows/Enter/Esc/F-keys, plus relative & absolute
  pointer support with a drawn cursor.
- **Countdown auto-boot** — configurable timeout (`+` / `-`), persisted.
- **System info panel** — firmware vendor, resolution, RAM (via
  `GetMemoryMap`), Secure Boot & SetupMode state, live clock.
- **Power menu** — warm restart, shutdown, exit to firmware.
- **Persisted settings** — own `TahoCfg` UEFI variable (NV+BS+RT).
- **Text-mode fallback** — if GOP is unavailable, lists entries over the
  console instead of crashing.

## Controls

| Key | Action |
|-----|--------|
| ↑ / ↓ | Move selection (skips disabled entries) |
| Enter / Space | Boot selected entry |
| T | Cycle theme |
| P / Esc | Power menu (restart / shutdown / exit firmware) |
| F5 | Re-scan boot entries |
| + / − | Countdown timeout ±1s (0 = manual) |
| Mouse | Hover selects, click boots |

## Build

Requires the `x86_64-unknown-uefi` Rust target:

```bash
rustup target add x86_64-unknown-uefi
cargo build --release --target x86_64-unknown-uefi
```

Output: `target/x86_64-unknown-uefi/release/taho.efi` (~40 KB, PE32+
`EFI_APPLICATION`, includes `.reloc`).

## Install / Test

**Do NOT replace your real bootloader until you've tested.** Safest path:

1. **QEMU/OVMF (recommended first test):**
   ```bash
   # copy taho.efi to a FAT disk image's \EFI\BOOT\BOOTX64.EFI
   qemu-system-x86_64 -bios OVMF.fd -drive format=raw,file=disk.img
   ```
2. **Real machine, non-destructive:** copy `taho.efi` to the ESP as
   `\EFI\TAHO\TAHO.EFI`, then boot it once from the firmware boot menu
   (usually `F12`/`F8`/`Esc` depending on vendor). Taho itself lists every
   other boot option, so you can always get back.
3. **Fallback boot file:** renaming it to `\EFI\BOOT\BOOTX64.EFI` makes it the
   automatic fallback bootloader — only do this if you can still enter the
   firmware setup to recover.

## Project layout

```
src/
  main.rs    entry point (efi_main), app state machine, screens
  uefi.rs    raw UEFI FFI: tables, GUIDs, Boot/Runtime services, variables
  gop.rs     Graphics Output Protocol + 2D primitives (alpha blend, lines…)
  font.rs    8×8 bitmap font renderer (font8x8, public domain)
  font/font_data.rs  glyph bitmap data
  input.rs   keyboard (SimpleTextInput) + mouse (SimplePointer)
  entries.rs Boot#### parsing + ESP *.efi scanner → device paths
  boot.rs    LoadImage/StartImage, memory map, SecureBoot vars, settings
  ui.rs      themes, aurora background, particles, glass panels, widgets
  math.rs    no_std float math (sin/cos/sqrt) for animations
```

## License

AGPL-V3.0 
