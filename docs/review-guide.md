# Reviewing the msi-wmi-platform series

The series, its patch list, how `msi-wmi-platform.c` is generated from `base.c` + the patches,
and the submission plan are in
[`msi-wmi-platform/patches-upstream/NOTES.md`](../msi-wmi-platform/patches-upstream/NOTES.md).
This page only adds what a reviewer needs on top of that.

## Where to start
- **Patch 0007** (control gated by `msi_control_supported()`) is the heart of the series and the
  part most likely to draw discussion: it enables control without a per-model entry. The
  evidence is in [`capability-map.md`](capability-map.md) and
  [`msi-center-architecture.md`](msi-center-architecture.md).
- 0004/0005 (capability cache, feature descriptors, two-pass probe) are the scaffolding 0007 and
  the later feature patches plug into.
- 0002 and 0014–0016 are the suspend/resume path: what deep S3 and hibernate reset, and how the
  driver restores and reports it.

## Design decisions
- **Control is gated by a heuristic, not per model and not by an EC probe.** MSI Center has no
  EC capability bit for control (the shift-mode `0x80` "ability" bit is *written*, never read);
  it gates on `IsSupport` (vendor + chassis + CPU-generation window + model lists). The driver
  replicates the safe core of that.
- **Presence** features (webcam) come from the runtime `Get_Device(0x01)` bitmap.
- `struct msi_wmi_platform_model` remains as the home for fan count and TDP limits, which cannot
  be probed, plus `force_control`/`deny_control` overrides.

## Known limitations
- The `deny_control` list is empty. MSI excludes a few Modern/Creator thin-and-lights; without
  them the heuristic can give a false positive (a `platform_profile` that does nothing — a soft
  failure). `disable_control=1` (patch 0009) is the user's escape hatch.
- `is_tigerlake` as the "modern EC" marker is validated on one board only.
- Fan count on unrecognised boards defaults to 4 (all channels shown; some may read 0).
- Three of the four LEDs from patch 0011 (mic-mute, mute, USB backlight) toggle their EC bits
  on the MS-16V5 but no physical indicator has been seen; see
  [`hw-test-protocol.md`](hw-test-protocol.md).

## How to verify
```sh
cd msi-wmi-platform && make verify && cd ..      # committed .c == base.c + patches
scripts/checkpatch.pl --strict --file msi-wmi-platform/msi-wmi-platform.c   # from a kernel tree
sudo ./install.sh wmi                              # DKMS build + install
sensors | grep -A6 msi_wmi_platform
cat /sys/firmware/acpi/platform_profile_choices
ls /sys/class/power_supply/BAT*/charge_control_end_threshold
```
The full hardware checklist is [`hw-test-protocol.md`](hw-test-protocol.md).
