# RTKVHD64.sys 6.0.9334.1: names and values from strings and code

Input for provenance-tagged Rust enums (`hda-bridge`, `rtkampi`). This is read-only research on the
Ghidra checkout `co-RTKVHD64` (program `/RTKVHD64.sys`, image base 0x10000, addresses as Ghidra shows
them). This file complements `ALC274-COEF-VERBS.md` and `RT1316-REGISTERS.md` and does not repeat them.

Confidence tags:
- **string-anchored**: the string is printed, used as a key, or returned right next to the value.
- **code-only**: inferred from decompile or disassembly alone. No string ties the name to the value.
- **unknown**: not resolved.

`dev` is the codec/adapter object (`param + 0x168` in RtkAmp code, `bridge + 0x10` in RtkI2C). `bridge` is
the I2C-bridge object at `dev + 0x4138`. `mgr` is `RtkAmpMgr`.

---

## 1. Codec I2C bridge

### 1.1 COEF index fields of the bridge object, default for codec 0x274

`RtkI2C_InitLayout` @ `0x4aba8` maps 0x274, 0x296, 0x700 and 0x1220 to family 0x225. Family 0x225/0x256/0x274/0x287/0x300
takes the `else` branch below, and ALC1220 (`dev+0x458c == 0x1220`) takes the other one. Every index is also flagged at
`dev + 0x18c + idx*0x14 = 1`, which marks it uncached/volatile in the COEF shadow cache. That is the cache
that `FUN_001ed488` / `FUN_001ed71c` consult at `+0x184/+0x188`.

```c
*(param_1+0x1c)=0x24; *(param_1+0x38)=0x25; *(param_1+0x20)=0x26; *(param_1+0x24)=0x27;
*(param_1+0x28)=0x28; *(param_1+0x34)=0x29; *(param_1+0x2c)=0x2a; *(param_1+0x30)=0x2b;
```

| bridge field | ini name (exact) | SetI2C name (exact) | 0x274 COEF | role, from use in `RtkI2C_Write` @ `0x4b748` / `RtkI2C_Read` @ `0x4bce8` | confidence |
|---|---|---|---|---|---|
| +0x1c | `I2CSlaveID_Idx` | `SlaveIDIdx` | **0x24** | `FUN_0004c704`: written with the slave only when it differs from the cached `+0x158` | value code-only. Name pairing: ini field order (below) + use |
| +0x38 | `I2CRegAdr_2_Idx` | `RegAdr2Idx` | **0x25** | register address bits 31:16 (`param_7[1]`, `param_5 >> 16` in Read) | code-only |
| +0x20 | `I2CRegAdr_Idx` | `RegAdrIdx` | **0x26** | register address bits 15:0 (`param_7[0]`) | code-only |
| +0x24 | `I2CWriteData_H_Idx` | `WriteDataHIdx` | **0x27** | write data bits 31:16 (`param_7[3]`) | code-only |
| +0x28 | `I2CWriteData_L_Idx` | `WriteDataLIdx` | **0x28** | write data bits 15:0 (`param_7[2]`) | code-only |
| +0x34 | `I2CCtrlReg_Idx` | `CtlRegIdx` | **0x29** | control/status word | code-only |
| +0x2c | `I2CReadData_H_Idx` | `ReadDataHIdx` | **0x2a** | read data bits 31:16 (`<<16`, only for 4-byte data) | code-only |
| +0x30 | `I2CReadData_L_Idx` | `ReadDataLIdx` | **0x2b** | read data bits 15:0 | code-only |

Where the names come from:
- `FUN_000e437c` parses **`RTSdWSetting.ini`**, section `[I2C_BASE]`, into `param_1[0x1c..0x23]` in this order:
  `I2CCtrlReg_Idx, I2CSlaveID_Idx, I2CRegAdr_Idx, I2CWriteData_H_Idx, I2CWriteData_L_Idx, I2CReadData_H_Idx, I2CReadData_L_Idx, I2CRegAdr_2_Idx`.
  Section `[I2C_CTL]` holds `I2C_ADDRESS_CTL`, `I2C_RW_FORMAT` (the `DAT_0012ccc0` string, read via Ghidra memory), `I2C_CLOCK_Select`, `SlaveID` and `SlaveID_8Bits`.
  `FUN_000e86e0` parses the same set from `SetI2C:` lines with keys `CtlRegIdx, SlaveIDIdx, RegAdrIdx, RegAdr2Idx, WriteDataHIdx, WriteDataLIdx, ReadDataHIdx, ReadDataLIdx, AdrCtrlValue, FmtCtrlValue, ClockSelValue, SlaveIDValue`.
  The same parser also has `SetSlave`, `knowles_IA61X`, `alc1013` and `sdw700i2c`.
- **This INI path is a separate SoundWire/tool configuration.** I found no code that copies these values into the
  HDA bridge object. The ALC274 layout is the hard-coded one above. The name-to-field pairing therefore rests on matching
  the role (string-anchored names, code-only mapping). **Unknown**: whether any build applies the INI to `RtkI2C`.
