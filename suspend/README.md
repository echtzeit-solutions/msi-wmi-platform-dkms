# Suspend: s2idle, S0ix and hibernate

Fixes and diagnostics for Modern Standby (s2idle / S0ix) found on the MSI Stealth GS66 12UHS
(MS-16V5, Alder Lake-P). Most of them are about the chip or the firmware, not the MSI board, and
each one says what it applies to and how to tell whether your machine needs it.

## Status on the MS-16V5

Honest summary, as of October 2026:

- s2idle works: the package reaches PC10 for the whole sleep and lid-open wakes the machine.
- **S0ix (SLP_S0) is not reached reliably yet.** On a stock kernel it was never reached in normal
  use (`slp_s0_residency_usec` stayed 0). The fixes below each remove a measured S0ix blocker.
  With them, S0ix has been reached in controlled test runs (for example 12 of 12 suspend cycles
  as long as nothing had probed the GMBUS adapters since boot, and 33.8 s of a 40 s s2idle with
  the TAD as the wake source), but not yet shown to hold over everyday suspends (lid close, long
  sleeps, suspend-then-hibernate). Earlier successes were intermittent.
- Open problem: on some boots three PMC-internal S0ix requirements (two clock-partition bits and
  an ARC-idle bit) stay unmet, and the cause is not known.
- Battery drain in s2idle has not been measured against deep S3 yet.

Check S0ix yourself:

```bash
sudo cat /sys/kernel/debug/pmc_core/slp_s0_residency_usec   # note the value
systemctl suspend                                            # sleep a minute or two, wake
sudo cat /sys/kernel/debug/pmc_core/slp_s0_residency_usec   # larger: S0ix was reached
```

If it does not grow, `pmc-blockers` (Alder Lake-P) names what blocked it.

## s2idle, not deep S3

The MS-16V5 is validated for **s2idle**. With deep S3 (`mem_sleep_default=deep`) the EC does not
arm the lid-open wake and only the power button wakes the machine (the firmware's `_WAK` path
and the EC arm lid wake in s2idle only). Keep `mem_sleep` at s2idle:

```bash
cat /sys/power/mem_sleep      # the [bracketed] one is active
```

If it says `[deep]`, remove `mem_sleep_default=deep` from the kernel command line.

## suspend-then-hibernate (optional)

Light sleep first (instant resume, lid wake), then hibernate after a delay (no drain). Needs
working hibernate (swap at least as large as RAM, resume device configured; an encrypted disk
asks for its passphrase again on resume).

```bash
sudo mkdir -p /etc/systemd/sleep.conf.d
sudo cp sleep.conf.example /etc/systemd/sleep.conf.d/10-suspend-then-hibernate.conf  # adjust the delay
systemctl hibernate                # test one hibernate/resume cycle first
systemctl suspend-then-hibernate   # then use it, or wire it to the lid
```

**Warning:** suspend-then-hibernate wakes through a kernel alarmtimer, which arms the alarm of
`rtc0`. On machines where firmware disables the CMOS RTC and provides an ACPI Time and Alarm
Device instead, `rtc0` is still the CMOS RTC, and an armed CMOS alarm was measured to block S0ix
on the MS-16V5 (not on every boot; see the caveat there). `acpi-tad-backport` makes the TAD
`rtc0`. KDE PowerDevil's wake timers have the same effect.

## Components

User-facing fixes:

| component | fixes | applies to | how to tell if you're affected |
|---|---|---|---|
| [`i915-gmbus`](i915-gmbus/) | a userspace EDID probe on an unused `i915 gmbus` i2c adapter blocks S0ix until reboot | Intel iGPU with ICP+ PCH, GMBUS pins without an HDMI connector (patch 0001: Alder Lake-P) | `grep -H . /sys/bus/i2c/devices/*/name \| grep 'i915 gmbus'` lists adapters; `pmc-blockers` shows `PCH_UNIT_NOT_IDLE` |
| [`hpet-halt`](hpet-halt/) | the firmware leaves the HPET counter running after the kernel stops using it; ITSS keeps its clock requested | Intel CPUs whose kernel says "HPET dysfunctional in PC10" (tested: Alder Lake-P) | that `dmesg` line, then the module's "stopped (load ...)" message |
| [`klc-usb`](klc-usb/) | the SteelSeries KLC RGB controller never autosuspends; 1 ms USB polling costs ~0.9 W at idle | any machine with USB `1038:113a` | `lsusb -d 1038:113a`; its `power/runtime_status` stays `active` |
| [`acpi-tad-backport`](acpi-tad-backport/) | the CMOS RTC is `rtc0` although firmware disabled it; the TAD becomes `rtc0` | ACPI `ACPI000E` present, `PNP0B00` disabled; 7.0 kernels only | `cat /sys/bus/acpi/devices/PNP0B00:00/status` is 0 while `cat /sys/class/rtc/rtc0/name` says `rtc_cmos` |

Diagnostics:

| component | does | applies to |
|---|---|---|
| [`pmc-blockers`](pmc-blockers/) | debugfs counters naming what kept the PCH out of S0ix during the last suspend, plus the PMC firmware trace | Alder Lake-P (CPU model 0x9A, PCI `8086:51ef`) |

### Install

Each component has its own `install.sh` (`install-dkms.sh` for i915-gmbus) taking
`--uninstall`, and the top-level installer runs them by name and lists the ones that match your
hardware:

```bash
sudo ../install.sh                          # what applies here
sudo ../install.sh i915-gmbus hpet-halt klc-usb acpi-tad
sudo ../install.sh acpi-tad --uninstall
```

Order: `i915-gmbus` (rebuilds the initramfs), `hpet-halt`, `klc-usb`, then `acpi-tad-backport`
(changes the kernel command line), then reboot once. Install `pmc-blockers` when you want to
see what still blocks S0ix.

### Upstream status

| component | upstream |
|---|---|
| i915-gmbus | two patches for drm/i915 (`i915-gmbus/000[12]-*.patch`), not sent yet |
| acpi-tad-backport | four RTC fixes for `acpi_tad` with a cover letter in `acpi-tad-backport/upstream/`, not sent yet; the report on x86 registering the disabled CMOS RTC is a draft on hold |
| hpet-halt | the real fix belongs in `arch/x86/kernel/hpet.c` (stop the counter where PC10 force-disables the HPET); no patch yet |
| klc-usb | udev rule; the cause inside usbhid is not pinned down, nothing to send yet |
| pmc-blockers | belongs in `drivers/platform/x86/intel/pmc/` as an ADL-P debugfs file; not sent |

The test harness used to find these (suspend cycling, PMC register sampling, the Windows
comparison runs) is personal lab tooling and not published.

## Other s2idle drain knobs (optional)

- **PCIe ASPM** is disabled by the FADT on this board; only `pcie_aspm=force` re-enables OS
  control (small stability risk, and it did not help S0ix here). NVMe L1 is already enabled by
  the firmware.
- **RGB keyboard** stays lit in s2idle; blank it on suspend (see `../keyboard-rgb/`).
- **`msi_wmi` "Unknown event" spam** can cause wakeups; unbind the legacy hotkey driver if unused.
- `powertop --auto-tune` / TLP enable USB autosuspend and runtime PM (watch out for USB input
  devices).
