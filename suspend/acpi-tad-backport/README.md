# acpi-tad-backport: mainline ACPI TAD driver with RTC class device, for 7.0

Mainline `acpi_tad` (upstream commit `a3df8bbe0a70`, "ACPI: TAD: Add locking around AML
evaluations") registers an RTC class device on the ACPI Time and Alarm Device (AWAC, ACPI000E),
with alarm support on the AC/DC wake timers (Rafael J. Wysocki, 2026; the RTC class interface is
in v7.1, alarm support came later). The source builds unchanged against 7.0. Installed through
DKMS into `updates/`, it overrides the in-tree `acpi_tad`. With `initcall_blacklist=cmos_init`
the TAD becomes `rtc0`, so alarmtimer, rtcwake and hwclock never arm the CMOS RTC alarm, which on
MS-16V5 blocks S0ix (see `../rtc-awac/README.md` for the measurements).

`acpi_tad.c` is the upstream file verbatim. Local patches (applied by DKMS):

| patch | why |
|---|---|
| 0001 do not advertise update interrupts | The RTC core sets `RTC_FEATURE_UPDATE_INTERRUPT` for every RTC and emulates update interrupts with alarms. The TAD has no update interrupt and upstream never reports alarm expiry, so `hwclock -r` (RTC_UIE_ON) blocks forever, and after it is killed `rtc_timer_do_work` spins at 100 % CPU holding the ops lock (seen 2026-10-08; `rmmod` hung in D state). This is not hardware-gated: no `_GCP` bit describes runtime events, so it is wrong for every TAD. Also sets `RTC_FEATURE_ALARM_WAKEUP_ONLY`, which is what upstream's alarms are. |
| 0002 alarm_irq_enable disarms the wake timers | Without the op, the RTC core's "last alarm removed" path (alarmtimer cancelling its timer on resume) cannot disarm the AWAC, which stays armed and can wake the system later. |
| 0003 report alarms that expire while running | The AWAC GPE fires only as a wake event (measured on MS-16V5: no GPE 0x72 in S0), so a delayed work item at the alarm time calls `rtc_update_irq()`. `Notify(TAD, 0x02)` (system notify, if the firmware sends it from the GPE method) triggers it early. After a wake from s2idle the work is overdue and reports the alarm right after resume. Drops `ALARM_WAKEUP_ONLY` again. |
| 0004 keep the alarm time across set_time | `_STV` takes seconds from now, so after `_SRT` (hwclock, the kernel's 11-minute NTP RTC sync) a pending alarm would shift by the clock correction. Reprograms it at its absolute time, or reports it if it is due under the new time. |
| 0005 (7.0 only, not for upstream) install the SystemCMOS handler | The AWAC's `_GRT`/`_SRT` access the CMOS through a SystemCMOS region. 7.0 installs that handler only for the CMOS RTC device, which is disabled here, so with `rtc_cmos` kept out every TAD access failed ("No handler for Region [RTCM]", `rtc0` I/O errors, `hctosys` failed). From 7.1, `drivers/acpi/x86/cmos_rtc.c` does it for ACPI000E itself. |

Neither upstream nor this handles the expired-timer wake policy (`_STP`) on the RTC path; both arm
the AC and DC timers to the same value.

```bash
sudo ./install.sh          # replaces the rtc-awac module, adds initcall_blacklist=cmos_init, reboot after
cat /sys/class/rtc/rtc0/name   # acpi-tad ... -> ACPI000E:00
sudo ./install.sh remove   # back to the in-tree acpi_tad and rtc_cmos (reboot)
```

Re-sync: `curl -o acpi_tad.c https://git.kernel.org/pub/scm/linux/kernel/git/torvalds/linux.git/plain/drivers/acpi/acpi_tad.c`,
then regenerate the patches and bump `PACKAGE_VERSION`. Drop this package on kernels that carry
it.