- Decompile oddity, code-only: `I2C_ADDRESS_CTL` is stored to `param_1[0x1c]`, the same slot as `I2CCtrlReg_Idx`, so it overwrites it. `I2C_RW_FORMAT` goes to `[0x25]`,
  `I2C_CLOCK_Select` to `[0x26]`, `SlaveID_8Bits` to `[0x27]` and `SlaveID` to `[0x28]`. This could be a decompiler artefact. I did not verify it in the disassembly.

Other strings:

| name | where | meaning | confidence |
|---|---|---|---|
| `DbgDisI2C` | `FUN_00337fd0` (registry `WhDbgCtrl\DbgDisI2C`, stored to `obj+0x314`) | `FUN_00346c98` (the `WriteI2C,slaveID=%02X,regAddress=%04X,dataValue=%02X,ret=%d` logger) skips `RtkI2C_Write` when `*(int*)(obj+0x314) != 0`: a **debug kill-switch for I2C writes** | string-anchored key; link by offset match, code-only |
| `DbgCoefIndex` | `WhDbgCtrl\DbgCoefIndex`, read in ~13 places | probably the filter for the `coefIndex=%02X,Data=%04X,setData=%04X,dataMask=%04X` trace in `FUN_001ed488` (`dev+0x4168 -> +0x670 == idx or 0xffffffff`) | code-only |
| `I2CAddress` | `FUN_000c6ab8`, registry `WOVSettings\I2CAddress` | wake-on-voice DSP, **not** the amp bridge | string-anchored, unrelated |
| `I2CRWFail`, `SetI2C`, `SlaveIDIdx`, `SlaveIDValue` | strings / INI keys | see above | |

### 1.2 Control word (COEF 0x29) composition

Driver call shape: `RtkI2C_Write(bridge, slave8, clock 1..4, addr_w 1..3, data_w 1..3, count, u16 rec[4]*, quiet)` and
`RtkI2C_Read(bridge, slave8, clock, addr_w, reg32, data_w, u32 *out, quiet)`. Width code 1/2/3 means 1/2/4 bytes; `iVar6` counts bytes for the timing pad.

| bits / source | 0x225 family (0x274) | default family (0x275/0x286/0x298) | composed as | confidence |
|---|---|---|---|---|
| `0x8000` | always | always | `uVar9 = *(bridge+0x154) | 0x8000` | code-only |
| `0x0400` | if `dev->(+0x4168)->+0x934` bit 12 | same | `| 0x8400` | code-only, flag meaning **unknown** |
| clock bits 13:12 | param 1 → 0x3000, 2 → 0x2000, 3 → 0x1000, 4 → 0 | same | literal | code-only (`I2C_CLOCK_Select` / `ClockSelValue` is the likely INI name) |
| `+0x154` "start" | **0x20** | 0x10 | OR'ed into every transaction | code-only |
| `+0x150` read | **0x10** | 0x08 | Read only | code-only |
| `+0x140` / `+0x144` addr 2 B / 4 B | **0x01 / 0x03** | 0x01 / 0x21 | from `addr_w` (`I2C_ADDRESS_CTL` / `AdrCtrlValue` likely) | code-only |
| `+0x148` / `+0x14c` data 2 B / 4 B | **0x04 / 0x0c** | 0x02 / 0x06 | from `data_w` (`I2C_RW_FORMAT` / `FmtCtrlValue` likely) | code-only |

Trace words decoded against callers (all code-only, consistent with the trace):

| word | caller and params | amp family |
|---|---|---|
| `0xb023` write | `FUN_004cb824` / `FUN_004cb8f8` with `mgr+0x268 = 3` (addr 4 B), `mgr+0x26c = 1` (data 1 B). `RtkAmp_ScanAndLoad` sets `(mgr+1) = 3; mgr[1].field_0x4 = 1` when `0xc170 == 0x10ec` on slaves 0x10..0x13 | RT1316/1318 (SDCA-style 0xc0xx) |
| `0xb037` read | `RtkI2C_Read(bridge, s, 1, 3, 0xc170/0xc172, 2, ...)` in `RtkAmp_ScanAndLoad` | RT1316 ID scan |
| `0xb035` read | `RtkI2C_Read(bridge, s, 1, 2, 0x7c, 2)` on slaves **0x38..0x3b**. A hit sets `amp_type = 0x1011` with 1 speaker and widths 2/2 | **RT1011**, not RT1308. This corrects ALC274-COEF-VERBS.md §2.2 |
| `0xb034` read | `FUN_0004cb80` (legacy read: `0x154 | 0x150 | 0x148 | 0x3000 | 0x8000`), regs 0x7c and 0x70 on slaves 0x10..0x13 | RT1308 / RT1305 / 0x1006 (AMPI scripts) |
| `0xb021` write | `FUN_00346c98` `WriteI2C(slave, reg16, data8)` → `RtkI2C_Write(...,1,2,1,1,...)` | other (c28 class) callers |

