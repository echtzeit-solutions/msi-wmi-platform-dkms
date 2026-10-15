# acpi-tad-backport: use the ACPI Time and Alarm Device as rtc0 (7.0 kernels)

## Applies to

Machines whose firmware exposes an ACPI Time and Alarm Device (AWAC, `ACPI000E`) and disables
the legacy CMOS RTC (`PNP0B00`). That is chipset firmware, common on Intel platforms since
Cannon Lake, not an MSI-specific detail. Check:

```bash
ls /sys/bus/acpi/devices/ | grep ACPI000E          # the TAD exists
cat /sys/bus/acpi/devices/PNP0B00:00/status        # 0 (or no such device): firmware disabled the CMOS RTC
cat /sys/class/rtc/rtc0/name                        # rtc_cmos ... : Linux registered it anyway
```

The installer refuses to run without `ACPI000E`.

## Why

On such machines x86 Linux registers `rtc_cmos` regardless (`add_rtc_cmos()` falls back to a
platform device, and the FADT does not set `ACPI_FADT_NO_CMOS_RTC`), so the CMOS RTC becomes
`rtc0`. Windows uses the TAD instead. Everything that sets a wake alarm goes through `rtc0`:

- `rtcwake`;
- the kernel's alarmtimer at every suspend while a `CLOCK_*_ALARM` timer is pending, which is
  what systemd `suspend-then-hibernate` and KDE PowerDevil use.

`rtc_cmos` then arms the CMOS alarm and enables the ACPI RTC fixed wake event. On the MS-16V5
(Alder Lake-P, BIOS E16V5IMS.10F) this was measured to keep s2idle out of S0ix: the PCH keeps
clock partition 2 (AON3) requested, LPM clock-source status bits 1 and 9 stay 0, and SLP_S0#
never asserts. 40 s s2idle, LPS0 window, `pmc_core` residency and the BTC counters from
`../pmc-blockers`:

| wake source | CLKPART2 blocked | S0i3.0 |
|---|---|---|
| CMOS RTC alarm (rtcwake) | 31-32 s (100 %) | 0 |
| TAD timer, CMOS alarm not armed | 0.38 s | 33.8 s |
| TAD timer, CMOS alarm also armed for later | 31 s | 0 |
| CMOS alarm, AIE and RTC_EN cleared after alarmtimer armed it | 0.37 s | 34.0 s |

Clearing only AIE was not enough; disabling the ACPI RTC event as well was.

**Caveat:** a later run reached S0ix with the CMOS alarm armed, so the alarm is not a blocker on
every boot. The S0ix failures on this machine turned out to have several causes (see
`../README.md`), and which of them the table above caught is not settled. Using the TAD as
`rtc0` is still what the firmware asks for, and it takes the CMOS alarm out of the picture.

## What it does

