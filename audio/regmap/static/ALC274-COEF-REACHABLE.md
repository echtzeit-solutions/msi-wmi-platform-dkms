# ALC274 COEF / coefex accesses in RTKVHD64.sys: reachability on MSI MS-16V5 (1462:131e) and bit meanings

Static analysis only (2026-10-13). Sources: Ghidra decompile checkout `co-RTKVHD64/modules/` (paths below are relative
to it), the PE image `ghidra-in/RTKVHD64.sys` (read with a small reader, `tools/pe.py`, for SSID tables), the Windows boot
trace facts in `audio/WINDOWS-TRACE.md` / `RTKVHD64-WRITE-PATHS.md` (COEF indices touched at boot / D0 / D3: 0x00 0x07
0x10 0x24 0x26 0x29 0x2b 0x6b 0x82, only 0x10 written outside the bridge), the Linux idle dump
`coef-after-biosreset.txt`, and Linux upstream `sound/hda/codecs/realtek/{realtek.c,alc269.c}`.
No hardware was touched.

Helper scripts (in `tools/`): `ssidtab.py` (evaluates every `table[i] == dev+0x4570` loop against an SSID),
`bitw.py OFF BIT` (finds code that sets/clears one policy bit), `ctx.py FILE FN` (if-chain around each COEF call),
`fw.sh`. Joined call-site list with liveness: `callsites-sku.tsv`.

## 0. Conventions

- `Hda_CoefUpdate(dev, idx, val, mask, mode)`: `mask == 0` is a plain write, else `new = (old & mask) | val`
  (read first). `Hda_CoefExUpdate(dev, nid, idx, val, mask, ..)` same on any NID. Below, "set bN" / "clr bN" / "bA:B = v".
- Objects: **chip** = AzCALC274 object (vt 0x16a160) at AzX+0x528. **dev** = chip+0x68 = AzX+0xc68 (the "Comm" object;
  policy dwords dev+0x4188..0x43e0, the 600-byte `codecPolicy` block). **AzX** = chip+0x70 = dev+0x4168 (codec object;
  "cfg" in the brief). **msi** = AzCMSI object.
- Named fields (debug-string provenance): `dev+0x4ae8` = **initFinished** (`RebootToggleHPJD,...,initFinished=%d`,
  c108/5a9530.c:352; set at end of `AzCommon_CommonInit` c00/13038.c:1462). `AzX+0x8ec` = **ResumeEntry** (same string).
  `dev+0x4570`/`0x4572` = SSID device/vendor (0x131e / 0x1462; uint at 0x4570 = 0x1462131e form, see c120/5c1a64.c:599).
  `AzX+0x71c` = HP pin (0x21, set in the constructor). `AzX+0x2098/0x209c/0x20a0/0x20a4` = LDO descriptor
  (idx 0x1b, mask 0x400 / idx 0x1b, mask 0x800).
- Provenance kinds: **dec** = decompile only; **str** = named by a nearby debug/registry string; **trace** = consistent
  with / proven by the Windows trace; **lnx** = Linux upstream sibling code; **idle** = Linux idle value fits; **inf** =
  inferred.
- Verdict column: **RUNS** (proven by trace), **OFF** (gate proven false on this machine, by trace or by code),
  **EVENT** (reachable only on a jack/headset/S4/property event that the trace does not contain; plausibility given),
  **NOT-274** (code path exists but only for another codec/customer).

## 1. Corrections to earlier notes (important)

1. **0x131e IS in MSI SSID tables.** `RTKVHD64-WRITE-PATHS.md` §4 says no table contains 0x131e. It searched 32-bit
   values; the AzCMSI tables are 16-bit device-ID arrays compared against `dev+0x4570`. `ssidtab.py 131e` finds 7 hits,
   all in `AzCMSI_ReadMsiInfo` (c23/28eaf4.c):

   | line | table [len] | idx | effect on this machine |
   |---|---|---|---|
   | 3800 | DAT_001c9e50 [0x10d] | 132 | dev+0x418c b24, dev+0x4190 b8, msi+0x240=1; codec 0x274 → msi+0x23c=1, msi+0x234=1 |
   | 3858 | DAT_001ca0e0 [0xb0] | 62 | dev+0x42e0 b23, msi+0x420=1 |
   | 3944 | DAT_001ca240 [0xcc] | 103 | msi+0x440=1 |
   | 3969 | DAT_001c9060 [0x65] | 79 | dev+0x4294=0x192, dev+0x4284=10 (→ msi+0x344=1 at 4467) |
   | 4011 | DAT_001c9340 [0x1eb] | 332 | msi+0x434=1 |
   | 4241 | DAT_001ca3f0 [0x25] | 20 | dev+0x4194 b28, **dev+0x41b4 b0**, dev+0x41bc b7 |
   | 4347 | DAT_001ca470 [0x10] | 5 | `FUN_0021e9c4(AzX,5)`, dev+0x41e8 b11 |

   Plus unconditional for codec 0x274 (4401): dev+0x42f8 b29, dev+0x424c b29, msi+0x44c=1. None of these
   blocks writes a COEF. The big SSID→platform-type switch (4505-5165) sends 0x131e to the default label
   (traced by hand: `0x131a < 0x131e`, not 0x131d/0x1342/0x1347, `!(0x1349 < 0x131e)` → `caseD_114e`), so msi+0x20c
   stays 0 and none of the per-platform COEF blocks (0x58=0xfff + 0x6f=0xc03b for type 0x2e, 0x21/0x23 for 0x2b/0x2e)
   run. Not in any `dev+0x4380` (WhDepop category) table either → no CWhDePop, consistent with the trace.
   The AzCMSI_Constructor tables (DAT_001c8f30, DAT_001c8fe0) do not contain 0x131e.