Hi-word quirk (code-only): in both write paths the `reg_hi` COEF (`+0x38`, 0x25) and `wdata_hi` (`+0x24`) are written only when
**`data_w == 3`** (4-byte data), not when `addr_w == 3`. In Read, `reg_hi` and `rdata_hi` are both gated on `data_w == 3`. RTKAMPI writes
also pass the register as a `ushort` (`FUN_004cb824(..., ushort reg, ...)`), so **script addresses are effectively 16-bit**, and 0x25 is never
written for RT1316. The batched path still writes 0x27 (`val >> 16`, normally 0) through index auto-increment.

### 1.3 Completion polling (answers "BUSY only or start bit?")

Windows checks **only bit 14 (0x4000)**. It never tests the start bit (0x20/0x10) or bit 15. This is code-only, but unambiguous in the decompile:

```c
// RtkI2C_Write 0x4b748, before EACH record (path A and B):
local_48 = ~-(uint)(*(int *)(param_1 + 0x160) != 0) & 0x4000;  iVar4 = 0x32;
while (uVar10 != 0 && iVar4 != 0 && (iVar6 = FUN_001ed71c(dev, *(param_1+0x34), &local_48, ...), -1 < iVar6))
  { uVar10 = local_48 >> 0xe & 1; iVar4--; }
// RtkI2C_Read 0x4bce8: same pre-poll, write ctrl, then post-poll:
} while (((local_res20[0] >> 0xe & 1) != 0) && (bVar10 = iVar8 != 0, iVar8 = iVar8 + -1, bVar10));
```

- The poll runs up to 50 iterations, with no delay between COEF reads. A timeout in Read returns 0 (fail). Write carries on regardless.
- **Write has no post-poll.** The "completion poll" seen in the trace is the **pre-poll of the next transaction**.
- When `bridge+0x160 != 0`, polling is skipped. Path B then appends `n` dummy `SET_COEF_INDEX` verbs (`cad<<28 | 0x2050000`) as a timed wait:
  `n = (bytes*9 + 10 + div) / div`, where `div` = 5/8/16/32 for clock 1/2/3/4, plus 3 for clock 1. Who sets `+0x160` is **unknown**.
- **Bit 14 is host-writable.** `FUN_0004c64c` waits up to 10× for bit 14 to clear (with `FUN_00012fb0(dev,2)` between reads), then **sets** it
  (`FUN_001ed488(dev, ctrl, 0x4000, 0xffffbfff)`). `FUN_0004c75c` clears it again (`value 0, mask 0xffffbfff`). Both bracket the
  `FUN_000bdbb4` "SmartAmpInitTime" firmware burst (records `0xfd` = burst, `0xfe` = delay). So bit 14 doubles as a software
  "bridge held" flag (code-only).
- Implication: the Windows driver can read stale data when it catches the `0xb034` "start set, BUSY not yet set" state that ALC274-COEF-VERBS.md
  reports. The documented Windows behaviour is BUSY-only. Our start-bit check is stricter than Windows, not weaker.

