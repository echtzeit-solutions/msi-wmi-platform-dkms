# RTAIODAT census: which SKUs carry EQ / DRC / amp / protection / mic data, and what the EQ curves do

2026-10-15. Static analysis only: no hardware access.

**Inputs:**
- `data/RTAIODAT.DAT` (2022, 2332 blobs).
- `data/RTAIODAT-msupdate-6.0.9782.1.DAT` (2024, 2854 blobs). All numbers below are from this file unless marked "2022".
- APO `RltkAPOU642.dll`: decompile checkout `co-RltkAPOU642` and the binary. RTTI and vtables were read directly from the PE.
- Driver checkout `co-RTKVHD64`.
- Earlier work: `HW-EQ.md`, `RT1316-REGISTERS.md` §8, `SPKPROT-R0.md`.

**Tool:**
- `rtk census [--tsv] [--compare OLD.DAT]`: one row per blob, or a statistics summary.
- `rtk eq <ssid|name> [--json]`: decoded EQ records.
- Code: `crates/rtk-tool/src/{eq,census}.rs`.
- Output: one row per blob in `static/dat-census.tsv` (2024 DAT, compared with 2022). Columns are in §8.

**Tags:**
- **C**: confirmed. The code or data is read directly.
- **D**: decompile-only. The meaning rests on code shape.
- **I**: inferred from value statistics or naming.

## 0. Answer

**1. The DAT EQ is parametric data for the APO, and the APO's filter math is now known (D).**
- Peaking band: the third field is the **bandwidth in Hz**, not a Q (Regalia-Mitra/Zölzer peak, `FUN_1801588d0`). So Q = f / bw.
- Gains are in 0.01 dB.
- `EQX3`/`EQX4`/`EQX5` bands carry a type code:

| Code | Filter |
|---|---|
| 0 | peak |
| 1 | first-order low shelf |
| 2 | first-order high shelf |
| 3 | low-pass |
| 4 | high-pass |

- LPF/HPF are first order, or two identical first-order sections ("order 2"). They are never resonant.

**2. The 4 records (D/C):**
- `EQEX`: records 0/1 are the L/R channels (C: the APO loops over min(channels, 2) with a 0x80 stride). Records 2/3 are only shadow-copied.
- `EQX3`/`EQX4`: records 0/1 are the L/R speaker voicing. Records 2/3 are a second cascade (L/R). It holds the default 10-band octave graphic EQ (31 Hz-16 kHz) at 0 dB with mask 0 in every SKU (inferred: the user GEQ).
- `EQX5`: 2 records (L/R) of 31 typed bands.

**3. `EQEX` field x and the trailer (I):**
- `x` (50..2000 Hz, default 500) is the corner of a stage-0 first-order low shelf with gain `pre_gain`, enabled by mask bit 0. Evidence:
  - The `EQPlus` class designs a first-order section at `x` (`FUN_180158840`).
  - Data: bit 0 is set in only 11 blobs, always with +2..+9 dB at 100-800 Hz.
- Words 30/31 are an HPF:
  - The slope value maps to a mode in the APO: 0 → off, -1..-20 → 1st order, < -20 → 2nd order.
  - Word 31 is the corner, 50-300 Hz.
  - Used in 123 of 203 `EQEX` blobs.

**4. Census (2024 DAT, 2854 blobs):**

| Section | Blobs |
|---|---|
| `RTEQEX` speaker EQ | 866 |
| `RTKHDRC` DRC | 683 |
| `RTSPKPT` | 340 |
| `RTKAMPI` amp scripts | 313 |
| `RTHDAEQ` | 59 |
| `rtmbdrc` | 40 |
| mic `RTMICEQ` | 1092 |
| mic `RTMICAR` | 1053 |
| Gen3p/Gen4p licence keys | 554 |
| `EDS` (Samsung) | 235 |
| `rtkhdase` | 380 |
| `RTEQVOLEX`, `RTHWEQ`, `RTOBEQ` | 0 |

**5. The decoded voicing is overwhelmingly "small-speaker protection + de-boxing":**
- Main class: **low-cut 603/865** (70 %). Median -3 dB corner 113 Hz (p10 53, p90 214).
- Next: mid-cut 81, loudness 80, flat 29.
- Multi-label: 570 curves have broad mid cuts (250 Hz-4 kHz) and 330 have narrow resonance notches (Q ≥ 4, median 2 kHz, -6 dB).
- 657 of 865 curves contain an explicit HPF.
- The 17.578 Hz pilot sits deep in that stopband: median **-17 dB**, 333 curves ≤ -20 dB.

