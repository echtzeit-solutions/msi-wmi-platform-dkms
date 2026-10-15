# msi-wmi-platform (DKMS build with generic MSI enablement)

DKMS build of the mainline `msi-wmi-platform` driver with the in-review
fan-curve / platform_profile / charge series applied, plus our follow-up series. Most of it is
generic to MSI notebooks with the WMI v2 interface; the MS-16V5 (GS66 Stealth 12UHS) is the
machine it was developed and tested on.

- **Generic control enablement** — control features (platform_profile, charge threshold, fan
  curves) are gated by `msi_control_supported()`, the same heuristic MSI Center's `IsSupport()`
  uses (MSI vendor + notebook/convertible chassis + WMI v2 + Tigerlake-or-newer EC flag), so
  they work on modern MSI notebooks with no per-model entry. The `model` table only carries fan
  count / TDP limits and `force_control`/`deny_control` overrides; `disable_control=1` turns
  control off. See `../docs/msi-center-architecture.md`.
- **Capability/feature architecture** — a runtime capability cache (`Get_Device(0x01)` presence
  bitmap) and a `msi_features[]` descriptor table (detect/setup/suspend/resume per feature),
  driven by a two-pass probe.
- **State restore on firmware resume** — deep S3 and hibernate reset the EC's shift mode, fan
  mode and all four fan-curve tables (speed and temperature breakpoints, per fan); s2idle keeps
  them. The driver snapshots them on suspend and, when `pm_resume_via_firmware()`, re-applies
  them on resume. A table or step that fails to restore is logged by name. No userspace resume
  hook is needed.
- **Status LEDs** — mic-mute, mute, keyboard-backlight enable and USB backlight as LED class
  devices (see "LEDs" below for how far that is validated).
- **Webcam power** — a `camera_power` attribute that cuts the integrated webcam's power at USB
  level, shown only when the firmware reports a webcam (`SupportedWebCam`).
- **debugfs lockdown** — the raw WMI/EC debugfs interface is refused under kernel lockdown.
- **MS-16V5 board quirk** — matched by EC firmware ID, so one `16V5` entry covers all
  `16V5EMS1.*` SKUs.

## Install

From the repository root:

```bash
sudo ./install.sh wmi
```

or directly, from this directory:

```bash
sudo ./install.sh              # build, install and load via DKMS
sudo ./install.sh --uninstall
```

### Manual DKMS

The version is `PACKAGE_VERSION` in `dkms.conf`:

```bash
VER=$(sed -n 's/^PACKAGE_VERSION="\(.*\)"/\1/p' dkms.conf)
sudo cp -r . /usr/src/msi-wmi-platform-dkms-$VER
sudo dkms add     -m msi-wmi-platform-dkms -v $VER
sudo dkms install -m msi-wmi-platform-dkms -v $VER --force
sudo modprobe -r msi_wmi_platform && sudo modprobe msi_wmi_platform
```

The module installs to `updates/dkms/` (overriding the in-tree module). DKMS signs it with your
MOK, so it loads under Secure Boot, and rebuilds it on kernel updates.
`firmware_attributes_class` is pulled in as a dependency.

## Usage

- **Fans:** `hwmon` device `msi_wmi_platform`. `pwmN_enable` = **1 manual** (user curve) /
  **2 auto** (EC control). Curve points: `pwmN_auto_pointM_temp` / `pwmN_auto_pointM_pwm`
  (pwm1 = CPU, pwm2 = GPU). The EC has a speed floor, so low setpoints do not scale linearly;
  measured setpoint → RPM is in [`../docs/fan-curve-rpm.md`](../docs/fan-curve-rpm.md).
- **Profiles:** `/sys/firmware/acpi/platform_profile`
  (low-power / balanced / balanced-performance / performance).
- **Battery:** `echo 80 | sudo tee /sys/class/power_supply/BAT*/charge_control_end_threshold`
  (10–100 %; the hardware resumes charging below end − 10 %).
- **Webcam power** (only present if the firmware reports a webcam):
  ```bash
  cat /sys/bus/wmi/devices/ABBC0F6E-8EA1-11D1-00A0-C90629100000*/camera_power
  echo 0 | sudo tee /sys/bus/wmi/devices/ABBC0F6E-8EA1-11D1-00A0-C90629100000*/camera_power
  ```
  `0` powers the camera off; it disappears from the USB bus until set back to `1`.

### LEDs

```bash
ls /sys/class/leds/ | grep -E 'platform::(mic)?mute|msi::'
echo 1 | sudo tee /sys/class/leds/platform::micmute/brightness
echo 128 | sudo tee /sys/class/leds/msi::usb_backlight/brightness   # 0..255
```

| LED | EC | Notes |
|---|---|---|
| `platform::micmute` | `0x2c` bit 0 | default trigger `audio-micmute` |
| `platform::mute` | `0x2d` bit 0 | |
| `msi::kbd_backlight` | `0xec` bit 1 | keyboard backlight on/off only, not the per-key RGB (that is `../keyboard-rgb/`) |
| `msi::usb_backlight` | `0xdb` byte | 0..255 |

Current behaviour: the LEDs are registered on every machine that passes the control heuristic
above, but the EC addresses and bits were only checked on the MS-16V5. Other MSI models may lack
an indicator or use different bits; a per-model presence list is planned. If you try them on
another model, please report which LEDs work, with your model name, the driver's probe messages
(`sudo dmesg | grep -i msi`, which include the EC firmware ID) and what each LED did.

## Single source of truth

`msi-wmi-platform.c` is **generated**, not hand-edited:

```
base.c  +  patches-upstream/00NN-*.patch   --( ./regen.sh )-->  msi-wmi-platform.c
```

`base.c` is Antheas Kapenekakis's in-review v1 series applied on mainline v7.0;
`patches-upstream/00NN-*.patch` is our follow-up series, the **same code** that is built here
and sent to LKML, so "tested" equals "submitted". `make verify` fails if the committed `.c` has
drifted from `base.c` + the patches. To change the driver, edit a patch (or add one) and run
`./regen.sh`; never edit the `.c`. Series contents, submission plan and the rebase workflow:
`patches-upstream/NOTES.md`. Attribution follows `Documentation/process/coding-assistants.rst`.

Package files: `base.c` + `patches-upstream/` (source), `msi-wmi-platform.c` (generated build
artifact), `firmware_attributes_class.h` (vendored kernel header), `regen.sh`, `Makefile`,
`dkms.conf`, `install.sh`.
