# Speaker DC resistance (R0) measurement in the Realtek APO

How `RltkAPOU642.dll`, the user-mode APO, measures the voice-coil DC resistance R0 of each speaker on the MSI
Stealth GS66 12UHS (ALC274 + RT1316, DAT blob `MSI_131E`), and what we need to reproduce it on Linux.
This is a clean-room description: algorithm, constants and data layout only. The Ghidra labels are applied by
`ghidra/ApoSpkProtLabels.java` (addresses use image base 0x180000000).

The Linux implementation is the resistance model in speakersafetyd (`src/resistance.rs` of the
`msi-ms16v5` branch, see `speakersafetyd/README.md`).

## Summary

- R0 is a **narrow-band |V|/|I| ratio at 17.578125 Hz**, taken from the amp's V-sense and I-sense feedback.
  There is no LMS or adaptive filter. Each signal goes through two identical 2 Hz-wide band-pass biquads,
  rectification and a ~170 ms one-pole low-pass. The ratio is refreshed every 52.5 ms.
- The APO has a **pilot-tone generator** at the same 17.578125 Hz. It is off by default, and nothing in the APO's
  parameter interface turns it on. On Windows, R0 is therefore estimated from whatever energy the playback signal
  (and amp/DAC noise) puts in the 16.6–18.6 Hz band. Any excitation in that band works, because V/I there is
  |Z(17.6 Hz)| ≈ Re.
- Calibration is **one-shot per APO instance**. If no R0 is stored and `ClearR0 == 0`, the first 302 process calls
  (≈3 s of streaming at 10 ms periods) each write the latest estimate to `RSA0_R0_L/R` as `floor(2^24 / R)`.
  Estimates outside `[0.6, 1.4] × Re_nominal` (Re_nominal = 4.0 Ω for this machine) are written as 0.
- The APO does not switch amp modes. Its only output channel is the registry (`HKLM\SOFTWARE\Realtek\SpkProtection`),
  which the kernel driver reads.

## 1. V/I data path

### Topology

| Object | Role |
|---|---|
| `SEP` (`SEP_*`) | Multi-speaker wrapper. Holds up to 4 `SepChannel` blocks of 0x940 bytes. |
| `SepChannel` | Holds `SpkProtParam` (0xc0), `SpkPilotCfg` (0x18), `SpkProtStatus` (0x834), `SpkRuntimeCfg` (0x1c) and an `APGG`. |
| `APGG` | Per-speaker core. Owns `DCResistance`, `Excursion`, `TemperatureEst`, `Gain` and `GainTemperature`. |

### Feedback stream

`SEP_Init` (`0x1805b49a0`) takes these parameters:

| Parameter | Allowed values |
|---|---|
| nOut | ≤ 4 |
| fsOut | 48k, 96k or 192k |
| nSpk | ≤ 4 |
| fsVI | 12k, 24k, 48k, 96k or 192k |
| decimate flag | — |

- **Format.** The V/I feedback arrives as one interleaved float buffer with `2*nSpk` channels. In our case that is
  the codec ADC loopback (SmartAMPVILoopbackPinId/ADCId).
- **Decimation.** With fsOut = 48k and the decimate flag set, VI at 24k/48k/96k/192k is decimated to 12 kHz.
- **Block size.** Processing runs in 1 ms blocks: `fsOut/1000` output frames and `fsVI/1000` VI frames.
- **Sample rates the DCR accepts.** `DCResistance_Init` accepts only 48000, 24000 or 12000.

### Channel order (`SEP_MapFeedbackChannels`, `0x1805b8950`)

The order depends on `modelId`. This machine reports modelId **0x3369** with 2 speakers.

1. If the buffer holds at least 3 frames, take the first sample and compute
   `r = (int)floor(x * 2^31) >> 8 & 7`. That is bits 8..10 of the sample as a left-justified 32-bit word, so the
   amp tags the stream. If `r ≥ 2*nSpk`, set `r = 0`. Otherwise reuse the previous `r`.
2. Map the channels:
   - `ch[(4-r)&3] = I0`
   - `ch[(5-r)&3] = I1`
   - `ch[(6-r)&3] = V0`
   - `ch[(7-r)&3] = V1`

   With r = 0 the frame is `[I0, I1, V0, V1]`. Other model IDs use other tables.

