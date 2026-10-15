# Hardware EQ / DRC ("voicing") paths in the Windows Realtek stack

2026-10-15. Static analysis only: no register writes, no playback.
Binaries: `RTKVHD64.sys` (hdxsstmsi 6.0.9xxx) and `RltkAPOU642.dll`, image bases 0x10000 and 0x180000000.
Sources: the decompile checkouts `co-RTKVHD64` and `co-RltkAPOU642`, both DATs (`data/RTAIODAT.DAT` 2022, `data/RTAIODAT-msupdate-6.0.9782.1.DAT`), the saved Windows SYSTEM hive, `/sys/firmware/acpi/tables`, and upstream `sound/hda/codecs/realtek/alc269.c`.
Labels: `audio/ghidra/RtkHwEqLabels.java` (driver) and `audio/ghidra/ApoEqLabels.java` (APO), applied to the Ghidra server repository `firmware-shared` (`/audio`).
Register defs: `rtk-regs` `alc274::proc_eq` and `rt1316::eq`.

Tags:
- **C**: confirmed. The code path or data is read directly.
- **D**: decompile-only. The meaning rests on code shape.
- **I**: inferred.

## 0. Answer

**Hardware voicing that exists:**
- **ALC274 / ALC225 family:** a processing EQ on coefex NIDs 0x53 (L) and 0x54 (R).
  - 16-bit Q2.13 coefficients, with 32-bit split words on some codecs.
  - Up to 7 bands: first-order shelves and second-order peaking biquads.
  - Controlled from `CTRL` (index 0 on NID 0x53).
- **RT1316:** 8 biquad slots, 4 gain words and 4 DRC records at `0xc200-0xc3a3`.

**How Windows drives it:**
- Codec EQ, three driver paths. All three are gated to other codecs or other OEMs:
  - `HwEq` (`HWEQReverse_Init`): ALC225/255/256/269/275 only.
  - Lenovo posture EQ (`RTHWEQ0..4`): customer 0x19.
  - `EqVol` (`RTEQVOLEX`): needs COEF 0x82 > 5.
- RT1316 EQ: only through generic register writes in DAT `RTKAMPI` scripts.
- The DAT EQ/DRC sections most SKUs carry (`RTEQEX*`, `RTKHDRC*`, `RTHDAEQ*`, `rtmbdrc`) are parametric data **for the APO**. The driver publishes them into the endpoint's `FxProperties` store and never writes them to the codec.

**MS-16V5 (1462:131e):** nothing applies (C).
- The DAT entry `MSI_131E` holds only `RTSPKPT`, `RTKAMPI` and `Gen3p1pk`, in both DATs.
- The RT1316 INIT script writes nothing in `c200-c3a3`.
- The codec is ALC274 with COEF 0x82 = 4.
- There is no ACPI `RTCF` table.
- There are no registry overrides.
- Windows' voicing on this machine is host-side software in the APO.

## 1. DAT EQ/DRC sections and their parsers (driver)

Sections are looked up by tag through `RtkDat_FindSection` (0x51de7c). The first hit wins (C):
1. A file override `<tag>.dat`.
2. The SSID blob's cached section list (`dev+0x4120`).
3. A registry binary value named `<tag>` under the driver key.

None of the three exists for EQ/DRC on this machine (C: DAT, hive and driver package checked).