2. **`EnabledBy274Coe82` is not MSI code.** The string is in `FUN_0054c67c` (b001/54c67c.c:1572), the constructor body of
   customer class **0x28** (`AzX_CreateCustomizedObjects` c16/21ea64.c:2263, `uVar23 == 0x28`). MSI is customer 8.
3. **COEF 0x30 is the codec's silence-detection block** (new, debug-string): see §3. The HardWareInit "LDO/COEF
   0x70,0x35,0x6d,0x38,0x3b,0x37,0x0c,0x30 block" is the **silence-detect feature init**, gated by `AzX+0x227c`, which is
   set only from `dev+0x41ec` b28 (c16/21ea64.c:2813), which only customer 0x28 sets (registry `Settings\SDT`,
   `SupportSilenceDetection`, `ForceSupportSilenceDetection`, or COEF 0x82 > 6). Off on MSI.
4. **DoCalibrationN58 is disabled by the ALC274 constructor itself**: it sets `dev+0x42d8` b26
   (c108/5a489c.c:120) and `DoCalibrationN58` returns immediately when b26 is set (c108/5a489c.c:541; HardWareInit
   gate c108/5a55d8.c:272). Only customer 0x28 (b001/54c67c.c, `& 0xfbffffff` in its 0x274 branch) and other-OEM
   CWhDePop/hook classes clear it (b001/54c67c.c:1485/1496). So Windows never runs the NID 0x58 HP depop on this machine; Linux does
   (`alc294_hp_init`).
5. The chip's variable COEF index `chip+0x120` is **constant 8** (constructor `param_1[0x24] = 8`, c108/5a489c.c:135),
   so the `Read:*(param_1+0x120)` sites are COEF **0x08** (§3).
6. Codec id 0x294 is aliased to 0x274 in `AzX_DeviceConstructor` (c15/21be6c.c:691: `0x294 → 0x274`, name "ALC294"):
   everything below applies to ALC294 too, which makes Linux ALC294 code direct sibling evidence.

## 2. What actually runs on 1462:131e (proven by trace + code)

| when | function | COEF ops | file:line |
|---|---|---|---|
| driver start | `AzX_DeviceConstructor` | R 0x00 → cached at AzX+0x7e8 | c15/21be6c.c:593 |
| driver start | `AzCALC274_Constructor` | R 0x82; `>5` → chip+0x10=1, `>6` → chip+0x14=1 (value 0x0004: neither) | c108/5a489c.c:136-143 |
| driver start, every D0 | `Hda_EapdReinit` (FUN_004453ec, from `AzCommon_CommonInit` and `AzPwr_D0Restore`) → `Alc_GetCoefEapdDesc` | **R 0x07** (default descriptor idx 7 / bit 4, always read before the codec switch), R 0x10, W 0x10 \|= 0x8000 if b15 clear; then `Hda_SetCodecGpioEapd` RMW 0x10 b14 | c49/444880.c:259 (0x07), :271/:284 (0x10), c49/444ea8.c (4453ec) |
| every D0 | `AzCALC274_HardWareInit` | **R 0x6b** → chip+0x98 (unconditional) | c108/5a55d8.c:270 |
| D3 / D0 / stream | `Hda_SetCodecGpioEapd` | 0x10 b14 clr / set | (prior docs) |

Everything else in this file is gated off or event-only. The trace (no other index touched) confirms the following gates
are false on this boot: `dev+0x41c0` b0, `dev+0x42d8` b23, `AzX+0x938` b0, `dev+0x41a8` b6, `dev+0x41a4` b22,
`dev+0x42b0` b27, `AzX+0x227c`, `dev+0x4194` b21 (D3 0x05 pulse), `dev+0x41f0` b1 (0x0e/0x0f), `dev+0x449c|0x44c4`
(0x08 b15/b5). For most of these no code setter exists on a live path (`bitw.py`), i.e. they could only come from the
registry/INF policy block.