### Scaling (`SEP_ProcessBlock`, `0x1805b6d90`)

Each sample is multiplied by `10^(dB/20)`, with the dB values taken from `SpkProtParam`:

| Signal | Field | Value for MSI_131E | Full scale |
|---|---|---|---|
| V | `vSenseGainDb` (+0x5c) | 23.6 dB | 15.14 V |
| I | `iSenseGainDb` (+0x60) | 19.4 dB | 9.33 A |

So R = 1.622 × (digital |V| / digital |I|).

`APGG_Process` then divides I by `iScale = 1 + (T_ambient − tRef) × iSenseTempCoef`. The coefficient is 0 for this
machine, so `iScale = 1`. An optional V→I crosstalk subtraction is controlled by `SpkPilotCfg.xtalkEnable`, which is
off by default.

### Relation to playback

The R0 estimator uses only V and I. Playback matters to it in two ways only:

- **Pilot tone.** When `pilotEnable` is set, `SEP_ProcessBlock` adds `10^(pilotLevelDb/20) × sin(2π·17.578125·n/fs)`
  to every output channel. The phase counter wraps at `round(fs/17.578125)` samples (2731 at 48 kHz). The output is
  then clipped to ±1.
- **Silence.** Program material is the only excitation when the pilot is off.

Playback is used for the excursion prediction, which is not covered here.

## 2. Estimator (`DCResistance`: `_Configure` at `0x1805bad50`, `_Process` at `0x1805ba830`)

### Filters (identical chains for V and for I)

1. **Band-pass, two cascaded biquad sections** (direct form II, same coefficients):
   - f0 = **17.578125 Hz**. It is 46.875 Hz when `modelId ∈ {0x2789, 0x278a}`.
   - Q = f0 / 2, so the bandwidth is 2 Hz.
   - K = tan(π·f0/fs) and d = 1 + K/Q + K².
   - b0 = (K/Q)/d, b1 = 0, b2 = −b0.
   - a1 = 2(K² − 1)/d and a2 = (1 − K/Q + K²)/d, with y = b·x − a·y.
2. **Rectify:** |x|.
3. **One-pole low-pass:** `y[n] = α/2·(x[n] + x[n−1]) + (1 − α)·y[n−1]`, with α = 2^−N.
   - N = 13 at 48 kHz when `algoMode < 50`. Otherwise N = min(algoMode − 46, 23).
   - N becomes N − 1 at 24 kHz and N − 2 at 12 kHz.
   - This gives τ ≈ 2^13/48000 ≈ **171 ms** at every rate.
   - On MSI_131E, `algoMode` = 4.

### Ratio

- The filtered values are written into a 12-sample slot buffer.
- After `blocksPerUpdate × 12` samples the ratio is recomputed. `blocksPerUpdate = (fs/100·14)/32`, which is 210 at
  48 kHz, so the period is 2520 samples or **52.5 ms**.
- The new value is

  `R = (1/12) · Σ_{k=0..11} Venv[k] / (Ienv[k] + 1e-10)`

  using only the 12 most recent samples.
- Between updates R holds its value. The initial value is 4.0 Ω.

### Timing

Each section's band-pass envelope settles in about 1/(π·2 Hz) ≈ 160 ms. Together with the LPF, a stable value takes
roughly 0.5–1 s of in-band excitation.

### Hold

`APGG_Process` calls the estimator only while `hold == 0` (`SpkRuntimeCfg.hold`). Otherwise R keeps its last value.

### Temperature (`Temperature_FromR`)

When `temperatureEnable` is set, T = T0 + (R/R0_stored − 1)/α.

| Parameter | Value for MSI_131E | Default |
|---|---|---|
| α (`alphaTcr`, +0x84) | 0.00358 /°C | 0.00393 |
| T0 (`tRef`, +0x8c) | 25 °C | — |

R0_stored comes from the registry. So the stored R0 must be the **cold** resistance, and every later R is the hot
Re(T). The APO does no temperature compensation when it stores R0. That works because calibration happens in the
first 3 s, while the coil is still cold. For models 0, 0x11d and 0x11f the ambient temperature comes from a codec
coefficient: NID 0x5c, index 0x69, `(v & 0x3ff) × 0.25 °C`, accepted only if 10 < T < 60. For our model it is fixed
at 25 °C.

