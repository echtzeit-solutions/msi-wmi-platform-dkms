# pmc_blockers: name what keeps Alder Lake-P out of S0ix

On Alder Lake-P the PMC keeps per-condition counters in its Shared SRAM (PCI `00:14.2`,
`8086:51ef`, BAR0). Windows' Intel PEP driver (`intelpep.sys`) reads them around every Modern
Standby and turns the non-zero ones into the "NoHwDrips" reasons shown in `powercfg /sleepstudy`.
Linux's `intel_pmc_core` doesn't expose them on ADL-P. This module does, via debugfs:

| File | Content |
|---|---|
| `/sys/kernel/debug/pmc_blockers/counters` | current value of every named counter |
| `/sys/kernel/debug/pmc_blockers/last_suspend` | per-counter delta across the last system suspend |
| `/sys/kernel/debug/pmc_blockers/trace` | PMC firmware trace ring, decoded, oldest first |
| `/sys/kernel/debug/pmc_blockers/last_suspend_trace` | trace records logged during the last system suspend |

Two counter lists, with Intel's own names (from `intelpep.sys` 10.0.26100.8737):

- `BTC_*` (109 entries, BAR0+0x1d00..0x1efc): blocking time, 10 ms per tick. Time a condition
  stopped SLP_S0 while the package was in C10.
- `PMC_*` (43 entries, BAR0+0x1804..0x1a40): PMC activity, 1 us per tick. These only count when
  energy reporting is enabled (PWRM+0x1048 bit 1, which intelpep sets); load with `enable_er=1`.

`*` marks the counters intelpep reports as blockers (flag 2). Unmarked ones are tracked only, and
often run at 100% as a consequence of not being in S0ix (clock partitions, oscillators).

For s2idle, "last suspend" means the LPS0 window: the module registers ACPI LPS0 prepare/restore
hooks (`acpi_register_lps0_dev`), so the snapshots are taken after the last device suspended and
before the first one resumes. Device suspend/resume traffic then stays out of the deltas and the
trace. Other sleep states fall back to a PM notifier.

The module enables the BAR's memory decode (it's off after boot) and restores the PCI command
register on unload. It only binds on Alder Lake-P (CPU model 0x9A) with the 0x51ef Shared SRAM.

## PMC trace ring

The PMC firmware logs its power-management events to a ring in the same SRAM (0x3c00..0x3dff,
123 data dwords, write pointer at +0x0c). The firmware itself was reverse engineered to get the
layout and code meanings (PMCC000, `PmcEmitTraceEvent`/`PmcAppendTraceRingRecord`). Each record is
`[args] [nargs<<24 | code] [timestamp]`. The timestamp is the PMC's free-running Timer0, and its rate
is unknown, so the module prints raw ticks and deltas.

| code | name | meaning |
|---|---|---|
| 0x2800/01 | LPM_ENTER | PMC got the hardware "enter LPM" event (0x1) |
| 0x2802/03 | S0IX_ENTRY | S0ix entry sequence (event 0x100) begin/end |
| 0x2806/07 | S0IX_ABORT | entry aborted |
| 0x2804/05 | S0IX_EXIT | exit sequence (event 0x80) |
| 0x2300..05 | SB_RX_PACKET/STEP | one eSPI OOB sideband packet handled (on MS-16V5: EC PECI temperature polls) |
| 0x2b00..07 | IDLE_MONITOR | idle monitor start/stop (events 0x4/0x8) |

The first line counts the key events. A good s2idle cycle shows `LPM_ENTER`, `S0IX_ENTRY` and
`S0IX_EXIT`. With `LPM_ENTER 0` the hardware never asked the PMC to go to S0ix. The ring holds about
60 two-dword records, so during a long suspend it wraps, and `last_suspend_trace` says so.

```
61 records: LPM_ENTER 0, S0IX_ENTRY 0, S0IX_ABORT 0, S0IX_EXIT 0, SB_RX_PACKET 9
ring wrapped: older records of this suspend were overwritten
0x365b0876   +50443001 0x2300 SB_RX_PACKET
0x365b1329       +2739 0x2301 SB_RX_STEP
...
0x4fd6ed7c   +23973759 0x2b04 IDLE_MONITOR
```

## Example (MS-16V5, Linux s2idle, 38 s in C10, no S0ix)

```
* 0x1ea4 BTC_POWER_MANAGEMENT_PCH_UNIT_NOT_IDLE      3462   34.620 s
* 0x182c PMC_THERMAL_SENSOR_ON_OFF_ACTIVITY       1737142    1.737 s
```

## Install / use

A diagnostic: it changes nothing about power management, it only reads counters. The installer
builds and loads it once; it is not loaded at boot unless you ask for it.

```bash
sudo ./install.sh                          # DKMS, load now
sudo ./install.sh --autoload               # ... and at every boot (/etc/modules-load.d/pmc-blockers.conf)
sudo modprobe -r pmc_blockers && sudo modprobe pmc_blockers enable_er=1   # with energy reporting
systemctl suspend                          # then, after waking:
sudo cat /sys/kernel/debug/pmc_blockers/last_suspend
sudo ./install.sh --uninstall              # unload and remove
```

## Regenerating the name tables

`adlp_counters.h` is generated from `adlp-counters.json` (the two tables extracted from intelpep's
`Pepv2AdlPMPchS0ixBlockingTimeCtrList` and `Pepv2AdlPMPchErCtrList`): `./gen_counters.py`.

Upstream, this belongs in `drivers/platform/x86/intel/pmc/` as an ADL-P debugfs file.