## 3. Per-index table (NID 0x20)

Idle = Linux idle value (`coef-after-biosreset.txt`).

### 0x00 ChipRev (idle 0x1004)
| bits | access | evidence | verdict | name / meaning | prov / conf |
|---|---|---|---|---|---|
| 15:0 | R once | `AzX_DeviceConstructor` c15/21be6c.c:593 caches to AzX+0x7e8. Generic consumers use b3:0 (`<6`, c80/4fe18c.c:889, ALC275 only), b7:4 (ALC269/887/888/662 variant), b15:12 (ALC259/888S). **No ALC274 consumer found.** | RUNS (read) | `ChipRev`: b15:12 `VARIANT`=1, b7:4 `SUBVARIANT`=0, b3:0 `REV`=4 (= low byte of revision id 0x100004) | dec+trace+lnx (`alc_get_coef0`), high for the read, field split inf |

### 0x03 (idle 0x0002)
| bits | op | function / gate | verdict | name | prov |
|---|---|---|---|---|---|
| b1 | set at D0, clr at D3 | chip slot 12 `AzCALC274_OnPowerState` 5a66fc.c:358 / :282; gate `dev+0x41a4` b22 && `dev+0x4170` | OFF | `PWR_B1` (codec block enable; idle=1 = D0 value) | dec+idle, low |
| b15:14 / b13:12 | = 3 or 0 | chip slot 86 5a8920.c:69 (param 8 → b15:14, 9 → b13:12), gate `AzX+0x93e` b0 == 0; only caller FUN_004d9328 (unreferenced root) | OFF/unknown | `PD_15_14`, `PD_13_12` | dec, low |

### 0x05 (idle 0x0700)
`AzX_ChangePowerManagementState` c20/237988.c:438/444: for codecs not in {0x269b,0x671,0x280,0x290} (so incl. 0x274) at D3
(`iVar4==9`): 0x05 b4:3 = 3 then 0. Gate `dev+0x4194` b21 → **OFF** (not in trace). Name `FIFO_RST_4_3` (inf from
"FIFO and filter clock" on 282/283; lnx-sibling hint only). The c06 class (FUN_000d33b4) touches 0x05 b8 only for 0x225.

### 0x06 (idle 0x6110)
| bits | op | function / gate | verdict | name | prov |
|---|---|---|---|---|---|
| b11:10 | clr | HardWareInit 5a55d8.c:206, gate `dev+0x41c0` b0 (DMIC/“pin 0x12 = mic” path, also sets 0x31 b14, 0x10 b5 clr) | OFF (trace) | `MODE_11_10` | dec, low |
| b9:8, b5:4 | = 2, 2 (0x220) | chip slot 2 `AzCALC274_InitFeatures` 5a489c.c:240, gate `AzX+0x92c` b28 | OFF (no live setter; not in trace) | `MODE_9_8`, `MODE_5_4` | dec |
| b9:8 | R, test `== 2` | c06 FUN_000c6ab8:1136 / FUN_000d33b4:534 (0x274-specific branch of a CommonInit helper class) | reads not in trace → that class is not created here | — | dec |

### 0x07 Misc07 (idle 0x8200) — **resolved: why Windows reads it**
Read by `Alc_GetCoefEapdDesc` before it switches on the codec id: it first fills the *default* COEF-EAPD descriptor
(idx 7, state bit 4) and reads COEF 7 (c49/444880.c:256-259), then for 0x274 overwrites the descriptor with idx 0x10 /
state b14 / mode b15 (:278-283). The 0x07 value is thrown away for 0x274. The call chain runs at CommonInit and in
`AzPwr_D0Restore` (via FUN_004453ec → `Alc_GetCoefEapdDesc` + `Hda_SetCodecGpioEapd`), hence **one 0x07 read per D0**.
Verdict RUNS (read only). Prov dec+trace, **high**. AzCMSI_InitStateCustomized writes 0x07 b5:4 only when msi+0x250
(codec 0x897 table) → NOT-274.

### 0x08 (idle 0xa807)
| bits | op | function / gate | verdict | name | prov |
|---|---|---|---|---|---|
| b7 | R (status) | HardWareInit 5a55d8.c:280: if b7 set → clr b3, chip+0x124=1, HP sensed → signal event; gate `dev+0x42b0` b27 | OFF (trace: no 0x08 access) | `HPJD_EVT_STS` | dec, low |
| b3 | set/clr | chip slot 22 (KS property GUID 4bc0b68b-…, id 0x46, user-mode event handle, vendor tag 0x10ec) 5a9530.c sets b3 and arms the 8 s timer; `AzCALC274_DeferredTimer8000` and slot 17 (HP unplug) clear it | OFF (same gate b27) | `HPJD_EVT_EN` | dec, low |
| b15, b5 | RMW | `AzX_HardWareInit` c16/224cb0.c:1193-1205, gate `dev+0x449c`\|`0x44c4` && AzX+0x468==1 (generic, any codec) | OFF (trace) | — | dec |

