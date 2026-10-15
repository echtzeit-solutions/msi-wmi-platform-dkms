# RT1316 register map (MS-16V5, I2C via ALC274 bridge, slave 0x10)

Compiled 2026-10-13. Read-only research, no hardware writes. Input for Rust enums/bitfields
(`crates/rtk-regs`, which is authoritative where they differ; overview in `../REGISTERS.md`).

Updates after compilation (2026-10-13):
- `c00b` bit 4 is not needed for V/I: the `c091` A/B runs read `c00b` = 0xa7 (bit 4 clear) and both delivered data
  with `c091` = 0x11.
- Read-only snapshots (idle / digital silence / -30 dBFS tone / after stop / mode switch):
  `c09c` bit 4 **is** readable status (0x61 silent, 0x71 with signal), not a write-only strobe; `c093` bits 2:1 and
  `c0a0` bit 0 are "silent" flags; `cf02` bit 7 is set while a signal plays (so `cf00-cf03` are not plain scratch);
  `c09d` bits 2:0 = power good. `c40d` stayed 0x3a over 90 s at -30 dBFS (temperature unproven).
- Single-bit write experiments (see `../REGISTERS.md` §3.1) supersede the guesses for `c090`,
  `c091[3:0]`, `c007/c008`, `c60b`, `c60c`, `c60e` and `c612` below: `c090`/`c091` configure the sense transmit
  slots (not the receive side), `c60e` b2 is a 6 dB output step, `c60c` acts as a limiter threshold, `c612` b4
  enables the playback data path.
- The SoundWire region (`0x2f00-0x2f60`, `0x3000-0x3220`, `0xd000-0xd004`) reads over I2C and does not change between
  idle and playback; `0x3004`/`0x3005` = 0x01/0x23 again.

Merged into the crate (2026-10-14, from `static/RT1316-PROPOSED-REGDEFS.tsv`): the upstream SoundWire addresses
(`0x2232`, `0x2f0a`, `0x2f36`, `0x2f55`, `0x3101`, `0x3202`-`0x3217`, `d001`-`d003`, `d102`, `c002`, `c00c`-`c00e`,
`c011`, `cf00`/`cf01`/`cf03`, `c428`, the SDCA controls), the measured-but-unnamed status bytes (`c080`-`c083`,
`c400`-`c40b`) and the candidates `c070`/`c094` now have `RegDef`s under the names in the tables below. Most are
low confidence: names say where they sit, not what they do. New finding: `c082` bit 7 reads 1 exactly while `c00b`
bit 3 (PROTECTION_ON) is set (`PROT_ACTIVE`, measured + inferred). `c40d` gained the negative result that no vendor
code reads it. Not merged: the TSV's `IV_ROUTE_C0B0` (conflicts with the measured `SENSE_MODE_C0B0`, §6) and its
ALC245 `CODEC_TEMP` row (another codec).

## 0. Sources and conventions

The LIVE, LIVE-1012 and snapshot dumps were taken on the author's machine; the raw captures are not
published, the values that matter are quoted in the tables.

| Tag | Source |
|---|---|
| **LIVE** | full regmap debugfs dump, 2026-10-13 14:16: amp power-gated idle (`c09c`=00), Basic mode, `c091`=0x11. Covers `c000-c7b4`, `cf00-cf03`, `d101-d103` (1980 regs, none missing) |
| **LIVE-1012** | bridge dump (2026-10-12 21:01, read over the ALC274 I2C bridge, 4-byte addr / 1-byte data). The only dump that includes `0x2xxx/0x3xxx/0xd00x`. Amp state: after an INIT+PROTECTION replay (`c00b`=bf) |
| **COLD** | `audio/data/regdump-2026-10-11-coldboot.txt`: firmware state before any Linux driver write (amp on, `c09c`=61) |
| **WIN** | MSI_131E RTKAMPI events (INIT, PWON/PWOF, PRON/PROF, BASIC/ADVANCE), confirmed write-for-write by the Windows WPP trace (VI-SENSE.md §7.2) |
| **SKU** | All RT1316 blobs in both RTAIODAT DATs (188 blob instances: 108 single-amp `0x20`, 80 dual-amp `0x20,0x24`), decoded with `rtk dump` (20 595 writes in all) |
| **UP** | Upstream Linux 7.0 `sound/soc/codecs/rt1316-sdw.c` (reg_defaults, blind_write, readable/volatile, kcontrols). No git history is available locally (`linux-upstream` is a 3-commit shallow clone) |
| **OURS** | `../rt1316-dkms/dkms/patches/` (`sound/hda/codecs/side-codecs/rt1316_hda.c`, `sound/soc/codecs/rt1316-lib.c`, `include/sound/rt1316.h`) |
| **SIB** | Sibling drivers: `rt1318.[ch]`, `rt1318-sdw.[ch]` (same `c00x` clock block layout), `rt1308.h`/`rt1308-sdw.c` (older 32-bit-reg amp; SDW maps reg `R` byte `b` to `0xc000 | R<<4 | b`), `rt1305.[ch]` (gain step), `rt1017-sdca-sdw`, `rt71x/72x` (SDW IP regs) |
| **MEAS** | Measurements in VI-SENSE.md §10, RTKAMPI-PROTOCOL.md (gain), the task brief (2026-10-13) |

Confidence levels: **C** confirmed-by-measurement, **N** named in a sibling or upstream driver, **I** inferred
(pattern/correlation), **U** unknown.

