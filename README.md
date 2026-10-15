# Linux on the MSI Stealth GS66 12UHS (MS-16V5) and the silicon it shares

Reverse-engineered Linux support for the MSI Stealth GS66 12UHS (board **MS-16V5**), with
the goal of making the hardware work at least as well as on Windows. Much of it is not
specific to this laptop. The fan and power control works on modern MSI notebooks in
general. The keyboard RGB covers the SteelSeries KLC controller used across MSI models. The
speaker amplifier work covers any Realtek RT13xx amp sitting behind a Realtek HDA codec
(other laptops and tablets). The suspend fixes apply to Alder Lake-P systems. Each component
says which machines it applies to and how to tell if yours is affected.

Verified on the GS66 12UHS (BIOS `E16V5IMS.10F`, EC `16V5EMS1.108`); other 12th-gen GS66
SKUs (12UGS, 12UE) share the board.

## What works

| Area | Component | Applies to | Status |
|---|---|---|---|
| Fan RPM, **fan curves**, **performance profiles**, **battery charge limit**, LEDs, webcam power switch | [`msi-wmi-platform/`](msi-wmi-platform/) DKMS driver | modern MSI notebooks (WMI v2) | ✅ (LEDs: verified on MS-16V5 only) |
| Custom fan curve at boot | [`fan-curve/`](fan-curve/) | any machine running the driver above | ✅ |
| **Per-key keyboard RGB**, brightness as a `kbd_backlight` LED | [`keyboard-rgb/`](keyboard-rgb/) (`msi-klc`, OpenRGB plugin) | MSI notebooks with a SteelSeries KLC (USB `1038:113a` and relatives) | ✅ |
| **Speakers** through the RT1316 smart amp, speaker protection | [`audio/`](audio/) | MS-16V5. RT13xx behind a Realtek HDA codec: needs a quirk entry | ⚠ experimental, Ubuntu 7.0 only for now |
| Suspend, lid wake | in-kernel s2idle, [`suspend/`](suspend/) | | ✅ |
| **S0ix** (low-power s2idle) | [`suspend/`](suspend/): i915-gmbus, acpi-tad-backport, hpet-halt, klc-usb | Alder Lake-P, Intel AWAC (`ACPI000E`) | ⚠ not reached reliably yet |
| Webcam, Wi-Fi, Bluetooth, touchpad | in-kernel | | ✅ |
| Fingerprint reader | | | ⏳ |

The full matrix, row by row, is in [`docs/hardware-support.md`](docs/hardware-support.md).

## Install

```bash
git clone https://github.com/echtzeit-solutions/msi-wmi-platform-dkms.git
cd msi-wmi-platform-dkms
./install.sh                 # lists the components that apply to this machine
sudo ./install.sh wmi        # the driver: start here
sudo ./install.sh fan-curve suspend        # more components, in the order given
sudo ./install.sh wmi --uninstall          # remove a component
```

`./install.sh --help` lists every component. Each component directory also has its own
`install.sh [--uninstall]` and a README with what it needs:

- **Driver (`wmi`)**: kernel ≥ 6.15 (developed on 7.0.x), `dkms` and the headers of the
  running kernel. With Secure Boot on, enroll the DKMS signing key (the installer explains how).
- **Audio and i915-gmbus**: these patch modules that are built from the kernel source, so for
  now they are packaged for Ubuntu's 7.0 `-generic` kernels (`linux-source-7.0.0`) only.
  Their READMEs explain how to apply the patches to your own kernel tree on other
  distributions.