### 0x0c (idle 0x022b)
b10 clr, b2 clr: HardWareInit silence-detect block (5a55d8.c:138-139). **OFF** (gate AzX+0x227c). Both already 0 at idle.
Name `SD_CFG_B10`, `SD_CFG_B2` (dec, low).

### 0x0d (idle 0x2420)
No ALC274 write path. `Alc_GetCoefEapdDesc` reads 0x0d only for 0x221/0x273/0x671/0x269b. `FUN_0044546c` (0x203/0x205
EAPD modes: 0x0d b14:12) is generic, not configured here. The b7:6 latch (alc274.rs) has no Windows writer at all.

### 0x0e (idle 0x65c0)
| bits | op | gate | verdict | name | prov |
|---|---|---|---|---|---|
| b8:6 | = 7 at D0 (0x1c0), = 0 at D3 | chip slot 12 5a66fc.c:350 / :281, gate dev+0x41a4 b22 | OFF | `PWR_8_6` (idle = D0 value 7) | dec+idle |
| b11:10 | = 3 (power up) / clr b10 (power down) | `AzX_InitStateCustomized` c20/22e6e4.c:2473/2490 around HP pin (AzX+0x71c) power, gate dev+0x41f0 b1 | OFF (trace) | `HP_PWR_11_10` | dec+inf |

### 0x0f (idle 0x7770)
b13:12 = 1 at power up / 0 at power down, same block/gate as 0x0e b11:10 (c20/22e6e4.c:2475/2492). OFF.

### 0x10 AmpCtl (idle 0x0420)
| bits | op | function / gate | verdict | name | prov |
|---|---|---|---|---|---|
| b15 | set | `Alc_GetCoefEapdDesc` (descriptor "mode bit" 0xf) | RUNS | `EAPD_BY_COEF` | dec+trace+lnx (alc_fill_eapd_coef clears it) **high** |
| b14 | set/clr | `Hda_SetCodecGpioEapd` (descriptor "state bit" 0xe) | RUNS | `AMP_ON` | dec+trace **high**. New corroboration: the silence-detect status getter (chip slot 89, 5a8920.c:175-212) reports "amp on" = 0x10 b14 whenever COEF 0x70 b0 = 0, i.e. b14 is the speaker-amp enable when SD is not in control |
| b5 | clr | HardWareInit 5a55d8.c:244 (dev+0x41c0 b0 && dev+0x10314 == 2) | OFF | `B5` (alc274.rs: must be 1) | dec |
| b(n) | set (`1 << (dev+0x10314 & 0x1f)`) | HardWareInit 5a55d8.c:249 (same gate, `dev+0x10314 & 0xff00 == 0`) | OFF | — | dec |
Linux sibling: ASUS Zen AIO 27 (ALC274) fixup writes **0x10 = 0xc420** (alc269.c ALC274_FIXUP_ASUS_ZEN_AIO_27), HP 27-ca1 writes 0xc580: the same COEF-EAPD + AMP_ON convention as Windows here (lnx, high).

### 0x16 (idle 0x4c50), 0x20 (idle 0x51ff), 0x37 (idle 0xfe05)
Chip slot 6 (5a8810): 0x37 b4 = p, 0x16 b9 = p. Chip slot 8 (5a887c): 0x37 b4 = p, 0x20 b8 = p. HardWareInit SD block:
0x37 b4 set. Callers of chip vt+0x20/+0x30/+0x40: `FUN_0045dea4` (class vt 0x15fe50 = **customer 0x1b**, c16/21ea64.c:2011),
`FUN_00140034` (other OEM), `AzX_DeviceDestructor` (+0x30 with 1 if dev+0x4234 b29; no live setter). **NOT-274-config / OFF.**
`FUN_0045dea4` passes "idle" (no running stream) as p → `IDLE_PWRSAVE` bits (inf, low).

