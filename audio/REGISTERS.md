# Registers, commands and protocols: what each bit does and how we know

Overview of the MS-16V5 audio control surface: the RT1316 amplifier, the ALC274 vendor COEFs and
I2C bridge, the V/I sense stream, the vendor tuning scripts (RTKAMPI), and the Windows-side
registry protocol. The machine-readable form is the `rtk-regs` crate (`crates/rtk-regs`) plus
the event/opcode tables in `rtkampi`. Every register, field, value, event and opcode there
carries its evidence. `rtk regs` prints the tables and annotates register dumps with them.

Detailed research notes, with every claim sourced: `regmap/RT1316-REGISTERS.md`,
`regmap/RT1316-RE-CORROBORATION.md` (fresh RE pass checking each measured bit),
`regmap/RTKVHD64-WRITE-PATHS.md` (+ `.tsv`): every hardware write in the Windows driver traced from
its chokepoint (`Hda_TransferVerbs`, `Hda_CoefUpdate`/`CoefExUpdate`, `RtkI2C_Write`, `RtkAmp_AmpWrite`) back
to its roots, with triggers and per-SKU gates. All verbs, COEFs and RT1316 writes in the Windows boot
trace map to a path, so the command inventory for this SKU is complete,
`regmap/ALC274-COEF-VERBS.md`, `regmap/RTKVHD64-NAMES.md`. The findings below come from read-only
amp snapshots (idle, digital silence, −30 dBFS tone, after stop, Basic/Advance switch) and from
single-bit write experiments on this machine (every write restored, §3.1); the raw captures are not
published, the results are stated here and in the crate. Where those notes and the crate differ, the
crate is current.

## 1. Provenance

| Tag (`rtk_regs::Sources`) | Meaning |
|---|---|
| `measured` | Observed on this machine: an A/B experiment, a readback, a status change we caused |
| `win-trace` | Seen in a runtime trace of the Windows driver (ETW/WPP, Process Monitor). Shows *what* it does, not why |
| `upstream` | Linux source or commit message (much of it from Realtek) |
| `vendor-data` | Values in the vendor tuning DATs, across 188 RT1316 configurations |
| `sibling` | Same name or encoding in a sibling chip's driver (RT1318, RT1308, RT1305) |
| `debug-string` | A string in a vendor binary, printed or used right next to the value |
| `decompiled` | Decompiled vendor code with no string anchoring the meaning |
| `inferred` | Pattern reasoning only |

`Sources::confidence()` gives the strongest claim: confirmed > named (upstream or debug string) >
corroborated (trace, vendor data or sibling) > decompile-only > inferred > unknown.
`Sources::upstreamable()` is false when a claim rests only on decompilation or inference. Such
claims must not end up in kernel code or changelogs. The kernel series stays clean: its one
RT1316-specific comment (the `0xc091` sense enable) is measured and backed by vendor data.

Coverage (2026-10-13):
- RT1316: 110 registers, 157 fields. 68 confirmed, 31 named, 11 corroborated. Measured writable masks for 61 registers (`rt1316::WRITABLE`). 45 of the registers are the low-confidence placeholders merged 2026-10-14 (§3).
- ALC274 COEFs: 19 registers, 22 fields. 6 confirmed, 10 named, 3 corroborated.

No register-level claim rests on decompilation alone. The RTKAMPI opcodes and the Windows registry
protocol mostly do, and are tagged accordingly.

## 2. Using it

```sh
rtk regs list rt1316                      # map with confidence + sources per register/field
rtk regs list alc274 --upstreamable       # mark claims that rest on decompiled code only
rtk regs list rt1316 --min confirmed --json
rtk regs annotate rt1316 regmap-dump.txt   # decode a debugfs regmap dump field by field
rtk regs annotate alc274 coef-dump.txt    # `idx value` COEF dumps work too
```