| Tag (census 2022 / 2024 DAT) | Payload | Parser | Destination | Conf |
|---|---|---|---|---|
| `RTEQEX%d` (1135 / 1183) | u32 magic + u32 size. `EQEX` 0x200 = 4 × 0x80 records. `EQX3`/`EQX4` 0x2c0 and `EQX5` 0x400 are newer variants | `RtkEq_LoadEqEx` 0x51ff44 | `dev+0x6ce0` / `+0x4ca4` / `+0x54e4`, then the APO | C |
| `RTHDAEQ%d` (66 / 65) | 0x88 + 0x24 bytes (older parametric set) | same, fallback when no RTEQEX | `dev+0x4ba8/+0x4c30`, published as 0xa4 bytes | C |
| `RTOBEQ%d` (0) | 0x20 bytes | same | `dev+0x4518` | C |
| `RTKHDRC` / `rtkhdrc%d` (875 / 915) | `DrcT`, header 0xc, 0x348 = 0xa8 + 2 × 0x150 bytes of floats (bands of 21 floats; field +8 clamped to 1.0) | `RtkDrc_Load` 0x51f468 | `AzX+0xd24` (3 sets × 0x150), then the APO | C (format) / D (meaning) |
| `rtmbdrc` (40) | 0x2e4 bytes, multiband DRC | `RtkDat_LoadRtMbDrc` 0x52297c | APO | D |
| `RTHWEQ0..4` (0) | `HWEQ` + n × `{u8 nid, u8 coef_idx, u16 data}` | `LenovoMM_HardWareInit` 0x3f6ec0 | **codec COEF writes** (§2.2) | C |
| `RTEQVOLEX` (0) | chained 0x38-byte `EQLV` headers + payload | `EqVol_LoadDat` 0x4e63e4 | **codec NID 0x53/0x54** (§2.3) | C (path) / D (fields) |
| `RTEQ<vid>…` / `RTDRC<vid>…` (0) | n/a | `RtkDat_FindEqDrcByCodec` 0x390f8c (other-OEM class) | n/a | D |

**EQEX record (0x80 bytes), from the clamp code in `RtkEq_ValidateParamRecord` 0x51fe94 (D):**
- Header:
  - `u32 enable_mask`: b0 = pre-gain, b(i+1) = band i.
  - `i32 pre_gain`: range ±1200, in 0.01 dB.
  - `u32 x`: range 50..2000, default 500. Meaning unknown.
- Then 9 × `{i32 gain, ±1200 (0.01 dB); i32 freq_hz, 1|10..80000, default 15000; i32 q, 1..10000, default 5000}`.
- A field out of range clears its enable bit.

These are parametric values, not coefficients. The APO designs the filters, so the coefficients depend on the sample rate.

**ACPI source (D):** when `dev+0x422c` b27 is set, `RtkEq_LoadAcpiRtcfEq` 0x51f9b4 scans the BIOS area for `RSD PTR `, walks the RSDT for a table `RTCF` and copies its `EQ01` sub-block.
- `RtkEq_GetAcpiRtcfBlob` selects `EQEX`/`EQX3` or `DrcT` records from that block.
- MS-16V5 has no `RTCF` table (C, `/sys/firmware/acpi/tables`).

**Acer source:** the `RtkAcerM` blob (0x52270c) fills `dev+0xfb20` with per-SSID EQEX/DrcT fallbacks.

## 2. Codec hardware EQ paths

### 2.1 `HwEq` object: "HWEQReverse" (BIOS-programmed EQ, re-synthesised per rate)

**Creation:** `HwEq_Init` 0x47ca4, at `AzX+0x400`, called from `AzX_HardWareInit` (registry `Settings\HWEQReverse_Init`).

**Codec gate:** it does anything only for these codec ids (C):

| Codec | EQ NIDs | Gate | Layout table |
|---|---|---|---|
| 0x225, 0x256 | 0x53 + 0x54 | NID 0x53 idx 0 b10:4 ≠ 0 | `g_HwEqBands_ALC225_256` 0x196050 |
| 0x255 | 0x53 + 0x54 | same | `g_HwEqBands_ALC255` 0x195ff0 |
| 0x269 | vendor NID | COEF 0x0f b12:8 ≠ 0 | 0x1960c0 |
| 0x275 | vendor NID | COEF 0x10 b11:6 ≠ 0 | 0x195f90 |

- **0x274 is not handled** (C).
- The gate bits mean "the BIOS loaded an EQ" (I).

**Flow (C/D):**
1. Read every band's coefficients back from the codec.
2. Reverse them to (gain dB, fc, Q):
   - `HwEq_RevShelf1A/1B` for first-order shelves.
   - `HwEq_RevPeak` for peaking bands.
   - `HwEq_RevBand3` for type-3 bands.