## 3. When calibration runs (`SpkProt_PublishR0AndState`, `0x18006b930`, once per APO process call)

Offsets in this section are relative to the publisher's `this`.

### State loaded at init (`SpkProt_LoadR0Config`, `0x1800708e0`)

- **Stored R0.** For modelId > 0x3318 the APO reads `RSA0_R0_L/R` (and `RSA1_R0_L/R`) and converts each with
  R = 2^24/value. Older models use `R0_*_MSB/LSB` instead.
- **Gate check.** Each R0 is checked against `[0.6, 1.4] × Re_nominal`, where Re_nominal is `SpkProtParam.reNominal`
  at +0x40 (4.0 Ω). If any speaker fails, all stored R0 values are set to 0.
- **Other values.** The APO also reads `SaveCurrentR0` (+0x6250) and `ClearR0` (+0x6254).

### Calibration condition (checked every call)

`(R0_L == 0 && ClearR0 == 0) || SaveCurrentR0 == 1`, and the window counter at +0x62bc is ≥ 0.

### Calibration window

- The counter at +0x62bc counts 0..301 and then stays at −1. Nothing resets it, so the window is **once per APO
  instance**, about 302 process calls or ≈3 s at 10 ms periods.
- On each call the APO reads `status.R` (0x834-byte status, +0x80c) for each speaker.
  - If `0.6·Re_nom ≤ R ≤ 1.4·Re_nom`: value = `floor(2^24/R)`.
  - Otherwise: value = 0.
- With `SaveCurrentR0 == 0` it writes `RSA0_R0_L/R` (and `RSA1_*` for 3 or 4 speakers). With `SaveCurrentR0 == 1` it
  writes `Cur_RSA0_*` instead, as a readout of the current hot R.
- The last write wins, so the stored R0 is the estimate after ≈3 s.
- The Windows values decode to `0x0038275e` → 4.559 Ω and `0x003b1420` → 4.330 Ω. Both are inside 2.4–5.6 Ω.

### Hold and stream gating (every 100 calls)

1. The APO reads `KSSTATE` from the `SpkProtection` key. The driver writes this value.
2. If `KSSTATE == 3` (RUN) and the endpoint property at +0x3ad4 is 1, then for each speaker:
   - `hold = 0`
   - `storedR0 = R0_x`
   - `ambient = 25` (or the sensor value for older models)

   These are sent through `SEP_SetRuntimeCfg`.
3. Otherwise `hold = 1`, which freezes the DCR and temperature estimate.

The R0 written during the window is therefore the estimate while the stream is running.

### Test tone, volume, silence

- No test tone is played. The pilot generator is disabled:
  - `g_SepPilotCfgDefault.pilotEnable = 0`.
  - Its only setter, `SEP_SetPilotCfg`, is not reachable from the parameter-GUID dispatcher `RtkFx_SetParamByGuid`.
- There is no volume or silence check. If there is nothing in band, the ratio is noise and usually fails the gate, so
  0 is written and the APO retries on the next instance.

### Diagnostics

Diagnostics are written periodically: every 11th call (counter +0x62b0), when the flag at +0x62a8 is set.
They are `ExcPrediction_*`, `ExcRmsPrediction_*`, `SepGainDb_*`, `TempPrediction_*` and `TempGainDb_*`, written as
strings.

## 4. RTSPKPT fields used (per-speaker 0xac-byte record = `SpkProtParam`)

### Record layout

- The RTSPKPT section for `MSI_131E` starts with **two 0xac-byte records**, one per speaker, at 0x000 and 0x0ac.
  The section holds four 0x21a4-byte profile blocks (at 0x0, 0x21a4, 0x4348, 0x64ec), see §6.
- The APO receives each record as a `VT_BLOB` endpoint property and loads it in `SpkProt_LoadSpeakerParams`. The host
  appends 0x14 bytes to make the 0xc0-byte `SpkProtParam`.

### Fields