`annotate` labels every value with the matching observed state ("firmware", "vendor INIT", "read
on, signal", ...). It flags values not seen before and set bits that no field covers.

## 3. RT1316 amplifier (`rtk_regs::rt1316`)

Byte registers with 4-byte addresses, reached over the codec bridge as slave 0x10. Writes use
1-byte data. The ID words at `c170`/`c172` are read as big-endian 2-byte data.

What drives the amp (confirmed):

| Register | Use |
|---|---|
| `c09c` `PWR_CTRL` | Write `0x71` on / `0x70` off. Reads are **status**: `0x00` off, `0x61` on and silent, `0x71` on with signal. Never read-modify-write |
| `c091` `IV_TX_CTRL` | **Bit 4 = V/I sense output enable**. Firmware leaves `0x01` (sense samples stay zero); vendor INIT and both mode events write `0x11`. The driver writes it at probe |
| `c012`/`c013` `DAC_GAIN_L/R` | Gain code, 0.375 dB/step: Basic `0xef`, Advance `0xf7`, chip default `0xff`. Scales the output only |
| `c605` `IV_MIX` | Bits 3:0 are inverted sense-path switches. INIT writes `0xf0` = all paths on |
| `c010` `DAC_VOL_CTL` | Bits 7:6 set the volume-change mode: immediate / zero cross / zero cross + soft ramp |
| `c09d`, `c093`, `c0a0`, `cf02` | Status: power good; silent flags; signal present |
| `0x3004`/`0x3005` | Sense tag slots. Values `0x01`/`0x23` match the measured tags. Never written |

### 3.1 Single-bit experiments (2026-10-13)

All effects below were checked spectrally (where the stimulus tone ends up, and how clean it
stays), not only by level, after the level-only reading misjudged several registers.

Method: change one register value while nothing plays, play a 3 s stereo stimulus (left 1 kHz,
right 1.5 kHz, −30 dBFS, amp gain lowered by 17.6 dB), capture the V/I stream and read the
status registers mid-playback, then restore and read back. The V and I sense of each speaker
show what reaches the speaker (drive level, which channel) and what the transmit side does.
The table below states the results (raw captures not published). The routing is L → left speaker,
R → right, with no crosstalk.

| Register | Measured effect |
|---|---|
| `c090` | Sense **transmit** config; playback unaffected. b0 = V slots, b1 = I slots, b5:4 = slot offset (moves the data out of slots 0/1, as the second amp of a pair does), b7 = frame format, b6 partly disturbs I. b2/b3 show no effect in a 2-slot capture |
| `c091` | b1:0 = V transmit slot select (1 = slots 0/1), b3:2 = I slot select (0 = slots 0/1), b4 = sense enable, b7:5 read-only |
| `c007` | **Sense ADC clock dividers** (RT1318 CLK6): changing b7:5 makes a 1 kHz stimulus appear at 4/8/1.5/6 kHz, clearing b4 at 0.5 kHz; b3:1 non-zero corrupts V. Keep 0x11 |
| `c008` | **Sense filter clock ratios** (RT1318 CLK7), b7:4 = I, b3:0 = V: codes 1–3 clean, all others give broadband garbage (no clean level change). Keep 0x11 |
| `c093` b7 + `cf02` b4 | Silence detection (`SIL_DET`, `SIL_DET2`): with it on, after digital silence the output stays muted until content of ~70 Hz or more arrives, so a lone low pilot never reaches the speaker. Off = `c093` 0x00 **and** `cf02` 0x10 (bit 7 alone is not enough, measured 2026-10-14); the vendor driver turns it off around every R0 calibration |
| `c60e` | b2 clear = speaker drive −6.3 dB; b1/b7 read-only; b0/b3/b6 no effect |
| `c60c` | Per-channel drive: b1 = left, b2 = right (clear: that speaker −18 dB V / −30 dB I); b0/b4/b5 no effect; b3/b6/b7 read-only (writable mask 0x37) |
| `c60b` | b7:6: clearing either replaces the sense content with an internal ~10 kHz signal (self-test source?) |
| `c612` | b4 = playback data path enable (clear: amp sees silence, sense zero); b5 read-only |
| `c00b` b3/b4, `c614`–`c616` | No observable effect at this level |
| `c00a` | b7/b4 = playback path enables (clear: amp gets silence), b6/b3 = sense output enables, b5 no effect, b2:0 read-only |
| `c00f` | b5/b0 = playback path enables, b4 = sense enable, b7 = V sense (clear: V lost, I replaced by a ~7.9 kHz signal), b6/b2/b1 no effect, b3 read-only |
| `c0a2` | b1/b4/b5 set = mute/standby (output −35…−53 dB, `c09c` status b6 clears); b0/b2/b3 no effect; b7:6 read-only |
| `d101` | b5 = standby (amp shuts down), b7 = I2S receive disable, b6 = interface clock/rate change (a 1 kHz stimulus shows at 2.5–6 kHz), b4 no effect, b3:0 read-only. Upstream SoundWire's `0xf0` would disable I2S |
| `c602`/`c603` | b2:0 = left/right I-sense configuration: 7 normal, any cleared bit corrupts that I; b4:3 no effect; b7:5 read-only |
| `c050`–`c054` | No bit has a visible effect at this level |
| `c020` / `c023` | I / V sense chain: b1:0 = channel source (1 = L/R swapped, 2 = right carries left), b7 = real +50…+60 dB gain, b5/b4 = left/right off; b6 read-only |
| `c022` / `c025` | I / V: b5 set or b7 clear corrupts the data (no clean scaling); b3 read-only |
| `c031` | **Per-speaker playback mute**: b3 = left, b2 = right |
| `c033` b5, `c034` b7 | Playback path disable (amp gets silence) |
| `c09a` | Sense transmit mapping: b2 swaps the two sense channels, b1:0 = I-only (I in all slots at double rate) |
| `c0b0` | Sense test modes: b2:0 = I-only at double rate, b6:4 = real +45 dB on V; upstream SoundWire's `0x77` lives here. Keep 0 |
| `c60f` | **Output gain steps**: b2 = +3 dB, b3 = +6 dB |
| Loud tests | 1 kHz tone −30 → −3 dBFS in 3 dB steps at Basic gain: V and I rise in exact 3.0 dB steps, \|Z\| constant (no limiting). With `c00b` b3 set (PROTECTION_ON) the same steps differ by < 0.1 dB. 3 min −12 dBFS pink noise warmed the coils < 1 K; `c40d`, `c408`/`c409`, `c427`/`c428`, `c080`–`c083`, `c400`–`c40b`, `c09e`/`c09f`, `c0a1` stayed constant throughout |
| No visible effect | `c014`–`c017`, `c021`, `c024`, `c030`, `c032`, `c050`–`c055`, `c060`, `c073`, `c094`, `c102`, `c106`, `c200`–`c202` (EQ off), `c606`–`c613` except `c60b`/`c60c`/`c60e`/`c60f`/`c612`, `c617` (`rt1316::NO_VISIBLE_EFFECT`) |
| `c012`/`c013` | 0.375 dB/code confirmed on the speaker voltage (239 → 216 → 192: −8.6 / −17.6 dB) |

Everything else is a fixed value from vendor INIT. The table records each such value with its
best guess:
- clock block `c001`–`c00f` (RT1318 layout);
- interface/slot config `c090`/`c091[3:0]`, which differs only on dual-amp SKUs;
- protection `c00b` bit 3, `c60b`–`c617`;
- EQ/DRC `c200`–`c3a3`: biquads in Q4.27, identity on this machine;
- PLL/analog `c7xx`.

`SDW_ONLY_WRITES` lists upstream SoundWire values that must not be copied to the I2S setup.

Placeholders (merged 2026-10-14 from `regmap/static/RT1316-PROPOSED-REGDEFS.tsv`): the upstream SoundWire
addresses (`0x2232`-`0x3217`, `d001`-`d003`, `d102`, `cf00`/`cf01`/`cf03`, `c002`, `c00c`-`c00e`, `c011`, `c428`,
the `0x41xxxxxx` SDCA controls), the constant status bytes `c080`-`c083` and `c400`-`c40b`, and the candidates
`c070` (RX select, RT1308 analogy) and `c094` (TX DAC slot, RT1318 analogy). They give dumps a name and record
the defaults; most say where a register sits, not what it does. One new fact among them: `c082` bit 7
(`PROT_ACTIVE`) reads 1 exactly while `c00b` bit 3 (PROTECTION_ON) is set. The proposed rename of `c0b0` to
`IV_ROUTE_C0B0` was not taken: the measured `SENSE_MODE_C0B0` stands.

### 3.2 Cross-check against captures

- **Windows traces** (two boot traces and the calibration `broadtrace.etl`): all 49 distinct RT1316
  writes decode completely with `rtk regs annotate` (no unknown register, no uncovered set bit).
  The first boot trace shows the vendor's silence-detect routine running around an R0
  calibration: at V/I start `c093` = 0x00 and `cf02` = 0x10 (silence detection off, so the low-frequency
  measurement reaches the speaker after silence; see VI-SENSE.md §10.4), PROTECTION_ON, an INIT replay after ~5 s, then `c093` = 0x80, `cf02` = 0x00 after the
  stream closes. Outside the bridge, the only COEF Windows writes is 0x10.
- **Razer Blade 16 capture** (`data/razer/`): its amp is an RT1318/ALC1318-family part (`c121`,
  `ea00`, `f10x`, written through the ALC298 bridge layout). It shares only the `c000`–`c007`
  clock-block layout with the RT1316; above that the maps differ (e.g. it writes `c605` = 0xda,
  `c203` and `c5xx` as RT1318 DSP blocks), so it adds no RT1316 bit meanings.

## 4. ALC274 vendor side (`rtk_regs::alc274`)

COEF access is `SET_COEF_INDEX` (verb 0x5) followed by `SET_PROC_COEF` (0x4, which
auto-increments the index) or `GET_PROC_COEF` (0xc00). The COEFs that matter:
- **0x10 `AmpCtl`**: bit 15 selects whether the master amp is driven by the COEF (Windows) or by
  the pin EAPD verb (Linux clears it, per upstream commit 394c97f8); bit 14 is the amp on/off bit
  while bit 15 is set.
- **0x24–0x2b: the I2C bridge.**
- 0x6b, 0x6e, 0x6f, 0x45/0x46/0x49/0x4a: combo-jack and depop COEFs, named from the Linux driver.

**Bridge transaction** (ALC225 family; `alc274::i2c_ctrl`, transport in `hda-bridge`):

```
I 0x24 P slave7            (only when the slave changes)
I 0x25 P addr[31:16]       (only for 4-byte data; Windows never needs it for RT1316)
I 0x26 P addr[15:0]  P wdata_hi  P wdata_lo  P ctrl      (index auto-increments)
ctrl = EN 0x8000 | CLK 0x3000 | START 0x20 | READ 0x10 | data_w<<2 | addr_w   (w: 0=1B 1=2B 3=4B)
       write 1 B to 4-byte address = 0xb023; read 1 B = 0xb033; read 2 B = 0xb037
poll I 0x29 G until START and BUSY are clear (Windows checks BUSY only); reads: I 0x2b G (+ I 0x2a G for 4 B)
```

An absent slave completes normally and reads `0xffff`, so check the ID at `c170`/`c172`.

Hidden nodes:
- NID 0x51 is the ALC5505 DSP slot. It is absent here, so Windows' first verb (0x7ff) is a no-op.
- NID 0x58 is the headphone depop engine.
- NID 0x5c is used for codec 0x245 only.

## 5. V/I sense stream (`rtk_regs::vi`)

| Item | Value |
|---|---|
| Capture path | pin 0x18 → selector 0x24 (index 2) → ADC 0x07 |
| Format | `0x0031`: 48 kHz, 24 valid bits in S32, 2 channels |
| Tags | Bits 9:8 of every sample: 0 = I left, 1 = I right, 2 = V left, 3 = V right |
| Frame layout | ch0 alternates I L / V L and ch1 alternates I R / V R, so one 4-slot group spans two frames and each signal runs at 24 kHz |
| Payload | `sample >> 10`, signed |
| Scaling | R = 1.622 × \|V\|/\|I\| (`V_SENSE_GAIN_DB` 23.6, `I_SENSE_GAIN_DB` 19.4) |
| Condition | Data flows only while `c091` bit 4 is set and the amp plays |

The tag order is measured; only this assignment yields about 5 Ω. The vendor APO's channel map,
from decompilation, agrees.

## 6. Vendor tuning scripts (`rtkampi`)

Events are the Windows smart-amp command ids (`sac`). Two vendor name tables give every value
(`debug-string`):
- 0–0x11: INIT … PROTECTION_OFF, with sentinels 0x12/0x13.
- 0x1000/0x1001: BASIC/ADVANCE_MODE.
- 0x1002 `AMP_EXTRAINFO`: carries the R0-limits record. Formerly misnamed R0_LIMITS.
- 0x1003–0x1006: 96k/192k mode variants.
- 0x1010–0x1015: Type1–3 modes.
- 0x1020–0x1023: Rotate modes.
- 0x1100: AMP_GLOBAL_INFO.

`Event::sources()` also marks which events occur in the DATs and which were seen executing.

Opcodes (`OpKind::sources()`):
- 1 write and 3 delay (ms) are confirmed by the trace.
- 2 is an indirect `0x6a`/`0x6c` write in both formats (formerly "paged", unconfirmed).
- 0xa/0xb read R0 words; 0x11/0x12 write them back.
- 0xc, 0xd, 0xf, 0x14 and 0x15 log register reads into named registry values.
- 0xe computes R0.
- 0x10 switches a codec GPIO.
- 0x80 holds the R0 limits.

The R0 ops act only for amp types 0x1011/0x1308; RT1316 scripts use write and delay only. The
6.0.9782 DAT has ops 0x16/0x18/0x1a/0x1b, which the 6.0.9334 driver does not know. Section flag
bits and record cond masks are decoded in `regmap/RTKVHD64-NAMES.md` §3.1; all are 0 in every
DAT.

## 7. Windows registry protocol (`rtk_regs::windows`)

- `HKLM\SOFTWARE\Realtek\SpkProtection` values:
  - `RSA%x_R0_L/R`: R0 as a Q24 reciprocal (`r0_ohm`/`r0_q24`).
  - `KSSTATE`: V/I stream state, 0/3.
  - `EnableSpkProtection`.
  - `DrvTEST`: opaque.
  - Calibration controls: `SaveCurrentR0`, `ClearR0`, `R0_FROM_WMI`.
- `…\RTKAMPInfo`: script logs and limits (`*_ohmX10`, `*_LowerLimitOhm`, …).
- Mode string: `RTKAMP_CurrentMode`.
- IOCTLs: `IOCTL_AMP_*` 0x22044c / 0x220450 / 0x220480.
- KS properties: `PROPERTY_CUSTOMIZED_RTKAMP_*`.

## 8. Open, ranked by what it would buy

1. **Receive slot routing**: no register in `c000`–`c6ff` (every byte with a known INIT or
   live value, single-bit flips) swaps or remixes the playback channels. Enables, mutes, standby
   and gain steps are mapped. Routing must sit in the untested `c7xx` PLL/analog blocks, in
   multi-bit combinations, or be fixed by the codec's I2S slot order.
   `c090` b2/b3/b6 and the moved sense slots need a 4-slot capture.
2. **Protection under thermal load**: up to −3 dBFS and 3 min of −12 dBFS noise neither the
   protection bits (`c00b` b3, `c60e` b0/b3/b6, `c614`–`c616`) nor any measurement candidate
   reacted, and the coils stayed within 1 K. Exercising the thermal path needs sustained
   near-full-scale playback (minutes at 0 dBFS, Advance gain), which is beyond these tests.
3. **On-chip measurement registers**: none of the candidates changed in any state measured
   (see the loud-test row in §3.1), so the chip probably exposes no live temperature/PVDD reading
   in `c000`–`c7b4`, or only under thermal load. A battery run for PVDD is still untried.
4. **COEF 0x10 bit 14's exact gate**, and the meaning of COEF 0x6e. Needs a boot that keeps the
   UEFI firmware's codec state and reads it before any Linux driver touches the codec.
5. **V-to-I timing within a tag group**: whether V and I of one tag group are sampled at the
   same instant (it limits the impedance fit, see `VI-SENSE.md`).
6. The absolute 0 dB point of the gain code; `c7xx` analog blocks; EQ/DRC control bytes, which
   are unused here.

Safe read-only experiments for each are listed in `regmap/RT1316-REGISTERS.md` §15 and
`regmap/ALC274-COEF-VERBS.md` §4.