**6. MSI does no voicing in the DAT (C):**
- Only 5 of 309 MSI/1462 blobs carry an EQ:
  - MSI_1267/1279 (`EQX4`): +12 dB on all 10 GEQ bands.
  - MSI_1443/1448 (RT1316 single-amp, `RTHDAEQ`): LS +5 dB @160 Hz, HPF 125 Hz 2nd order, seven cuts of 3-10 dB at 200 Hz-1.1 kHz.
- MSI's DAT content is amp scripts + `RTSPKPT` (+ Gen3p1pk). On dual-RT1316 SKUs the amp biquads form a **crossover**: woofer amp LPF2 1.8-3.9 kHz, tweeter amp HPF2 1.8-3.9 kHz. 63 of 67 dual-amp SKUs program it (46 LPF + HPF, 17 tweeter HPF only).

**7. RT1316 (146 blobs: 143 MSI, 3 Acer) (C):**
- Single-amp RT1316 SKUs never program the amp EQ (76/76 MSI). MS-16V5 = MSI_131E is one of them, unchanged between the DATs.
- Acer_155A/167B program an amp HPF2 at 108 Hz (pilot -31.7 dB).
- Acer_1618 programs LPF2 1.28 kHz + HPF2 16 Hz plus the only full amp DRC.
- 21 MSI dual-amp SKUs write the DRC mode bytes `c388/c391` (woofer 04, tweeter 02); Acer_1618 writes full DRC records.

## 1. Method

**Selection:**
- Blobs are parsed with `rtaiodat`. Each section tag is mapped to a family (§8).
- Amp scripts are parsed with `rtkampi`. The EQ payloads are decoded by `rtk-tool/src/eq.rs` (§2).
- Curves are evaluated at 48 kHz on a 1/12-octave grid, 20 Hz-20 kHz, plus the pilot at 17.578125 Hz.
- The classified curve is the **left voicing record of the first `RTEQEX%d` section** (lowest index, normally `RTEQEX0`).
- 241 blobs carry 2-7 `RTEQEX%d` sections. The driver picks one by the EQ index (`MEQIdx`/jack/device, `HW-EQ.md` §3). The extra ones are counted, not classified.

**Vendor:**
- From the name prefix (`ASUS`, `Acer`, `DELLBC`, `SS` = Samsung, `HP*`, `Paga` = Pegatron, `TF` = Tongfang, ...) or a leading 4-hex-digit PCI vendor ID. Otherwise from the SSID vendor ID.
- 641 blobs have no SSID index entry (Acer, HP and Dell mostly). The driver must select them another way (name / `AIODatTableIndex`; not traced).
- 63 blobs stay `unknown` (demo/test tables, codenames).

**Codec:** not determinable. Blobs carry no codec ID; they are keyed by subsystem ID only (C).

**Blob `kind`:** the declared section count (C: 2843/2854 match). The 11 mismatches are blobs where the section iterator stops at an unparsable header (mostly `EDS`).

**Amp EQ:**
- Taken from the first value each register gets (INIT first, then other events), per slave.
- Biquads use the RT1316 layout (`RT1316-REGISTERS.md` §8): Q4.27 big-endian `b0 b1 b2 a1 a2`, slots L1 `c203`, L2 `c217`, R1 `c22b`, R2 `c23f` (bank B `c303-c352`).
- Kind:
  - LP if DC ≈ 1 and Nyquist ≈ 0.
  - HP if the reverse.
  - Otherwise EQ.
- Corner = -3 dB point.
- RT1318 scripts write `c200-c3a3` too (Razer: `c200=d8 c203=84/9c ...`), but these are not biquads (other controls). They are excluded (I).
- RT1305/RT1308 EQ register maps are unknown, so they are not decoded.

**DRC:** `RTKHDRC` = `DrcT` + 0x0c header + 10 sub-records of 21 words. Only the count with word 0 == 1 ("enabled") is reported. Parameter meaning is open.

## 2. EQ payload formats (`RTEQEX%d`, `RTHDAEQ%d`)