### 0x1b LdoCtl (idle 0x4e4b) — gates resolved
| bits | op | function / gate | verdict |
|---|---|---|---|
| b11:10 | set both / clr both | `Alc274_LDO1LDO2Ctrl` 5a9530.c (descriptor AzX+0x2098..0x20a4 from constructor) ← HardWareInit 5a55d8.c:146-161 gate **AzX+0x938 b0 && (ResumeEntry \|\| !initFinished)**; ← slot 12 D3 / D0-post (5a66fc.c:194/214) gate AzX+0x938 b0 | OFF |
| b10 | clr at D3, set at D0 | slot 12 5a66fc.c:189 (D3) / tail (D0) gate **dev+0x41a8 b6** | OFF |
| b10 | set if clear | HardWareInit 5a55d8.c:260-262 gate **dev+0x42d8 b23**; destructor 5a4c64 :386 same gate | OFF |
| b10 | clr | slot 14 power-down (param 2) 5a5e1c :627, gate dev+0x42d8 b23 (with 0x6b b15:8 = 0x50) | OFF |
| b11, b10 | set b11, set b10 at D0; clr both at D3 | slot 12 combo-jack branch 5a66fc.c:352-354 / :279, gate dev+0x41a4 b22 | OFF |

Who sets the flags: `AzX+0x938` b0 — no code setter (only reachable via the AzX+0x92c policy pointer used by other-OEM
FUN_00050ee0, or registry). `dev+0x41a8` b6 — no code setter. `dev+0x42d8` b23 — only `AzCMSI_ReadMsiInfo` platform
type 0x25 (c23/28eaf4.c:5823); this SSID is type 0 → off. Strings: `HardWareInit,PowerOn LDO1LDO2`,
`Alc274::LDO1LDO2Ctrl,_PowerOn=%d` (str, high for "LDO1 = b10, LDO2 = b11").

### 0x30 **SilenceDetect** (idle 0x1000) — new
Fields from chip slots 89/90 (`AzCALC274_SilenceDetectCfgGetSet`, 5a8920.c:184-260, :364-415) and the formatters
`FUN_000c614c` / `FUN_000c61c0` (c06/c5974.c:513/582, shared with `RtkAmp_SilenceDetectCfg_RT1308`):

| bits | name | values | prov |
|---|---|---|---|
| b15 | `SD_EN` | set with b3 by SD init (0x8008), cleared at teardown | dec, med |
| b14:12 | `SD_LEVEL` | 0 −78 dB, 1 −84, 2 −90, 3 −102, 4 −108, 5 −114, 6 −126, 7 −132 dB | **str, high** |
| b10:8 | `SD_TIME` | 0 80 ms, 1 160 ms, 2 320 ms, 3 640 ms, 4 1.28 s, 5 2.56 s, 6 5.12 s, 7 0.16 ms (test) | **str, high** |
| b7 | `SD_B7` (writable) | | dec |
| b6, b5, b4, b2 | status/ro (reported only) | | dec |
| b3 | `SD_AUTO_PD`? (writable; printed as its own flag) | | dec, low |
| b1:0 | status: amp reported OFF when b15 && b1 && b0 | | dec, med |

Idle 0x1000 = SD off, level −84 dB, 80 ms. All writers (HardWareInit block 5a55d8.c:140-141, slot 2 5a489c.c:249,
destructor :397, slot 90 :415) need `dev+0x41ec` b28 → **NOT-274-config on MSI** (customer 0x28 only; `SupportSilenceDetection`).
Gate also requires COEF 0x82 > 6 (chip+0x14) or `AzX+0x22ac` (registry `Settings\SDT`).

### 0x31 ViAltRoute (idle 0x8400)
b14 set: `RtkAmp_ScanAndLoad` c70/4c8398.c:841, codec 0x274 && (`dev+0x41b4` b19 \|\| b20) → V/I capture ADC = 0x0a,
selector none, pin 0x18; else ADC 0x07 / selector 0x24 / pin 0x18. This SSID sets dev+0x41b4 **b0** only
(ReadMsiInfo :4241) → **OFF** (trace). Also HardWareInit 5a55d8.c:241 under dev+0x41c0 b0 → OFF.
Name `VI_TO_ADC0A` (dec+trace, med).

### 0x33 (idle 0x8420)
b11 set at D3 (slot 12 5a66fc.c:283, gate dev+0x41a4 b22) → OFF. idle b11=0 = D0 value. CWhDePop writes 0x33 = 0x8420
(not created). Name `PWR_B11` (dec, low).

### 0x35 (idle 0x0968), 0x38 (idle 0x4901), 0x6d (idle 0x0000), 0x70 (idle 0x8000)
SD-feature init in HardWareInit (5a55d8.c:132-142): 0x70 b0 clr, 0x35 b1:0 = 1, 0x6d b5:0 = 0x18, 0x38 b3 set, …, 0x6d b5:0 = 0x22.
Destructor: 0x6d b5:0 = 0x18 if chip+0x18. **0x70 b0** is `SD_AMP_CTL` (chip slot 91 `AzCALC274_SilenceDetectAmpCtl`
5a8920.c:557: b0 = 1 while a stream is active and SD owns the amp; when chip+0x18 it toggles pin 0x14 PINCTL instead;
the status getter reads it to decide whether amp state = 0x10 b14). All **OFF** (AzX+0x227c). Prov dec, med for 0x70 b0, low for the others.