| Off | Value (MSI_131E) | Meaning | Status |
|---|---|---|---|
| 0x00 | 1 | enable | confirmed |
| 0x04 | 1 | excursion stage enable | confirmed |
| 0x08 | 1 | temperature estimate enable | confirmed |
| 0x0c | 0x3369 | modelId. Selects the DCR frequency, the channel map and the RSA registry format. | confirmed |
| 0x10 | 4 | algoMode. Sets the DCR LPF shift; 4/5/≥50 also gate a Butterworth pre-filter. | confirmed |
| 0x24 | 0.0006 | Xmax (m) | probable |
| 0x3c | 0.4 | excursion parameter | — |
| 0x40 | **4.0** | Re_nominal in Ω. Basis of the R0 gate. | confirmed |
| 0x54 | 100 | excursion-stage power-envelope time (ms), see §6 | confirmed |
| 0x5c | **23.6** | V-sense gain (dB) | confirmed |
| 0x60 | **19.4** | I-sense gain (dB) | confirmed |
| 0x6c | 300 | pre-filter frequency (capped at 150) | probable |
| 0x84 | **0.00358** | voice-coil α (/°C) | confirmed |
| 0x88 | 0 | I-sense temperature coefficient | confirmed |
| 0x8c | **25** | T_ref (°C) | confirmed |
| 0x90..0xa8 | 10, 100, 90, 80, 170, 340, 680 | temperature margin/limit/warn/release (°C) and attack/release time constants (ms), see §6 | confirmed |

The excursion-model floats at 0x18..0x34 (`100, 200, 200, 6e-4, 3.6e-4, 3.5e-4, 2.8e-4, 0.375`) feed the Excursion
stage and are not needed for R0.

## 5. Writes towards the driver

- The R0 path never sends an IOCTL or KS property to switch the amp mode or protection.
- The APO's only outputs are registry values under `HKLM\SOFTWARE\Realtek\SpkProtection`:
  - `RSA0_R0_*` and `Cur_*`
  - `R0_*_MSB/LSB` and `Check_R0*_ohmx10` for models 0x11d and 0x11f
- The kernel driver reads `RSA0_R0_*` and enables Advance mode when R0 is present.
- Register reads: `Hda_ReadProcCoef` (`0x180053180`) sends HDA verbs 0x5/0xC through `IOCTL_KS_PROPERTY`
  (0x2f0003). This is used only for the temperature and bypass bits on models 0, 0x11d and 0x11f.

## What Linux needs

### 1. V/I capture

Capture the codec's VI-loopback ADC as a 4-channel interleaved stream:

- Rate: 48 kHz, or 12/24 kHz.
- Format: preferably S32_LE, so the r-tag in bits 8..10 of the first sample survives. With r = 0 the frame is
  `[I_L, I_R, V_L, V_R]`, but verify the r-tag or the order on hardware.
- Scaling: V × 15.14 and I × 9.33. Only the ratio of the two scales (1.622) matters for R.

### 2. Excitation

The estimator needs energy at 17.578 Hz. A deterministic Linux calibration should add a pilot sine at
**17.578125 Hz** to both speaker channels while capturing V/I. This is what the APO's disabled pilot path would do.

- Duration: at least 3 s.
- Level: low. The APO's level default is not meaningful (0 dBFS, and the pilot is disabled). Start around −40 to
  −30 dBFS and raise it until I is well above the noise floor.

Relying on program material, as Windows does, is fragile.

### 3. Estimator and storage

1. Run the DCR filter chain above and take R after about 2–3 s.
2. Gate R to `[0.6, 1.4] × 4.0 Ω`.
3. Store `floor(2^24/R)` per speaker, cold.

Then use that value wherever the driver needs R0. For example, Advance mode is enabled only when R0 is present.

## Open questions

- **Pilot tone.** Does anything else, such as another APO build or the driver, enable the pilot (`SEP_SetPilotCfg`,
  vtable slot 6)? None was found in this DLL, so the Windows R0 comes from program content and noise. The real pilot
  level is unknown.
- **VI stream.** The r-tag, the VI sample rate and the decimate flag must be confirmed on the live stream.
- **Endpoint property.** The property at +0x3ad4 (`DAT_1806bf1a8`), which must be 1 for `hold = 0`, has not been
  identified.