The driver strips the 8-byte `magic,size` header and publishes the rest to the APO (`HW-EQ.md` §1, §3).

**APO entry `FUN_1800a7280`:** dispatches by blob size.

| Size | Format | Engine mode | Record copy |
|---|---|---|---|
| 0xa4..0x1ff | RTHDAEQ | 1 | `+0xf94` |
| 0x200..0x2bf | EQEX | 2 | 4 × 0x80 |
| 0x2c0..0x3ff | EQX3/4 | 3/4 | 0x2c0, mode 4 when PKEY `…bf310` is set |
| ≥ 0x400 | EQX5 | 5 | 8 × 0x80 |

**Engine:**
- Interface vtable `0x1806b3748`.
- Implementation vtable `0x1814186a0` in `RT_CONST`, methods `+0xcf8/+0xd10/+0xd20`.
- These forward to a GUID parameter bag. The DSP handler `FUN_18053b4a0` routes the records:

| Format | Records | Destination |
|---|---|---|
| `EQX3/4` | +0 / +0xb0 (ch 0/1) | modules `+0x138`, `+0x148` |
| `EQX3/4` | +0x160 / +0x210 (ch 0/1) | modules `+0x140`, `+0x150` |
| `EQX5` | +0 / +0x200 (ch 0/1) | `+0x158` |
| `EQEX` | 4 × 0x80 | `+0x6ac`; `FUN_18053adf0` feeds records 0..min(nch,2)-1 |

**DSP classes:** RTTI names, read from the complete-object locators: `CascadedEQPlus`, `CascadedPeakEQ`, `CascadedShelving`, `LHPF`, `BpfEQ`, `Shelving`, `EQPlus`, `CascadedIIR1/2`. All are in `RT_CODE` `0x1804e1000-0x1804f1000`.

### 2.1 Record layouts

Words are little-endian i32. Gains are in 0.01 dB.

| Format | Record | Layout | Conf |
|---|---|---|---|
| `EQEX` | 0x80 × 4 | w0 `mask` (b0 stage 0, b(i+1) band i); w1 `pre_gain`; w2 `x`; w3..29 9 × `{gain, freq_hz, bw_hz}` (peaks); w30 `hpf_slope` (0 / -20 / -40 in data); w31 `hpf_hz` | layout C (driver clamp `FUN_0051fe94` + APO), w30/31 meaning I |
| `RTHDAEQ` | 0x88 (+0x24 tail, +4 in 31 blobs) | as `EQEX` w0..31; w32..40 a second block. The APO reads w32 as an enable; w33..37 are scaled /1000, w38/39 << 16 (limiter/dynamics-like, defaults at `DAT_18093cd6c`) | D (copy) / I (meaning) |
| `EQX3`, `EQX4` | 0xb0 × 4 | w0 `mask` (b i = band i); w1..30 10 × `{gain, freq_hz, bw_hz}`; w31..40 10 × type; w41 LPF order selector (1 → 2 sections, else 1); w42 HPF order selector; w43 unknown (0) | D (`CascadedEQPlus` `FUN_1804e1e20`/`FUN_1804e2210`, `LHPF` `FUN_1804e5850`) |
| `EQX5` | 0x200 × 2 | w0 `mask`; w1..93 31 bands; w94..124 31 types; w125/126 order selectors; w127 unknown | I (by analogy, word counts fit exactly: 1 + 93 + 31 + 3 = 128) |

### 2.2 Band types and filter math

**Band types (D):** `CascadedEQPlus` sorts each enabled band into one of three sub-modules.
- Type 0: peak, into `CascadedPeakEQ`. The APO range checks: gain -36..+12 dB, f ≤ 20 kHz × fs/48k, bw 0..16000.
- Type 1/2: shelf, into `CascadedShelving` with flag 0 (low shelf, `FUN_180158420`) or 1 (high shelf, `FUN_1801581e0`).
- Type 3/4: into `LHPF` kind 0 (LPF) / kind 1 (HPF). Only the frequency is used; the gain and bw fields are ignored.

**Data agrees (I):**

| Type | Bands | Frequency | Other |
|---|---|---|---|
| 4 | 550 | 25-600 Hz, median 150 | 421 1st order, 129 2nd order |
| 2 | 231 | median 10 kHz | gain median +3 dB |
| 3 | 20 | median 9.5 kHz | |
| 1 | 22 | | e.g. Acer_118C "LS +7.9 dB @ 18.45 kHz" = broadband make-up gain |

