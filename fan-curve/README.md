# Fan curve for msi-wmi-platform

The `msi-wmi-platform` driver exposes the EC's own fan curve through hwmon: `pwm1` (CPU fan),
`pwm2` (GPU fan), six `pwmN_auto_pointM_temp` / `pwmN_auto_pointM_pwm` points each, and
`pwmN_enable` (1 = your curve, 2 = EC automatic). The curve is written once and the EC runs it;
there is no polling daemon. Don't use lm-sensors `fancontrol` here: it rewrites `pwm`
continuously and fights the EC.

This works on any machine where `msi-wmi-platform` (the DKMS build from `../msi-wmi-platform`)
exposes `pwm1_auto_point*`. The shipped curve was tuned on the MS-16V5 (Stealth GS66 12UHS);
treat it as an example and tune it for your machine.

## Files
- `msi-fan-curve`: reads the conf, validates it, writes the curve, then switches to manual mode.
- `msi-fan-curve.conf`: six temperature/speed points per fan.
- `msi-fan-curve.service`: applies the conf at boot.
- `install.sh`: installs the three.

## Install
```bash
sudo ./install.sh          # or from the repo root: sudo ./install.sh fan-curve
```
This installs `/usr/local/bin/msi-fan-curve` and the systemd unit, copies the example conf to
`/etc/msi-fan-curve.conf` only if that file doesn't exist yet, enables the service and applies
the curve. To re-tune, edit `/etc/msi-fan-curve.conf` and run
`sudo systemctl restart msi-fan-curve`.

## Uninstall
```bash
sudo ./install.sh --uninstall
```
Disables and removes the service and script and sets `pwmN_enable=2` on the `msi_wmi_platform`
hwmon, which hands the fans back to the EC (factory curve). `/etc/msi-fan-curve.conf` is kept.

## The conf
- `CPU_TEMP` / `GPU_TEMP`: six temperatures, ascending.
- `CPU_SPEED` / `GPU_SPEED`: six speeds in percent; the script converts to pwm 0-255.
- Point 1's speed applies **below** the first temperature. `0` there means fans off at idle.
- Temperatures are plain **°C**, not the usual hwmon millidegrees. That is the driver's current
  unit; it is expected to move to millidegrees, and the script will follow.
- If a board has no `pwm2` curve, the GPU lines are skipped.

The EC has a minimum running speed: low non-zero values all give the same RPM, and only 0 %
stops a fan (when the EC allows it). The measured setpoint-to-RPM table for the MS-16V5 is in
[`../docs/fan-curve-rpm.md`](../docs/fan-curve-rpm.md).

## Sleep and resume
No sleep hook is needed. s2idle keeps the manual mode and the curve. Deep S3 and hibernate reset
them in the EC, and the DKMS driver (0.4+) re-applies the saved fan state after a firmware
resume. On the stock in-tree driver, which has no resume handler, you would need a sleep hook
for deep S3 and hibernate.

## Notes
- Manual mode (`pwm1_enable=1`) switches both fans to the user tables (one global EC bit).
  `echo 2 > .../pwm1_enable` goes back to EC automatic and its factory curve.

## Migrating from msi-ec / isw
Both `msi-ec` and `isw` describe the same EC fan table as 7 speeds and 6 temperatures. The
driver's six points map to the EC's speed0..speed5: `point_i` holds `(temp_{i-1}, speed_{i-1})`,
so point 1 = (temp0, speed0), and speed0 is the speed below the first temperature. Keep it;
dropping it loses the silent idle. speed6 (above the last temperature) has no point and stays
with the EC.

- **msi-ec**: the `curve` string interleaves `speed temp speed temp ... speed` (13 values),
  written to `cpu/curve` and `gpu/curve` with `fan_mode=advanced`. The shipped conf comes from
  the msi-ec string `0 50 41 55 55 60 65 65 85 68 100 80 120`: temps `50 55 60 65 68 80`, speeds
  `0 41 55 65 85 100`, with the final 120 dropped.
- **isw** keeps `*_temp_0..5` and `*_fan_speed_0..6` in `/etc/isw.conf`: copy temp_0..5 and
  fan_speed_0..5 over.

`msi-ec` writes the same EC registers as `msi-wmi-platform`; unload or blacklist it. Retire the
isw unit too, for example `sudo systemctl disable isw@16V5EMS1.service`.