### 0x3b (idle 0x60d9) — resolved
| bits | op | where / gate | verdict |
|---|---|---|---|
| b15 | set at D3 (`iVar5==9`), clr at D0 unless chip+0x18 | slot 12 5a66fc.c:280 / :356, gate **dev+0x41a4 b22 && dev+0x4170** (the combo-jack power branch) | OFF (no live setter of b22 except an SSID-0x7xx/0x8xx table in FUN_00457118) |
| b15, b3 | set (0x8008) | HardWareInit SD block 5a55d8.c:136 | OFF |
Name `PD_B15` ("deep power-down at D3"; idle b15=0 = D0 value). dec+idle, med.

### 0x40 (idle 0x8800)
CWhDePop only: constructor writes 0x8800 (b002/5913f8.c:2279, 0x256/0x274), HardWareInit / AfterRestoreComplete clear
b12 for 0x274 (c106/5990f0.c:910, q15/599770.c:375). Not created → OFF. Linux ASUS Zen AIO 27 (ALC274) also writes
0x40 = 0x8800 (lnx). Idle already 0x8800. Name `CFG40` (lnx+idle).

### 0x45 UajCtl (idle 0x5089), 0x46 UajDetect, 0x47, 0x49, 0x4a JdCtl — combo jack (EVENT)
Chip slot 33 `AzCALC274_ComboJackDetect` (5a7ac8.c), reached through `AzX_SoftwareModeComboJack` (c20/238bdc.c:652)
when the RtkCustomized (AzCMSI) slot returns an error. Strings `I-PHONE`, `Nokia`, `unKnow`, registry `Settings\HeadSetType`.
Sequence (masks keep b9:0 of 0x45):
- unplug (state 0/1): 0x47 b3 = 0; 0x45 b15:10 = 0x11 (0x4400) or 0x31 (0xc400 with dev+0x42d8 b0 \|\| 0x42e8 b0); coefex 0x57[5] b14 clr; 0x4a b5:4 = 2 (unless AzX+0x938 b7); 0x6b b15:12 = 0; 0x6b b4:3 = 3 if a headset-mic pin is configured (AzX+0x1f30); 0x4a b8:6 = 2 if dev+0x41c4 b20.
- mic-in (2..4): 0x45 b15:10 = 0x10 (0x4000) / 0x31; 0x4a b5:4 = 3; 0x6b b15:12 = 0; 0x49 b9 = 1 (or 0); 0x6b b4:3 = 0.
- detect (0x22/0x32/0x105): 0x4a b4 clr, [0x4a b11:10 = 2 if AzX+0x93f b0], **0x4a b15 clr**, 0x45 = 0xd0xx, 0x49 b9:8 = 2, 800 ms, R 0x46: b7:4 == 0xf → CTIA ("I-PHONE", 0x45 b15:10 = 0x35 → 0xd4xx); else 0x45 = 0xe0xx, 80 ms, R 0x46: 0xf → OMTP ("Nokia", 0xe4xx); else "unKnow" (0xd4xx). Then 0x4a b5:4 = 3, 0x6b b4:3 restored from the D0 copy, optional 0x4a = \|0x8000 pulse (dev+0x422c b8) and one retry.
- 0x100 (dev+0x42d0 b11-13 SKUs): 0x4a b11:10 pulse 3→0, 0x4a b8 clr, 0x57[5] b14, 0x6b b15:12 = 5, 0x45 = 0x5000/0xd000 …
Slot 17 (5a6fcc) on HP unplug: 0x45 b12 clr (dev+0x42d8 b0 \|\| 0x42e8 b0), 0x4a b8:6 restore, 0x4a b8 clr (dev+0x41c4 b20).
`AzCALC274_RebootToggleHPJD` (5a9530.c:351-368, string `RebootToggleHPJD,ResumeEntry=%d,initFinished=%d,deviceType=%02X`):
0x45 b15 pulse, 0x6f b6 pulse, 0x4a b7:6 = 0, **0x4a b15 pulse** — called from slot 14 when AzX+0x938 b0 or dev+0x42d0 b11-13 / 0x41a8 b19 → OFF.