**Filter math** (`t = tan(π·f/fs)`, V = 10^(G/20)). Implemented in `eq.rs` and unit-tested:

| Filter | Design | Source | Conf |
|---|---|---|---|
| peak (fc, bw, G) | a = (t_bw−1)/(t_bw+1) for boost, (t_bw−V)/(t_bw+V) for cut; d = −cos(2π fc/fs); den = [1, d(1−a), −a]; num = den + (1+a)(V−1)/2 · [1, 0, −1]. Exact G at fc; **bw in Hz** | `FUN_1801588d0` | D |
| low shelf | a from t_fc (cut: (t−V)/(t+V)); den [1, a]; num [1+k, a+k], k = (1+a)(V−1)/2 | `FUN_180158420` | D |
| high shelf | t' = t (boost) or t·V (cut); a = (t'−1)/(t'+1); num [1+k, a−k], k = (1−a)(V−1)/2 | `FUN_1801581e0` | D |
| LPF / HPF | a = (t−1)/(t+1); LPF num (1+a)/2·[1, 1], HPF (1−a)/2·[1, −1]; "order 2" = the same section squared (−6 dB at fc, Q 0.5) | `FUN_180158840`/`…700`/`…790`/`…650` | D |

**Q scaling:** there is none. The stored value is the bandwidth in Hz (D). Statistics agree (I):
- Q = f/bw has median 2.1 (p10 1.0, p90 6.0).
- The `EQEX` default bw 5000 at default f 15000 gives Q 3.
- The GEQ defaults (31 Hz/28, 1 k/507, 16 k/8112) are octave-ish bands.

**`EQEX` stage 0 (`pre_gain`, `x`):**
- Modeled as a first-order low shelf `pre_gain` @ `x`, active only with mask b0 (I).
- `pre_gain` ≠ 0 without b0 occurs (8× +12 dB, 8× +9 dB at x = 100) and is then ignored, matching the driver clamp that clears b0.

## 3. Classification scheme

Applied to the left voicing record. Every tag is relative to `ref` = median response over 300 Hz-3 kHz, except `flat` and `gain±`.

| Tag | Rule |
|---|---|
| `flat` | max \|H\| < 0.5 dB over 20 Hz-20 kHz and at the pilot (mask 0, or only 0 dB bands) |
| `lowcut` | H(60 Hz) − ref ≤ −6 dB, or an explicit HPF ≥ 60 Hz |
| `subsonic` | not lowcut, but H(20 Hz) − ref ≤ −3 dB or an HPF < 60 Hz |
| `bass+` / `treble+` / `loudness` | max boost ≥ 3 dB in 40-250 Hz / 2-12 kHz / both |
| `midcut` | a peak cut ≥ 3 dB with Q < 4 centred 250 Hz-4 kHz |
| `notch` | a peak cut ≥ 3 dB with Q ≥ 4 (resonance notch) |
| `treble-` | H(14 kHz) − ref ≤ −6 dB (LPF / high-shelf cut) |
| `gain+` / `gain−` | ref ≥ +3 / ≤ −3 dB absolute (broadband level, typically make-up or headroom) |
| `mild` | none of the above |

**Primary class:** the first tag that applies, in this order: flat, lowcut, loudness, bass+, midcut, treble+, notch, subsonic, treble−, gain+, gain−, mild.

**Assumptions:**
- 48 kHz.
- Peaks/shelves/LP/HP exactly as §2.2.
- `EQEX` stage 0 and HPF as inferred.
- Stage-2 (`EQX3/4` records 2/3) not included; it is never active.
- DRC not included.

## 4. Results

### 4.1 Sections per DAT

| Family | 2022 | 2024 |
|---|---|---|
| blobs | 2332 | 2854 (527 new, 43 changed, 5 removed) |
| `RTEQEX%d` | 835 | 866 |
| `RTHDAEQ%d` | 60 | 59 |
| `RTKHDRC` (`DrcT`) | 660 | 683 |
| `rtmbdrc` | 40 | 40 (Acer 37, Dell 2, Quanta 1) |
| `RTEQVOLEX` / `RTHWEQ` / `RTOBEQ` | 0 | 0 |
| `RTKAMPI` | 146 | 313 |
| `RTSPKPT` | 145 | 340 (144 without `RTKAMPI`: Acer 69, Dell 59) |
| `RTMICEQ*` / `RTMICAR` | 990 / 794 | 1092 / 1053 |
| `Gen3p*`/`Gen4p*` keys | 539 | 554 (MSI 153, ASUS 152, Acer 125, Samsung 62) |
| `EDS` | 230 | 235 (Samsung 225) |
| `rtkhdase` | 377 | 380 (HP 112, ASUS 107) |
| `Babble_`/`BSS_`/`CONF_` (voice) | 26 | 26 (Samsung 19) |

**Other tags:**
- `RTPL` (11), `SBAM`/`SBSB` (3 each), `AFX0/1`, `RTAMPCFG`, `SAMSfPa`, `RtHdatEx` (2 each).
- `CxSfPt`, `Dipole`, `Tacoma_R`, `rtfwpres`, `10C3EQ`/`10C3DRC`/`10E3EQ` (1 each; old ASUS private tags).

**Third-party hints:**
- No Waves/Nahimic/Dolby/MaxxAudio names.
- DTS appears only in 3 blob names (`DTSAPO3`, `DTS_APO3`, `ASUS_DTSSkylak`).
- Third-party processing is licensed through the `Gen3p` keys (I).

**DRC:** 646 blobs carry EQ + DRC, 37 DRC only, 220 EQ only. Enabled `DrcT` sub-records:

| Enabled / total | Blobs |
|---|---|
| 4/10 | 538 |
| 2/10 | 66 |
| 0/10 | 27 |
| 6/10 | 27 |
| other | 25 |

### 4.2 Who voices in the DAT (2024)

| Vendor | Blobs | EQ | Voiced | DRC | Amp | SPKPT | Mic | Lic | Main EQ classes |
|---|---|---|---|---|---|---|---|---|---|
| ASUS | 853 | 16 % | 16 % | 10 % | 1 % | 1 % | 86 % | 18 % | lowcut 111, flat 10, loudness 5 |
| MSI | 308 | 1 % | 2 % | 0 % | 55 % | 46 % | 25 % | 50 % | (MSI_1267/1279 +12 dB) |
| Acer | 300 | 67 % | 66 % | 65 % | 3 % | 25 % | 55 % | 42 % | lowcut 122, midcut 42, loudness 20 |
| Samsung | 296 | 49 % | 55 % | 49 % | 0 | 0 | 56 % | 21 % | lowcut 126, midcut 10, notch 5 |
| HP | 156 | 74 % | 69 % | 68 % | 1 % | 0 | 24 % | 1 % | lowcut 101, flat 9, midcut 3 |
| Dell | 140 | 12 % | 21 % | 6 % | 21 % | 49 % | 14 % | 2 % | lowcut 9, notch 3 |
| Clevo | 111 | 6 % | 6 % | 4 % | 12 % | 1 % | 80 % | 1 % | loudness 5, bass+ 2 |
| Lenovo | 95 | 68 % | 67 % | 63 % | 2 % | 2 % | 23 % | 0 | lowcut 58, midcut 4 |
| Gigabyte | 63 | 94 % | 94 % | 2 % | 0 | 0 | 3 % | 0 | loudness 39, midcut 9, treble+ 7 |
| Tongfang | 40 | 20 % | 10 % | 0 | 65 % | 45 % | 48 % | 3 % | flat 4, bass+ 2 |
| Razer | 39 | 0 | 0 | 0 | 54 % | 5 % | 51 % | 13 % | none |

**Patterns:**
- **Do voicing in the DAT:** Acer, HP, Lenovo, Samsung, Toshiba, Gigabyte (desktop boards: loudness), Weibu, Emdoor.
- **Don't:** MSI, Razer, Clevo, Tongfang, Mitac, Dell (Dell's newer "BC" SKUs carry amp + `RTSPKPT` only).
- ASUS: mostly mic data; 16 % voiced.
- Format by vendor:

