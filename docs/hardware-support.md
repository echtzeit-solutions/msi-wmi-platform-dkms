# Hardware support matrix

Reference machine: **MSI Stealth GS66 12UHS**, board **MS-16V5**, BIOS `E16V5IMS.10F`,
EC firmware `16V5EMS1.108`, kernel 7.0.x. Everything below was tested on that machine; the
"Applies to" column says which other machines and chips the same component should cover.

Legend: ✅ works · ⚠ partial / experimental / needs setup · ⏳ not supported yet · ➖ out of scope

## Platform: fans, profiles, battery, EC features

All of these come from the `msi-wmi-platform` DKMS driver (kernel ≥ 6.15). Control features
(fan curves, `platform_profile`, charge limit) are enabled by the same heuristic MSI Center
uses: MSI vendor, notebook/convertible chassis, WMI v2 and a Tigerlake-or-newer EC. Presence
features come from the firmware's `Get_Device(0x01)` bitmap. So "applies to" for these rows
means *modern MSI notebooks* in principle, but only the MS-16V5 has been verified.

| Feature | Status | Component | Applies to | Notes |
|---|---|---|---|---|
| Fan RPM | ✅ | `msi-wmi-platform/` | any MSI WMI notebook (also mainline, read-only) | hwmon `fanN_input`, RPM = 480000 / tach |
| Fan curves (CPU/GPU) | ✅ | `msi-wmi-platform/`, `fan-curve/` | modern MSI notebooks (heuristic) | hwmon `pwmN_enable` 1 = manual, 2 = EC auto + factory curve; the EC keeps a ~3000 RPM floor, see [`fan-curve-rpm.md`](fan-curve-rpm.md) |
| Performance profiles | ✅ | `msi-wmi-platform/` | modern MSI notebooks (heuristic) | `platform_profile`: low-power / balanced / balanced-performance / performance (EC shift mode 0xD2) |
| Battery charge limit | ✅ | `msi-wmi-platform/` | modern MSI notebooks (heuristic) | `charge_control_end_threshold` 10–100 %; the EC resumes charging below end − 10 % |
| Profile + fan state across suspend | ✅ | `msi-wmi-platform/` | same as above | deep S3 / hibernate reset the EC's shift mode, fan mode and curve tables; the driver re-applies them on firmware resume (s2idle keeps them) |
| Fan curve temperature tables on resume | ✅ | `msi-wmi-platform/` | same as above | both speed and temperature tables are restored, and restore failures are logged (patches 0014–0016) |
| Status LEDs: mic-mute, mute, USB backlight | ⚠ | `msi-wmi-platform/` | modern MSI notebooks (heuristic) | LED class devices; the EC bits are validated only on MS-16V5, where no physical LED has been seen yet for these three |
| Keyboard backlight enable | ✅ | `msi-wmi-platform/` | modern MSI notebooks (heuristic) | `msi::kbd_backlight`, on/off only (EC 0xEC bit 1). Colour and brightness belong to the RGB controller below |
| Webcam power switch | ✅ | `msi-wmi-platform/` | MSI notebooks with `Get_Device` webcam bit | `camera_power` cuts the camera's USB power (it de-enumerates) |
| debugfs EC access locked down | ⚠ | `msi-wmi-platform/` | all | debugfs writes are refused under kernel lockdown; the `-EPERM` path is not yet tested on hardware |
| Cooler boost | ➖ | — | — | EC 0x98 bit 7; not exposed as sysfs, reset on resume |
| Fn hotkeys | ⚠ | in-kernel `msi_wmi` | — | some keys unmapped; spurious WMI "Unknown event" messages |

## Keyboard RGB (SteelSeries KLC)

| Feature | Status | Component | Applies to | Notes |
|---|---|---|---|---|
| Per-key RGB, effects, brightness | ✅ | `keyboard-rgb/msi-klc` | MSI SteelSeries KLC per-key keyboards (GE73/GE66/GS66/GK70/GK80 …, ~40 USB PIDs from MSI Center's model table) | CLI over hidraw; RAM-only by default, flash writes need an explicit flag |
| Per-key RGB in OpenRGB | ✅ | `keyboard-rgb/openrgb-plugin` | GS66 KLC `1038:113a` | out-of-tree plugin, Direct mode; in-tree support is a small change described in `keyboard-rgb/OPENRGB-INTREE-GUIDE.md` |
| KLC USB autosuspend | ✅ | `suspend/klc-usb` | KLC `1038:113a` | udev rule; saves ~0.9 W at idle by stopping the 1 ms USB polling |

## Suspend

| Feature | Status | Component | Applies to | Notes |
|---|---|---|---|---|
| s2idle with lid-open wake | ✅ | `suspend/` | MS-16V5 | use s2idle; under deep S3 the EC does not wake on lid open |
| Hibernate / suspend-then-hibernate | ✅ | `suspend/` | any | needs swap ≥ RAM and a configured resume device; LUKS re-unlock works |
| S0ix (SLP_S0 during s2idle) | ⚠ | `suspend/i915-gmbus`, `suspend/acpi-tad-backport`, `suspend/hpet-halt`, `suspend/pmc-blockers` | Alder Lake-P (i915/HPET/PMC parts), ACPI TAD/AWAC machines (TAD part) | each fix removes one measured blocker; S0ix is still reached only intermittently, because PMC-internal requirements remain unmet. `pmc-blockers` is a diagnostic that names them |

## Audio

| Feature | Status | Component | Applies to | Notes |
|---|---|---|---|---|
| Speakers via the RT1316 smart amp | ⚠ experimental | `audio/rt1316-dkms`, `audio/speakersafetyd`, `audio/sof` | ALC274 + hidden RT1316 behind the codec's I2C master; quirk for SSID `1462:131e` (MS-16V5), `model=alc274-msi-rt1316` for other machines | builds only against Ubuntu's `linux-source-7.0.0` for now; speaker protection daemon with V/I sense |
| HDA codec / SOF | ✅ | in-kernel | — | `sof-hda-dsp` loads; without the RT1316 package the speakers stay as the firmware left them |

## Other devices

| Device | Status | Component | Notes |
|---|---|---|---|
| Webcam (Bison UVC `5986:2127`) | ✅ | in-kernel | stock UVC |
| Wi-Fi / Bluetooth (Intel AX211, BT `8087:0033`) | ✅ | in-kernel | iwlwifi / btusb |
| Trackpad (Synaptics I2C-HID) | ✅ | in-kernel | |
| Fingerprint reader (Synaptics `06cb:009b`) | ⏳ | — | not supported by this repo yet |
| dGPU (NVIDIA, RTD3) | ➖ | — | proprietary driver or nouveau |

## Where the details are

See [`README.md`](README.md) in this directory for the index of the reverse-engineering notes
behind these rows, and [`upstream-state.md`](upstream-state.md) for which parts are on their
way into mainline.
