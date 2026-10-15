# Per-key RGB keyboards on MSI laptops (SteelSeries KLC)

Most MSI laptops with a per-key RGB keyboard (GE/GS/GT/GP/P/Stealth/Z16/Z17 families) carry a
**SteelSeries "KLC"** lighting controller on **USB-HID**, separate from the keyboard matrix and the
EC. The MS-16V5 (GS66 Stealth 12UHS) uses `1038:113a`; MSI Center's SteelSeries specs list about
40 KLC PIDs, all speaking the same protocol. The `msi-wmi-platform` driver does not touch it.

This directory has two ways to drive it, plus the tooling that produced their data.

## msi-klc (command-line tool and daemon)

[`msi-klc/`](msi-klc/README.md) is the canonical tool, written in Rust:

- auto-detects any KLC keyboard in its embedded model table (no hardcoded `/dev/hidrawN`) and
  applies that panel's colour correction;
- whole-keyboard and per-key colours, the reactive keypress trail, onboard effects, layout select;
- software-owned brightness (`msi-klc brightness 50%`), because the KLC on the MS-16V5 has no
  working host brightness command;
- `msi-klc daemon` registers a `uleds` LED named `msiklc::kbd_backlight`, so UPower and
  GNOME/KDE show their normal keyboard-backlight OSD and slider for it (systemd unit in
  [`msi-klc/packaging/`](msi-klc/packaging/README.md)).

```sh
cd msi-klc && cargo build --release
sudo target/release/msi-klc all 00FF00
sudo target/release/msi-klc key CLK_Escape=FF0000 CLK_Power=0000FF
```

Everything except `persist` is RAM-only. `persist` writes the controller's flash and needs an
explicit `--i-understand-flash-risk` flag.

## OpenRGB

- [`openrgb-plugin/`](openrgb-plugin/README.md): an out-of-tree OpenRGB plugin for `1038:113a`
  (Direct mode, per-key matrix). Build it against your OpenRGB source with
  `qmake6 OPENRGB_ROOT=/path/to/OpenRGB && make`.
- [`OPENRGB-INTREE-GUIDE.md`](OPENRGB-INTREE-GUIDE.md): what an in-tree OpenRGB merge request
  would change. OpenRGB already implements the KLC frame in `MSILaptopController`; the GS66 only
  needs a detector and a model entry.

Only one program can own the hidraw node: stop `msi-klc daemon` before starting OpenRGB.

## Protocol

[`KLC-PROTOCOL.md`](KLC-PROTOCOL.md) has the full write-up: transport, vendor command table,
per-key element encoding, effect programs, the brightness gate and the persistence model. One
warning worth repeating here: output-report command **`0x09` is save-to-flash**, not a refresh.
The command that shows the new colours is **`0x0D`**. In the firmware we disassembled, `0x09`
triggers a flash save, so tools that send it after every frame (msi-perkeyrgb does) may wear the
controller's flash.

## Power: USB autosuspend

The KLC polls USB every millisecond and keeps the xHCI awake, costing about 0.9 W at idle on the
MS-16V5. [`../suspend/klc-usb/`](../suspend/klc-usb/README.md) has a udev rule that lets it
autosuspend while leaving the lighting interface usable.

## Reverse-engineering tooling

The layout and model tables are read from your own MSI Center install, not maintained by hand.
They are interoperability facts and are tracked, one copy each, in `msi-klc/data/`, where
`msi-klc` embeds them at build time.

| File | What |
|---|---|
| `extract-msi-layouts.py` | Decompiled `MysticLight_AllDevice.dll` → `msi-klc/data/msi-layouts.json`: supported PIDs, keymaps (`GE73Keys` etc., key name → HID usage), and the six region groups (`Group1..6_Offset`) of the `0x0E` frame. |
| `extract-klc-models.py` | Decrypted SteelSeries per-model specs → `msi-klc/data/msi-klc-models.json`: USB id, colour scale and key coordinates for each KLC model. |
| `gen-openrgb-gs66.py` | `msi-layouts.json` → `openrgb-plugin/openrgb-gs66-arrays.h` (GS66 = `GE73Keys` without numpad). Fails on key names it cannot map to OpenRGB. |
| `steelseries-klc-findings.json` | Notes from the SteelSeries GG device database: KLC devices have no onboard profile storage. |
| `upstream/msi-perkeyrgb-fixes.patch` | Small patch for msi-perkeyrgb: GS66/GS76 model aliases and the Power key in its region table. |

### Regenerating the data

Layouts, from MSI Center's Mystic Light assembly (the Windows partition is fine):

```sh
DLL="/mnt/win/Program Files (x86)/MSI/MSI Center/Mystic Light/MysticLight_AllDevice.dll"
ilspycmd "$DLL" -o /tmp/mlad_src              # dotnet tool install -g ilspycmd
./extract-msi-layouts.py /tmp/mlad_src/MysticLight_AllDevice.decompiled.cs
./gen-openrgb-gs66.py
```

Models: MSI Center installs SteelSeries Engine's per-device specs (`.edevice` files, golisp
source). They are encrypted; decrypt them to `.lisp` files in `edevice-decrypted/` (git-ignored,
not shipped here; this repo does not include the decryption step), then:

```sh
./extract-klc-models.py edevice-decrypted/
```

The per-key laptop layout is shared across models: one `GE73Keys` map plus the six-group
partition covers the whole MSI SteelSeries per-key notebook family (controller PIDs `1122` and
`113A`).