| Format | Main vendors |
|---|---|
| `EQX5` | Acer 139, Lenovo 1 |
| `EQX4` | HP 106, Samsung 91 |
| `EQX3` | ASUS 64, Acer 55, Lenovo 41 |
| `EQEX` | ASUS 68, Gigabyte 58, Samsung 32 |

- L ≠ R voicing occurs in 79 curves (Samsung 27, Gigabyte 27, ASUS 26).

### 4.3 EQ curve classes (865 curves)

**Primary class:**

| Class | Curves |
|---|---|
| lowcut | 603 |
| midcut | 81 |
| loudness | 80 |
| flat | 29 |
| treble+ | 21 |
| notch | 15 |
| bass+ | 14 |
| subsonic | 11 |
| mild | 9 |
| gain+ | 2 |

**Multi-label tags:** lowcut 603, midcut 570, notch 330, treble+ 326, loudness 236, gain− 225, subsonic 94, gain+ 86, bass+ 36, treble− 24.

**Typical parameters (I, from the decoded bands):**
- **HPF:** 550 HP bands, f p10/med/p90 = 62/150/300 Hz, 77 % first order.
  - `EQEX` HPF: 123 curves, 50-300 Hz, mostly first order.
  - Curve -3 dB corner (all lowcut): 53/113/214 Hz.