3. Synthesise 0x80-byte COEF images for 44.1, 48, 96 and 192 kHz (`HwEq_SynthForRate`).
4. On each render-format change (`AzX_OnStreamFormatChange` 0x235d88, AzX slot 95), `HwEq_ApplyForRate` 0x49218 does the following:
   1. Clear the enable bit.
   2. Write the bands for the new rate.
   3. Restore the enable (`HwEq_SetEnable` 0x49068).
5. The destructor restores the original table (`HwEq_Restore_Destroy` 0x48928).

**Coefficient formats (C, from the conversion helpers):**
- 16-bit Q2.13: `x / 8192`. Encode with `round(x * 8192)`, saturating.
- 32-bit split words, type 5/6 hi/lo halves: `x / 2^25`.

**Shelf math (D):** `dB = 20 log10(2g + 1)`, `fc = atan((1 - p) / (1 + p)) · fs / π`.

**Band types (D):**
- 1 / 2: first-order shelf (two indices).
- 3: three-coefficient band.
- 4: peaking biquad (three indices).
- 5 / 6: 32-bit hi/lo halves.

| Codec | Bands per NID |
|---|---|
| 225/256 | shelf (3, 4), one 32-bit band (5-0x0a), 4 peaks (0x0f-0x1a), shelf (0x1b, 0x1c) |
| 255 | shelf, type-3 band (5-7), 4 peaks (8-0x13), shelf (0x14, 0x15) |
| 269 | shelf, 3 peaks, shelf (0x10-0x1c) |
| 275 | shelf, 3 peaks, shelf, type-3 band (0x31-0x33) (0x11-0x1d, 0x31-0x33) |

**Enable and commit (D):**
- 225/255/256: NID 0x53 idx 0 b14.
- 269: COEF 0x0f b15.
- 275: COEF 0x10 b14, COEF 0x1e b7, and b11 on rev ≥ 6.
- Writes are plain coefex writes with the EQ disabled. There is no separate commit on this path.

### 2.2 Lenovo posture EQ (`RTHWEQ0..4`, customer 0x19 only)

**Class (C):**
- Factory: `AzCLenovo_Factory` 0x407ae4.
- Object: pool tag `LENO`, `vtbl_LenovoMM` 0x15e9c0.

**Load (C):** `LenovoMM_HardWareInit` (slot 10) loads five COEF write lists, logged under `MMLidInfo` as `NID=%02X CoeIdx=%02X CoeData=%04X`.

**Apply (C):** `LenovoMM_ApplyPostureEq` 0x3fd204 replays one list with `Hda_CoefExUpdate` (plain writes, mask 0). The list is chosen from the lid state and the mode:

| Lid / mode | Set | String |
|---|---|---|
| lid closed | 1 | "EQ1 Close" |
| mode 1 (default) | 0 | "EQ0 Laptop" |
| mode 2 | 1 | "EQ1 Flat" |
| mode 3 | 2 | "EQ2 Tablet" |
| mode 4 | 3 | "EQ3 Stand" |
| mode 5 | 4 | "EQ4 Tent" |

**Triggers:**
- Init: slot 27, `LenovoMM_InitStateCustomized`.
- Posture/lid notification: `LenovoMM_OnModeLidChange`, with registry `_LastMM` / `_LastLidClose`.

**Applicability:**
- The registers it writes are whatever the DAT lists; neither DAT has any `RTHWEQ` section.
- MSI is customer 8 (`AzCMSI`), so this class is never created here (C).

### 2.3 `EqVol` codec-DSP EQ/volume (`RTEQVOLEX`)

**Gate:** `EqVol_Init` 0x4e2208 (pool `EQLV`, `vtbl_EqVol` 0x1623e0) runs only when `dev+0x41e8` b7 is set. Only the other-OEM function 0x54c67c sets that bit, and only when COEF 0x82 (HwFeatureLevel) > 5. MS-16V5 reads 4 (C).

**Registry:** `EQVol\DATBUFFERS`, with `DefFF` / `DefPOS` defaults (form factor / posture).

**Write sequence (D):** `EqVol_WriteN53N54` 0x4e8c20:
1. Per channel (NID 0x53 L, 0x54 R): idx 3, 4, 0x1b, 0x1c, 0x1d.
2. NID 0x53 idx 0 = the saved control value.
3. Set idx 0 b15 (update strobe, I).

