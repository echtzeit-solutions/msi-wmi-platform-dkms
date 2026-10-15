# RT1316: the measured register bits checked against vendor binaries, vendor data and public sources

Written 2026-10-13. Read-only reverse engineering; no hardware access. This file checks the measured facts in
`../REGISTERS.md` §3.1 and `crates/rtk-regs/src/rt1316.rs` against the following sources:
- the Realtek Windows binaries in the Ghidra server repository `firmware-shared`, folder `/audio`;
- both RTAIODAT DATs;
- public sources.

Verdicts:
- **corroborated**: independent evidence agrees.
- **consistent**: the evidence fits but does not single out the meaning.
- **contradicted**: some evidence disagrees.
- **no evidence**: nothing found either way.

Sources searched:

| Source | What was done |
|---|---|
| `/RTKVHD64.sys` 6.0.9334.1 | Ghidra scan of **every instruction's scalar operand** for the measured registers, plus 0x3004/0x3005/0xcf02 (script `ImmScan2`, below). Also a raw scan of the file for 16-/32-bit LE/BE tables holding three or more of these addresses within 128 bytes |
| `/RltkAPOU642.dll`, `live-2026-10-13/{RtkIntU642.dll, IntcOED.sys, IntcAudioBus.sys}` | Same immediate scan |
| `RtkUApo2Api.dll`, `RtkMicUUn642.dll`, service `RtkAudUService64.exe` (svc1020) | Strings check |
| Windows partition DriverStore | `grep -l 'rt1316\|SmartAmp'` over all `.sys/.dll/.exe`. The only other RTKVHD64 build there is the older 6.0.9257.1 |
| DATs | Every `RTKAMPI*` section of both DATs: 150 RT1316 scripts in 6.0.9782, 42 in 6.0.9334 |
| Upstream Linux | `linux-upstream/sound/soc/codecs/rt13{08,16,18,20}*`, `sdw_utils/soc_sdw_rt_amp_coeff_tables.h` |
| Web | The datasheet and driver search is detailed in §4 |

Scratch outputs are in `~/.cache/claude-scratch/linux-msi-ms16v5/{re-corrob,dat-ops}/`, not in the repo. DAT tooling:
`dat-ops/ampdump` is a small bin on the repo's `rtaiodat`/`rtkampi` crates that walks every RTKAMPI section. `rtk dump` cannot
reach blobs that have trailing-space names, duplicate names or no SSID. The aggregator scripts are `dat-ops/{ops,regs,allregs}.py`.
`regmap/allsku-writes.txt`, cited by `RT1316-REGISTERS.md`, does not exist in the tree.

## 0. Headline results

1. **The driver does write RT1316 registers from code, not only from the DAT.**
   - `RtkAmp_SetSilenceDetect` @ `0x4c9a44` (IRtkAmp vtable slot 0) writes `c093 = on ? 0x80 : 0x00`, then `cf02 = on ? 0x00 : 0x10`.
   - For RT1308 amps the same function writes reg `0x09` (`RT1308_SIL_DET`) bit 31. Upstream calls that bit the silence-detection
     enable (commit 730e051c78b0, below).
   - This corrects `RTKVHD64-NAMES.md` §5 ("no literal 0xc0xx except the ID scan"). The earlier grep missed it because the
     decompiler shows these values as arguments of the renamed `RtkAmp_AmpWrite`.
   - The new fact is in §2.1.
2. **c090/c091 have the byte values of RT1308's `IV_SENSE` register.** RT1308 initialises IV_SENSE (reg 0x1a) to `0x87010000`, so
   its top bytes are `0x87, 0x01`. These are the single-amp `c090 = 0x87` and the firmware `c091 = 0x01`. This supports the
   measured result that c090/c091 configure the sense (IV) transmit side.
3. **c091 b4 is not the sense enable in dual-amp configurations.** None of the 66 dual-amp SKUs sets b4 in any event: amp 0x20
   gets `0x01`, amp 0x24 gets `0x0b`. Those SKUs instead set c090 b3 (`0x8f`/`0x9f`). The measured b4 meaning holds for the
   2-slot I2S setup only.
4. **The tag order of the sense stream is decoded identically by both APO builds:** RltkAPOU642 and the APO that runs on this
   machine, RtkIntU642.