- **Peaks:** 3933 active, 48 % cuts.
  - Gain p10/med/p90 = −8.4/+1.2/+6.0 dB.
  - f 250/1500/9000 Hz.
  - Q 1.0/2.1/6.0.
  - Cuts cluster at 0.5-1 kHz (937) and 4-8 kHz (560).
  - Boosts at 128-512 Hz ("bass hump above the HPF", 716) and 2-16 kHz (1142).
- **Notches** (cut ≥ 3 dB, Q ≥ 4): 543 bands, median 2 kHz, −6 dB (p10 −12 dB). Octaves 0.5-1 kHz and 4 kHz dominate (box/port resonances, I).
- **High shelf:** median +3 dB at 10 kHz (231 bands).
- **Low-pass:** 20 bands at 5-18 kHz.
- **Bands per voicing record:** 4-7 typical (0 in 54, max 13).

**Pilot (17.578 Hz) through the voicing curve (non-flat curves):**

| Attenuation | Curves |
|---|---|
| > −6 dB | 180 |
| −6..−18 dB | 248 |
| −18..−30 dB | 294 |
| ≤ −30 dB | 114 |

- Median −17 dB.
- Vendors with ≤ −20 dB: Acer 80, Samsung 66, HP 63, ASUS 49, Lenovo 29.
- The APO voicing sits before the speaker-protection pilot mixer in our design (open: a Linux voicing curve for this machine). A Linux port of any of these curves must not be applied to the pilot path.

### 4.4 Amp scripts

**Amp types (323 `RTKAMPI` sections in 313 blobs):**

| Amp | Sections |
|---|---|
| RT1316 × 1 | 84 |
| RT1316 × 2 | 67 |
| RT1305 × 1 | 73 |
| RT1305 × 2 | 14 |
| RT1308 × 1 | 45 |
| RT1308 × 2 | 4 |
| RT1318 × 1 / × 2 / × 3 | 29 / 2 / 3 |
| RT1320 × 1 | 2 |

In 2022: RT1305 84, RT1316 42, RT1308 24, no RT1318/RT1320.

**Events:** all 146 RT1316 blobs use the same event set: INIT, AMP_EXTRAINFO, POWERON/OFF, PROTECTION_ON/OFF, BASIC_MODE, ADVANCE_MODE.

**Amp biquads (RT1316 only):**
- HP + LP: 47 sections; HP only: 19.
- Every decoded LP/HP is 2nd order (b2 ≠ 0; DC/Nyquist gains exactly 1/0, C).
- Enable writes, two patterns:
  - `c202=c0`@INIT/POWERON, `c202=00`@POWEROFF, `c200=c0`@INIT (57 MSI SKUs).
  - `c202=80`@INIT/BASIC_MODE (6 old MSI SKUs, one biquad).

**Crossover patterns (MSI dual-amp):** woofer = slave 0x10/0x20, tweeter = 0x12/0x24.

| Woofer LPF2 | Tweeter HPF2 | SKUs |
|---|---|---|
| 2314 | 2281 | 15 |
| — | 1946 | 9 |
| 2003 | 1974 | 7 |
| 1918 | 1890 | 6 |
| 2122 | 2091 | 5 |
| — | 3948 | 4 |
| — | 2487 | 4 |
| 3948 | 1946 | 3 |
| 3948 | 3948 | 3 |
| 1810 | 1784 | 3 |
| 3001 | 3001 | 2 |
| 2523 | 2487 | 2 |