**Conflict:** don't run this together with the out-of-tree
[msi-ec](https://github.com/BeardOverflow/msi-ec) driver. Both write the same EC registers
(shift mode, fan mode) and fight over them. The in-tree msi-ec (kernel ≥ 6.4) only sets
charge thresholds, but that overlaps too: pick one owner for the charge limit.

## Trying this on another machine

Your model does **not** need to be listed. The driver enables control features with the
same heuristic MSI Center uses. On other boards the sensors are safe, and a wrong
heuristic hit typically means a control that silently does nothing. If anything misbehaves:

- fan control: `echo 2 | sudo tee /sys/class/hwmon/hwmonX/pwm1_enable` gives the fans back
  to the EC with the factory curve; unloading the module does the same.
- keep the sensors but disable all control: `modprobe msi_wmi_platform disable_control=1`
  (make it permanent with an `options` line in `/etc/modprobe.d/`).
- worst case: `sudo ./install.sh wmi --uninstall` brings back the in-tree, read-only driver.

Please report success or failure (open an issue) with:
- the board name (`cat /sys/class/dmi/id/board_name`)
- the `dmesg | grep msi_wmi` lines, which include the EC firmware ID, how the model was
  matched and the `Get_Device(0x01)` presence bitmap
- which sysfs features appeared and which worked

For the keyboard, audio and suspend components, see the "applies to" and "am I affected"
sections in their READMEs.

## Layout

| Directory | Contents |
|---|---|
| [`msi-wmi-platform/`](msi-wmi-platform/) | DKMS kernel driver, generated from the mainline driver plus our patch series in `patches-upstream/` |
| [`fan-curve/`](fan-curve/) | Fan-curve service: script, config, systemd unit |
| [`keyboard-rgb/`](keyboard-rgb/) | `msi-klc` (Rust CLI and daemon), OpenRGB plugin, KLC protocol notes, layout extractors |
| [`audio/`](audio/) | RT1316 amp kernel patches (DKMS), SOF topology, speakersafetyd setup, PipeWire/WirePlumber config, RE notes and Rust tools (`rtk`) |
| [`suspend/`](suspend/) | S0ix fixes (i915 GMBUS, ACPI TAD RTC, HPET), KLC USB autosuspend, the `pmc_blockers` diagnostic |
| [`msi-center-manifest/`](msi-center-manifest/) | MSI Center feature manifest: decryptor plus a queryable census of how MSI gates features per model |
| [`docs/`](docs/) | Feature matrix, EC register maps, MSI Center architecture, upstream status ([index](docs/README.md)) |
| [`lib/`](lib/) | Shell helpers shared by the installers |

## Upstreaming

Everything here is meant to end up upstream: kernel patches go to mainline, keyboard support
goes to OpenRGB. [`docs/upstream-state.md`](docs/upstream-state.md) tracks each component's
target, patch location and status.

## AI-generated code

Much of this repository was written by AI coding assistants (Anthropic Claude via Claude
Code), directed and reviewed by the maintainer. That includes most of the reverse-engineering
analysis (done in Ghidra on the owner's own Windows driver binaries, so this is not a clean
room). Kernel patches carry `Assisted-by:` tags and a "Tool-generated content" note, following
the kernel's `Documentation/process/coding-assistants.rst` and `generated-content.rst`. The
human submitter adds the `Signed-off-by` only after review. Some upstreams, such as OpenRGB,
do not accept AI-generated contributions; see [`keyboard-rgb/OPENRGB-INTREE-GUIDE.md`](keyboard-rgb/OPENRGB-INTREE-GUIDE.md).

No vendor binaries are committed. Where tables were extracted from vendor software for
interoperability (keyboard layouts, PMC counter names), the extractor is in the repo next to
the table.

## License and disclaimer

Community project, not affiliated with MSI. It writes to the embedded controller and drives a
speaker amplifier; use at your own risk.

- Kernel code is GPL-2.0, per the SPDX header of each file. `msi-wmi-platform` is
  GPL-2.0-or-later, but it is combined with the GPL-2.0-only `firmware_attributes_class.h`;
  the `suspend/` modules are GPL-2.0-only.
- The OpenRGB plugin is GPL-2.0-or-later.
- The Rust userspace tools in `audio/` and `keyboard-rgb/msi-klc/` are `MIT OR Apache-2.0`;
  the license files are in those directories.
- Everything else (scripts, configs, docs) is GPL-2.0 ([`LICENSE`](LICENSE)).