COEF access helpers (string-anchored): `FUN_001ed488(dev, idx, value, mask, cachemode)` logs
`coefIndex=%02X,Data=%04X,setData=%04X,dataMask=%04X`. `mask == 0` is a plain write, otherwise it does `old & mask | value`. Verbs go to NID 0x20:
`0x5xxxx` set index, `0x4xxxx` set value (`cad<<28 | 0x2050000 | idx`, `cad<<28 | 0x2040000 | val` in path B). `FUN_001ed71c` reads
COEFs (WPP #0x29).

---

## 2. Smart-amp command / event enum (`sac`, DAT event id)

There are two independent name tables with literal case constants. The `sac` value **is** the DAT directory event id:
`RtkAmp_SmartAmpCmd(mgr, sac)` calls `RtkAmp_RunEvent(mgr, slave7, sac, 0)`, and that matches `dir.event == sac`.

- `RtkAmp_EventName` @ `0x4cb0d4` returns `"e…"` (disassembly: `CMP ECX,…` → `LEA RAX,[0x5dd4xx]`, strings read from memory).
- `FUN_00047a30` returns the same names without the `e` prefix, using plain numeric `if (param_1 == 0x…)` in the decompile.

Both are **string-anchored**.

| value | name (exact) | `rtkampi` const today | note |
|---|---|---|---|
| 0x00 | `eINIT` | INIT | INIT also triggers `R0_Cal_PreActionA` / `ActionA` / `ActionB` (`SmartAmpCmd` l.197-257) |
| 0x01 | `ePLAY` | PLAY | |
| 0x02 | `eSTOP` | STOP | |
| 0x03 | `ePOWERON` | POWERON | |
| 0x04 | `ePOWEROFF` | POWEROFF | |
| 0x05 | `ePAUSE_MUTE` | PAUSE_MUTE | |
| 0x06 | `eUNPAUSE_UNMUTE` | UNPAUSE_UNMUTE | |
| 0x07 | `eINIT_POST` | INIT_POST | |
| 0x08 | `eForcePOWEROFF` | FORCE_POWEROFF | |
| 0x09 | `eForceRestore` | FORCE_RESTORE | |
| 0x0a | `eVol_MUTE` | VOL_MUTE | |
| 0x0b | `eVol_UNMUTE` | VOL_UNMUTE | |
| 0x0c | `eUNINSTALL` | UNINSTALL | |
| 0x0d | `eR0_Cal_ActionA` | R0_CAL_A | |
| 0x0e | `eR0_Cal_ActionB` | R0_CAL_B | |
| 0x0f | `eR0_Cal_PreActionA` | R0_CAL_PRE_A | |
| 0x10 | `eProtection_On` | PROTECTION_ON | after the section: `FUN_004cda90(mgr)` |
| 0x11 | `eProtection_Off` | PROTECTION_OFF | same |
| 0x12 | `SACmdCount` | – | only in `FUN_00047a30` (sentinel) |
| 0x13 | `SACmdINVALID` | – | only in `FUN_00047a30` |
| 0x1000 | `eBasicMode` | BASIC_MODE | |
| 0x1001 | `eAdvanceMode` | ADVANCE_MODE | **confirmed** (was inferred) |
| 0x1002 | **`eAMP_EXTRAINFO`** | R0_LIMITS | **rename**: the section carries op 0x80, read by `FUN_004cb2e8`, which scans `dir.event == 0x1002` |
| 0x1003 | `eBasicMode_96k` | – | `RtkAmp_GetModeEvent` @ `0x4ca9e0`: rate 88200/96000 |
| 0x1004 | `eAdvanceMode_96k` | – | |
| 0x1005 | `eBasicMode_192k` | – | rate 176400/192000 |
| 0x1006 | `eAdvanceMode_192k` | – | |
| 0x1010 | `eBasicMode_Type1` | – | Ghidra's enum shows it as `BASIC_MODE|PROTECTION_ON` (artefact) |
| 0x1011 | `eAdvanceMode_Type1` | – | |
| 0x1012 | `eBasicMode_Type2` | BASIC_MODE_TYPE2 | confirmed |
| 0x1013 | `eAdvanceMode_Type2` | – | |
| 0x1014 | `eBasicMode_Type3` | – | |
| 0x1015 | `eAdvanceMode_Type3` | – | |
| 0x1020 | `eRotateMode_0d` | – | |
| 0x1021 | `eRotateMode_90d` | – | |
| 0x1022 | `eRotateMode_180d` | – | |
| 0x1023 | `eRotateMode_270d` | – | |
| 0x1100 | `eAMP_GlobalINFO` | AMP_GLOBAL_INFO | |
| other | `unknown_cmd` / `Unkown` | | |

Mode selection (string-anchored via `L"Basic"/L"Advance"/L"Basic_96k"/…`): event = `0x1000 + advance_mode`. When `mgr->hires_modes` is set,
96k → `0x1003 + adv` and 192k → `0x1005 + adv`. An external handler (`dev+0x4168` vtable `+0x428`) can override this, presumably with the TypeN / Rotate ids
(code-only). Events seen in the two DATs: 0, 3, 4, 0xd, 0xe, 0x10, 0x11, 0x1000, 0x1001, 0x1002.

---

## 3. RTKAMPI script interpreter

`RtkAmp_RunEvent` @ `0x4cb9dc` dispatches on payload `u16[0]`. 0x10ec goes to `RtkAmp_ExecRtkScript` @ `0x4cbaec` (16-byte records). Anything
else goes to `RtkAmp_ExecOtherVendorScript` @ `0x4cc6d4`, which is really the **legacy `AMPI` format** with 8-byte records and a dir offset in bytes. Same logic in
`FUN_004cb2e8`. All semantics below come from the disassembly of `0x4cbaec` and are **code-only** unless a string is named.

### 3.1 Container fields

| field | meaning | evidence |
|---|---|---|
| hdr `u16 @0` | 0x10ec = modern | `FUN_004cb2e8`: `if (*psVar2 == 0x10ec)` |
| hdr `u16 @4` | amp type. **Only `0x1011` and `0x1308` get R0 handling**: preload `RSA%01x_R0_%ws` into the R0 globals, gate CAL_A/B, op 0x13 T0, op 0x15 OCP polarity. **RT1316 (0x1316) scripts skip all of it** | `CMP word ptr [R15+0x4],0x1011` / `0x1308` |
| hdr `u8 @0xb` | dir entry count | `MOVZX EDX, byte ptr [R15+0xb]` |
| dir `u8 @0` | **slave selector**: 0 = every amp, otherwise `sel >> 1 == slave7` (8-bit I2C address). DATs use 0, 0x20, 0x24 and 0x26 | `SHR AL,1; CMP AL,R12B` |
| dir `u8 @1` | **not read** by either interpreter or by `FUN_004cb2e8`. It is 0 in all 2,778 entries of both DATs | absence of any access |
| dir `u16 @2` | section start as a record index (×16 from payload start). Legacy uses a byte offset | `MOVZX EBP, word [RBX+2]; SHL RBP,4` |
| dir `u32 @4` | event id (§2) | `CMP [RBX+4], R8D` |
| section `u8 op` | must be 6, otherwise the section is rejected (WPP 0x67). The record list ends at op 7 | |
| section flags (`op_word & 0xff00`) | **0x100**: dispatch uses the opcode of the last executed record (`CMOVNZ EAX,[RSP+0x60]`). Ops 4/5 do anything only with this bit set. **0x200**: skip the record when `mgr+0x178 == 0`. **0x400**: skip when `mgr+0x178 != 0`. **0x800**: skip when `FUN_004cf344(dev) != 0`. The flags apply to every record of the section | `BT CX,0x9/0xa/0xb`. `mgr+0x178` = "render stream active", set in `FUN_004cce00` from a port query (`FUN_004cca04` pins 0, 0x12 → bit0; 0xc-0xd → bit6; plus bit15) |
| record `u32 @0xc` cond | `(cond & 3) && !(mgr+0xb8 & 3)` → skip. `(cond & 4) && !(mgr+0xb8 & 4)` → skip. `mgr+0xb8` = 3 by default, 4 for 0x1305/0x1006 amps with ≥2 channels (reg 0x7a) | `TEST AL,0x3; TEST byte [RSI+0xb8],0x3` |

DAT reality check (`audio/data/RTAIODAT*.DAT`, scanned for modern payloads): every section flag byte is 0, every dir byte 1 is 0, and every cond is 0.
The 9782 DAT contains ops **0x16, 0x18, 0x1a and 0x1b**, which this 9334 driver does not know. The default case is `JNZ 0x4cbb2d` (return), so **an unknown op aborts the rest of
the section** in 9334.

### 3.2 Opcodes (modern, `ExecRtkScript`)

The slave is `slave7` (`DL`). The amp write is `FUN_004cb824(mgr, slave, (ushort)reg, val)` → `RtkI2C_Write(..., mgr+0x268, mgr+0x26c, ...)`, and the
read is `FUN_004cba2c(mgr, slave, (ushort)reg, &out)`. `PFX` = the global `DAT_001dc520`, last formatted as `RSA%01x_R0_%ws` (e.g. `RSA0_R0_L`). It is only
refreshed in the R0-cal pre-block for amp types 0x1011/0x1308.

| op | rtkampi name today | semantics found | evidence | confidence |
|---|---|---|---|---|
| 1 | Write | `write(reg16, val)` | `MOV R9D,[RBP+8]` → `MOVZX R8D,[RBP+4]` → `CALL 0x4cb824` | code-only |
| 2 | PagedWrite | **indirect write: `write(0x6a, reg)`, then `write(0x6c, val)`**, same as legacy op 2. Rename to IndirectWrite | `MOV R8W,0x6a; R9D=[RBP+4]; CALL 0x4cb824; R8W=0x6c; R9D=[RBP+8]` | code-only |
| 3 | DelayMs | `KeDelayExecutionThread(-10000*reg)`, unit **ms** confirmed. `val` ignored | `FUN_00012d08`: `local_res10[0] = (longlong)(param_1 * -10000)` | code-only (unit exact) |
| 4 | WriteVar | only with section flag 0x100: `write(prev.reg, prev.val)`. Current reg/val are only logged (WPP 99) | `R8W=[RSP+0x64], R9D=[RSP+0x68]` → `FUN_004cb8f8` | code-only, odd. Never exercised by real DATs |
| 5 | WriteVarPaged | only with flag 0x100: `write(0x6a, prev.reg)`, then `write(0x6c, prev.val)` | same | code-only |
| 0xa | Read | `read(reg)` → **R0 high word global `DAT_001dc4e0`** | `LEA R9,[0x1dc4e0]` | code-only |
| 0xb | Read | `read(reg)` → **R0 low word global `DAT_001dc4e4`** | `LEA R9,[0x1dc4e4]` | code-only |
| 0xc | ReadLog | `read(reg)` → registry `PFX_VBatteryVoltage` | fmt @`0x5dd790` = `L"%ws_VBatteryVoltage"` | **string-anchored** |
| 0xd | ReadLog | `read(reg)` → registry `PFX_ClockDetect` | fmt @`0x5dd7e0` = `L"%ws_ClockDetect"` | **string-anchored** |
| 0xe | R0Calibrate | `R0 = e0<<16 | e4`, `ohmX10 = (2^24 / R0) * 10` (`pow(2.0,24.0)`). Limits come from event 0x1002 op 0x80 (default 0x19..0x37, i.e. 2.5..5.5 Ω). Writes `RSA%01x_R0_%ws` (zeroed if out of range), `…_ohmX10`, `…_LowerLimitOhm`, `…_UpperLimitOhm`. Sets `mgr+0x50` = cal OK | strings @`0x5d1150`, `0x5d1120`, `0x5dcc80`, `0x5dccc0` | **string-anchored** |
| 0xf | ReadLogTagged | `read(reg)` → registry `PFX_#%04x` with tag = `val` | fmt @`0x5dd7c0` = `L"%ws_#%04x"` | **string-anchored** |
| 0x10 | CodecGpio | `FUN_00444ea8(dev+0x45a8 or override, val & 0xf, (val & 0xf0) != 0, 0)`: codec GPIO/EAPD switch, index = low nibble, on = high nibble != 0 | `AND EDX,0xf`; `TEST EDX,0xf0; SETA` | code-only |
| 0x11 | WriteIfR0 | if `e0 != 0`: `write(reg, e0)` (**R0 high word**) | `MOV R9D,[0x1dc4e0]` | code-only |
| 0x12 | WriteIfR0 | if `e0 != 0`: `write(reg, e4)` (**R0 low word**) | `MOV R9D,[0x1dc4e4]` | code-only |
| 0x13 | T0Check | type 0x1011 only: reg-read `PFX_T0`. If ≤ 100, `write(reg, T0*4)` | fmt @`0x5dd820` = `L"%ws_T0"`; `CMP R9D,0x64; SHL R9D,2` | string-anchored |
| 0x14 | ReadIcVersion | `read(reg)` → `RSA_ICVer` (driver key and `HKLM\Software\Realtek\SpkProtection`) | @`0x5dd800` = `L"RSA_ICVer"` | **string-anchored** |
| 0x15 | ReadOcp | `read(reg)`. `PFX_OCP` = (type 0x1011) ? `!(v >> 4 & 1)` : 0. `PFX_OCP_Value` = raw | @`0x5dd830` `L"%ws_OCP"`, @`0x5dd840` `L"%ws_OCP_Value"` | **string-anchored** |
| 0x80 | R0Limits | not executed (default case aborts). Read by `FUN_004cb2e8`: `reg` bytes = `[lowL, upL, lowR, upR]` in ohm×10, and `0xff` means no limit | `*param_4 = local_resa & 0xff; … >> 8; >> 0x10; >> 0x18` | code-only |

For legacy (`ExecOtherVendorScript`): op 1 = `FUN_0004cab8(slave, (u8)rec[2], u16 rec[4])`. Op 2 = `0x6a ← a`, `0x6c ← b`. Op 3 = delay. Ops 4/5 are flag-gated
like the modern ones. Other ops return 0.

---

## 4. Per-amp registry values

Keys live in the driver key `…\Services\Realtek\Audio\RTKAMPInfo` (`RtkAmp_RegWriteDword`), and many are mirrored to `HKLM\Software\Realtek\SpkProtection`.
`%01x` = amp index (`slave_idx >> 1` for 0x1011), `%ws` = `L` (@`0x5d1100`) or `R` (@`0x5d1110`).

| name (exact) | source register / computation | family | function | confidence |
|---|---|---|---|---|
| `RSA%01x_R0_%ws` | **RT1011**: `R0 = rd(0x1560) << 16 | rd(0x1562)` (16-bit addr, 16-bit data) after a cal sequence (0x1009, 0x4, 0xa, …, 0x300 = 0x3f1d, 3 s wait). **RTKAMPI**: e0/e4 from ops 0xa/0xb. **Legacy RT1305/1308**: `(AMP_55 << 16 | AMP_56)`. **UEFI**: `0xa000000 / ohmX10` (`UEFI_VAR_R0`, `UEFI_FT_UefiVar_H/L`) | 1011, RTKAMPI, 1305/1308 | `FUN_004d1e2c`, ExecRtkScript 0xe, `FUN_004d0ff4`, `FUN_004ca3e8` | string-anchored. Register numbers code-only (they match Linux `rt1011.h` 0x1560/0x1562, from memory) |
| `RSA%01x_R0_%ws_ohmX10` | 1011/RTKAMPI: `2^24*10 / R0`. Legacy: `R0 / 2^25 * 10` | | same | string-anchored formula; scale code-only |
| `RSA%01x_R0_%ws_LowerLimitOhm` / `_UpperLimitOhm` | event 0x1002 op 0x80 bytes, default 0x19/0x37 | all | `FUN_004cb2e8` | string-anchored |
| `RSA%01x_R0_%ws_VBatteryVoltage` | RT1011: `rd(0x31f)` (`799`). RTKAMPI: op 0xc register | 1011 / script | `FUN_004d1e2c` l.218 | string-anchored |
| `RSA%01x_R0_%ws_ClockDetect` | RT1011: `rd(0x20)`. RTKAMPI: op 0xd register | 1011 / script | `FUN_004d1e2c` l.226 | string-anchored |
| `RSA%01x_R0_%ws_T0` | UEFI record byte (written). Read back by op 0x13 → `write(reg, T0*4)` | UEFI / 1011 | `FUN_004ca3e8` l.236 | string-anchored |
| `RSA%01x_R0_%ws_OCP` | op 0x15 register bit 4 inverted (type 0x1011), else 0 | script | ExecRtkScript | string-anchored |
| `RSA%01x_R0_%ws_SlaveAddress` | `local_320` = the amp's `slave7` from the scan | all | `RtkAmp_ScanAndLoad` l.688/693 | string-anchored |
| `RSA%01x_AmpType` | script header `u16 @4` | all | ScanAndLoad l.696 | string-anchored |
| `RSA%01x_%ws_AMP_55` / `_AMP_56` | legacy indirect regs: `wr(0x6a, 0x55)` → `rd16(0x6c)`, `wr(0x6a, 0x56)` → `rd16(0x6c)`, after `wr(0x51, 0x909)`, `wr(0x52, 0x40b0)`, `wr(0x18, 0x219)`, 2 s wait | RT1305/1308 (1-byte addr, 2-byte data) | `FUN_004d0ff4` (caller `FUN_004cf3e0`) | string-anchored |
| `RSA%01x_%ws_AMP_4E` / `_AMP_4F` | `X = 2^49 / R0` (`|((1/(R0/2^25))*2^25)/2|`): 4E = `X >> 16`, 4F = `X & 0xffff`. Written back as indirect `0x6a ← 0x4e` (L) / `0xfe` (R), `0x6c ← hi` (R: `| 0xf800`), then `0x4f` / `0xfd` ← lo | RT1305/1308 | same | string-anchored. Write-back addresses code-only |
| `Check_R0L_ohmx10` (`Cur_` prefix variant), `R0_L_MSB` / `R0_L_LSB`, `LchR0ForSST` (and the R counterparts) | `R0 >> 16` / `R0 & 0xffff` / `2^24*10 / R0`, with R0 from `FUN_004cb2e8`-limited input. `Cur_` is used when `mgr+0x18 != 0` | "SST" (Intel DSP) path | `FUN_004c7968`, `FUN_004bf5a4` | string-anchored. R0 source not traced |
| `KR0BYDAT` | `RTKAMPInfo\KR0BYDAT` DWORD read in ScanAndLoad: "calibrate R0 by DAT script". Sets `mgr->r0_cal_enabled = 1` just before the read (exact gating not traced) | – | `0x4c8398` l.375 | string-anchored key; semantics code-only |
| `R0_ForceKOneTime` | if `dev[0x4240] & 4` and the value is absent: write 1, run `FUN_004bf5a4` and `FUN_004eb9d4` (forced one-time R0 cal) | – | `0x4c8398` l.948 | string-anchored |
| `R0_FROM_WMI` | `SpkProtection\R0_FROM_WMI`: skips copying RSA keys when set | – | `FUN_004cce00` | string-anchored |
| `CalibrationDataL` / `CalibrationDataR` | `FUN_0002d838` (registry names only; not traced) | **unknown** | | |
| `Count_DrvScannedAmps` / `Count_DrvScannedSpeakers` | scan results | all | ScanAndLoad | string-anchored |

Amp scan summary, `RtkAmp_ScanAndLoad` @ `0x4c8398` (string-anchored only by the WPP/registry names; register values code-only):
- Slaves 0x10..0x13 are read through legacy `FUN_0004cb80`, regs **0x7c / 0x70**. `0x10ec` there gives type 0x1308/0x1305 (slaves 0x10-0x11) or 0x1006 (0x12-0x13). Reg 0x7a ≥ 2 means 2 channels.
- Slaves 0x38..0x3b: `rd(0x7c)` with 2/2 widths. `0x10ec` there gives **type 0x1011**.
- Slaves 0x10..0x13 again when `mgr+0x1b8` is set and nothing has been found yet: `rd(0xc170)` 4/2. `0x10ec` there gives `amp_type = rd(0xc172)` (e.g. 0x1316), with widths 3/1 for writes.

---

## 5. Other names next to literal registers / COEFs

| name (exact) | value | where | evidence | confidence |
|---|---|---|---|---|
| `I2S CLK Enabled` / `I2S CLK Disabled` | `cad<<28 | NID(mgr+0x104)<<20 | 0x70720` / `0x70700` = **SET_PIN_WIDGET_CONTROL 0x20 / 0x00** on a pin NID from `mgr+0x104`. Also `FUN_004444e8/004443d0(…, 8)` and `FUN_002135dc(…, 1/0)` | `FUN_004de2a4` (inside `>>>>>DoPowerSavingWithI2SClk CurrnetMain=%d …`) l.285/315 | string printed right after the verb | **string-anchored** |
| `Coef03` | ALC COEF **0x03**: bit 10 cleared via RMW (`mask 0xfffffbff`) for main output; bit 9 tested for secondary. Same function also RMWs COEF 0x33/0x35/0x3b bit 1 | `FUN_0059dea4` (`eIntelPowerSaving{Main,Secondary}OutputDevRunState,Coef03=%04X`) | `FUN_001ed71c(dev,3,…)`, then the printf | string-anchored (index). Bit meaning **unknown** |
| `Coef15(%duA)` | coefex **NID 0x58 index 0x15**, read after `58[00] = 0xf888` and a poll of `58[00]` b15 (`DRE chk 58[00] cnt=%d`) | `FUN_000bf96c` l.660-680, `FUN_001109b4` | `FUN_001eddc8(dev,0x58,0x15,…)` | string-anchored |
| `N58Coef09/15/18` | coefex NID 0x58 idx 0x09/0x15/0x18 (`DoCalibration,N58Coef09=%04X,…`) | `FUN_005a489c` | printf | string-anchored (indices from name) |
| `InitCoef%02x` | table loop of 0x11 COEF writes (`FUN_001ed488(dev, idx[i], val[i], 0)`), e.g. values 0x3d90, 0xa67a, 0x201b, 0x5060, 0xa050, 0x2a96, 0xd289 | `FUN_005913f8` l.2515 | | table values code-only |
| `I2SoutJDHiddenIndex` / `I2SoutJDHiddenDefault` | COEF index at `obj+0x5ac`, default value at `obj+0xb7*4`, marked uncached; logged by `CWhDePop:` | `FUN_005913f8` l.2711 | | string-anchored. Values per-SKU (not literal) |
| `IOCTL_AMP_SET_CHANNEL_MAPPING` / `_SET_SPEAKER_MUTE` / `_HANDLE_INTERRUPT` | **0x22044c / 0x220450 / 0x220480** | `FUN_004f13fc` name table (with `IOCTL_DSP_*` 0x220410..0x220448) | `if (param_1 == 0x22044c) return "IOCTL_AMP_SET_CHANNEL_MAPPING"` | **string-anchored** |
| `bI2SbyStream`, `ForceConfigI2SOut` | registry DWORD names | `FUN_004dcd54` l.591/752 | | name only, use **unknown** |
| `SmartAmpInitTime` | registry value under `Settings`, timing of the `FUN_000bdbb4` firmware burst (bit-14 hold, §1.3) | `FUN_000bdbb4` | | string-anchored name; semantics code-only |
| RT1011 cal sequence | regs 0x1009 (0x740f, 0x770f), 0x4, 0xa, 0xc, 0x110, 0x104, 0x108, 0x322, 0x326, 0x32d, 0x10e, 0x32e, 0x1300, 0x324, 0x316, 0x313, 0x50c, 0x516, 0x510, 0x512, 0x300; restore 0x4 = 0xa000, 0xa = 0x802 | `FUN_004d1e2c` | literal `FUN_004cb824(…)` lines | code-only (no names) |
| Legacy R0 sequence | regs 0x3a, 0x60 (`0xc273` / `0xe273`, mask 0xf3ff), 0x50, 0x51 = 0x909, 0x52 = 0x40b0, 0x18 = 0x219, indirect 0x50/0x51/0x52/0x5d (0x5d ← 0x9142) | `FUN_004d0ff4` | literal | code-only |

No literal 0xc000-0xdfff RT1316 register appears in RtkAmp code except the ID scan `0xc170` / `0xc172`. Every RT1316 write comes from the DAT.
I did not find 0x3004/0x3005 or 0xf0xx near amp code (grep of the `refs:` lines was not exhaustive).

## 6. Corrections for existing models

1. `rtkampi::Event::R0_LIMITS (0x1002)`: the official name is **`eAMP_EXTRAINFO`**. Add 0x1003-0x1006, 0x1010-0x1015, 0x1020-0x1023, 0x12/0x13 (string-anchored).
2. `OpKind::PagedWrite (op 2)` is the same indirect `0x6a/0x6c` write as legacy op 2. Ops 0xa/0xb load the R0 hi/lo globals, and ops 0x11/0x12 write them back
   (0x11 = hi, 0x12 = lo). Op 0xc = VBatteryVoltage and op 0xd = ClockDetect (string-anchored). DelayMs is in ms.
3. Script register addresses are passed as `ushort`, so they are 16-bit in practice.
4. Dir byte 1 is never read. Section flag bits 0x200/0x400 = stream-active gating, 0x800 = external gate, 0x100 = previous-op mode. The cond mask
   bits 0-1 / 2 are matched against `mgr+0xb8` (3 or 4).
5. `hda-bridge`: Windows polls only BUSY (b14), up to 50×, before each transaction (and after, for reads). It never checks the start bit. b14 is also
   host-settable as a hold flag.
6. ALC274-COEF-VERBS.md §2.2: `0xb035` (slaves 0x38-0x3b, reg 0x7c) is the **RT1011** probe, not RT1308.