5. **The new DAT ops 0x16/0x18/0x1a/0x1b are RT1318-only R0-calibration ops.** They never appear in RT1316 scripts.

## 1. Per measured fact

| Fact (measured) | Verdict | Evidence |
|---|---|---|
| **c090** sense TX config: b0 V slots, b1 I slots, b5:4 slot offset, b7 frame format. Playback unaffected. `0x87` single, `0x8f`/`0x9f` dual | **corroborated** (sense-side role, slot offset). b3 unexplained | **Vendor data:** 84 mono SKUs write `0x87` (INIT/BASIC/ADVANCE). All 66 dual-amp SKUs write `0x8f` on amp 0x20 and `0x9f` on amp 0x24, so the second amp uses slot offset 1 (b5:4 = 01), as measured. No other slot offsets appear. **Sibling:** RT1308 `IV_SENSE` 0x1a init `0x87010000` (`rt1308.c` init list, <https://elixir.bootlin.com/linux/latest/source/sound/soc/codecs/rt1308.c>). The RT1308 SDW driver writes the same register as bytes `c1a0 = 0x84`, `c1a1 = 0x01` (`rt1308-sdw.c` io_init); the RT1308 SDW byte map is `0xc000 \| R<<4 \| n` with n = 0 the top byte. Upstream RT1316 SDW writes `c090 = 0xb0` (SDW-only). **Binaries:** no code reference in any binary (immediate scan). **Open:** b3 is set in every dual config and in no mono config. It is a candidate 4-slot/TDM sense enable, which fits "b2/b3 no effect in a 2-slot capture" |
| **c091** b4 sense output enable, b1:0 V slot, b3:2 I slot, b7:5 RO. `0x01` firmware, `0x11` INIT, `0x0b` second amp | **corroborated** for b1:0/b3:2 and for b4 on single amp; **contradicted** as a general sense enable | **Vendor data:** 84 mono INITs write `0x11`, as measured. Dual amp 0x20 = `0x01` (V slot 1, I slot 0); amp 0x24 = `0x0b` (V = 3, I = 2), so the slot-select fields fit the measured layout exactly. **But** no dual-amp SKU sets b4 in INIT or in the mode events. Acer_155A/1618/167B write `0x11` in INIT and then `0x01` in BASIC/ADVANCE; these are also the only SKUs with `c09c = 0x7b/0x7a`, so they probably do not use V/I at all. Either b4 is specific to the 2-slot I2S feedback path, or dual-amp Windows configs do not stream V/I. **Sibling:** RT1308 IV_SENSE byte 2 = `0x01` (see c090). The rt1318 `RT1318_FEEDBACK_PATH` 0xc321 calibration value `0x0b` equals the second-amp c091 value, which is weak (`rt1318.c`, <https://elixir.bootlin.com/linux/latest/source/sound/soc/codecs/rt1318.c>). **Binaries:** no code reference |
| **c007/c008** sense mode / range nibbles (c008 b7:4 I, b3:0 V) | **consistent**, with a competing sibling reading | **Vendor data:** only `0x11` (84 mono) and `0x22` (66 dual), INIT only. **Upstream:** rt1316-sdw writes c007 = c008 = 0x11 again inside the `/* for IV sense */` block, which supports a sense role. **Sibling:** rt1318 names them `RT1318_CLK6`/`CLK7`: c007 = DIV_NLMS b7:6, DIV_AD_MONO b5:3, DIV_POST_G b2:0 (<https://elixir.bootlin.com/linux/latest/source/sound/soc/codecs/rt1318.h>). Dual-amp SKUs double both nibbles, which fits a clock divider for a 4-slot frame better than a gain range. The measured level steps (code 0 = +20…+33 dB, 0xf = −13…−26 dB) could be what a mis-set decimator divider does to the sense ADC. **Not settled:** call it "sense ADC clock/decimation" unless a 4-slot capture separates the two readings |
| **c60c** b1 L drive, b2 R drive (writable mask 0x37) | **consistent** | `0x37` in all 150 RT1316 SKUs (INIT), never with b1/b2 clear. No code or public reference |
| **c60e** b2 = 6 dB output step | **consistent**; no support for a "protection on" meaning | `0x05` in all 150 SKUs, written by **both** PROTECTION_ON and PROTECTION_OFF (same byte), so it is not a protection toggle. Upstream SDW blind-writes `0x05` too. No public name |
| **c60b** b7:6 sense mixing | **consistent** | `0xff` in all 150 SKUs. Upstream SDW blind-writes `0x10` (SDW-only). No public name |
| **c612** b4 playback path enable | **consistent** | `0x16` in all 150 SKUs; b4 is never cleared. No public name |
| **c605** inverted I/V sense switches | **corroborated** (upstream name) | Upstream `SOC_DOUBLE("Isense Mixer Switch", 0xc605, 2, 0, 1, 1)` and `SOC_DOUBLE("Vsense Mixer Switch", 0xc605, 3, 1, 1, 1)` (`rt1316-sdw.c`, <https://elixir.bootlin.com/linux/latest/source/sound/soc/codecs/rt1316-sdw.c>). `0xf0` in all 150 SKUs |
| **c09c** power: write `0x71`/`0x70`, read status `0x61`/`0x71` | **corroborated** (write side); read side **no evidence** | 147 SKUs: INIT/POWERON `0x71`, POWEROFF `0x70`; the 3 Acer SKUs use `0x7b`/`0x7a`, and upstream SDW uses `0x7b`. So b0 is on/off and b1/b3 are optional. No binary reads c09c, so nothing confirms the status semantics |
| **c012/c013** gain, 0.375 dB/code | **consistent** | Basic/Advance pairs differ by 8 codes in ~145 SKUs (`ef/f7`; others `e1/e9`, `f2/fa`). Acer SKUs use c012 ≠ c013 (155A BASIC `f1/ef`, ADVANCE `f4/f2`), which shows the registers are per channel. The APO has a hard-coded temperature-gain step `10^(0.375/20)` (`kTempGainStep` @ `0x18077a42c`, ApoSpkProtLabels). That is a digital step in the APO, not proof of the amp's step size. No public step value (rt1318's volume is a different 9-bit register) |
| **c010[7:6]** volume ramp mode | **corroborated** (upstream) | Commit 8744776363c3 "ASoC: rt1316: fix key tone missing" adds the enum at 0xc010 shift 6: immediately / zero crossing / zero crossing with soft ramp. Its message: "In default, the driver selects that the volume update when a zero-crossing with a soft ramp". That is firmware `0xa5` (b7:6 = 2). <https://github.com/torvalds/linux/commit/8744776363c3>. **DAT:** 80 newer SKUs write `0x65` (zero crossing without soft ramp); MSI_131E and 69 other SKUs never write c010; `0xa5` is never written |
| **c00b** b3 set by PROTECTION_ON | **corroborated**, with a caveat | **DAT:** INIT `0xb7` (80 mono, 10 dual) or `0xbf` (3 mono, 56 dual, MSI_139A). PROTECTION_ON writes `0xbf` in all 150, but so does PROTECTION_OFF, so OFF does not clear b3. Upstream SDW writes `0x30` before its biquad tables (`soc_sdw_rt_amp_coeff_tables.h`, commit cf6946d95005), which hints that b5:4 gate the EQ path (speculative) |
| **Sense stream** tags in sample bits 9:8: 0 = I L, 1 = I R, 2 = V L, 3 = V R | **corroborated** (decompiled, two APO builds) | `SEP_MapFeedbackChannels`, RltkAPOU642 @ `0x1805b8950` and live RtkIntU642 @ `0x1803cb600`. For model 0x3369 (MSI_131E): `r = (int)floor(x * 2^31) >> 8 & 7` of the first sample, i.e. a 3-bit tag in bits 10:8; with r = 0 the frame is `[I0, I1, V0, V1]`. Upstream tag registers 0x3004/0x3005 are 3-bit fields at [6:4] and [2:0]. The chip defaults `0x01`/`0x23` reproduce the measured order **only if** upstream's control names are read with I and V swapped ("Left V Tag" = 0x3004[2:0] would be the I-right tag). See `RT1316-REGISTERS.md` §2. Neither binary references 0x3004/0x3005 (every immediate 0x3004/0x3005 in RTKVHD64 is an SSID or COEF-value comparison) |
| V full scale 23.6 dB, I 19.4 dB | **corroborated** (vendor data via APO) | `SEP_ProcessBlock` multiplies by `DbToLin(vSenseGainDb)` (+0x5c) and `DbToLin(iSenseGainDb)` (+0x60). The MSI_131E SpkProtParam values are 23.6 / 19.4 (`SPKPROT-R0.md` §1). No public source |

## 2. New register facts

### 2.1 Silence detect: c093 b7 and cf02 b4 (RTKVHD64, code)

`RtkAmp_SetSilenceDetect(mgr, on)` @ `0x4c9a44` is slot 0 of `vtbl_IRtkAmp` @ `0x161e80`, the vtable that `RtkAmp_ScanAndLoad` installs. It
returns early when the codec object's `+0x22c8` is set. For each scanned amp it does the following:

```c
if (type == 0x1308 && slave != codec->0x21e0) AmpWrite(slave, 0x09, 0x61030000 | (on ? 0x80000000 : 0));
if (type == 0x1316) { AmpWrite(slave, 0xc093, on ? 0x80 : 0); AmpWrite(slave, 0xcf02, on ? 0 : 0x10); }
```

- RT1308 reg 0x09 is `RT1308_SIL_DET` (`rt1308.h`). Commit 730e051c78b0 "ASoC: rt1308: add silence detection and manual PDB
  control" moves its init from `0x61c30000` to `0xe1c30000`, i.e. sets b31, and says "We enable the silence detection function in
  initial settings" (<https://github.com/torvalds/linux/commit/730e051c78b05f0ce87df06e0fc1ea002d722fe8>). So `on` = silence
  detection enabled, and the RT1316 counterpart is **c093 b7**.
- This fits what we already know about c093:
  - INIT and upstream both write c093 = `0x80`, so SD is on by default.
  - The snapshots show c093 b2:1 and c0a0 b0 as "silent" flags.
- **cf02 b4 is set only while silence detection is off.** That suggests a "force not silent / manual power-down override", which
  matches RT1308's "manual PDB control" in the same commit (inferred).
  - The snapshots already showed cf02 b7 as "signal present", so cf02 is a live SD/PDB register, not scratch.
  - No DAT ever writes cf02.
- The caller (through the vtable) was not traced.
- Proposal for `rt1316.rs`:
  - c093 b7 `SIL_DET_EN`, sources `decompiled` + `sibling` + `vendor-data` (INIT 0x80);
  - cf02 b4 `SIL_DET2_OFF` (was `SIL_DET_OVERRIDE?`): measured 2026-10-14, set together with c093 b7 clear it turns silence detection off (VI-SENSE.md §10.4).

Neighbouring functions, labelled:
- `RtkAmp_SilenceDetectCfg_RT1308` @ `0x4c9c18`: Get/Set of the RT1308 SIL_DET fields. RT1308 only, no RT1316 branch.
- `RtkAmp_CheckAndStoreR0` @ `0x4c9fd8` (vtable slot 3): channel 2..5 → `(Cur_)RSA0/1_R0_L/R`, range-checked against
  `RtkAmp_GetR0Limits`.

### 2.2 Other facts

- **c090/c091 = RT1308 IV_SENSE byte pair** (§1). The sibling drivers give no bit names.
- **c091 b4 is absent in all dual-amp configs, and c090 b3 is set only in dual-amp configs** (§1). b3 is the lead candidate
  for a 4-slot/TDM sense mode.
- **c2xx/c3xx:** upstream programs RT1316 biquads at `c200`, `c203–c252` and `c261–c270`, then `c380–c3a3`, with `c00b = 0x30`
  first and `RT1316_MAX_BQ_REG 580`. This confirms the `RT1316-REGISTERS.md` §8 EQ/DRC block.
  - Source: Dell tweeter/woofer tables, commit cf6946d95005 (<https://github.com/torvalds/linux/commit/cf6946d95005>).
  - `c380–c391` hold 16-bit values such as 0x1388/0x1770/0x03e8, consistent with the DRC/limiter guess.
  - DAT: dual-amp SKUs write `c388`/`c391` = `0x02` on amp 0x24 (20 SKUs) and `0x04` on amp 0x20 (17).
- **c0a3:** upstream RT1316 writes `0x71`, the same value RT1308-SDW writes to `c0a1` = RT1308 reg 0x0a `CLK_DET`
  (MCLK/BCLK detect enables b25/b24). This is a weak name candidate.
- **9334 → 9782:**
  - RT1316 SKUs went from 42 to 150 (108 new, none removed).
  - The only new register is c010 (`0x65`).
  - The only changed existing SKU is Acer_155A: BASIC c012 `ef → f1`, ADVANCE c013 `f4 → f2`, power delay `100 → 40 ms`, EQ
    enable `c200/c202 = 0xc0`.
  - MSI_134A writes `c051 = 0x08` / `c053 = 0x04` instead of `0x7f`/`0x70`.

### 2.3 DAT ops 0x16, 0x18, 0x1a, 0x1b (6.0.9782 only)

All of these ops occur only in RT1318 (`0x1318`) scripts, in R0_CAL_A (0xd) and R0_CAL_B (0xe). Every record has cond = 0 and flags = 0.
Register names are from `rt1318.h`.

| op | count | event | reg, val | inferred semantics | confidence |
|---|---|---|---|---|---|
| 0x16 | 32 | R0_CAL_A | `0xddc5`, 4 | read the right-channel R0 (`R0_R`, 4 bytes), twin of op 0xa (`0xdbc5` = R0_L) | high |
| 0x1a | 30 | R0_CAL_A | `0xdc49`, 2 | read 2 bytes into a stored value, just before R0Calibrate | medium-low |
| 0x18 | 32 | R0_CAL_B | `0xddb5`, 4 | write the stored right R0 to `PRE_R0_R`, twin of op 0x11 | high |
| 0x1b | 30 | R0_CAL_B | `0xdb93`, `0xdd93` | write the 0x1a value to both registers (L, R). The 0xdd93/94 default 0x0064 = 100 suggests a T0/temperature word | medium-low |

- The R0_CAL_B sequence matches `rt1318_r0_restore()`, and R0_CAL_A matches `rt1318_calibration_sequence()` plus `r0_calculate`.
- RT1316 scripts use only write and delay, so these ops tell us nothing about RT1316 bits.
- The 6.0.9334 driver aborts the section at the first unknown op.

## 3. Binary coverage (what was not found)

- **RTKVHD64.sys:**
  - The only RT1316-range immediates used as amp registers are `c170`/`c172` (ID scan) and `c093`/`cf02` (§2.1).
  - Other scalar hits in 0xc000–0xc7ff are subsystem-ID compares (`dev+0x4570/0x4574`), COEF values (`R9W` arguments to
    `Hda_CoefUpdate`) and masks:
    - `0xc090`/`0xc0a3`/`0xc0b0` in `FUN_00361f00`/`FUN_00370b74`;
    - `0xc012` in `FUN_00462888`;
    - `0xc007` in `FUN_0046ada8`;
    - `0x3004` in `FUN_00432db0`, `FUN_0043deac`, `FUN_005239a4`.
  - The raw table scan found only SSID lists (e.g. file offset `0x19ad00`: u16 lists of `0xc0xx`/`0xc5xx`/`0xb0xx` subsystem IDs).
- **APOs** (RltkAPOU642, RtkIntU642) and **Intel** IntcOED/IntcAudioBus: no immediates for any measured register. The APOs see
  only the sense stream.
- **RtkUApo2Api.dll:** a COM parameter wrapper (Hap/Sst/Acx/AMApi25 ParamWrap, SampleRateConverter), with no amp or register
  strings. Not imported.
- **RtkMicUUn642.dll:** shares the APO SpkProtection R0 key code (`RSA0_R0_L`, `Cur_R0_L_MSB`, …) but has nothing register-level.
  Not imported.
- **RtkAudUService64.exe:**
  - SmartAmp R0 helpers for HP WMI BIOS storage and ACX (`CHPWmiSmartAmpR0Helper`, `CSmartAmpAcxHelper`: KR0, R0 range/T0,
    `m_Reg50To55` R0 IDs).
  - `CIntelDspR0Calibration`, `SetAlc1308_To_Basic`.
  - No RT1316 register access. Already in the separate `svc-re` project, so it was not re-imported.
- **Windows DriverStore:** `SdcaClass.sys` (Microsoft) mentions SmartAmp generically. No other RT1316-specific binary.

## 4. Public sources

- **Not found:**
  - no RT1316/ALC1316 datasheet or register guide (the RT1308/RT1318 datasheets were not found either);
  - no RT1316 register names in coreboot, Zephyr, SOF or ALSA UCM (`ucm2/sof-soundwire/rt1316.conf` sets only RX Channel
    Select and DAC switches);
  - nothing in GitHub code search for 0xc090/0xc091 with Realtek terms.
- **Unreachable** (bot walls / 403 / 429): lore.kernel.org, patchwork.kernel.org, grep.app, sourcegraph, code.opensuse.org.
  Android kernel trees and Chromium EC were not searched specifically.
- **Sibling layouts that do not map:**
  - rt1318's `FEEDBACK_PATH` 0xc321 and TDM block 0xf9xx have no RT1316 counterpart in 0xc0xx/0xc6xx that we can see (RT1316
    reads `0xc321` as an EQ coefficient byte);
  - rt1320 and rt1017 use unrelated c0xx/c6xx layouts (e.g. rt1320 silence detect = `0xc044[7:5]`).

## 5. Ghidra labels added in this pass

Scripts in `audio/ghidra/` were applied and the programs saved. Samples were verified with `VerifyLbl`:
`0x4c9a44`, `0x4c9fd8`, `0x161e80`, `0x5d2cb0`, `0x5dcb50` in RTKVHD64; `0x1803cb600`, `0x180059b70`, `0x1803ce0b0` in
RtkIntU642; `0x1805b8950`, `0x1806b6768` in RltkAPOU642.

| Program | Script | Added |
|---|---|---|
| `/RTKVHD64.sys` | `RtkAmpLabels.java` | **26**: 3 functions (`RtkAmp_SetSilenceDetect`, `RtkAmp_SilenceDetectCfg_RT1308`, `RtkAmp_CheckAndStoreR0`), `vtbl_IRtkAmp`, 22 registry-name strings `ws_*` (by content; `[data]`) |
| `/live-2026-10-13/RtkIntU642.dll` | **new** `RtkIntApoLabels.java` | **38**: 36 functions ported from RltkAPOU642 (22 exact-hash, 9 pool-tag/constant, 4 feature/string matches, plus `crt_powf`), including `SEP_MapFeedbackChannels`, `DCResistance_Configure` and `SpkProt_PublishR0AndState`, plus the strings `ws_RegPath_SpkProtection` and `ws_KSSTATE` |
| `/RltkAPOU642.dll` | `ApoSpkProtLabels.java` | **3** globals (`ws_RegPath_SpkProtection`, `ws_KSSTATE`, `ws_RSA0_R0_L`) + 2 plate notes (tag order, sense scaling) |

The port method is recorded in every RtkIntU642 plate:
- **exact**: unique mnemonic and operand-type hash in both programs;
- **tag**: same pool tag or float constants between exact anchors;
- **feature**: same model-ID switch constants or registry strings.

Functions that could not be matched safely were left unnamed: SEP_Init, SEP_ProcessBlock(V2), APGG_Process, APGG_SetParams.

Helper scripts (not in the repo; in `~/ghidra_scripts`): `ImmScan2.java` (immediate scan), `FnSigDump.java` (function hashes),
`VerifyLbl.java`. Alignment: `~/.cache/claude-scratch/linux-msi-ms16v5/re-corrob/align.py`.

## 6. Suggested follow-ups

1. `rt1316.rs`:
   - add c093 b7 `SIL_DET_EN` and cf02 b4 (from §2.1);
   - mark c091 b4 as "2-slot I2S sense enable; dual-amp configs use b4 = 0";
   - add c090 b3 as a dual/TDM candidate;
   - add the RT1308 IV_SENSE sibling source to c090/c091;
   - add the rt1318 CLK6/CLK7 alternative to c007/c008;
   - note that PROTECTION_OFF leaves c00b b3 and c60e unchanged.
2. Update `RTKVHD64-NAMES.md` §5 and the `rtkampi` op table (ops 0x16/0x18/0x1a/0x1b are RT1318 R0 ops).
3. Approved hardware test: toggle c093 b7 / cf02 b4 while idle and playing, and watch c093 b2:1, c0a0 b0, cf02 b7 and `c09c`
   status.
