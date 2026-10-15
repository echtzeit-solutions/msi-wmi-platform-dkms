# Fan curve setpoint → RPM (MS-16V5 / GS66 12UHS)

This is the reference for the EC's fan speed floor and range; other docs link here instead of
repeating the numbers.

## Summary

| Curve value (EC %) | Result |
|---|---|
| 0 % | fan **off** (hard stop) |
| 14–42 % | **floor: ~3000 RPM** (CPU ~2950–3000, GPU ~3020–3060). The fan cannot run slower than this except at 0 % (1–13 % not measured) |
| ~57–100 % | linear control range: CPU ~3400 → ~4750 RPM, GPU ~3450 → ~4170 RPM |

Maximum speed: CPU fan ~4750 RPM, GPU fan ~4170 RPM (different fan models).

In manual mode the EC also enforces a temperature-dependent minimum: with the board warm, a
curve point of 0 did not stop the fan. Treat 0 % as "off when the EC allows it".

## Measurements

Flat curve at each level (manual mode, `pwmN_enable=1`), idle ~45 °C, both fans. "pwm" is the
hwmon auto-point value (0–255); the driver stores it in the EC as a percentage (0–100).

| pwm (0–255) | EC % | CPU fan1 RPM | GPU fan2 RPM |
|---:|---:|---:|---:|
| 0   | 0 %   | 0 (off) | 0 (off) |
| 36  | 14 %  | 3000 | 3057 |
| 73  | 28 %  | 2944 | 3018 |
| 109 | 42 %  | 2944 | 3018 |
| 146 | 57 %  | 3404 | 3453 |
| 182 | 71 %  | 3966 | 3966 |
| 219 | 85 %  | 4528 | 4173 |
| 255 | 100 % | 4752 | 4173 |

No points were measured between 42 % and 57 %, so the floor ends somewhere in that gap.

## Notes

- Readback rounding (e.g. 219 → 216) is pwm ↔ percent quantisation.
- RPM = 480000 / tach.
- The curve only takes effect in manual mode (`pwmN_enable=1`). `pwmN_enable=2` hands control
  back to the EC and restores the factory curve.
