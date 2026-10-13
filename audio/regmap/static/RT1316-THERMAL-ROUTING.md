# RT1316: thermal, playback slot routing, and amp addresses missing from rt1316.rs (static analysis)

Date 2026-10-13. Static only: decompile checkouts, string dumps, the vendor DAT files, upstream sibling
drivers, and data already captured in the repo. No hardware was accessed.

Path abbreviations:
- `KD` = `~/.cache/claude-scratch/linux-msi-ms16v5/ghidra/co-RTKVHD64/modules` (kernel driver, state clean)
- `APO` = `.../ghidra/co-RltkAPOU642/modules`
- `INT` = `.../ghidra/co-RtkIntU642/modules` (the live 2026-10-13 DLL)
- `UP` = `~/src-laptop/linux-upstream/sound/soc/codecs`
- `AU` = `~/src-laptop/linux-msi-ms16v5/audio`
- `DAT` = both `AU/data/RTAIODAT.DAT` and `RTAIODAT-msupdate-6.0.9782.1.DAT`, parsed by `tools/ampi.py` in this
  directory. Outputs are `ampi-raw.tsv` (6234 records) and `ampi-raw-msupdate.tsv` (49073 records). The repo's
  `rtk` binary was not used because the permission classifier blocked it, so the parser was rewritten from
  `RTKAMPI-PROTOCOL.md`.

