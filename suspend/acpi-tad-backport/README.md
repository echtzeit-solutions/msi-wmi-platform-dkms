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
| 0001 do not advertise update interrupts | The TAD never signals alarm expiry to the OS, but the RTC core believes update interrupts work and emulates them with alarms. `hwclock -r` (RTC_UIE_ON) on the TAD RTC then blocks forever, and after it is killed `rtc_timer_do_work` spins at 100 % CPU holding the RTC ops lock (seen on 2026-10-08 with the unpatched module; `rmmod` hangs in D state). Upstream candidate. |
| 0002 alarm_irq_enable disarms the wake timers | Without the op, the RTC core's "last alarm removed" path (alarmtimer cancelling its timer on resume) cannot disarm the AWAC, so it stays armed. |

Awake alarms (an alarm coming due while running) are still not reported, as upstream: the AWAC
GPE only fires as a wake event. Suspend wakeups and alarmtimer are unaffected.

```bash
sudo ./install.sh          # replaces the rtc-awac module, adds initcall_blacklist=cmos_init, reboot after
cat /sys/class/rtc/rtc0/name   # acpi-tad ... -> ACPI000E:00
sudo ./install.sh remove   # back to the in-tree acpi_tad and rtc_cmos (reboot)
```

Re-sync: `curl -o acpi_tad.c https://git.kernel.org/pub/scm/linux/kernel/git/torvalds/linux.git/plain/drivers/acpi/acpi_tad.c`,
then regenerate the patches and bump `PACKAGE_VERSION`. Drop this package on kernels that carry
it.