- **`ClearR0`.** Its semantics are odd: a non-zero value blocks recalibration. Deleting the values is probably done
  elsewhere (driver or GUI).

## 6. Temperature limits and gain law (RE, 2026-10-12)

Static analysis of `RltkAPOU642.dll` plus the `MSI_131E` RTSPKPT values. Section offsets are into the 0xac
record. APGG offsets = record offset + 0xb0.

### 6.1 Objects

| Object | Where | Notes |
|---|---|---|
| `GainTemperature` (0x38 bytes, tag `0TNG`) | ctor `0x1805bc7c0`, vtbl `0x18141d708` | one per speaker, `APGG+0x38` |
| `_Init(fs)` | `0x1805bc840` | fs ∈ {48k, 24k, 12k} (the APGG/VI rate), gain state `g` (+0x0c) = 1.0 |
| `_Configure` | `0x1805bc870` | called from `APGG_SetParams` (`0x1805ba230`, at `0x1805ba4c7..ba525`) |
| `_Process(margin, T, gainOut[], n)` | `0x1805bc0e0` | called from `APGG_Process` (`0x1805b9922..b993d`) once per 1 ms block, writes n per-sample gains |
| `_Coef(ms)` | `0x1805bc940` | `c = 1 / (fs · ms · 0.001)` |

### 6.2 Record fields (complete list of APO readers)

| Off | Type | MSI_131E | Meaning | Evidence |
|---|---|---|---|---|
| 0x00 | int | 1 | speaker enable (any enabled → SEP active) | `SEP_IsEnabled` `0x1805b4820` |
| 0x04 | int | 1 | excursion limiter enable (else exc. gain = 1) | `APGG_ExcursionGain` `0x1805b9a70` |
| 0x08 | int | 1 | temperature stage enable (else temp. gain = 1) | `APGG_Process` `0x1805b9820` |
| 0x0c / 0x10 | int | 0x3369 / 4 | modelId / algoMode (see §2). algoMode 5 forces exc. gain 1.0 | `APGG_ExcursionGain` |
| 0x14 | int | (host) | overwritten per speaker by the host with `(int)(f × 65536)`, f from host+0x3f7c/0x3f80; meaning unknown | `SpkProt_LoadSpeakerParams` `0x180094bc0` |
| 0x18, 0x1c | float | 100, 200 | excursion-limiter parameters | `APGG_SetParams` → `gain` vtbl+0x18 |
| 0x20 | float | 200 | copied, no reader found | – |
| 0x24 | float | 0.0006 | Xmax (m): excursion model, limiter, status+0x810 | `APGG_SetParams` |
| 0x28, 0x2c, 0x30 | float | 3.6e-4, 3.5e-4, 2.8e-4 | limiter excursion levels (m; 0x2c and 0x30 are passed squared), status+0x814..0x81c | `APGG_SetParams` |
| 0x34, 0x38 | float, int | 0.375, 1 | limiter step (dB) and mode | `APGG_SetParams` |
| 0x3c | float | 0.4 | excursion-model parameter | `APGG_SetParams` → `excursion` vtbl+0x18 |
| 0x40 | float | 4.0 | Re_nominal (R0 gate) | §3 |
| 0x44 | float | 0.0625 | copied, no reader found | – |
| 0x48 | int | **0** | band-split enable (channel 0 decides). 0 → full-band gain | `SEP_ProcessBlock` `0x1805b6d90` |
| 0x4c / 0x50 | int | 0 / 950 | band-split edges in Hz (471-tap filter at 48 kHz, low band 0..950 Hz) | `SEP_SetSpkParams` `0x1805b83c0` → `SEP_SetBandLimits` `0x1805b8020` |
| 0x54 | float | 100 | **power-envelope time (ms)** for the excursion stage, `coef = 1 − e^(−2.2/(fs·t))` (10–90 % time), APGG+0x88; not a temperature release | `APGG_SetParams`, `APGG_PowerEnvelope` `0x1805ba0a0` |
| 0x58 | **int** | **6** | **maximum attenuation, dB**: temperature floor `gMin = 10^(−6/20)` = 0.501; also the last argument of the limiter configure | `0x1805ba417` (`cvtdq2ps`), `GainTemperature_Configure` |
| 0x5c / 0x60 | float | 23.6 / 19.4 | V / I sense gain (dB) | §1 |
| 0x64 | int | 1 | excursion-envelope peak mode (uses 0.1 ms / 300 ms fixed coefs) | `APGG_ExcursionGain` |
| 0x68 | float | 0.1 | excursion-model parameter | `APGG_SetParams` → `excursion` vtbl+0x18 |
| 0x6c | float | 300 | Butterworth pre-filter on V and I before the excursion stage (cap 150 Hz; algoMode 4/5/≥50) | `APGG_Process` |
| 0x70..0x80 | int, float×4 | 0, 1, 3, 0.5, 1.5 | excursion-limiter parameters | `APGG_SetParams` (stack args) |
| 0x84 / 0x88 / 0x8c | float | 0.00358 / 0 / 25 | α, I temp. coef, T_ref | §2 |
| **0x90** | float | **10** | **plausibility margin**: T ≥ 0x94 + 0x90 (110 °C) → freeze | `GainTemperature_Process` (arg 1, from APGG+0x140) |
| **0x94** | float | **100** | **T_limit (°C)**: fast attack at T ≥ 100 | `_Configure` → +0x18; status+0x828 |
| **0x98** | float | **90** | **T_warn (°C)**: slow attack at 90 ≤ T < 100 | +0x1c; status+0x82c |
| **0x9c** | float | **80** | **T_release (°C)**: release at T ≤ 80; 80 < T < 90 = hold (hysteresis) | +0x20; status+0x830 |
| **0xa0** | float | **170** | fast-attack time constant (ms), clamped 1..5000 | +0x24 |
| **0xa4** | float | **340** | slow-attack time constant (ms) | +0x28 |
| **0xa8** | float | **680** | release time constant (ms) | +0x2c |

