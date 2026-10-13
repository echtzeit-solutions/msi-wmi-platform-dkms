# ALC274 (MS-16V5) hazard COEFs and the NID 0x5c eFuse protocol: static findings

Static analysis only (2026-10-13). Nothing was sent to hardware. Sources:

| tag | source |
|---|---|
| WIN-D | Ghidra decompile `~/.cache/claude-scratch/linux-msi-ms16v5/ghidra/co-RTKVHD64/modules/<mod>/<file>.c:<line>` (paths below are relative to `modules/`) |
| TSV | `regmap/coef-callsites.tsv` (6435 COEF call sites) |
| STR | `regmap/strings/RTKVHD64.sys.txt` |
| LNX | `~/src-laptop/linux-upstream/sound/hda/codecs/realtek/{realtek.c,alc269.c}` (the upstream tree is a 3-commit shallow clone, so `git log -S` gives nothing) |
| EXP | `audio/regmap/bitexp-2026-10-13/results-coef*.jsonl` (the earlier hardware runs, used only to cross-check) |

Provenance labels: **decompiled** (read in WIN-D code), **debug-string** (named by a driver string), **upstream** (Linux code or comment), **inferred** (my reasoning). Confidence: high / medium / low.

## 0. Ground rules that every finding depends on

- **`Hda_CoefUpdate(dev, idx, value, mask)` / `Hda_CoefExUpdate(dev, nid, idx, value, mask)`:** if `mask != 0`, the call reads first and writes `new = (old & mask) | value`. If `mask == 0`, it writes `value` directly with no read.
  - Source: `c09/00000000001ed71c.c:641-760` (decompiled, high).
  - So `0xd,0,0xffffff3f` means "clear bits 7:6", and `0xd,0x40,0xffffff3f` means "bits 7:6 = 01".
  - Every write also goes into a per-device COEF cache, which `Hda_CoefCacheRestore` replays at D0 restore (`c09/00000000001ed71c.c:179`; same function).
- **ALC274's own class code never touches 0x0d, 0x1a, 0x2c-0x2f or 0x6e.** This covers `AzCALC274_Constructor`, `HardWareInit`, `DoCalibrationN58`, `Alc274_LDO1LDO2Ctrl` and the ALC274 UAJ code in module `c108`.
  - Its COEF set is 0x03 0x06 0x0c 0x0e 0x10 0x16 0x1b 0x20 0x30 0x31 0x33 0x35 0x37 0x38 0x3b 0x45 0x46 0x47 0x49 0x4a 0x6b 0x6d 0x6f 0x70 0x82, plus coefex 0x57 and 0x58 (TSV rows `c108/*`; decompiled, high).
  - The Windows boot trace agrees: the only COEF Windows writes outside the bridge is 0x10 (ALC274-COEF-VERBS §1.3).
  - **So Windows gives no ALC274-specific value, mask or restore sequence for any hazard index.** Everything below comes from sibling codec classes.
- **The ALC274 COEF map belongs to the ALC225/256/300 family.**
  - `FUN_0004aba8` puts 0x274 in the same I2C-bridge layout as 225/256/287/296/300/700 (RTKAMPI-PROTOCOL.md table; decompiled, high).
  - The idle values match the ALC256 defaults from LNX `alc256_fixup_set_coef_defaults_coefs`: 0x37 = 0xfe05, 0x45 = 0x5089, 0x29 = 0x3000.
  - The idle values also match the ALC283 named table (LNX `alc283_coefs`): **0x2e = 0x2902 "PLL"**, 0x39 = 0x110a "class D test 3", 0x3d = 0xc2ba "classD OCP", 0x03 = 0x0002 "Power Down Control", 0x05 = 0x0700 "FIFO and filter clock".
  - Exact value matches like these are good evidence that the analog/clock block around 0x2e-0x3d has the same layout. Upstream, medium.
