# Speaker DC resistance (R0) measurement in the Realtek APO

How `RltkAPOU642.dll`, the user-mode APO, measures the voice-coil DC resistance R0 of each speaker on the MSI
Stealth GS66 12UHS (ALC274 + RT1316, DAT blob `MSI_131E`), and what we need to reproduce it on Linux.
This is a clean-room description: algorithm, constants and data layout only. The Ghidra labels are applied by
`ghidra/ApoSpkProtLabels.java` (addresses use image base 0x180000000).

Bead: `linux-msi-ms16v5-8ep.6`.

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
  Further tables (excursion model data) start at 0x2160, 0x4304 and 0x64a8.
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
| 0x54 | 100 | release time (ms) | probable |
| 0x5c | **23.6** | V-sense gain (dB) | confirmed |
| 0x60 | **19.4** | I-sense gain (dB) | confirmed |
| 0x6c | 300 | pre-filter frequency (capped at 150) | probable |
| 0x84 | **0.00358** | voice-coil α (/°C) | confirmed |
| 0x88 | 0 | I-sense temperature coefficient | confirmed |
| 0x8c | **25** | T_ref (°C) | confirmed |
| 0x90..0xa8 | 10, 100, 90, 80, 170, 340, 680 | thermal-limit and band parameters of the gain stages | not traced |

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
