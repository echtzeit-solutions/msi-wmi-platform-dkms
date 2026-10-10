# KLC: stop the RGB controller from keeping USB awake

**KLC** is the SteelSeries keyboard lighting controller (USB `1038:113a`, "SteelSeries KLC")
behind the MS-16V5's per-key RGB. It runs the lighting effects in its own firmware; SteelSeries
GG (Windows) or OpenRGB (Linux, interface 1.0 hidraw) only change them. Keystrokes do not go
through it: the keyboard itself is PS/2 (i8042).

It has two HID interfaces, each with a 1 ms interrupt-IN endpoint. Interface 1.1 is a generic
key device whose descriptor includes power/sleep keys, so udev tags it `power-switch`; logind
opens it (and stores the fd in PID 1) and kwin opens it through libinput. While it is open,
usbhid polls it every millisecond, the device has no remote wakeup (`bmAttributes 0x80`) and
`power/control` defaults to `on`, so it never autosuspends.

## Measured (2026-10-10, 7.3, quiet idle, screen on, wifi up, cable out)

| | package | PC2 | PC8 |
|---|---|---|---|
| KLC attached | 4.21 W | 62 % | 23 % |
| KLC detached (KLC and xHCI suspended) | 3.32 W | 52 % | 33 % |

PMC live status (PWRM+0x1c5c, sampled every 20 ms) with the KLC detached: `USB2PLL_OFF_STS`
0 -> 100 %, `XTAL_USB2PLL_OFF_STS` 0 -> 97 %, `xHCI_PG_STS` 0 -> 98 %, `xHCI0_D3_STS`
0 -> 100 %, `USB2_SUS_PG_Sys_REQ_STS` 0 -> 97 %, PCIe/USB3 PLLs off 88/89 -> 100 %.
The lighting animation itself costs the SoC nothing; the 0.9 W is the 1 ms USB polling.
LED power is outside RAPL and was not measured.

## Fix

`71-klc-no-input-poll.rules` drops the `power-switch` tag and makes libinput ignore the input
device, so nothing opens it, and sets `power/control=auto`. The device then autosuspends;
OpenRGB still works through interface 1.0's hidraw node, which resumes it on access.

```bash
sudo ./install.sh          # install + re-add the device
sudo ./install.sh remove
```

Check: `cat /sys/bus/usb/devices/3-4/power/runtime_status` should read `suspended` after a
few seconds with nothing using the lighting. Open question: whether the LEDs stay lit while
the KLC is suspended.

Found with `suspend/reboot-loop/s0ix-cycles` (`live=`, `usbunbind=`) and `quiet-sample.sh`.