- **The COEF file persisting across a cold boot is a known behaviour in this family.**
  - LNX `alc269.c` comment above `alc256_fixup_set_coef_defaults` (ALC256, TongFang): "A certain other OS sets these coeffs to different values. On at least one TongFang barebone these settings might survive even a cold reboot."
  - The ALC256 fix is a plain re-write of the defaults. That works on ALC256 because those COEFs are ordinary R/W; it does not prove that a latched bit can be cleared. Upstream, high for persistence.

## 1. Per-index findings

### COEF 0x0d (idle 0x2420; after the latch 0x24e0)

| item | finding | provenance | conf. |
|---|---|---|---|
| Name | "Digital Misc control" (ALC285, a 225-family member): `alc285_hp_init` reads 0x0d, clears **bits 8 and 4** (`update(0x0d, 0x110, 0)`) during the HP depop calibration, then restores them (LNX `alc269.c:564-600`) | upstream | high for the name on ALC285; medium for ALC274 |
| Bits 8 and 4 on Windows | The same depop sequence in Windows: `0x0d` mask `0xfffffeef` (clear b8 and b4), then restore from a saved value, next to the strings `DRE chk 58[00] cnt=%d` and `Coef15(%duA)` (`c06/00000000000bf96c.c:625,694`, `c06/00000000001109b4.c:544,609`, `c06/00000000000c1780.c:573,622`). ALC245/285/287 also toggle b8 (`c06/0000000000083718.c:590`) | decompiled, debug-string | high |
| **Bits 7:6 and 11:10** | Combo-jack (UAJ) state machine of the **ALC300/302/303 class** (modules c119/c122, codec gate `dev+0x4594 == 0x303/0x300/0x302` at `c119/00000000005c0a50.c:466-508`, `c118/00000000005c0250.c:148`; strings `I-PHONE`, `Nokia`, `unKnow`, registry `HeadSetType`). Writes:<br>- headset detect: b11:10 ← `~flag<<…` (b10), **b7:6 = 01** (`0xd,0x40,0xffffff3f`)<br>- unplugged, headphone or "unKnow": first **clear b11:10**, then **clear b7:6**; unplug then sets b11:10 = 11 around a PINCTL toggle of pin 0x1a<br>(`c122/00000000005c5b5c.c:496-498, 579-581, 657-668, 687-689, 709-711, 731`) | decompiled | high that 7:6 and 11:10 are combo-jack/mic-path controls on ALC300; medium for ALC274 (same family, but ALC274's own UAJ in c108 uses 0x45/0x4a/0x49/0x6b instead) |
| Bits 7:6 = 11 as a deliberate value | One SSID-specific table writes `0x0d = 0x20c0` (bits 7:6 = 11; `c81/0000000000505220.c:531`, dev 0x820, codec unknown). Another writes 0x4040 and then **0x2440** (b6 = 1, b5 = 0) (`c34/00000000003b2d88.c:930-933`, SSIDs 0x696/0x698) | decompiled | high that some siblings set b7:6 on purpose; their codec is unidentified |
| Bit 5 | `0xd,0x20,…` set and clear in several classes (c13, c23, c26 `FUN_0036ed08` for 0x256) | decompiled | role unknown |
| Bits 13:12/14 | `0x2000`/`0x9fff`, `0x4000`/`0x8fff` on ALC269-family codecs (0x269b, 0x221, 0x671). Different map | decompiled | n/a for ALC274 |
| What triggered the latch | EXP wrote **0x24d0**: it set b7, b6 **and b4**, and cleared b5. Writing 0x2420 back read **0x24e0**. So b4 did not stick, b5 followed the write, and b7:6 stayed at 1. **Nothing static says whether b4 or b7:6 caused the latch.** b4 is the bit the depop procedure clears and restores (row above), so b4 = 1 may have started something that latches 7:6 | inferred | low |
| Meaning on ALC274 | Most likely a mux/enable for the ADC 0x07 input path. ALC300 uses 7:6 = 01 for "headset mic" mode, and on this machine the V/I sense data returns over I2S into ADC 0x07. Setting 7:6 probably moves ADC 0x07 off the I2S-in source (matches "sense reads zero"). Not confirmed | inferred | low-medium |
| Software clear | **No static procedure for ALC274.** Realtek's only "clear 7:6" sequence (ALC300 UAJ) is in this order: **(1) clear b11:10, (2) clear b7:6**, then optionally set b11:10 = 11. On ALC274, b10 is 1 at idle (0x2420), and no experiment cleared b10 before clearing 7:6. If b11:10 select a mode in which 7:6 are held, that order might release them. **This is an untested hypothesis and not a recommendation**: b10/b11 are themselves unknown on ALC274 | inferred from decompiled order | low |

### COEF 0x1a (idle 0x83cb)

| item | finding | provenance | conf. |
|---|---|---|---|
| Realtek-written full values in this family | **0x83cb** (exactly our idle value) in an SSID table (`c116/00000000005ba9a8.c:2048`, followed by `0x70 = 0x8000`). **0x8d0b** / **0x8f4b** for ALC245/ALC285 on AMD platforms: the driver writes it, reads it back and logs **`AMD,Coef1A=%04X`** (`c112/00000000005aeb14.c:705-708`, `c84/000000000050b87c.c:2799,3085`, always with `0x76 = 0xf000` and policy bit `dev+0x41fc` b24). LNX: ALC285 HP Envy x360 `0x1a = 0x8c03` (`alc269.c:3132`), ALC233 no-jack `0x9003` | decompiled, debug-string, upstream | high |
| Bit 15 | 1 in every full-word value the family writes (0x83cb, 0x8d0b, 0x8f4b, 0x8c03, 0x9003). Our bad write **0x73cb cleared it**; the readback 0x830b had it set again | decompiled, EXP | high that b15 = 1 is required or forced |
| Bits 14:12 | No Realtek code sets b14 or b13. **b12 alone** is set on some HP 225-family SSIDs (`0x1a,0x1000,0xffffefff` with `0x1a b2` in `c06/00000000000aa348.c:120,306`) and in c47/c95/c96 (`0x1a,0x1000,0xffff`). Our write set b14:12 = 111, a combination Realtek never writes | decompiled | high that b14:13 are never driven; meaning unknown |
| Bits 11:10 | Codecs with an internal speaker amp (ALC215/225/245/285/289/295/299 constructor `FUN_005a04bc`, `c106/000000000059fe40.c:497-498`; variant `c123/00000000005c7f00.c:780-799`) **save 0x1a, set b11:10 = 11**, and in the destructor **write the saved word back** (`c106/000000000059fe40.c:672`), together with 0x36 b14 and coefex 0x5c idx 0. Bit 11 is also set in the CWhDePop Intel power-saving D3 path (`c106/000000000059dea4.c:281…662`) | decompiled | high for the code; meaning (internal-amp/I2S power or clock enable) inferred, low |
| Bits 7:6 | ALC287 sets b7 at init (`b000/00000000003d30f0.c:3303`). Our readback after the bad write lost 7:6 (0x83cb → 0x830b) even though the written word had them set, so on ALC274 b7:6 look like **status** (they fell when the amp went to standby). In EXP, setting b7:4 (0x8ccb) zeroed the sense data | decompiled, inferred | low |
| Bit 3 / bit 4 | ALC293/ALC283 maps ("Combo JD gating with LINE1-VREFO", "Line1 input control by verb", LNX `realtek.c:1264,1388`, `alc269.c:2591`). **Different map; not applicable** | upstream | n/a |
| Software clear | None found. No Realtek code writes b15 = 0 or b14:13 ≠ 0, so there is no "undo" sequence to copy. Rewriting 0x83cb is what Realtek itself writes on one SSID, but EXP shows a plain rewrite did not release the standby | — | — |

### COEF 0x2c-0x2f (idle 0x0f00, 0x1f4f, 0x2902, 0xe280)

| idx | finding | provenance | conf. |
|---|---|---|---|
| 0x2c | Plain R/W in EXP (every pattern read back as written). Siblings: 0x2c b14 toggled with a parameter (c37 0x280, c80 0x275, c91, c80), b15:14, b13. On the ALC1220 bridge layout 0x2c is the bridge **ctrl** word; on ALC274 it is just past the bridge window (0x24-0x2b) | decompiled, EXP | role unknown |
| 0x2d | EXP: b11:4 and b12 are not writable (status). Siblings with I2S/sample-rate code: `FUN_0038f708` (ALC274/ALC298 branch `c28/000000000038f708.c:395-397` → `:87`) sets **0x2d b15 = 1, b14 = b12 = 0**, then **COEF 0x30 b2:0 = sample rate (0 = 44.1k, 1 = 48k, 2 = 96k, 3 = 192k)** and b4:3 = 0, then programs an I2C device at 7-bit address 0x1a. Other code drives 0x2d b15 from the speaker pin 0x17 state (`c28/0000000000375d60.c:549,1014`). ALC275 layout: 0x2d/0x2e = bridge wdata, 0x2f = bridge ctrl | decompiled | medium that 0x2d b15 is an I2S/digital-port enable on ALC274/298; this path is SSID/feature-gated and not on our trace |
| 0x2e | **"PLL"**: ALC283 writes exactly 0x2902 (LNX `alc269.c:359`), our idle value. EXP: b15 not writable. Siblings toggle b3:2 (`0x2e,0xc,0xfffffff3` for 215/245/285/287, `c06/000000000009ce6c.c:715,793`; `c37/00000000003cfa50.c:306,350`) | upstream | medium |
| 0x2f | EXP: after the 0x1a incident, b6:4 read 1 and do not follow writes. Siblings: b15:14 = 11 for 255/256/285/292/293/298 (`c41/00000000003f6ec0.c:357`, `b000/000000000042bc78.c:846`), b14, b10:8. Some SSIDs (0x54b, c55) use 0x2d/0x2e/0x2f with 0xb016/0xb01e as an **ALC275-style bridge ctrl**. This is a different layout, so on ALC274 0x2f is **not** a bridge register | decompiled, EXP | b6:4 = amp standby status: inferred, low |
| Hazard naming | 0x2e is likely the codec PLL, so writing it can stop clocks (I2S BCLK included). 0x2d holds I2S-port mode/enable bits on the ALC274/298 path. Treat 0x2c-0x2f as the **digital-interface/clock block**, not scratch registers | inferred | medium |

### COEF 0x6e (= 0x0c25; Linux writes it for 0x234/0x274)

| item | finding | provenance | conf. |
|---|---|---|---|
| Who else writes 0x0c25 | Windows, in an SSID table for HP machines (dev 0x8925, 0x8a02, 0x8a7e, 0x8a9a, …): **0x26 (or 0x36) = 0x5757, 0x6e = 0x0c25, 0x10 b14 = 0**, and on some of them 0x1a b12/b2, next to pin 0x18 config 0x81d111f0 (the smart-amp V/I pin config) (`c06/00000000000aa348.c:58-60,117-121,246-248,290-311`). Also `q06/00000000003fdf0c.c:2091` | decompiled | high that 0x0c25 is a Realtek "recommended" word for smart-amp/I2S-sense setups in this family |
| Bit 13 | Cleared at construction for ALC245/285 (`c106/000000000059fe40.c:519`) and the ALC300/303 class (`c118/00000000005c0250.c:137`), always together with `0x66 b9:4 = 0x3f`. 0x0c25 already has b13 = 0 | decompiled | high |
| Bit 10 | One SSID sets it (`c04/0000000000050ee0.c:3636`) | decompiled | – |
| Name | ALC282 "class D test 3" is a different (shifted) map, and ALC283's "class D test 3" is at 0x39. **No name for 0x6e in this family.** Unrelated to coefex **NID 0x5c** idx 0x6e (R0 right LSB, §2) | upstream, inferred | – |
| Hazard | Not a latch hazard. Linux and Windows-on-siblings both write 0x0c25, so it is safe to keep | inferred | medium |

## 2. NID 0x5c eFuse (codec-integrated speaker amp R0)

### 2.1 What it is and where it applies

- The eFuse belongs to the **codec-integrated smart amp** ("Codec_R0_*"), **not** the RT1316.
  - The manager object is constructed only when policy `dev+0x4198` b29 is set ("HAPRtSmartAMP"): `q11/0000000000105604.c:483-491`, `c20/000000000022e6e4.c:1614-1620`.
  - Constructor `FUN_004beed0` (`b001/00000000004bdce0.c:127-366`) selects the mode by codec:
    - **mode 1:** 0x215 / 0x245 / 0x285 / 0x287 / 0x289
    - **mode 2:** 0x300 / 0x302
    - **mode 0:** anything else; mode 0 never touches the eFuse.
  - Decompiled, high.
- **On MS-16V5 (0x274):**
  - The code is mode 0 even if constructed.
  - The constructor writes coefex `0x5c idx 0xf b0` in every mode. The boot trace has no NID 0x5c traffic, so the object is not instantiated here.
  - **There is no eFuse R0 for the RT1316 path.** RT1316 R0 comes from its own calibration and the registry (SPKPROT-R0.md).
- **What is stored:** the left and right speaker **R0** (DC resistance from calibration) of the internal amp. Up to **5 write slots**, used up in thermometer order.
  - Per slot: 2 words (L, R) = bits 24:9 of the 25-bit R0 code.
  - The live R0 result sits in coefex 0x5c idx 0x6b/0x6c (L MSB[8:0] / LSB) and 0x6d/0x6e (R). Source: `b001/00000000004c0768.c:355-366`.
  - The R0 code is a reciprocal in Q24: `ohm_x10 = 10 / (code / 2^24)`, so `R0[Ω] = 2^24 / code`. Assuming `uVar12 = 0x18` as in the read path, which uses 0x18 explicitly.
  - SST form: `(2^24 / code) * 2^27`.

### 2.2 Read path: `FUN_004bf648` (`c66/00000000004bf5a4.c:150-406`); constructor poll `b001/00000000004bdce0.c:272-291`

**A read needs a write.** Before reading the status or slot words, the driver sets **coefex 0x5c idx 0x87 bit 14** with a read-modify-write. It never clears the bit afterwards. Whether 0x8f/0x91-0x9a return valid data without this trigger is unknown statically. I believe 0x87 b14 is the "load eFuse into shadow registers" strobe and 0x8f b12 is its busy flag (inferred, medium).

```
# all accesses: NID 0x5c, SET_COEF_INDEX idx; GET_PROC_COEF / SET_PROC_COEF
if registry RTKAMPInfo\ReadFromEfuse == 0 (default 1): return       # REG only
v = read(0x87); write(0x87, v | 0x4000)                              # WRITE (RMW): load/sense strobe
sleep 1 ms
used = read(0x8f) & 0x1f                                             # thermometer: slots burned
slot = {0x01:1, 0x03:2, 0x07:3, 0x0f:4, 0x1f:5}.get(used, 0)         # other patterns -> 0 / unchanged
(idxL, idxR) = {1:(0x91,0x92), 2:(0x93,0x94), 3:(0x95,0x96), 4:(0x97,0x98), 5:(0x99,0x9a)}[slot]
registry RTKAMPInfo\eFuse_CurIdx = slot
if slot != 0:
    wL = read(idxL); wR = read(idxR)
    codeL = wL*0x200 + 0x100 ; codeR = wR*0x200 + 0x100              # 16-bit word -> 25-bit code (+half LSB)
    ohmx10_L = 10 / (codeL / 2^24) ; ohmx10_R likewise
    if codeL != registry R0_L (MSB<<16|LSB) and
       (limits unset (-1,-1) or both ohmx10 within Codec_R0_{L,R}_{Lower,Upper}LimitOhm):
        store R0_L_MSB/LSB, R0_R_MSB/LSB, Check_R0L_ohmx10, Check_R0R_ohmx10
          to RTKAMPInfo and HKLM\Software\Realtek\SpkProtection
```

The constructor, in mode 1, also runs this after `FUN_004bf648`:

```
v = read(0x87); write(0x87, v | 0x4000)            # WRITE again
repeat up to 10x: if !(read(0x8f) & 0x1000) break; sleep 1 ms   # bit 12 = load busy
w9a = read(0x9a); flag = (w9a != 0x17aa)           # 0x17aa = Lenovo PCI vendor id (purpose unknown)
```

`FUN_004bf5a4` only round-trips a `DrvTEST` registry value and does no hardware access.

The read only happens when policy `dev+0x41a0` b15 is clear (`+300` flag).

### 2.3 Write path, for understanding only (`FUN_004bfd5c`, `c66/00000000004bf5a4.c:540-866`). **Never run it: it burns OTP.**

- Caller: `b001/00000000004c0768.c:449` and `c67/00000000004c1a6c.c:655`. It runs after a fresh calibration, when no registry R0 exists and the result lies within the limits; afterwards it re-reads through `FUN_004bf648`.

```
curIdx += 1; if curIdx > 5: return 0                       # 5 OTP slots
cmd = read(0x86)
mode1: cmd = (cmd & ~7) | curIdx | 0x108                    # b8, b3 + slot number
mode2: write(0x87, (read(0x87) & ~7) | 1); cmd = (cmd & ~3) | (curIdx-1) | 0x100
if registry RTKAMPInfo\WriteToEfuse == 0 (default):          # dry run: log only
    registry eFuseChk_5C86 = cmd
else:
    write(0x86, cmd)                                         # program command (data = live R0 in 0x6b-0x6e)
    poll 0x8f bit13 == 0 (10 ms, 1 ms step)  else fail       # program busy
    write(0x87, read(0x87) | 0x4000)                         # reload
    poll 0x8f bit12 == 0 (10 ms) else fail                   # load busy
    registry WriteToEfuseSuccess = 1
s = read(0x90); registry eFuseChk_5C90 = s
m = 3 << (2*curIdx - 2); registry eFuseChk_Match_bits = ((s & m) == m)   # 2 verify bits per slot
```

## 3. Hazard summary (what to avoid on ALC274 NID 0x20)

| idx | rule | why |
|---|---|---|
| 0x0d | Never write b7:6 or b4. Do not touch b11:10 or b8 either (combo-jack/depop controls in the family). Linux never writes 0x0d on 0x274 | latch observed. b4 = depop-controlled "digital misc" bit; b7:6 = mic/ADC path select in ALC300 |
| 0x1a | Never write. Bit 15 must stay 1; b14:13 are never driven by Realtek | standby latch observed; family treats 0x1a as a platform/amp power word (save/restore pattern, AMD-specific values with readback check) |
| 0x2c-0x2f | Read only | 0x2e = PLL (likely), 0x2d = I2S-port bits, 0x2f partly status |
| 0x6e | Writing 0x0c25 is fine (Linux does it every init) | Realtek writes the same word on sibling smart-amp machines |
| NID 0x5c 0x86/0x87 | Do not write; not present or not used on 0x274 | OTP program/load strobes |

**Software clear:** no static source contains a procedure that releases the 0x0d/0x1a latches.
- The only lead is the order in the ALC300 UAJ code: clear 0x0d b11:10, then b7:6. It is untested, and b10/b11 are unknown on ALC274, so it carries its own risk.
- Upstream's answer to sticky COEFs (ALC256 TongFang) is to rewrite the defaults, which our experiments already showed is not enough here.
- No Windows "codec function reset" or COEF-default routine exists either: `CodecFunctionResetCnt` (`c08/0000000000141e64.c:134`) only counts detected resets.