**Enable / disable (D):** `EqVol_SetN53Enable` 0x4e924c:
- On: `ctrl | 0xc41c`, wait 10 ms, then `ctrl | 0x4c1c`.
- Off: clear b11, wait 10 ms, clear b14.

**ALC274 chip object:** slot 4 (`AzCALC274_SetN53EqEnable` 0x5a88e8) writes the same b14. Its callers are EqVol and other-OEM classes (C), so it never runs here.
- The earlier label "idle power-save" (`ALC274-COEF-REACHABLE.md` §4) is superseded: b14 is the processing-EQ enable (D).

## 3. Selection and (re)application of the APO EQ/DRC

**EQ index:** `dev+0x4b94`, set by `AzX_SelectEqIndex` 0x237650 (C).
- Restored from registry `MEQIdx` at init when policy bits allow.
- Also set from front-panel-JD and OEM property paths.
- It selects `RTEQEX<n>` / `rtkhdrc<n>`.

**`EQMODE` (`Settings`, 0..2)** picks one of three preset banks (C). Gated by policy bits `dev+0x4230` b6, `dev+0x42b0` b10, `dev+0x423c` b22.
- `AzX_SelectEqModeBank` 0x2374d8 copies the bank into the active buffer.

**`DRCMODE` (0..2)** picks one of three DRC sets (`AzX_SelectDrcModeBank` 0x2375fc) (C).

**Publishing (C):** `RtkEq_PublishToApo` 0x1ea1c (a flat default when EQ is off for the current device) and `RtkDrc_PublishToApo` 0x1f1d34 write through `RtkFx_SetEndpointProperty` 0x1f4ce4.
- Target: `MMDevices\Audio\Render\{ep}\FxProperties`.
- Value format: REG_BINARY `{u32 0x41 (VT_BLOB), u32 size, data}`.
- PKEYs: `{3ba0cd54-830f-4551-a6eb-f3eab68e3700}`:

| pid | Content | Effect id |
|---|---|---|
| 3 | EQ | 2 |
| 0x12 | EQ, second stream | 0x68 |
| 7 | DRC | 0xc |
| 0x19 | DRC, second stream | 0x78 |

**When it runs:** init (`AzX_InitStateCustomized`), jack or device-type change (`AzX_PinWidgetDeviceTypeChangeCustomized`, `TempDisFPJD`), and EQ-index/mode changes.

**Registry on this machine (C, SYSTEM hive):**
- No `EQMODE`, `DRCMODE`, `MEQIdx` or `HWEQReverse_Init`.
- `Settings\EQ_AGC_CONTROL = 0` and `ForceSST = 1`.
- `EQ_AGC_CONTROL` has two users:
  - 0x137748: an other-OEM KS property handler. It stores the value and, from a property, toggles NID 0x53 idx 0 b14 (a user "EQ on/off"). This further supports b14 = EQ enable.
  - 0x45e0dc: the `AudienceMode` handler, reachable in the call graph. Its only literal COEF write is NID 0x20 COEF 0x0a.
- Neither runs an EQ path on this SKU (D).

**`Featurebyte*`:** `FeaturebyteEQ` (0x26b924) and `FeaturebyteForDistance` (0x83718) are registry-backed OEM feature bytes in other-OEM classes (D, not followed further).

## 4. APO (`RltkAPOU642.dll`)

**Intake (C):** the PKEYs above are read in the property-store paths (`FUN_180090530`, `FUN_1800e3090`, `FUN_1800a7280`).
- Labels: `PKEY_Rtk_EqParams` 0x1806bf160, `PKEY_Rtk_DrcParams` 0x1806bf1c0, plus the `...2` variants.