Proposed names: 0x45 b15:12 `UAJ_MODE` (4 HP/default, 5 unplugged, 0xc/0xd detect-CTIA, 0xe OMTP), **0x45 b10 `UAJ_TYPE_VALID`**
(set in every final state, clear while detecting; Linux values 0x4689/0xd689/0xe689 also have it), 0x45 b11 (0xc400/0xd400 variants, `UAJ_B11`),
0x45 b15 `UAJ_RESET` (pulse, str "RebootToggleHPJD"), 0x46 b7:4 `UAJ_TYPE_RESULT` (0xf = match), 0x47 b3 `UAJ_DET_START`?,
0x49 b9:8 `UAJ_DET_CFG`, 0x4a b15 `HP_JD_RESET` (lnx "Reset HP JD", str RebootToggleHPJD), 0x4a b11:10 `JD_PULSE`, 0x4a b8:6 `JD_MODE`, 0x4a b5:4 `JD_STATE` (2 unplugged/D3, 3 detected; idle 1), 0x4a b4 `JD_B4`.
Linux sibling (`coef0274` tables, realtek.c:1278/1403/1548/1875, `alc_determine_headset_type` 0x46 b7:4 == 0xf after 850 ms):
same index set and the same detect order; values differ in b9 (Linux writes the whole word 0x5289/0x4289/0xd289). Verdict
**EVENT**: plausible on a headset plug if software combo-jack mode is enabled for this SKU (not resolved; `AzX_SoftwareModeComboJack`
callers not traced). Prov dec+str+lnx, med.

### 0x60 (idle 0x5554)
b3 set for codec 0x274 in FUN_004b8d40 (c64/4b862c.c:562) together with pin 0x1f config 0x01c46160 (SPDIF-in style),
in a "TVAVMode" helper reached from other-OEM / generic hooks (FUN_00132c48, FUN_0045b6e0) → not configured here.
Name `PIN1F_DIGIN_EN` (dec+inf, low).

### 0x66 (idle 0x1881)
CWhDePop only (FUN_0059b958 :251/:272, WhDepop category 0x69): b4:3 = 0 around a 200 ms step, then 3. OFF.

### 0x6b UajMicVref (idle 0x4278) — resolved
| bits | op | where | verdict |
|---|---|---|---|
| 15:0 | **R at every D0** → chip+0x98 | HardWareInit 5a55d8.c:270 (unconditional) | RUNS |
| b4:3 | restore from chip+0x98 / set 3 / clr | slot 33 (5a7ac8.c:279/325/375/537) | EVENT |
| b15:12 | = 0 / 5 | slot 33, slot 12 (D3 = 0, D0 = 5, b22 branch), slot 14 power-down (b15:8 = 0x50) | EVENT / OFF |
The D0 read exists only to snapshot the value the combo-jack code later restores (b4:3 "mic Vref by verb" and the UAJ
state nibble). Slot 14 reads b15:12 to decide `& 0xf000 == 0` → drive mic pin VREF. Linux probe sets b4:3 (realtek
`alc_update_coef_idx(0x6b, 0x18, 0x18)`); Linux ASUS/HP ALC274 fixups write 0x6b = 0x5060 / 0x0060. dec+trace+lnx, high.

### 0x6e (idle 0x0c25)
No Windows writer for 0x274 (only Linux `alc_fill_eapd_coef`). Unknown.

### 0x6f HpDepopMode (idle 0x0c0b)
| bits | op | where / gate | verdict |
|---|---|---|---|
| b3:0 | 0 (manual) → 0xb (auto) around NID 0x58 depop | DoCalibrationN58 5a489c.c:580/602/614/623 | OFF (dev+0x42d8 b26 set by our constructor) |
| b5 | pulse | DoCalibrationN58 alt branch (AzX+0x938 b13) :608/610 | OFF |
| b8 | set | same :612 | OFF |
| b6 | pulse | RebootToggleHPJD 5a9530.c:360-362 | OFF |
| b4 | R poll (busy while set, ≤3×50 ms) | slot 17 5a66fc.c:627 before re-running depop on HP plug | OFF (b26) |
| b13:12 | = 2 | HardWareInit 5a55d8.c:247 (dev+0x41c0 b0, codec flag 0x10314 == 2, !AzX+0x938 b4) | OFF |
Names: b3:0 `DEPOP_MODE` (lnx "Set HP depop to manual mode", high), b4 `DEPOP_BUSY` (dec, med), b5 `DEPOP_B5_PULSE`, b6 `DEPOP_RST`, b8 `DEPOP_B8`.

### 0x82 ChipInfo82 (idle 0x0004) — resolved
Read once in `AzCALC274_Constructor` (c108/5a489c.c:136). Thresholds: `> 5` → chip+0x10 = 1 (no consumer found in c108),
`> 6` → chip+0x14 = 1 = "codec silence-detect capable" (required by SD init slot 2 :244 and by the SD get/set slots
89/90 :174/:361). Customer 0x28 reads it again: `> 5` → dev+0x41e8 b7 + dev+0x42f0 b0 + registry `EnabledBy274Coe82`,
`> 6` → dev+0x41ec b28 + `SupportSilenceDetection` (b001/54c67c.c:1560-1590, 1655). With 0x0004 on this machine none of these
apply. Name **`HwFeatureLevel`** (silicon feature/revision level; ≥6 and ≥7 unlock features). Write to 0x82 in
`RtkAmp_ScanAndLoad` (:870, b14:13 = 2) is ALC298-only. dec+str+trace, high for the thresholds, med for the name.

