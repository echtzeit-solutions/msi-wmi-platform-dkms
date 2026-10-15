# KLC: stop the RGB controller from keeping USB awake

**KLC** is the SteelSeries keyboard lighting controller (USB `1038:113a`, "SteelSeries KLC")
behind the MS-16V5's per-key RGB. It runs the lighting effects in its own firmware; SteelSeries
GG (Windows) or OpenRGB (Linux, interface 1.0 hidraw) only change them. Keystrokes do not go
through it: the keyboard itself is PS/2 (i8042).

Applies to any machine with this controller (`lsusb -d 1038:113a`), which MSI uses for per-key
RGB on several models. Measured and tested on the MS-16V5 only.

It has two HID interfaces, each with a 1 ms interrupt-IN endpoint. Interface 1.1 is a generic
key device whose descriptor includes power/sleep keys (udev tags it `power-switch`, logind and
kwin open it). The device has no remote wakeup (`bmAttributes 0x80`) and `power/control`
defaults to `on`, so it never autosuspends and the xHCI polls it every millisecond.

Setting `control=auto` is not enough: on 7.0, with no process holding any of its nodes, with
the input device's `inhibited=1`, and with usbhid unbound from interface 1.0, it stayed
`active`. Only unbinding usbhid from interface 1.1 lets it suspend (cause inside usbhid not
pinned down; a stuck pressed-key state is a candidate).

## Measured (MS-16V5, 7.3, quiet idle, screen on, wifi up, cable out)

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

`71-klc-no-input-poll.rules` unbinds usbhid from interface 1.1 whenever it binds, and sets
`power/control=auto`. The device then autosuspends. Interface 1.0 (hidraw/hiddev) stays bound,
so OpenRGB still works and resumes the device on access. The KLC's key interface is gone; it
never produced keystrokes on this machine (the keyboard is PS/2).

```bash
sudo ./install.sh              # install the rule and apply it to the present device
sudo ./install.sh --uninstall  # remove it, rebind interface 1.1, power/control back to on
```

Check, with nothing using the lighting:

```bash
for d in /sys/bus/usb/devices/*; do
    [ "$(cat $d/idVendor 2>/dev/null):$(cat $d/idProduct 2>/dev/null)" = 1038:113a ] &&
        cat $d/power/runtime_status      # suspended after a few seconds
done
```

Open question: whether the LEDs stay lit while the KLC is suspended.