**Pilot:**
- Tweeter amps see the pilot at **−80..−95 dB**. R0/thermal estimation by pilot is only possible on the woofer amp of such SKUs (I).
- The woofer LPF passes it (0 dB).

**Amp DRC (`c380-c3a3`):**
- 21 MSI dual-amp SKUs write only the mode bytes `c388/c391`: woofer 04, tweeter 02 (17) or tweeter 02 only (4).
- Acer_1618 writes full records `03 e8 03 e8 00 00 f8 f8 02` / `00 14 00 14 00 00 f8 f8 01`.

**Gains `c261+`:** Acer_1618 only (unity).

**2022 → 2024:** Acer_155A dropped an extra R2 "EQ" biquad at +18 dB DC (a data bug, I). Its HPF2 108 Hz on both channels stays.

### 4.5 MSI (309 blobs: vendor MSI or SSID 1462:*)

**Family sets:**

| Families | Blobs |
|---|---|
| {Amp, SpkProt} | 96 |
| {Licence} | 60 |
| {Amp, SpkProt, Licence} | 41 |
| {MicAr, Licence} | 28 |
| {MicAr} | 27 |
| {Amp, MicAr, Licence} | 11 |
| other | 46 |

**Amp:**
- RT1316 × 1: 76.
- RT1316 × 2: 67 (63 with crossover biquads).
- RT1305: 25.

**EQ:**
- Only MSI_1267/MSI_1279 (`EQX4`, +12 dB on every GEQ band ≈ +12 dB broadband with ripple; likely a placeholder) and MSI_1443/1448 (`RTHDAEQ`, §0).
- MSI_1070/10E0/1107/1167 `RTHDAEQ` decode flat.
- No MSI blob has `RTKHDRC`.

**Single-amp RT1316 MSI SKUs (MS-16V5 class), 76:**
- `RTSPKPT` in all.
- `Gen3p1pk` in 25.
- No amp EQ, no DAT EQ, except the two `RTHDAEQ` SKUs above.

**MSI_131E:** `RTKAMPI` (RT1316 × 1 @0x20) + `RTSPKPT` + `Gen3p1pk`, byte-identical in both DATs (C).

**DAT diff:** 133 MSI blobs are new in 2024, 9 changed (only `Gen3p1pk` keys or new key sections).

### 4.6 RT1316 SKUs (146; 42 in 2022)

- All have the identical event set; 144 carry `RTSPKPT`.
- Single-amp (79): only Acer_155A/167B (HPF2 108 Hz) and Acer_1618 program the EQ.
- Dual-amp (67): 63 program crossover biquads, 21 write DRC mode bytes.
- DAT voicing: only MSI_1443/1448 (`RTHDAEQ`).
- So for every RT1316 SKU, voicing beyond the crossover is done in the APO/host or not at all.

### 4.7 DAT diff 2022 → 2024

**Counts:**
- 527 new blobs: MSI 133, ASUS 105, Acer 68, numeric-name 53, Clevo 24, ...
- 43 changed.
- 5 removed: ASUS1483, ASUS1B93, ASUS1BA3, ASUS13D3, Clevo_6540.

**Changes:**
- `rtkhdase` content: 14.
- `RTKAMPI`: 7 (ASUS 5, Acer_155A, DELL_0B37).
- `RTSPKPT`: 6.
- Gen3p keys: 10.
- Mic sections added/changed: 9.
- SSID ranges: 4.
- EQ: removed in 5 ASUS blobs (`RTEQEX0`/`RTHDAEQ0` replaced by mic data), plus one `RTKHDRC` change (27820211).

**No EQ curve value changed in any surviving blob (C).**

## 5. Consequences for MS-16V5 voicing

- There is nothing to port from the DAT for 1462:131e. Windows voicing on this machine is host-side and not stored as SKU data (`HW-EQ.md` §0).
- A data-driven prior for a Linux curve is the DAT consensus for small laptop speakers:
  - HPF 100-150 Hz first order, or 2nd order above ~80 Hz.
  - A broad −5..−10 dB cut at 0.5-1.5 kHz.
  - 1-3 notches (Q 4-10) at the measured resonances.
  - A +3 dB high shelf above ~8-10 kHz.
  - Make-up gain as headroom allows.