Mainline `acpi_tad` (upstream commit `a3df8bbe0a70`, "ACPI: TAD: Add locking around AML
evaluations") registers an RTC class device on the TAD, with alarms on the AC/DC wake timers
(Rafael J. Wysocki, 2026). The source builds unchanged against 7.0. Installed through DKMS into
`updates/`, it overrides the in-tree `acpi_tad`. With `initcall_blacklist=cmos_init` on the
kernel command line, `rtc_cmos` (built in) never probes and the TAD becomes `rtc0`, used by
alarmtimer, `rtcwake`, `hwclock` and the kernel's NTP RTC sync. The boot-time clock still comes
from the CMOS through the x86 persistent clock.

| function | ACPI |
|---|---|
| time | `_GRT` / `_SRT` (the same CMOS clock, UTC as before) |
| alarm | `_STV` on the AC and DC wake timers, seconds from now |
| alarm while awake | delayed work at the alarm time (patch 0003) |

`acpi_tad.c` is the upstream file verbatim. Local patches, applied by DKMS:

| patch | why |
|---|---|
| 0001 do not advertise update interrupts | The RTC core sets `RTC_FEATURE_UPDATE_INTERRUPT` for every RTC and emulates update interrupts with alarms. The TAD has no update interrupt and upstream never reports alarm expiry, so `hwclock -r` (RTC_UIE_ON) blocks forever, and after it is killed `rtc_timer_do_work` spins at 100 % CPU holding the ops lock (`rmmod` then hangs in D state). No `_GCP` bit describes runtime events, so this is wrong for every TAD. Also sets `RTC_FEATURE_ALARM_WAKEUP_ONLY`, which is what upstream's alarms are. |
| 0002 alarm_irq_enable disarms the wake timers | Without the op, the RTC core's "last alarm removed" path (alarmtimer cancelling its timer on resume) cannot disarm the TAD, which stays armed and can wake the system later. |
| 0003 report alarms that expire while running | The TAD GPE fires only as a wake event (measured on MS-16V5: no GPE 0x72 in S0), so a delayed work item at the alarm time calls `rtc_update_irq()`. `Notify(TAD, 0x02)`, if the firmware sends it, triggers it early. After a wake from s2idle the work is overdue and reports the alarm right after resume. Drops `ALARM_WAKEUP_ONLY` again. |
| 0004 keep the alarm time across set_time | `_STV` takes seconds from now, so after `_SRT` (hwclock, the 11-minute NTP RTC sync) a pending alarm would shift by the clock correction. Reprograms it at its absolute time, or reports it if it is due under the new time. |
| 0005 (7.0 only, not for upstream) install the SystemCMOS handler | The TAD's `_GRT`/`_SRT` access the CMOS through a SystemCMOS region. Without `rtc_cmos` that handler was missing on 7.0 ("No handler for Region [RTCM]", `rtc0` I/O errors, `hctosys` failed). From 7.1, `drivers/acpi/x86/cmos_rtc.c` installs it for ACPI000E itself. |

Neither upstream nor this handles the expired-timer wake policy (`_STP`) on the RTC path; both
arm the AC and DC timers to the same value.

## Install

```bash
sudo ./install.sh              # or from the repo root: sudo ./install.sh acpi-tad
# reboot
cat /sys/class/rtc/rtc0/name   # acpi-tad ACPI000E:00
sudo hwclock -r                # returns at once
```

The installer adds `initcall_blacklist=cmos_init` with the distro tool (grubby, kernelstub, or
`/etc/default/grub` + grub-mkconfig) and rebuilds the initramfs. It also removes `rtc-awac`, the
standalone driver this package replaced, if an earlier version of this repo installed it.

## Uninstall

```bash
sudo ./install.sh --uninstall  # removes the DKMS module and the kernel parameter; reboot
```

## Kernels other than 7.0

`dkms.conf` has `BUILD_EXCLUSIVE_KERNEL="^7\.0\."`, so DKMS builds this only for 7.0 kernels and
silently skips others, and the kernel parameter stays on every boot entry. What you get then
depends on the kernel's own `acpi_tad`:

- **7.1 and later:** the in-tree `acpi_tad` registers the RTC class device itself (the RTC
  interface landed for v7.1; alarm support followed later; this was not re-checked against a
  7.1 tree here, so check that your kernel's `acpi_tad` registers an RTC). It lacks patches
  0001-0004 unless they were merged, so expect the `hwclock -r` hang and the other problems in
  the table above.
- **Before 7.0:** the in-tree `acpi_tad` has no RTC class device. With `rtc_cmos` blacklisted
  there is **no RTC at all**: no `hwclock`, no `rtcwake`, and alarmtimer cannot wake the
  machine, so suspend-then-hibernate never hibernates.

Before booting a non-7.0 kernel for good, run `sudo ./install.sh --uninstall` or remove
`initcall_blacklist=cmos_init` from that boot entry.

## Upstream

`upstream/` holds the four RTC fixes as a series for linux-acpi (`0000-cover-letter.patch` to
`0004-*`, not sent yet; the cover letter still has a test TODO) and a draft report,
`rfc-x86-rtc-cmos-alarm-s0ix.txt`, about x86 registering the CMOS RTC when the firmware disables
it. The report is on hold because of the caveat above. Directions it proposes: don't register
the fallback CMOS RTC when PNP0B0x is described but disabled and an enabled ACPI000E exists; or
let alarmtimer prefer the TAD; or keep the ACPI RTC event disabled across s2idle when another
wake source is armed.

Re-sync: `curl -o acpi_tad.c https://git.kernel.org/pub/scm/linux/kernel/git/torvalds/linux.git/plain/drivers/acpi/acpi_tad.c`,
then regenerate the patches and bump `PACKAGE_VERSION`. Drop this package on kernels that carry
the fixes.