Access notation: `rw` reads back what was written; `ro`/status = reads are hardware state; `vol` = upstream marks it
volatile; `strobe` = written bit does not read back.

Web search (2026-10-13) found no public RT1316 datasheet or register guide; hits were only copies of
`rt1316-sdw.c` (e.g. <https://codebrowser.dev/linux/linux/sound/soc/codecs/rt1316-sdw.c.html>). Patchwork/lore
review threads were not fetchable (bot wall / 403). Nothing in this file depends on web sources.

Access path: the hda driver only exposes `0xc000-0xd103` (`rt1316_hda_readable`). The bridge itself handles
4-byte addresses (LIVE-1012 read `0x2232..0x3217` and `0xd001..0xd003`). ID reads use 2-byte data
(`c170` → `0x10ec`), everything else 1-byte data.

---

## 1. Address 0x0000

| Addr | Name (proposed) | Access | Reset/live | WIN | Fields | Conf | Sources |
|---|---|---|---|---|---|---|---|
| `0x0000` | `RESET_OR_MODE` | write-only / self-clearing? | COLD reads 0x00 | INIT[0] `=0x01` (first write, all 271 SKU INITs) | unknown; bit0 written | U | WIN, SKU, COLD |

Notes: written before everything else, reads 0 afterwards on Linux (but Linux never wrote it, so readback after a
write is untested). Not in UP tables. In SoundWire address space `0x0000` is DP0/SCP; over I2C it is likely a
vendor reset/"I2C mode" register. Distinct from `0xc000` (UP soft reset). Do not model it as a readable register.

---

## 2. SoundWire IP / SDCA registers (`0x2xxx`, `0x3xxx`, `0x41xxxxxx`)

These belong to the SoundWire interface. In the I2S-via-codec setup they are probably inert, except the V/I tag
registers, which match the measured tag layout.

| Addr | Proposed name | Access | UP default / UP write | LIVE-1012 | Fields / meaning | Conf | Sources |
|---|---|---|---|---|---|---|---|
| `0x2232` | `SDW_2232` (SDW-only) | rw | – / 0x80 ("for IV sense") | 0x00 | unknown; rt711/715 default 0x80 | U | UP, SIB |
| `0x2f0a` | `SDW_2F0A` | rw | – / 0x00 | 0x01 | rt712-dmic default 0x01 | U | UP, SIB |
| `0x2f36` | `SDW_2F36` | rw | – / 0x8e | 0x8e | rt712 0xcf, rt722 0x00 | U | UP, SIB |
| `0x2f55` | `SDW_2F55` | vol (rt1318) | – / 0x03 | 0x00 | rt1318 0x22, rt1017 0x02 | U | UP, SIB |
| `0x3004` | `IV_TAG_I` (UP: "Left V/I Tag Select") | rw | 0x00 / 0xa0 | **0x01** | see below | **I** (fits C data) | UP, LIVE-1012, MEAS |
| `0x3005` | `IV_TAG_V` (UP: "Right V/I Tag Select") | rw | 0x00 / 0xb1 | **0x23** | see below | **I** | UP, LIVE-1012, MEAS |
| `0x3101` | `SDW_3101` | rw | – / 0x00 | 0x00 | | U | UP |
| `0x3202` | `SDW_3202` | rw | – / 0x02 | 0x00 | rt1318 default 0x00 | U | UP, SIB |
| `0x3203-0x320e` | block in `rt1316::BLOCKS` (rt1318: `0x3203` = `SAPU_SM`) | readable | – | – | | N(sib) | UP, SIB |
| `0x3206` | `SDW_3206` | rw | 0x00 / 0x80 | 0x00 | rt1017 writes 0x80 | U | UP, SIB |
| `0x3211` | `SDW_3211` | rw | – / 0x0b | 0x09 | | U | UP, LIVE-1012 |
| `0x3216` | `SDW_3216` | rw | – / 0x06 | 0x0a | | U | UP, LIVE-1012 |
| `0x3217` | `SDW_3217` | rw | – / 0xb5 | 0x55 | | U | UP, LIVE-1012 |
| `0xd001-0xd004` | `SDW_D001`..`SDW_D003` (d004 not in the map) | ? | – / 03 bf 03 bf | 03 ff 03 (d001-d003) | look like two 16-bit L/R values (0x03bf UP, 0x03ff live) | U | UP, LIVE-1012 |

`0x3004/0x3005` field breakdown (UP kcontrols: "Left V Tag" bits 2:0 and "Left I Tag" bits 6:4 of `0x3004`,
the same for Right in `0x3005`, 3-bit tags):

| Field | bits | LIVE-1012 | Measured tag (VI-SENSE §10.1) |
|---|---|---|---|
| `0x3004[6:4]` | 3 | 0 | tag 0 = **I left** |
| `0x3004[2:0]` | 3 | 1 | tag 1 = **I right** |
| `0x3005[6:4]` | 3 | 2 | tag 2 = **V left** |
| `0x3005[2:0]` | 3 | 3 | tag 3 = **V right** |
| `[7]` | 1 | 0 | UP SDW sets it (0xa0/0xb1): probably tag-insert enable for the SDW path |

The live values are the chip defaults shared with rt1318/rt1308 (`0x3004=0x01`, `0x3005=0x23`). Read as "0x3004 =
I tags (L hi / R lo), 0x3005 = V tags", they agree with the measured stream exactly; UP's L/R-V/I naming does not.
Whether these registers drive the I2S tags at all is not proven (they were never changed).

SDCA controls (UP, function 4 "smart amp"; addresses from `SDW_SDCA_CTL`). Not known to be reachable or
meaningful through the I2C bridge:

| Control | Address | UP default | Notes |
|---|---|---|---|
| `SDCA_UDMPU21_CLUSTER` ("RX Channel Select") | `0x41080100` | 0 | enum `L,R / L,L / L,R / L,L+R / R,L / R,R / R,L+R / L+R,L / L+R,R / L+R,L+R`. The only named RX select for this chip; the Windows amp write path (16-bit register) cannot address it |
| `SDCA_FU21_MUTE_L` / `_R` | `0x41000189` / `0x4100018a` | 1 / 1 | DAC mute (DAPM "DAC Switch", inverted) |
| FU21 volume (defined, unused) | `0x41000191` (L) | – | |
| `SDCA_XU24_BYPASS` | `0x41001208` | 1 | UP blind write sets 0 (DSP not bypassed) |
| `SDCA_PDE23/27/22_REQ_PS` | `0x41001888` / `0x41001908` / `0x41001988` | 3 | class-D path, PS0 on play, PS3 off |
| `SDCA_PDE24_REQ_PS` | `0x41001a08` | 3 | I/V sense supply (DAPM "PDE 24") |

---

## 3. `0xc000-0xc00f` clock block

Layout matches rt1318 (`RT1318_CLK1..CLK7` at `c001, c003..c008`; `c00a-c00f` present in rt1318 defaults). Field
encodings below are rt1318's; they are plausible but not verified for RT1316.

| Addr | Proposed name | Access | UP default | LIVE | WIN | Fields | Conf | Sources |
|---|---|---|---|---|---|---|---|---|
| `c000` | `SW_RESET` | vol, write `0x02` = soft reset | – | 00 | not written | bit1 soft reset (UP `rt1316_io_init`, rt1017 the same) | N | UP, SIB |
| `c001` | `CLK1` (clock source) | rw | 00 | **14** | 14 (all SKUs) | rt1318: `[6:4]` PLL input (0 BCLK0, 1 BCLK1, 2 RC, 3 MCLK, 4-7 SDW1-4), `[2:0]` SYSCLK (0 BCLK, 1 SDW, 2 PLL2F, 3 PLL2B, 4 MCLK, 5-7 RC). I2S: 0x14; UP SDW: 0x45; rt1318-sdw 0x43 | N(sib)/I encoding | UP, SIB, WIN |
| `c002` | `CLK_C002` | rw? | 00 | 00 | – | | U | UP |
| `c003` | `CLK2` | rw | 00 | 00 | 00 | rt1318: `[5:4]` DIV_AP, `[1:0]` DIV_DAMOD (/1,/2,/4,/8) | N(sib) | SIB, WIN |
| `c004` | `CLK3` | rw | 00 | 11 | 11 | rt1318: `[6:4]` AD_STO1 div, `[2:0]` AD_STO2 div (/1../16): /2,/2 | N(sib) | SIB, WIN |
| `c005` | `CLK4` | rw | 00 | 00 | 00 | rt1318: AD_ANA_STO1/2 div | N(sib) | SIB |
| `c006` | `CLK5` | rw | 00 | 00 | 00 | rt1318: `[5:4]` FIFO_IN div, `[1:0]` FIFO_OUT div | N(sib) | SIB |
| `c007` | `CLK6` (IV-sense clock div) | rw | 00 | 11 | 11 (single amp), **22** (all dual-amp SKUs) | rt1318: `[7:6]` NLMS div, `[5:3]` AD_MONO div, `[2:0]` POST_G div. UP writes it again in the "for IV sense" group. The doubling in dual-amp (4-slot TDM?) SKUs fits a divider | N(sib)+I | SIB, UP, SKU |
| `c008` | `CLK7` (IV-sense clock div) | rw | 00 | 11 | 11 / 22 (as c007) | same as c007 | N(sib)+I | same |
| `c009` | `CLK8` | rw | 00 | 00 | 00 | UP "for IV sense" group | I | UP, WIN |
| `c00a` | `CLK_EN1` | rw | 00 | d8 | d8 | probably per-block clock enables (rt1318 default fc) | I | SIB, WIN |
| `c00b` | `CLK_EN2` | rw (bits 3 and 4 read back: LIVE-1012 = bf) | 00 | **a7** (firmware) | INIT **b7**; PRON/PROF **bf**; 127 SKUs put bf in INIT | bit4: set by INIT (firmware leaves 0); bit3: set by PROTECTION_ON/OFF (identical bytes); UP SDW writes 0x30 | C (readback), I (meaning: clock enable for the protection/sense DSP blocks) | WIN, SKU, LIVE, LIVE-1012, MEAS |
| `c00c-c00e` | `CLK_C00C`..`CLK_C00E` (was `CLK_EN3..5`?) | rw | 00 | 00 | – | | U | UP, SIB |
| `c00f` | `CLK_EN6` | rw | 00 | f7 | f7 | UP SDW writes 0x01 | I | UP, WIN |

`c00b` bits for Rust (I = inferred meaning, names provisional):

| bit | value in a7 / b7 / bf | proposal |
|---|---|---|
| 7 | 1/1/1 | `EN7` |
| 5 | 1/1/1 | `EN5` |
| 4 | 0/1/1 | `EN4` (INIT sets it, firmware leaves it 0; whether V/I needs it is not settled: the c091 A/B in VI-SENSE §10 did not log `c00b`) |
| 3 | 0/0/1 | `EN_PROT` (PROTECTION_ON). **Enables an on-chip 17.58 Hz pilot** (measured 2026-10-15 offline in the 2026-10-13 bit-test V/I captures `bits-full/c00b-{b7,bf,af}.wav`, aplay to hw, no Linux pilot, speaker gain 192, silence detection on, 1 kHz L / 1.5 kHz R program): b7 shows nothing at 17.578 Hz (≤ 5 dB over the floor); bf and af show a line at 17.580 Hz, ~39 mV on V L and V R (+72 dB over the 8-40 Hz floor), R channel V/I = 4.36 Ω (= R0 R), present from the first 0.5 s of the stream. Program tones unchanged. Live test 2026-10-15 (`pilot-src/run-1750`, bit 3 set/cleared during a running stream, 1 kHz −30 dBFS / digital silence / 1 kHz): the line appears within 0.5 s of the write and stops on clear; **17.578 Hz**, **18.7 mV peak on V L and V R (~4.0 mA), independent of amp volume (`c012` ff/ef/a7) and codec Speaker volume (60/30)**, i.e. injected after every volume; V/I 4.70 / 4.50 Ω ±0.03; program level unchanged. With silence detection off it runs through digital silence; with it on (`c093` 0x80) digital silence gates the amp (`c09c` 0x61, `c082` b7 clears, V/I stream all zeros) and the pilot stops. The 2026-10-13 capture read ~39 mV (amp mode/state then not recorded) |
| 2:0 | 7/7/7 | `EN2..0` |

---

## 4. `0xc010-0xc017` DAC volume / gain

| Addr | Proposed name | Access | UP default | LIVE | WIN | Fields | Conf | Sources |
|---|---|---|---|---|---|---|---|---|
| `c010` | `DAC_VOL_CTL` | rw | a5 | a5 | not written (123 other SKUs write **0x65**) | `[7:6]` volume-change mode: 0 immediately, 1 zero crossing, 2 zero crossing + soft ramp (3 = undefined). `[5:0]` = 0x25: unknown (ramp rate?) | N (UP enum "DAC Output Vol Control", OURS "RT1316 DAC Volume Ramp") | UP, OURS, SKU |
| `c011` | `DAC_C011` | rw | 00 | 00 | – (UP "for IV sense" writes 0) | | U | UP |
| `c012` | `DAC_GAIN_L` | rw (polled readback follows writes, gainpoll.txt) | ff | ef | BASIC ef, ADVANCE f7 | `[7:0]` gain code, **0.375 dB/step** (Advance-Basic = 8 codes = +3.1 dB measured). Absolute scale by rt1305 analogy: dB = code×0.375 − 94.35, so ff = +1.28, f7 = −1.73, ef = −4.73 dB (unverified) | C (step), N(rt1305, absolute) | MEAS, SIB, WIN |
| `c013` | `DAC_GAIN_R` | rw | ff | ef | as c012 | same | C | same |
| `c014` | – | rw | 40 | 40 | – | | U | UP |
| `c015-c017` | – | rw | 00 | 00 | – | | U | UP |

SKU spread for c012/c013 (Basic/Advance): ef/f7 (most), f2/fa, e1/e9, ee/ee, f1, f4. Gain does not gate sense
(e7..ff all give V/I data, MEAS).

---

## 5. `0xc020-0xc087` (sense trims, unknown blocks)

| Addr | Proposed name | Access | UP | LIVE | WIN | Notes | Conf |
|---|---|---|---|---|---|---|---|
| `c020` | `IV_PARAM_L[23:16]` | rw | blind 00 ("for IV sense") | 00 | 00 | `c020-c022` and `c023-c025` look like two 24-bit L/R words: live `0x0013d6` each. Windows/UP rewrite only bytes 0 and 2 | I |
| `c021` | `IV_PARAM_L[15:8]` | rw | – | 13 | – | not written by anyone; POR | I |
| `c022` | `IV_PARAM_L[7:0]` | rw | blind d6 | d6 | d6 | | I |
| `c023-c025` | `IV_PARAM_R` | rw | 00 / – / d6 | 00 13 d6 | 00 – d6 | | I |
| `c030` | – | ? | – | 50 | – | | U |
| `c032-c034` | – | ? | – | 11 01 27 | – | | U |
| `c050` | `CTRL_C050` | rw | blind 83 | 80 | 80 | bit7 enable?; SDW sets bits 1:0 | U |
| `c051` | – | rw | – | 7f | 7f (2 SKUs: 08) | threshold-like | U |
| `c052` | – | rw | – | 00 | 00 | | U |
| `c053` | – | rw | – | 70 | 70 (2 SKUs: 04) | | U |
| `c054` | – | rw | – | 00 | 00 | | U |
| `c055` | – | ? | – | 01 | – | | U |
| `c060` | – | ? | – | 01 | – | | U |
| `c073` | – | ? | – | 06 | – | | U |
| `c070` | `RX_DATA_SEL_C070` | ? | – | 00 | – | candidate RX channel select (`[1:0]`) by RT1308-SDW analogy only (`0xc000 \| DATA_PATH<<4`, LR/LL/RL/RR); never bit-tested | U |
| `c080-c083` | `STATUS_C080`..`STATUS_C083` | ? (c082 ro) | – | 40 2f 3b 02 | – | never written by anyone; `c080`, `c081`, `c083` constant in all 643 bit/loud-test status samples; candidate status/ADC readings. **`c082` bit 7 = `PROT_ACTIVE`**: reads 1 (0xbb) while `c00b` bit 3 is set (af/bf), 0 (0x3b) with a7/b7 | U; I (c082 b7) |
| `c086-c087` | – | ? | – | ff 07 | – | | U |

---

## 6. `0xc090-0xc0b0` power, interface, sense output

| Addr | Proposed name | Access | UP | LIVE | COLD | WIN | Fields | Conf | Sources |
|---|---|---|---|---|---|---|---|---|---|
| `c090` | `DAI_CTRL1` | rw | blind **b0** (SDW) | 87 | 87 | INIT/BASIC/ADVANCE **87** | single-amp 87; dual-amp SKUs: amp 0x20 = **8f**, amp 0x24 = **9f**. So bit3 = something set in 2-amp (4-slot TDM?) setups, bit4 = picks the second amp's slot pair. bits 2:0 = 7, bit7 = 1 in all I2S configs. Likely the I2S/TDM RX format & slot register | I | WIN, SKU, UP |
| `c091` | `DAI_CTRL2` / `IV_TX_CTRL` | rw | not in UP | **11** | 01 (firmware) | INIT/BASIC/ADVANCE **11** | **bit4 = V/I sense output enable: 0 → sense samples all zero, 1 → live V/I on the I2S feedback (A/B measured)**. bit0 = 1 always. Dual-amp SKUs: amp 0x20 = 01, amp 0x24 = **0b** (bits 3,1). So `[3:0]` likely a TX slot/format select and bit4 an enable used only in 2-slot I2S | **C** (bit4), I (rest) | MEAS, WIN, SKU |
| `c093` | `SIL_DET` (was `STATUS_C093`) | vol; bit7 rw, bits 2:0 ro | – / blind 80 | 87 | 87 | INIT 80 | write 0x80, reads 0x87 in both on and idle | C (readback), U (meaning) | UP, WIN, LIVE, COLD |
| `c094` | `TX_DAC_SLOT_C094` (candidate) | rw 0x77 | – | 10 | – | – | two 3-bit fields `[6:4]` = 1, `[2:0]` = 0 in the shape of RT1318 TDM_CTRL9 `TX_L_DAC1_1[6:4]` (RT1308 `I2S_TX_DAC_SET` follows IV_SENSE); changing it live had no effect on 2-slot playback | U | SIB, MEAS |
| `c09a` | – | ? | – | 30 | – | – | | U | |
| `c09c` | `PWR_CTRL` | **write ≠ read** | blind **7b** (SDW) | 00 (gated) | 61 (on) | INIT 71, POWERON **71**, POWEROFF **70** (5 SKUs: 7b/7a) | write: bit0 = amp on (1) / off (0); bit4 = strobe/apply, never reads back; bits 6:5 written 1 always; bits 3,1 optional (UP SDW and 5 SKUs set them; meaning unknown, maybe SDW/sense related). Read: **0x61 when on, 0x00 when off**: read bits 6:5 and 0 behave as status | **C** (r/w behaviour), I (bit names) | MEAS, OURS, WIN, SKU, UP |
| `c09d` | `PWR_STATUS` | vol; bit7 rw, bits 2:0 ro | – / blind 80 | **80** (off) | **87** (on) | INIT 80 | bits 2:0 = 7 only while the amp is on: per-block power-good/ready flags | I (two observations) | UP, WIN, LIVE, COLD |
| `c09e-c09f` | – | ? | – | 04 04 | – | – | per-channel status? | U | |
| `c0a0-c0a1` | – | ? | – | 21 78 | – | – | | U | |
| `c0a2` | – | rw | – | 01 | – | 01 | | U | WIN |
| `c0a3` | `PWR_CTRL2`? | vol | – / blind **71** | 70 | – | not written | same 0x7x pattern as `c09c`; UP SDW writes "on" 0x71. Live 0x70 while V/I works, so not needed for I2S | I | UP, LIVE, LIVE-1012 |
| `c0b0` | – | rw | – / blind **77** twice ("for IV sense") | 00 | – | not written | SDW-only IV routing? Not needed for I2S V/I (measured with 00). The crate keeps the measured `SENSE_MODE_C0B0` (§3.1 of `../REGISTERS.md`); the proposed `IV_ROUTE_C0B0` was not merged | I | UP, LIVE-1012 |

`c09c` as a Rust model: separate `PwrCtrlWrite { on: bit0, opt1: bit1, opt3: bit3, strobe: bit4 = 1, fixed6_5: 0b11 }`
and `PwrStatusRead { on: bit0, st5: bit5, st6: bit6 }`. Never read-modify-write it.

---

## 7. `0xc100-0xc174` misc, ID

| Addr | Proposed name | Access | UP | LIVE | Notes | Conf |
|---|---|---|---|---|---|---|
| `c102` | – | rw? | blind 00 | 08 | | U |
| `c106` | – | rw? | blind 00 | 00 | | U |
| `c170-c171` | `VENDOR_ID` (BE16) | ro | – | 10 ec | 0x10ec; read as one 2-byte-data transaction at `c170` (Windows scan, OURS `rt1316_check_id`) | **C** |
| `c172-c173` | `DEVICE_ID` (BE16) | ro | – | 13 16 | 0x1316 | **C** |
| `c174` | `VERSION_ID` | ro | – | 02 | chip revision (rt1308: version 2 = "VER_C") | I |

ID reads with 1-byte data return the individual bytes (LIVE), so the register file is byte-wide big-endian.

---

## 8. `0xc200-0xc3a3` EQ (biquads), pre/post gain, DRC

Format confirmed from SKU data: each biquad is 5 × 32-bit **big-endian, two's complement, 1.0 = 0x08000000**
(Q4.27) coefficients `b0, b1, b2, a1, a2` at a 20-byte stride, with the denominator `1 + a1·z⁻¹ + a2·z⁻²`.
Check: MSI_131D amp 0x20 writes `b0=b2=0x0061d238, b1=0x00c3a470 (=2·b0), a1=0xf5a68ecf, a2=0x03e0ba11` →
DC gain (b0+b1+b2)/(1+a1+a2) = 1.000 (a 2nd-order low-pass); amp 0x24 writes the matching high-pass. Live default
of every biquad is `b0 = 0x08000000`, rest 0 (identity).

| Addr | Proposed name | Access | LIVE | SKU writes | Meaning | Conf |
|---|---|---|---|---|---|---|
| `c200` | `EQ_CTRL1` | rw | 40 | c0 (109 SKUs, INIT) | enable bits 7:6? | I |
| `c201` | `EQ_STATUS` | vol (UP) | 80 | – | status/update-busy? | U |
| `c202` | `EQ_EN` | rw | 00 | 80 (one biquad, MSI dual-amp), c0 (multi); 65 SKUs: POWERON c0, POWEROFF 00 | bit7 / bit6 = enable for the two filter banks or channels | I |
| `c203-c216` | `BQ_L1` | rw | b0=08000000 | yes (142) | biquad L1 | C (format) |
| `c217-c22a` | `BQ_L2` | rw | identity | yes | biquad L2 | I (L/R assignment) |
| `c22b-c23e` | `BQ_R1` | rw | identity | yes (110), equal to `BQ_L1` in stereo SKUs (Acer_1618, MSI_1346) | biquad R1 | I |
| `c23f-c252` | `BQ_R2` | rw | identity | yes, equal to `BQ_L2` | biquad R2 | I |
| `c261-c264`, `c265-c268`, `c269-c26c`, `c26d-c270` | `EQ_GAIN0..3` | rw | 0x08000000 each | Acer_1618 writes unity | four Q4.27 gains: probably pre-L, pre-R, post-L, post-R (rt1308 has `BQ_PRE_VOL_L/R`, `BQ_POST_VOL_L/R`) | I/N(sib-ish) |
| `c303-c316`, `c317-c32a` | `BQ_L3`, `BQ_L4` | rw | identity | MSI_1346 writes identity to c303 | second bank, L | I |
| `c32b-c33e`, `c33f-c352` | `BQ_R3`, `BQ_R4` | rw | identity | identity to c32b | second bank, R | I |
| `c380-c388`, `c389-c391` | `DRC1_L`, `DRC1_R` | rw | 0 | Acer: `03 e8 03 e8 00 00 f8 f8 02` both; 39 SKUs write only the last byte (`c388`/`c391`) = 02 or 04 | 9-byte record: two 16-bit times (1000), 0, two thresholds (f8 = −8?), mode/enable byte | I |
| `c392-c39a`, `c39b-c3a3` | `DRC2_L`, `DRC2_R` | rw | 0 | Acer: `00 14 00 14 00 00 f8 f8 01` | second stage (20 ms?), mode 1 | I |

MS-16V5 (MSI_131E) writes none of these; the chain is identity, EQ disabled. How Windows drives
(or does not drive) this block and the codec-side EQ: `HW-EQ.md`; layout helpers: `rtk-regs` `rt1316::eq`.

---

## 9. `0xc400-0xc428` (status / measurement candidates)

| Addr | LIVE | UP | Notes | Conf |
|---|---|---|---|---|
| `c400` | 40 | readable | `MEAS_C400` | U |
| `c401` | 0c | | `MEAS_C401` | U |
| `c402`, `c404`, `c406` | 80 80 80 | | three identical bytes (`MEAS_C402/C404/C406`) | U |
| `c408-c409` | 02 e1 | | 16-bit 0x02e1 = 737?, constant under load (`MEAS_C408`, `MEAS_C409`) | U |
| `c40b` | 01 | | `MEAS_C40B` | U |
| `c40d` | 3a | | `MEAS_C40D`. 0x3a = 58, constant over 90 s polling, 3 min pink noise and PROTECTION_ON; no vendor code (RTKVHD64, APO, DAT) reads it. Not a temperature as far as anything shows | U |
| `c427-c428` | ff 1f | **vol** | 13-bit 0x1fff? live measurement (PVDD/temperature/IV peak), saturated or idle code (`MEAS_C427`, `MEAS_C427_LO`) | U (vol = hardware-updated) |

---

## 10. `0xc600-0xc617` sense, protection

| Addr | Proposed name | Access | UP | LIVE | WIN | Fields | Conf | Sources |
|---|---|---|---|---|---|---|---|---|
| `c602` | `SENSE_CFG_L`? | rw | blind 07 | 07 | 07 | L/R pair with c603 | U | UP, WIN |
| `c603` | `SENSE_CFG_R`? | rw | blind 07 | 07 | 07 | | U | |
| `c604` | – | ? | – | 0f | – | | U | |
| `c605` | `IV_MIX` | rw | **default 30** | f0 | f0 | **inverted switches (0 = on)**: bit0 = I-sense R, bit1 = V-sense R, bit2 = I-sense L, bit3 = V-sense L (UP `SOC_DOUBLE("Isense Mixer Switch", 0xc605, 2, 0, 1, 1)`, `"Vsense Mixer Switch", 0xc605, 3, 1, 1, 1`; OURS "RT1316 Isense/Vsense Switch" with private_value `2|0<<8`, `3|1<<8`). bits 5:4 = 1 by default; bits 7:6 set by INIT, meaning unknown | N (bits 3:0), C (f0 gives V/I), U (7:4) | UP, OURS, WIN, MEAS |
| `c606-c60a` | – | ? | – | 28 04 10 5a 18 | – | | U | |
| `c60b` | `PROT_C60B` | rw | blind **10** | ff | ff | | U | UP, WIN |
| `c60c` | `PROT_C60C` | rw | – | 37 | 37 | 0x37 = 55 equals the upper R0 limit 5.5 Ω × 10 in `R0LIM 0x37193719` (may be a coincidence; nothing writes 0x19) | U | WIN |
| `c60d` | – | ? | – | 20 | – | | U | |
| `c60e` | `PROT_EN` | rw | blind **05** | 05 (firmware) | PRON/PROF **05** | protection control; same value from UP, Windows and firmware | I | UP, WIN, SKU |
| `c60f-c611` | – | ? | – | 01 55 01 | – | | U | |
| `c612` | – | rw | – | 16 | 16 | | U | WIN |
| `c613` | – | ? | – | 10 | – | | U | |
| `c614` | `PROT_C614` | rw | blind 20 | 20 | 20 | `c614-c617` are written with the same values by UP SDW and Windows (20 0a 02 00) | U | UP, WIN |
| `c615` | | rw | blind 0a | 0a | 0a | | U | |
| `c616` | | rw | blind 02 | 02 | 02 | | U | |
| `c617` | | rw | blind 00 | 00 | 00 | | U | |

---

## 11. `0xc700-0xc7b4` analog / PLL-like blocks

Six-byte blocks at a 0x10 stride share a pattern (`17 xx 26/3e/2e 06 80 06`). UP's blind write programs `c710-c715`
to exactly the bytes the RT1308 SDW driver writes to its `PLL_1`/`PLL_2` (`c030-c032 = 17 81 26`,
`c040-c042 = 80 80 06`), and the firmware state matches UP's blind write. So these are probably PLL/analog config
words. UP's "default" for `c710-c715` (`80 00 3e 80 80 06`) equals the live `c730` block except the byte Windows
writes (`c730`=06), which suggests these blocks share a POR pattern.

| Addr | UP default / blind | LIVE | WIN | Notes | Conf |
|---|---|---|---|---|---|
| `c700-c703` | 0a aa 1a 0a / c702=0a, c703=0a | 0a aa 0a 0a | – | rt1308-sdw writes 0x0a to its `PLL_INT` (`c052`) and `CLK_2` (`c080`) | I |
| `c710-c715` | 80 00 3e 80 80 06 / **17 80 26 06 80 06** | 17 80 26 06 80 06 | – | `PLL1`? K=0x17, M-bypass bit7, N=0x26 in the rt1308 PLL_1 layout | I |
| `c720-c725` | – | 17 00 3e 06 80 06 | – | | U |
| `c730-c735` | – | 06 00 3e 80 80 06 | `c730`=06 | | U |
| `c740-c745` | – | 13 80 30 06 05 1e | – | | U |
| `c750-c755` | – | 17 00 2e 06 80 06 | – | | U |
| `c7a0-c7a5` | – | 50 25 09 05 15 05 | – | | U |
| `c7b4` | – | 20 | – | last readable register in the block | U |

---

## 12. `0xcf00-0xcf03`, `0xd101-0xd103`

| Addr | Proposed name | Access | UP | LIVE | WIN | Notes | Conf |
|---|---|---|---|---|---|---|---|
| `cf00-cf03` | `SCRATCH_CF00`, `SCRATCH_CF01`, `SIL_DET2` (cf02), `SCRATCH_CF03` | rw? | readable | 00 | – | rt1308-sdw uses `cf01` as a driver-owned "hibernation flag" (writes 1 after init, reads it to skip re-init). If RT1316 has the same scratch, it is a better state-loss sentinel than `c012` | N(sib, weak) |
| `d101` | – | rw | default 00, blind **f0** | 00 | INIT 00 | rt1017 writes a0. SDW vs I2S interface select? | U |
| `d102` | `STATUS_D102` | vol | default 30 | 30 | – | status | U |
| `d103` | – | rw | default 00, blind **9b** | 00 | – | | U |

---

## 13. Upstream defaults vs live

| Addr | UP `reg_defaults` | UP blind write | LIVE | Comment |
|---|---|---|---|---|
| c001 | 00 | 45 | 14 | I2S clocking (WIN) |
| c004 | 00 | 11 | 11 | |
| c007 / c008 | 00 | 11 | 11 | |
| c00a | 00 | – | d8 | WIN |
| c00b | 00 | 30 | a7 | firmware; WIN b7/bf |
| c00f | 00 | 01 | f7 | WIN |
| c012 / c013 | ff | – | ef | Basic mode |
| c605 | 30 | – | f0 | WIN (bits 7:6) |
| c702 | 1a | 0a | 0a | firmware = UP blind |
| c710 | 80 | 17 | 17 | firmware = UP blind |
| c711 | 00 | 80 | 80 | |
| c712 | 3e | 26 | 26 | |
| c713 | 80 | 06 | 06 | |
| c010, c014, c700, c701, c703, c714, c715, d101-d103 | – | – | same as UP default | |

Registers where UP's blind write differs from both LIVE and WIN (SDW-specific, do not copy to I2S): `c001`=45,
`c00b`=30, `c00f`=01, `c050`=83, `c090`=b0, `c09c`=7b, `c0a3`=71, `c0b0`=77, `c60b`=10, `c102`=00 (live 08),
`d101`=f0, `d103`=9b, all `0x2xxx/0x3xxx`, `d001-d004`.

Live (firmware) vs Windows INIT: only `c00b` (a7 vs b7, bf after PRON), `c091` (01 vs 11, fixed by OURS since the
mode event), `c09c` (status semantics), `c093/c09d` (status bits), `0x0000` (never written on Linux).

---

## 14. Open unknowns, ranked by impact on driving the amp

1. **I2S format / slot assignment** (`c090`, `c091[3:0]`, maybe `c001`, `c007/c008`, `d101`). Only fixed values
   are known (single amp 87/11; dual-amp 8f/01 and 9f/0b). Needed for any other BCLK/slot setup (96k/192k mode
   events exist) and for a TDM-capable model. Medium.
2. **`c09c` bits 1, 3, 5, 6 and the status read**; `c09d`/`c093` status bits. Power works with the known
   0x71/0x70, but a correct `is_powered()` check and fault detection need the status bits. Medium.
3. **Protection block** (`c00b` bit3 = on-chip 17.58 Hz pilot, see §3; `c60e`, `c60b`, `c60c`, `c612`, `c614-c617` may set its level/frequency): what PROTECTION_ON further
   enables (on-chip limiter, DC detect, overtemperature?) and whether `c60c` is an R0 limit. High for safety,
   but all known-good values are fixed by the DAT.
4. **Measurement/status registers** (`c40d`, `c408-c409`, `c427-c428`, `c080-c083`, `c09e-c0a1`, `d102`): an on-chip
   temperature or PVDD reading would help speakersafetyd. Medium.
5. **`c00b` bit4 and `c605[7:6]`**: INIT sets them; no experiment isolated them (the `c091` A/B did not log `c00b`). Low-medium.
6. **Gain absolute dB** (`c012/c013` at code 0 and 0xff): the step is known, the 0 dB point is not. Low (relative
   control is enough).
7. **EQ/DRC control bytes** (`c200`, `c201`, `c202`, `c388/c391`): unused on MS-16V5. Low.
8. **`0x0000`, `c7xx` analog blocks, `0x2xxx/0x3xxx` SDW IP**: copy the known values, do not touch. Low.

## 15. Safe read-only experiments

All via the driver's regmap debugfs (`/sys/kernel/debug/regmap/<auxdev>-rt1316-hda/registers`) or single
`regmap_read`s; no amp writes. Normal driver activity (power gating on play/stop, the mode control) produces the
state changes. Note: volatile registers are only re-read from hardware if marked volatile in the driver, so either add
the candidates to `rt1316_hda_volatile` in a debug build or use `rtk probe --regdump` with the driver unbound
(bridge transactions are COEF writes on the codec, but only reads on the amp).

1. **On/off/playing snapshot diff**: dump `c000-c7b4` (a) gated idle, (b) during silent playback (`aplay` of
   zeros), (c) during a −30 dBFS tone, (d) right after stop. Diff to classify every status bit (`c09c`, `c09d`,
   `c093`, `c0a3`, `c080-c087`, `c09e-c0a1`, `c201`, `c400-c428`, `d102`).
2. **Temperature/PVDD candidate**: poll `c40d`, `c408-c409`, `c427-c428` at 1 Hz through a 5-minute loud-ish
   playback and cool-down, compare with `sensors`. On AC vs battery for PVDD.
3. **Status after state loss**: read `cf00-cf03`, `c00b`, `c091`, `c09c` after s2idle and after S3/hibernate to see
   whether `cf0x` survives and which registers reset (sentinel choice).
4. **SDW-region liveness**: with the driver unbound, read `0x3000-0x3005`, `0x3202-0x320e`, `0x2f00-0x2f60`,
   `0xd000-0xd004` and the SDCA addresses (`0x41000189`, `0x41001888`, `0x41001a08`, `0x41080100`). All-ones means
   unmapped over I2C. Values that track playback (e.g. PDE status) would be a second power indicator.
5. **Tag register cross-check without writes**: confirm on another boot that `0x3004`=01 / `0x3005`=23 and that
   captured tags still follow (I L=0, I R=1, V L=2, V R=3). A later, approved write test (swap two tags) would
   settle whether these registers drive the I2S tags.
6. **Mode-event before/after**: dump around a BASIC↔ADVANCE switch (the driver control writes only
   `c090/c091/c012/c013`) to check that nothing else moves (would reveal hidden side effects or auto-cleared bits).
7. **Windows-side dump** (no Linux writes): run the same read-only `c000-c7b4` dump from the Windows driver state
   via a warm reboot into Linux before any driver binds (blacklist `snd_hda_scodec_rt1316`, read with `rtk probe
   --regdump`). This gives Windows' Advance + PRON state, including `c00b`=bf and any registers the Windows
   driver changes indirectly.
