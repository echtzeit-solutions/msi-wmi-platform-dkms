# Feature catalog — MSI MS-16V5

The features the firmware exposes to query or control, mapped to (a) the WMI/EC access
primitive and (b) the Linux interface that carries it. Built by cross-referencing the DSDT,
msi-ec, MSI Center RE and the EC firmware dispatch. Measured on BIOS `E16V5IMS.10F`, EC firmware
`16V5EMS1.108`. For the user-facing status of each feature see `hardware-support.md`.

## Host ↔ EC interfaces
1. **Standard ACPI EC** (ports 0x62/0x66) — named fields in the DSDT (`capability-map.md`).
2. **Generic index/data mailbox = I/O ports 0x360 (index) / 0x361 (data)** — DSDT `WMIO`
   region; `WMRD(addr)->val`, `WMWT(addr,val)`. Exposes the *entire* EC RAM byte-wise.
3. **WMI method interface** — GUID **`ABBC0F6E-8EA1-11D1-00A0-C90629100000`** (`MSI_ACPI`,
   bound by `msi-wmi-platform`). `05901221-…` is only the generic Binary-MOF blob (wmi-bmof),
   not the method interface. The ACPI-level `WMAM` (EC.SCM0) takes a **32-byte command
   buffer** `{IPAR selector, BS00..BS31 payload}`; MSI's `MSIWMIACPI2` wraps it as
   `InvokeWmiMethod(Methods, selector, data[])`.

## WMI method domains (from MSIWMIACPI2 `Methods` enum — MSI's own names)
Get/Set pairs for each domain:
`WMI`, `EC`, `BIOS`, `SMBUS`, **MasterBattery**, **SlaveBattery**, **Temperature**,
**Thermal**, **Fan**, **Device**, **Power**, **Debug**, **AP**, **Data**, **Package**.
Each domain takes a **selector byte** (2nd argument) + payload. `Debug` and `AP` are not
surfaced in the MSI Center UI.

## Features → EC register → Linux interface
"Driver" = implemented in `msi-wmi-platform` (patch numbers refer to
`msi-wmi-platform/patches-upstream/`; "base" = the in-review upstream series the driver is
built on).

| Feature | Access | Linux interface | State |
|---|---|---|---|
| Fan RPM (CPU/GPU) | Get_Fan; RPM = 480000 / tach | hwmon `fanN_input` | driver (mainline) |
| CPU/GPU temp | EC 0x68 / 0x80 (`SYST`) | hwmon `tempN_input` | not exposed |
| Fan curves (7-pt speed + temp tables) | Get/Set_Fan (speed), Get/Set_Temperature (temp); EC 0x6A/0x72 (CPU), 0x82/0x8A (GPU) | hwmon `pwmN_auto_point*` | driver (base); temp tables restored on resume (0014–0015) |
| Fan mode (auto/silent/advanced) | EC 0xD4; AP fan-table enable bit | hwmon `pwmN_enable` | driver (base) |
| Shift / perf mode | EC 0xD2 (`&0xC3 \| 0x80 \| 0x40` + mode) | `platform_profile` | driver (base); re-applied on resume (0002) |
| Super-battery | EC 0xEB (`PSNM`) | follows the eco shift mode | implicit via `platform_profile` |
| Battery charge threshold | EC 0xD7 (`percent \| 0x80`) | power_supply `charge_control_end_threshold` | driver (base) |
| Mic-mute / mute LED | EC 0x2C / 0x2D | leds `platform::micmute` / `platform::mute` | driver (0011) |
| USB backlight | EC 0xDB (byte) | leds `msi::usb_backlight` | driver (0011) |
| Keyboard backlight enable | EC 0xEC.1 (`KBBL`) | leds `msi::kbd_backlight` | driver (0011); per-key RGB is the USB-HID KLC (`keyboard-rgb/`) |
| Webcam power | EC 0x2E.1 (`CAML`) | `camera_power` sysfs attribute | driver (0012), gated on the `Get_Device` webcam bit |
| Raw EC / WMI access | all Set_* methods | debugfs | driver (base); refused under kernel lockdown (0013) |
| Cooler Boost | EC 0x98 bit7 | — | not exposed |
| Fn/Win swap | EC 0xE8 bit4 | — | not exposed |

## The WMAM dispatch (from the DSDT, verified live with acpi_call)
Path: `\_SB.PC00.LPCB.EC.SCM0.WMAM(Arg0=inst, Arg1=cmd, Arg2=32B buf{IPAR,BS00..BS30})` →
returns 32B `BFL0{BL00=status, BL01..=data}`. Callable via acpi_call (cmd 3 returns the EC
version `16V5EMS1.108`). It is a **generic EC-RAM access ABI**, not secret per-feature logic:

| Arg1 | Function |
|---|---|
| 0x01/0x02 | buffer echo / init (return BFL0) |
| 0x03 | firmware info: EC 0x37 + 0xA0–0xBB (version string) |
| 0x04 | ping (return 1) |
| 0x05 / 0x06 | **read / write** EC page 0xE0–0xFF (IPAR = sub-block) |
| 0x07 / 0x08 | read / write EC page 0x00–0x26 |
| 0x09–0x1A | read/write further pages + semantic groups (temps 0x68/0x80; Fn/superbatt/kbd 0xE8/0xEB/0xEC; fan 0xD4–0xDF; etc.) |
| **0x1B** | **read ANY EC addr** (BL01 = WMRD(IPAR)) |
| **0x1C** | **write ANY EC addr** (WMWT(IPAR, BS00)) |
| 0x1D | interface version (BL01=MAJR, BL02=MINR) |

The full extraction was made from a local DSDT dump and is not in this repo; reproduce it with
`acpidump`/`iasl -d` and read the `WMAM` method under the EC device.

**Consequence:** the host-accessible feature surface is the 256-byte EC RAM (IPAR is 8-bit).
There are no hidden WMI-only domains; "hidden" features are EC bytes nobody uses
(`ec-ram-map.md`) and EC-internal XRAM 0xF000+ (RE only).

## Not surfaced anywhere yet
- The `Get_Debug`/`Set_Debug` and `Get_AP`/`Set_AP` selectors beyond the fan-table bit.
- The EC firmware's serial debug monitor (strings `<01>IDATA <02>ECRAM <03>GPIO <04>KBC
  <05>ESB`): a built-in diagnostic console.
- EC-RAM fields present in the DSDT but never touched by MSI Center, e.g. USB power-share at
  0xBF and keyboard backlight levels at 0xD3 (see `register-consistency.md`).