Hard-coded: step `s = 10^(0.375/20)` = 1.0441 (`0x18077a42c`, the same 0.375 dB as record 0x34, but not read from
it).

### 6.3 Law (per speaker, per VI sample)

T comes from §2: `T = T_ref + (R/R0 − 1)/α`. R is refreshed every 52.5 ms, so T is piecewise constant.

```
c(t_ms) = 1 / (fs · t_ms/1000)
if      T ≥ 110 or T is NaN:  g unchanged                          (freeze)
else if T ≥ 100:              g += (max(g/s, gMin) − g) · c(170)  (fast attack)
else if T ≥ 90:               g += (max(g/s, gMin) − g) · c(340)  (slow attack)
else if T > 80:               g unchanged                          (hold, hysteresis)
else:                         g += (min(g·s, 1)    − g) · c(680)  (release)
```

The rate does not depend on fs:

| Region | Rate | Time for 0 → −6 dB, or back |
|---|---|---|
| ≥ 100 °C | −(1−1/s)/0.17 s → **−2.16 dB/s**, exponential approach to −6 dB in the last 0.375 dB | ≈ 2.6 s to −5.6 dB |
| 90..100 °C | **−1.08 dB/s** | ≈ 5.2 s |
| ≤ 80 °C | (s−1)/0.68 s → **+0.56 dB/s** up to 0 dB | ≈ 10 s |

Thresholds as resistance ratio (α = 0.00358, T_ref 25): 80 °C = 1.197·R0, 90 °C = 1.233·R0, 100 °C = 1.269·R0,
110 °C = 1.304·R0. With R0 = 4.559/4.330 Ω: 5.46/5.18, 5.62/5.34, 5.78/5.49 and 5.95/5.65 Ω.

### 6.4 How the gain is applied (`SEP_ProcessBlock` `0x1805b6d90`)

- `APGG_Process` gets two per-speaker gain buffers: SEP+0xb0[i] = excursion gain, SEP+0xd0[i] = temperature gain.
- Linking uses an element-wise minimum (`DAT_1809a2e18` → `0x1804a4de0`, `b = min(a, b)`):
  `gExc = min_i excGain[i]`, `gTemp = min_i tempGain[i]`, `gExc = min(gExc, gTemp)`.
  So **one gain for all speakers**, the hotter or more excursion-limited one wins.
