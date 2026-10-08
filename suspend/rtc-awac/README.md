# rtc_awac: use the ACPI AWAC instead of the CMOS RTC (S0ix blocker)

On the MS-16V5 (BIOS E16V5IMS.10F) an **armed CMOS RTC alarm keeps s2idle out of S0ix**. With the
alarm armed, the PCH keeps the AON3 clock partition requested (LPM clock-source bits 1 and 9) and
the PMC never asserts SLP_S0#. `rtc_cmos` enables the ACPI RTC fixed wake event for an armed alarm,
and that combination is the blocker.

Who arms it:
- `rtcwake`
- the kernel's alarmtimer at every suspend whenever a `CLOCK_*_ALARM` timer is pending (systemd
  `suspend-then-hibernate`, KDE PowerDevil)

So on Linux S0ix was blocked almost always.

The firmware already says not to use it: the legacy RTC (PNP0B00) has `_STA` = 0, and the AWAC
Time and Alarm Device (ACPI000E) is enabled; Windows uses that one. x86 Linux registers `rtc_cmos`
regardless.

This module registers an RTC class device on the AWAC:

| function | ACPI |
|---|---|
| time | `_GRT` / `_SRT` (the same CMOS clock, in UTC as before) |
| alarm | `_STV` on the AC and DC wake timers (PWRM 0x1800/0x1804), seconds from now |
| alarm while awake | delayed work at the alarm time (the AWAC GPE 0x72 only fires as a wake event); `Notify(AWAC, 2)` is handled too |

`install.sh` also adds `initcall_blacklist=cmos_init` to the kernel command line, so `rtc_cmos`
(built in) never probes. `rtc-awac` then becomes `rtc0`, the RTC that alarmtimer, `rtcwake`,
`hwclock` and the kernel's NTP RTC sync use. The boot-time clock still comes from the CMOS via the
x86 persistent clock.

Measured (40 s s2idle, LPS0 window, before this module):

| wake source | CLKPART2 blocked | S0i3.0 |
|---|---|---|
| CMOS RTC alarm (rtcwake) | 31-32 s (100 %) | 0 |
| AWAC timer, CMOS alarm off | 0.38 s | 33.8 s |
| AWAC timer, CMOS alarm also armed for later | 31 s | 0 |

## Install

```bash
sudo ./install.sh          # DKMS + /etc/modules-load.d/rtc-awac.conf + kernel parameter, then reboot
cat /sys/class/rtc/rtc0/name   # rtc-awac
sudo ./install.sh remove   # back to rtc_cmos (reboot)
```

Upstream, x86 should not register the CMOS RTC platform device when ACPI disables PNP0B00 and an
ACPI000E device is present, and `acpi_tad` could register this RTC class device itself.