## 4. coefex

| NID idx | op | where / gate | verdict | meaning | prov |
|---|---|---|---|---|---|
| 0x57 [3] | = 0xda3 / 0x9a3 | slots 35/36 (5a66fc.c:718, 5a7710.c:102-121) on HP pin events, gate dev+0x42cc b31 (no live setter) | EVENT/OFF | HP amp control word (0xda3 headset-mic / 0x9a3) | dec+lnx (255/256 "HP amp control") |
| 0x57 [4] b2:0 | = 1 then 4 | slot 12 D0 (5a66fc.c:249/268), gate dev+0x41a4 b22 | OFF | HP amp power level (1 low, 4 high) | dec+lnx |
| 0x57 [5] b14 | clr (unplug) / set | slot 33 | EVENT | "Direct Drive HP amp: verb control" | lnx |
| 0x58 [0] b15 | set (start) | DoCalibrationN58 :588/:616 | OFF (b26) | HP depop start | lnx, high |
| 0x58 [0] b14 | clr | DoCalibrationN58 :582, if chip+0x60 (dev+0x42b0 b27) | OFF | — | dec |
| 0x58 [0] b3 | set | alt branch :615 | OFF | — | dec |
| 0x58 [1] b7 | R poll ≤10×50 ms | :596/:619 | OFF | depop busy | lnx, high |
| 0x58 [9]/[0x15]/[0x18] | R; retry if b12:8 == 0x1f | :625-627, string `DoCalibration,N58Coef09=%04X,N58Coef15=%04X,N58Coef18=%04X` | OFF | depop calibration results (b12:8 saturates at 0x1f = fail) | str, med |
| 0x58 [0x16] | R, `== 0` → TRUE | FUN_005a489c :33 (no callers; adjacent to chip ctor) | unknown | calibration-done predicate? | dec, low |
| 0x53 [0] b14 | = p | chip slot 4 5a88e8 (callers: EqVol, customer 0x1b) | NOT-274-config | processing-EQ enable (HW-EQ.md §2.3; was "idle power-save") | dec, med |
| 0x5a [0] | | `RtkAmp_ScanAndLoad` 0x225 only | NOT-274 | | |
| 0x5b [0x0a] | = 0x5200 | AzCMSI_AfterRestoreComplete / ReadMsiInfo, codec 0x1220 only | NOT-274 | | |
| 0x5c [*] | | 0x245/0x287 V/I blocks | NOT-274 | | |
| 0x51 | 0x7ff | CommonInit | RUNS | ALC5505 reset, no-op | |

## 5. Flag provenance summary (gates of the ALC274 paths)

| flag | set by (live) | value here | evidence |
|---|---|---|---|
| dev+0x42d8 b26 `SkipN58Depop` | AzCALC274_Constructor | **1** | c108/5a489c.c:120 |
| dev+0x42d8 b23 `Ldo1Ctl` | ReadMsiInfo platform type 0x25 only | 0 | c23/28eaf4.c:5823 |
| dev+0x41ec b28 `CodecSilenceDetect` | customer 0x28 only; cleared by slot 2 | 0 | b001/54c67c.c:1584/1655, c108/5a489c.c:246 |
| AzX+0x227c | = dev+0x41ec b28 | 0 | c16/21ea64.c:2813 |
| AzX+0x22ac | customer 0x28 (`Settings\SDT`) | 0 | b001/54c67c.c:1650 |
| dev+0x41b4 b19/b20 (V/I ADC 0x0a) | none for 0x131e; table 1ca3f0 sets b0 | 0 | c23/28eaf4.c:4241 |
| dev+0x41c0 b0, dev+0x41a8 b6, dev+0x42b0 b27, AzX+0x938 b0, dev+0x4194 b21, dev+0x41f0 b1, dev+0x42cc b31 | no live code setter found | 0 (trace) | `bitw.py` |
| dev+0x41a4 b22 | FUN_00457118 SSID 0x7xx/0x8xx only | 0 | c50/456c10.c:729 |
| chip+0x18 | never set in c108 | 0 | — |

Limits: policy bits can also come from the registry/INF (the 600-byte block at dev+0x4188 is exported to user mode,
c11/1faa74.c:2048, and has a debug override `AzX+0x1d4/0x1d8/0x1e4`, c16/21ea64.c:3181); no bulk loader was found, so
"no setter" means "not set by code". Range switches on dev+0x4570 outside ReadMsiInfo were not exhaustively evaluated
(only table loops and immediates). Decompile is 66-100 % per function; chip method names are inferred from behaviour.