Provenance kinds: **decompiled**, **debug-string**, **sibling** (another Realtek part's upstream driver),
**vendor-data** (DAT scripts), **measured** (existing repo captures, re-read here), **inferred**.

---

## 1. Temperature / thermal

### 1.1 No source reads an RT1316 temperature

| Claim | Evidence | Kind | Conf |
|---|---|---|---|
| The kernel driver makes only 4 literal RT1316 accesses: `c170`/`c172` ID reads, `c093` write, `cf02` write. None of them is a temperature read. | `KD/c70/00000000004c8398.c:516,522` (ScanAndLoad), `KD/c70/00000000004c9a44.c:111-112` (SetSilenceDetect). The `RtkAmp_AmpWrite` caller list has no other RT1316 literals. | decompiled | high |
| All other amp reads go through the DAT script interpreter (ops 0xa-0xf, 0x14, 0x15). | `KD/c72/00000000004cbaec.c:393-570` | decompiled | high |
| The RT1316 DAT scripts contain **no read ops at all**: in all 273+ RT1316 sections of both DATs, the ops are 0x1, 0x3, 0x6, 0x7 and 0x80 only. So Windows never reads any RT1316 register except the ID words. | `ampi-raw*.tsv` (aggregate in §4) | vendor-data | high |
| Script op 0x13 "T0 check" applies only to amp type 0x1011 (RT1011). It reads the registry value `<RSA prefix>_T0` and runs the record's write only if T0 < 0x65 (101). It never reads a chip register. | `KD/c72/00000000004cbaec.c:520-540` | decompiled | high |
| Script op 0x15 "OCP" reads a register taken from the script and stores `<prefix>_OCP` (bit 4 inverted, RT1011 only). No RT1316 script uses it. | `KD/c72/00000000004cbaec.c:546-555` | decompiled | high |
| `FUN_000bab68` (an SST IPC thread, no static caller) polls RT1011 register `0x152a` (`<<20`) about once a second. The RT1316 is not involved. | `KD/c06/00000000000ba4f8.c:845-853` | decompiled | high |
| The driver's "Temperature" strings belong to other paths: `IC_Temperature`/`TS_LSB`/`TS_MSB` to the ALC245 codec (§1.3); `*_Temperature_In_OED` and `ReadMaximR0Cal_..._Temperature=%02X` to the Maxim amp / OED path. | `KD/c67/00000000004c1a6c.c:760-773`, `KD/c23/000000000028925c.c:235-640`, `regmap/strings/RTKVHD64.sys.txt:2315,4073,4863,6128` | decompiled + debug-string | high |
| The candidate registers `c40d` (0x3a), `c408-c409` (02 e1), `c427-c428` (ff 1f) and `c080-c083` (40 2f 3b 02) never change: 643 of 643 captured status snapshots are identical, including 3 min of −12 dBFS pink noise and PROTECTION_ON. `poll-temp.txt` shows 90 s of 1 Hz polling, also constant. So nothing supports a live die-temperature register in `c000-c7b4`. | `AU/regmap/bitexp-2026-10-13/*.jsonl`, `AU/regmap/loudtest-2026-10-13/*.json`, `AU/regmap/snapshots-2026-10-13/poll-temp.txt` | measured | medium-high (a value that never moves could still be a sensor that updates only near its trip point) |
| Siblings: RT1318 `STP_TEMP_L 0xdb00` and the RT1320 `temperature_l/r_calib` T0 properties belong to on-chip DSP protection. RT1316 has no `0xdbxx` writes in any DAT and no such code upstream. The RT1011 `A_TEMP_SEN 0x0316` / `SPK_TEMP_PROTECT_* 0x050c-0x0517` are a 16-bit register map for a different chip. | `UP/rt1318.h:64`, `UP/rt1320-sdw.c:1904,3437-3440,3512`, `UP/rt1011.h:65,91-99` | sibling | high (that these do not transfer to RT1316) |

**Answer:** neither the RT1316 nor anything Windows does reads a die temperature from it. Any thermal
shutdown inside the RT1316 is autonomous and has no register we can see. Inferred: the latched status bits in
`c09d`/`c0a0`/`c082` are the likeliest place for an OTP flag, but none has been shown to be one.

### 1.2 The APO voice-coil thermal model (the only thermal protection on Windows)

Everything in this section was already reverse-engineered in `AU/SPKPROT-R0.md` §2 and §6. It was re-checked here
against the decompile, and `RtkIntU642.dll` (the live build) has the same code.

- **Estimator:** `Temperature_FromR`: `T = T0 + (R/R0 − 1)/α`. Source: `APO/c135/00000001805bb6a0.c:63-68`
  (`return R/R0/α + T0 − 1/α`). Kind: decompiled, conf high.
  - R is the DC resistance from V/I: a 17.578 Hz band-pass, then rectify and a ~171 ms LPF, updated every 52.5 ms
    (SPKPROT-R0 §2).
  - R0 is the stored cold calibration value, `RSA0_R0_L/R` as 2^24/R.
- **Ambient (T0 at R0):** `0x41c80000` = 25.0 °C, rewritten every 100 calls. It is replaced by the codec sensor
  `Hda_ReadProcCoef(NID 0x5c, idx 0x69)`, `(v & 0x3ff) × 0.25 °C`, accepted only for 10 < T < 60, and only when
  modelId ∈ {0, 0x11d, 0x11f}. This machine's modelId is 0x3369, so the ambient stays **fixed at 25 °C**.
  - `APO/b001/000000018006b930.c:1057` (default), `:1079-1086` (sensor path)
  - `INT/b000/0000000180059b70.c:916,937-943` (same code)
  - Kind decompiled, conf high.
- **Parameters** come from the RTSPKPT blob in the DAT, which reaches the APO as a VT_BLOB endpoint property.
  There are **no registry tunables**. MSI_131E record values (SPKPROT-R0 §4, §6.2):

| RTSPKPT off | Name (our label) | MSI_131E | Default |
|---|---|---|---|
| 0x08 | temperatureEnable | 1 | – |
| 0x84 | alphaTcr α (/°C) | 0.00358 | 0.00393 (`Temperature_New`) |
| 0x88 | iSenseTempCoef | 0 | – |
| 0x8c | tRef T0 (°C) | 25 | 25 |
| 0x90 | margin (freeze above limit + margin) | 10 → freeze at T ≥ 110 °C or NaN | – |
| 0x94 | T_limit, fast attack | 100 °C | – |
| 0x98 | T_warn, slow attack | 90 °C | – |
| 0x9c | T_release | 80 °C (80-90 = hold) | – |
| 0xa0 / 0xa4 / 0xa8 | fast attack / slow attack / release τ (ms) | 170 / 340 / 680 | – |
| 0x58 (int) | max attenuation (dB) | 6 (gMin 0.501) | – |
| hard-coded | step `10^(0.375/20)` | `kTempGainStep` @ `0x18077a42c` | – |

- **Threshold compares:** `APO/c135/00000001805bc0e0.c:126` (`T < limit+margin`), `:128` (`limit < T || T < warn`)
  and `:129` (`release < T` → hold). Decompiled, high.
- **Gain law and linking:** see SPKPROT-R0 §6.3-6.4. Both speakers get one shared gain:
  `min(exc_i, temp_i)`.
- **Thresholds as R/R0** (α = 0.00358, T0 = 25): 80 °C = 1.197, 90 °C = 1.233, 100 °C = 1.269, 110 °C = 1.304.
- **Diagnostics:** REG_SZ values `TempPrediction_L/R/W1/W2` and `TempGainDb_*`, written every 11th call to the key
  handle at `this+0x6278`. Source: `APO/b001/000000018006b930.c:1201-1348`. The key path was not traced. The APO's
  R0 key is `HKLM\SOFTWARE\Realtek\SpkProtection` (`APO/c29/00000001800708e0.c:1414`). Decompiled, medium on
  the key.

### 1.3 Codec-side temperature sensor (not on this machine)

- **ALC245 (codec-integrated amp) temperature sensor**, coefex NID 0x5c. Source:
  `KD/c67/00000000004c1a6c.c:760-773`. Kind decompiled, conf high that it is ALC245-only (consistent with
  `ALC274-COEF-VERBS.md:232`).
  1. Clear idx 0x4d b14.
  2. Write registry `TS_LSB` → idx 0x5a and `TS_MSB` → idx 0x59 [7:0] (trim).
  3. Set idx 0x4d b14.
  4. Read idx 0x69, store it as `IC_Temperature`.
  5. Set idx 0x87 b14.
- **Units:** `(v>>2)&0xff` °C in the SST/AMD threads, which send the value as `T << 22`. The window is 10..80 °C
  in the AMD thread (`KD/q00/000000000010faf4.c:234-237`) and also `0x27fffff < T<<22 < 0x14000000` in
  `KD/c06/00000000000ba4f8.c:763-768`. In the APO the units are 0.25 °C per LSB over 10 bits.
- ALC274 has no NID 0x5c path on this SKU, so Linux has no ambient sensor here. Use 25 °C as Windows does.

---

## 2. Playback (RX) slot routing and V/I TX slot mapping

### 2.1 What the vendor data says

| Finding | Evidence | Kind | Conf |
|---|---|---|---|
| Every RT1316 register written by any DAT script falls inside `rt1316.rs`: `0x0000`, `c001-c0a2`, the `c2xx/c3xx` biquad/DRC banks, `c602-c617`, `c730`, `d101`. **No** `0xd0xx` (other than d101), `0xe0xx`, `0xf0xx`, `0x2xxx`, `0x3xxx` or `0x41xxxxxx` write exists for RT1316. | set difference against `rt1316.rs` = ∅ (`dat-1316-addrs.txt`) | vendor-data | high |
| Dual-amp SKUs (MSI_12E8, MSI_1305, MSI_131D, MSI_1323, MSI_1324, …) configure the two amps differently only in `c090` (0x8f/0x9f), `c091` (0x01/0x0b), `c007/c008` = 0x22, and **biquads on the second amp only** (`c203…` in its INIT/2B48). Nothing else differs, so there is no RX slot write. | `ampi-raw-msupdate.tsv`, MSI_12E8 rows | vendor-data | high |
| Inference: on dual-amp SKUs both amps play the **same stereo pair (slots 0/1)**. The woofer/tweeter split is done by the second amp's biquads. Only the TX (sense) side needs per-amp slots, because the amps share the feedback line, which is what `c090[5:4]` and `c091[3:0]` provide. So the vendor never needed an RX slot select, and the chip default (L = slot 0, R = slot 1) is what every Windows SKU uses. | above, plus `REGISTERS.md:89` ("playback unaffected" by c090) | inferred | medium-high |
| The Windows driver **cannot** address SDCA/32-bit registers on RT1316. `RtkAmp_AmpWrite`/`AmpRead` take a `ushort` register, and the interpreter passes `(short)rec.reg`. The msupdate DAT's RT1320 scripts do carry `0x41xxxxxx`, `0x1000dbxx` and `0x3fc2bfxx` addresses, so those need a newer driver. | `KD/c72/00000000004cb60c.c:284-297,491-498`, `KD/c72/00000000004cbaec.c:395` | decompiled | high (prototype as recovered by Ghidra) |
| Windows writes no RX-slot COEF on ALC274: the ETW batch stream showed only COEF 0x10 plus the bridge. | `AU/regmap/RTKVHD64-WRITE-PATHS.md:278-283` | measured (existing) | high |

### 2.2 Candidates for an RX slot / channel select (none confirmed)

| Candidate | Why | Against | Kind | Conf |
|---|---|---|---|---|
| SDCA `UDMPU21` cluster `0x41080100` ("RX Channel Select": L,R / L,L / … / L+R,L+R) | UP `rt1316-sdw.c:68,153,413`. This is RT1316's own named RX channel select. | SoundWire SDCA control. Windows cannot reach it (16-bit addresses). Not known to work over I2S; the bridge does 4-byte addresses, so a read-only probe is possible. | sibling (own chip, SDW driver) | medium that it exists; low that it routes I2S |
| `c094` [6:4] and [2:0] (live 0x10, writable mask 0x77) | Two 3-bit fields, the same shape as RT1318 `TDM_CTRL9` `TX_L_DAC1_1[6:4]` / `TX_R_DAC1_1[2:0]` (`UP/rt1318.h:276-279`). | Measured: writing 0x00, 0x11, 0x12, 0x14, 0x30 or 0x50 during 2-slot playback left the 1 kHz on L and the 1.5 kHz on R (`bitexp results-*.jsonl`, `c094=*`). Either the field is not an RX select, it latches only at power-up, or it acts only in a TDM frame wider than 2 slots. | sibling + measured | low |
| `c0b0` (upstream writes 0x77 "for IV sense", live 0x00, all bits writable) | Also a 0x77 two-nibble pattern. | Upstream groups it with IV sense, and V/I worked with 0x00. | sibling | low |
| `c070` [1:0] | RT1308-SDW "RX Channel Select" is `0xc000 | DATA_PATH(0x07)<<4` → `c070` bits 1:0 (LR/LL/RL/RR) (`UP/rt1308-sdw.c:375-383`). | RT1316 does not follow the RT1308-SDW byte map (its IV-sense register is `c090`, RT1308's is `c1a0`). `c070` reads 0 and was **never bit-tested**: the sweep only flipped registers with non-zero or known values (`writable-masks.json`). | sibling | low |
| Zero-valued registers in general (`c002`, `c00c-c00e`, `c011`, `c061-c07f`, `c095-c099`, `c0b1-c0ff`, …) | The bit sweep skipped them, so an RX select could hide there. That is the honest reason the sweep "did not find" one. | – | inferred | – |

### 2.3 V/I TX slot mapping (summary; already in `rt1316.rs`/REGISTERS.md)

- `c090` b0 = V slots, b1 = I slots, b5:4 = slot offset, b7 = frame format. b3 is set only on dual-amp SKUs, so it
  is a candidate 4-slot/TDM enable.
- `c091` b1:0 = V slot, b3:2 = I slot, b4 = sense enable (2-slot I2S).
- `c09a` b2 = swap the sense channels.
- `0x3004/0x3005` = sense tags.
- Dual-amp vendor values confirm the field layout: amp 0x20 = 8f/01, amp 0x24 = 9f/0b.
- Sibling corroboration: RT1308 `IV_SENSE = 0x87010000` (`UP/rt1308.c:36`).
- New: in the RT1308 I2C map, `I2S_TX_DAC_SET 0x1b` follows `IV_SENSE 0x1a` (`UP/rt1308.h:38-39`). If RT1316 keeps
  that order, the register after the c090-c093 group, `c094`, would be the TX/DAC slot register. That fits its 0x77
  mask and the RT1318 TDM_CTRL9 shape (inferred, low-medium). Test it with a 4-slot capture, and with `c094` changed
  **before** POWERON.

---

## 3. Amp addresses Windows touches that are not in `rt1316.rs`

- **Windows (driver + APO + DAT): none.** The full RT1316 address set Windows can touch is the DAT write set
  plus `c093`, `cf02`, `c170` and `c172`, and every one of them is in `rt1316.rs` (direct or in `BLOCKS`). The APO
  reaches no amp register at all: its only hardware read is `Hda_ReadProcCoef`, with 2 call sites, both on codec
  NID 0x5c (`APO/b001/000000018006b930.c:1061,1081`).
- **Missing addresses from other sources** are listed below and in the TSV, with their sources:
  - Upstream `rt1316-sdw.c` blind writes, defaults and access ranges: `0x2232`, `0x2f0a`, `0x2f36`, `0x2f55`,
    `0x3101`, `0x3202`, `0x3203-0x320e`, `0x3206`, `0x3211`, `0x3216`, `0x3217`, `c002`, `c00c`, `c00d`, `c00e`,
    `c011`, `cf00`, `cf01`, `cf03`, `d001-d003`, `d102` (volatile), `c428` (volatile), and the SDCA controls.
    These are sibling (own chip, SDW).
  - Measured-only status bytes that `rt1316.rs` lacks: `c080-c083`, `c400`, `c401`, `c402/c404/c406`,
    `c408-c409`, `c40b`.
  - A reinterpretation of existing data: **`c082` b7 tracks `c00b` b3**. Writing `c00b` = 0xaf or 0xbf (b3 set)
    gave `c082` = 0xbb; 0xb7 or the base 0xa7 gave 0x3b. b3 is the bit vendor PROTECTION_ON sets, so `c082` b7 is
    probably a "protection block clocked/active" status (`bitexp results.jsonl`, variants `c00b=*`). Measured +
    inferred, medium.

---

## 4. RT1316 DAT op inventory (both DATs combined)

- Ops: 0x1 (write), 0x3 (delay 0x28/0x64 ms in PWON/PWOF on 4 and 40 sections), 0x6/0x7 (section bracket),
  0x80 (R0 window `0x37193719` = 2.5-5.5 Ω, in C1R0/C2R0).
- No reads, no 0x11/0x12 conditional writes, no 0x13/0x14/0x15.
- Writes:
  - INIT: `0x0000`, `c001`, `c003-c00b`, `c00f`, `c010` (125 SKUs, 0x65), `c012/c013`, `c020`, `c022`, `c023`, `c025`,
    `c050-c054`, `c090`, `c091`, `c093`, `c09c`, `c09d`, `c0a2`, `c200`, `c202`, `c203-c252`, `c261-c270`,
    `c303-c33e`, `c380-c3a3`, `c602`, `c603`, `c605`, `c60b`, `c60c`, `c612`, `c614-c617`, `c730`, `d101`.
  - PRON/PROF: `c00b`, `c60e`.
  - Mode events: `c090`, `c091`, `c012`, `c013`, `c202-c216`.
- Sibling DAT observations, which do not apply to RT1316:
  - RT1318 scripts write `0xf800` = 0x20 (`SINE_GEN0`), `0xf903` once, and SDCA `0x41001888` = 0 (PDE23 power
    state). Each RT1318 also has KR0A/KR0B R0 sections on `0xdbxx/0xddxx`, using ops 0x0a, 0x0e, 0x11, 0x16, 0x18,
    0x1a and 0x1b. Ops 0x16-0x1b are unknown to this driver build.

## 5. Suggested next steps (hardware, for the main session)

1. **Read only** `0x41080100` and the FU21/PDE SDCA addresses over the 4-byte bridge. If they return non-0xff
   values, try RX Channel Select = "R,L" (value 4) during a two-tone playback.
2. Bit-test `c070`, `c094` and `c0b0` with POWEROFF → write → POWERON, not live.
3. Bit-test the zero-valued untested registers (`c002`, `c00c-c00e`, `c011`, `c061-c07f`, `c095-c099`, `c0b1+`).
4. Thermal: on Linux use the APO model as specified (α 0.00358, T0 25 °C fixed, thresholds 80/90/100/110 °C).
   No chip register is needed.