- Both are sample-and-hold resampled from the VI rate to the output rate (floor index), then
  `out = gExc · lowBand + gTemp · highBand`. With record 0x48 = 0 (this machine) there is no split:
  `lowBand` = input and `highBand` = 0, so `out = min(all excursion and temperature gains) · in` on every channel.
  With the split on, temperature alone would act above 950 Hz.
- Linear gain on the samples, no extra smoothing beyond the one-pole update above. The output is clipped to ±1.
- Diagnostics: `status.tempPrediction` = T, `status.tempGainDb` = 20·log10(g[0]) (`FUN_1804964d0`), published as
  `TempPrediction_*` / `TempGainDb_*` (§3).

### 6.5 Invalid R, hold, timing

- **The live R has no gate.** The 0.6–1.4 × Re_nominal gate only applies to storing and loading R0 (§3).
- **R0 = 0** (gate failed or not calibrated) gives T = +inf → freeze, so g stays where it is (1.0 from init).
  There is no temperature protection until a valid R0 is loaded.
- `SpkProt_LoadR0Config` reads R0 only when the APO initialises. As far as traced, an R0 calibrated during the
  running instance is used only by the **next** APO instance (confidence medium).
- **R implausibly high** (≥ 1.304·R0) → freeze. Below R0 (T < 25 °C), and R ≈ 0 when there is no V/I signal,
  → release.
- **hold = 1** (KSSTATE ≠ 3 or endpoint property +0x3ad4 ≠ 1, polled every 100 process calls ≈ 1 s): the
  temperature and excursion gains are forced to 1.0 for that block. The `GainTemperature` state is frozen,
  not reset. APGG starts with hold = 0 and `Temperature_New`'s R0 = 4.0 until the first poll.
- **The APO has no timer near 46 s.** Its only periodic counters are 302 calls (R0 window), 100 calls
  (KSSTATE poll) and 11 calls (diagnostics). `EnableSpkProtection` is written by the kernel driver, not by
  the APO (`RTKVHD64 FUN_004cdb80`: values 1/0, −1 when the gate `mgr+0x1b8` is set but the mode ≠ 10, −3 =
  restore the last value; it signals the events at +0x180/+0x198). Its caller and the 46 s delay were not
  traced.

### 6.6 What the "tables" at 0x2160/0x4304/0x64a8 are

They are not excursion tables. RTSPKPT (0x8698 bytes) is a memory image of **four 0x21a4-byte profile blocks**
starting at 0x0000, 0x21a4, 0x4348 and 0x64ec. Unused bytes hold the MSVC debug fill 0xCDCDCDCD. The last 4
bytes look like a checksum.

| Block part | Size | Content (block 0) |
|---|---|---|
| +0x0000 | 0x2160 | SpkProtParam[]: 2 records used, the rest is fill |
| +0x2160 | 0x1c | blob A: `enable = 0`, then (−900, 900, 135) per channel. Read by `SpkProt_LoadSpeakerParams` (property `DAT_1806bc2d0`) and pushed through RTKAPOAPI vtbl 0xcb0/0xcb8; function unknown |
| +0x217c | 0x10 | blob B: `enable = 0`, 4, 100, 100 (property `DAT_1806bc2e8`, vtbl 0xcc0/0xcc8/0xcd0); function unknown |
| +0x218c | 8 | two floats 0.001 |
| +0x2194 | 0x10 | fill, plus one dword `0xc0004800` |

- Blocks 0 and 2 are identical.
- Block 1 is a second speaker variant: Xmax 0.7 mm, levels 4.2e-4/3.3e-4, 0x3c = 0.33, band edge 700 Hz,
  α = 0.0036. Its temperature fields (0x90..0xa8) and 0x58 are the same.
- Block 3 is zero.
- How the host picks a block for the endpoint property blobs was not traced. The values above are block 0.

### 6.7 Linux daemon recipe

For each speaker, compute T from R (§2, with the stored cold R0), run the §6.3 state machine with
`fs = 1000 / ms_per_update` (any rate works if c is taken per step), then apply `min(g_L, g_R)` as one linear gain
on both channels. Treat T ≥ 110 °C, NaN and R0 = 0 as "freeze". This matches Windows for program material while
the excursion limiter is out of scope.