- Keep any such HPF out of the pilot path: the median DAT curve costs 17 dB at 17.6 Hz.
- The amp biquads stay unused on single-amp RT1316 SKUs. That matches Windows and keeps the pilot clean.

## 6. Open questions

1. **`EQEX` words 30/31:** confirm they are an HPF. Needed: identify the class at engine `+0x200` and its vtable `+0x20` (for `EQEX`), and `+0x400` (for `RTHDAEQ`).
2. **`EQEX` stage 0:** confirm it is a low shelf in the APO's EQEX path. The `EQPlus` class reading the same 0x78 bytes looks like a band-level analyser (`FUN_1804e2bc0` accumulates per-band energies). The processing class for `EQEX` is not pinned.
3. **`EQX5` layout:** check in code (handler module `+0x158`; class not yet identified). Also check `EQX3` vs `EQX4` (APO mode 3 vs 4 selected by PKEY `…bf310`; same layout).
4. **`EQX3/4` records 2/3:** settle the role (user GEQ assumed). Also the w43 / `EQX5` w127 word.
5. **`RTHDAEQ` second block:** w32..40, a limiter/compressor-like parameter set.
6. **`DrcT`:** field meaning (thresholds/ratios/times); the 4/10 enabled pattern is near-universal.
7. **`rtmbdrc`:** layout.
8. **Non-SSID blobs (641):** how the driver selects them (name match via ACPI/OEM string?).
9. **RT1318 `c200-c3a3`** and RT1305/RT1308 EQ register maps.
10. **Section iterator:** it stops early in 11 blobs, mostly `EDS`.

## 7. Reproduce

```
cd audio
cargo run -p rtk-tool -- --dat data/RTAIODAT-msupdate-6.0.9782.1.DAT census --compare data/RTAIODAT.DAT        # summary
cargo run -p rtk-tool -- --dat data/RTAIODAT-msupdate-6.0.9782.1.DAT census --compare data/RTAIODAT.DAT --tsv > regmap/static/dat-census.tsv
cargo run -p rtk-tool -- --dat data/RTAIODAT-msupdate-6.0.9782.1.DAT eq Acer_118C
```

The DAT files are not in the repository; see `../RTKAMPI-PROTOCOL.md` for where to get them. The one-off helper scripts used alongside `rtk` are not published.

## 8. TSV columns (`static/dat-census.tsv`)

**Identity:**
- `index`, `name`, `vendor`, `ssid_vendor`, `ssids`, `kind` (= declared section count).
- `status_vs_2022` (same/changed/new).

**Amp:**
- `amp` (`RT1316x2`), `amp_slaves`, `amp_events`.
- `amp_biquads` (`slave:slot=LP2@corner` …).
- `amp_bq_pilot_db` (worst channel cascade at 17.578 Hz).
- `amp_eq_ctrl` (`c200`/`c202` writes), `amp_drc` (`c380+` writes), `amp_gains`.

**EQ:**
- `spkpt`, `eq_sections`, `eq_formats`.
- `eq_tag` (classified section), `eq_class` (primary), `eq_tags` (all), `eq_curve_L` (band list, see `Record::describe`).
- `eq_lr_same`, `eq_stage2_active`, `eq_pilot_db`, `eq_low_corner_hz`, `eq_bass_max_db`, `eq_treble_max_db`.
- `hdaeq_class`, `hdaeq_curve`.

**Other families:**
- `drc_sections`, `drc_enabled` (`n/10`), `mbdrc`, `eqvol`, `hweq`, `miceq`, `micar`.
- `licence` (Gen3p/Gen4p), `eds`, `hdase`, `voice` (Babble/BSS/CONF), `other_tags`.

**Family mapping** (tag prefix, case-insensitive, longest match): `RTEQEX`, `RTEQVOLEX`, `RTHDAEQ`, `RTKHDRC`, `RTMBDRC`, `RTHWEQ`, `RTOBEQ`, `RTKAMPI`, `RTSPKPT`, `RTMICEQ`, `RTMICA*`, `GEN3P*`/`GEN4P*`, `EDS`, `RTKHDASE`, `BABBLE`/`BSS`/`CONF`.