**Software EQ/DRC classes (RTTI, C for the names):**
- EQ family: `EQ`, `EQPlus`, `CascadedEQPlus`, `CascadedPeakEQ`, `ExEQ`, `ConEQ`, `BpfEQ`, `EQMC`, `EQTool2..5`.
- `EQTool2..5` probably match `EQEX` / `EQX3` / `EQX4` / `EQX5` (I).
- Filters and helpers: `LHPF`/`ExLHPF`, `BB2_HPF`, `BB2_PREHPF`, `FIRFilter`, `FIRDesign`, `IIR2FIR`, `CasSameBiquad2Ch2/4`, `DynamicPeakFilter`.
- Level and dynamics: `AdaptiveVolumeEQ`, `fltDRC`, `DRCLt`, `MBandDRC`, `DpSpk_EqPwr`.
- Each class has an `…API` wrapper.

**`CSkylakePP*` (Intel SST offload, C/D):**
- `CSkylakePPController_Init` 0x18011eae0 finds the SST processing node through `IMMDevice → IDeviceTopology`.
- It then uses `IKsControl::KsProperty` with two property sets:
  - `{3a2f82dc-886f-4baa-9eb4-082b9025c536}` id 6: node id.
  - `{bae9ce37-aa99-4bc7-9bdf-4cbf3d23e1b9}` id 0/1: module list, 0x94-byte entries matched by module GUID.
- The parameters go to Intel DSP firmware modules, not to the codec or the amp.
- `SkylakePP_CreateOffloadEffects` 0x18007e550 creates only third-party/SEP wrappers: DAX2, ICEPower, MaxxAudio, SEP, SoundAlive, StudioSound.
- `CSkylakePPEQ` / `CSkylakePPDRC` factories (0x18011dc20 / 0x18011db20) have no code caller (only `.pdata`). The SST EQ/DRC offload is unused in this build (D).

**Conclusion:** no "hardware" EQ is reached from the APO. Its EQ and DRC run on the host CPU (C for the absence of codec/amp register paths in the APO; I for SST EQ never running).

## 5. Register maps

### 5.1 ALC274 / ALC225 family processing EQ: coefex NID 0x53 (L), 0x54 (R)

`rtk-regs` `alc274::proc_eq`. On ALC274 nothing touches this block on MS-16V5. Whether this silicon revision implements it is open.

| idx | Name | Meaning | Conf |
|---|---|---|---|
| 0 (0x53 only) | `PEQ_CTRL` | b15 update strobe (I), b14 EQ enable (D), b11 / b10 / b4:2 set in the EqVol enable sequence (D) | D |
| 1 | `PEQ_AGC_MUX` | b3:0 AGC mux (upstream ALC283) | upstream |
| 2 | `PEQ_02` | b15 pulsed at init (upstream ALC225/256) | upstream |
| 3, 4 | shelf 1 | pole p, gain g (Q2.13) | D |
| 5-0x0a | 32-bit band | hi words 5/7/9, lo words 6/8/0x0a (225/256); type-3 band 5-7 on 255 | D |
| 0x0f-0x1a | 4 peaking bands | 3 Q2.13 words each (225/256) | D |
| 0x1b, 0x1c | shelf 2 | pole, gain (225/256) | D |
| 0x1d | ? | written by EqVol after 0x1b/0x1c | D |

**Ordering:** disable (b14 = 0), write the coefficients, then enable. EqVol also sets b15 afterwards. The coefficients are per sample rate (re-synthesised for 44.1/48/96/192 kHz).

### 5.2 RT1316 `0xc200-0xc3a3`

`rtk-regs` `rt1316::eq` and REGS; extends `RT1316-REGISTERS.md` §8 and an earlier unpublished hardware-EQ report.

| Addr | Name | Content | Conf |
|---|---|---|---|
| c200 | `EQ_CTRL1` | default 0x40, vendor INIT 0xc0 | vendor data + I |
| c201 | `EQ_STATUS` | volatile, 0x80 | upstream + measured |
| c202 | `EQ_EN` | b7/b6 bank or channel enables; POWERON 0xc0, POWEROFF 0 | vendor data + I |
| c203 / c217 / c22b / c23f | `BQ_L1/L2/R1/R2` | 5 × BE32 Q4.27 `b0 b1 b2 a1 a2`, `H = (b0 + b1 z⁻¹ + b2 z⁻²) / (1 + a1 z⁻¹ + a2 z⁻²)` | format: vendor data + upstream + measured; L/R: I |
| c261 / c265 / c269 / c26d | `EQ_GAIN0..3` | BE32 Q4.27 (pre/post L/R?) | I |
| c303 / c317 / c32b / c33f | `BQ_L3/L4/R3/R4` | second bank | I |
| c380 / c389 / c392 / c39b | `DRC1_L/R`, `DRC2_L/R` | 9 bytes: BE16 time, BE16 time, BE16 0, thr, thr, mode (`c388` / `c391` = mode) | I |

