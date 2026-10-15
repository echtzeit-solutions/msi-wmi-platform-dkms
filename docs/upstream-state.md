# Upstream state

Where each component of this repo is meant to end up, and how far it has got. As of
2026-10-15 **nothing has been sent yet**; every series below is a local draft.

## Overview

| Component | Upstream target (subsystem / list) | Patches | Sent? | Status |
|---|---|---|---|---|
| `msi-wmi-platform` (fan curves, profile, charge, resume, LEDs, webcam, lockdown) | platform/x86, `platform-driver-x86@vger.kernel.org` (Armin Wolf, Hans de Goede, Ilpo Järvinen) | `msi-wmi-platform/patches-upstream/0001–0016` | no | follow-up to Antheas Kapenekakis's in-review series; plan and fold-ups in `patches-upstream/NOTES.md` |
| ACPI TAD RTC fixes (`acpi-tad-backport`) | ACPI, `linux-acpi@vger.kernel.org` + `linux-rtc@vger.kernel.org` (Rafael J. Wysocki, Alexandre Belloni) | `suspend/acpi-tad-backport/upstream/0000–0004` | no | ready apart from a final test run noted in the cover letter. Patch 0005 of the DKMS package is a 7.0-only backport, not for upstream |
| CMOS RTC alarm vs S0ix report | x86 / ACPI / RTC lists | `suspend/acpi-tad-backport/upstream/rfc-x86-rtc-cmos-alarm-s0ix.txt` | no | **on hold**: its S0ix claim was retracted after S0ix also succeeded with the CMOS alarm armed; needs a rewrite |
| i915 GMBUS pins | drm/i915, `intel-gfx@lists.freedesktop.org` | `suspend/i915-gmbus/0001–0002` (against 7.3; a 7.0 variant is in `suspend/i915-gmbus/dkms/`) | no | problem measured on MS-16V5 (S0ix in 12/12 cycles before a userspace EDID probe, 0/9 after); fix in use via the DKMS package |
| RT1316 amplifier behind the ALC274 | ALSA HDA / ASoC, `linux-sound@vger.kernel.org` (Takashi Iwai, Mark Brown) | `audio/rt1316-dkms/dkms/patches/7.0.0/0001–0017` | no | experimental; still being verified on hardware. Patch 0007 differs between 7.0 and 7.3 |
| KLC per-key RGB in OpenRGB | OpenRGB (GitLab merge request), `Controllers/MSILaptopController/` | none: `keyboard-rgb/OPENRGB-INTREE-GUIDE.md` describes the change; `keyboard-rgb/openrgb-plugin/` works meanwhile | no | OpenRGB does not accept AI-generated contributions, so the change has to be written by hand from the guide |
| HPET left running by firmware | x86, `x86@kernel.org`: stop the counter in the PC10 force-disable path (`arch/x86/kernel/hpet.c`) | none (`suspend/hpet-halt` is an out-of-tree module) | no | idea only |
| Alder Lake-P S0ix blocker counters | `drivers/platform/x86/intel/pmc/`, `platform-driver-x86@vger.kernel.org` (David E. Box) | none (`suspend/pmc-blockers` is an out-of-tree debugfs module) | no | idea only |

## msi-wmi-platform: the base we build on

Mainline `msi-wmi-platform` (since v6.10, maintainer Armin Wolf) only reads the four fan
tachometers (RPM = 480000 / reading) and offers debugfs access to the WMI methods.

The fan-curve / `platform_profile` / TDP / charge-limit support is an in-review series:
**"[PATCH] platform/x86: msi-wmi-platform: Add fan curves/platform profile/tdp/battery
limiting"**, by Antheas Kapenekakis (first posted 2025-05-11, for the MSI Claw), carried forward
by Derek J. Clark (repost 2026-05-08). Not merged yet. Refs:
<https://yhbt.net/lore/all/20250511204427.327558-1-lkml@antheas.dev/>,
<https://marc.info/?l=linux-kernel&m=177826569805402&w=2>.

`msi-wmi-platform/base.c` is that series (v1) applied on mainline v7.0; our patches sit on top.
The maintainer's directives from that thread, and how the series answers them:

| Directive (Armin Wolf) | Our series |
|---|---|
| Fan/PWM control off by default, per verified model | Control is gated by MSI Center's own heuristic instead (0007), with `deny_control` and the `disable_control` parameter (0009) as overrides. Expect discussion; the fallback is generic profile + charge with conservative fan control |
| Detect by 4-char board / EC ID, not full DMI string | 0001 matches the EC firmware ID prefix (`16V5`) |
| Keep sensors and debugfs on unrecognised boards | yes; control features are hidden there |
| Restore OEM fan curves on disable/unload | in the base series; temperature tables added by 0014–0015 |
| Handle suspend/resume | 0002, 0014–0016 |

Things to raise on the thread that we did not patch: the inherited `pr_format` typo (should be
`pr_fmt`), the `oxp_psy_ext_props` name copied from the OneXPlayer driver, and the firmware
attribute `u32 min/max` fields with `>= 0` checks and `-1` sentinels.

## Related projects

- **msi-ec** ([BeardOverflow/msi-ec](https://github.com/BeardOverflow/msi-ec)): out-of-tree EC
  driver whose `CONF29` covers EC `16V5EMS1.107`/`.108`. Mainline only carries its charge
  threshold part (since 6.4). It writes the same registers as `msi-wmi-platform`, so don't run
  both. We use it as a cross-reference (`register-consistency.md`).
- **MControlCenter** ([dmitry-s93/MControlCenter](https://github.com/dmitry-s93/MControlCenter))
  and **isw** ([YoyPa/isw](https://github.com/YoyPa/isw)): `register-consistency.md` lists the
  wrong addresses they use on this board (isw: fan mode 0xF4, charge 0xEF, USB LED 0xF7;
  MControlCenter: turbo 0xC0, and charge address probing that tries 0xEF before 0xD7). Not
  reported yet.
- **msi-perkeyrgb**: dormant; its four-region split misses the sixth key group (Power/Ins/Del).
  `keyboard-rgb/msi-klc` replaces it here.

## History

- The project started as a fresh EC driver, then switched to building on Antheas Kapenekakis's
  series once it turned out to cover the same features, adding the MS-16V5 as its first
  notebook.
- Early additions: EC-firmware-ID matching (one `16V5` entry covers every `16V5EMS1.*` SKU),
  and re-applying `platform_profile` after deep S3, where the EC resets shift mode (0xD2) and
  Cooler Boost (0x98) but keeps fan mode, charge limit and super-battery.
- "GPU fan doesn't work" (as MControlCenter reports for this board) turned out to be correct
  hwmon semantics: user curves are ignored in auto mode (`pwm_enable=2`). In manual mode the
  GPU fan follows its curve.
- RE of MSI Center 2.0.71.0 showed a line-wide register convention with no per-model branch,
  which led to the capability/feature-descriptor rework (0004–0007).
- Later: LEDs, webcam power and debugfs lockdown (0011–0013), then full fan-curve restore with
  temperature tables and error reporting on resume (0014–0016).