**Driver path:** `RTKAMPI` op 1/2 writes only, one byte per transaction over the bridge.
- No commit register.
- Designed for 48 kHz.
- `RTKVHD64.sys` has no literal in this range.
- MSI_131E writes none of it.

## 6. Open questions

1. ~~Does this ALC274 revision implement NID 0x53/0x54?~~ Yes, measured 2026-10-15 (§7).
2. Exact semantics of `PEQ_CTRL` b15/b11/b10/b4:2, and of idx 0x1d.
3. Band type 3 and the 32-bit band (types 5/6): filter shape.
   - The 0x80-byte synth images (`HwEq_SynthForRate`) are not decoded.
4. RT1316 biquad L/R and bank roles, the gain words and the DRC fields (carried over from the earlier report).
5. Which APO class consumes PKEY pid 3 for `EQEX` versus `EQX3/4/5` (the EQTool2..5 mapping is inferred).
6. The policy bits that gate `EQMODE`/`DRCMODE` come from the `GlobalPolicy` blob. Their MS-16V5 values were not decoded here.

## 7. Measured on MS-16V5 (2026-10-15, read-only)

Idle, no stream; `SET_COEF_INDEX` + `GET_PROC_COEF` only, index re-selected for every read; RT1316 through
the kernel regmap (debugfs `registers`). The raw dumps are not published; the values below are the findings.

**ALC274 coefex NIDs** (idx 0..0x9f; all other indices read 0):

| NID | Non-zero (idx=value) | Reading |
|---|---|---|
| 0x50, 0x51, 0x52, 0x55, 0x5a, 0x5c | none | absent (an absent NID answers 0; 0x51 = ALC5505 slot, 0x5c = eFuse/V-I block of other codecs) |
| **0x53** | 00=0008, 09=0200, 1d=0800, 1e=0800 | **EQ block present**; `PEQ_CTRL` = 0x0008: b14 = 0 (EQ off), b3 set |
| **0x54** | 09=0200, 1d=0800, 1e=0800 | same register file as 0x53 without the control word: L/R pair confirmed |
| 0x56 | 00=cf00, 02=0098, 03=0004 | present, unmapped |
| 0x57 | 00=24c4, 01=08af, 02=1400, 03=80a0, 04=822c, 05=1800, 06=20a3 | HP amp (`HpAmp`) |
| 0x58 | 00=3888, 01=2000, 03=31cc, 0f=f080, 11=0621, 14=c000, 15=1142, 16=fcbc, 17=fac8, 18=1f1f, 19=0013, 1a=008a | HP depop (`HpDepop`); 0x18 b12:8 = 0x1f is the "calibration failed/saturated" pattern Windows retries on |
| 0x5b | 00=1130, 01=8540, 03=0800, 04=03ca, 05=2f82, 07=0700, 08=0540 | present, unmapped |

The EQ coefficient words read 0 (bands 3..0x1c) apart from idx 9 = 0x0200 and 0x1d/0x1e = 0x0800, the
reset state: the block exists on this revision but is disabled and unprogrammed. The register file ends at
idx 0x1e (0x1f..0x9f read 0), matching the 0x00-0x1d layout of §5.1 plus one word.

**RT1316 `0xc200-0xc3a3`** (idle): `c200` = 0x40, `c201` = 0x80, `c202` = 0x00 (EQ off), all eight biquad
slots at identity (`b0` = 0x08000000: c203, c217, c22b, c23f and the second bank c303, c317, c32b, c33f),
gain words c261/c265/c269/c26d = 1.0 (0x08000000), DRC records 0. So the second bank exists in hardware with
the same layout, and the vendor INIT does not set `c200` b7 on this SKU.
