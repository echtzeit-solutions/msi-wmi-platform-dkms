# RTKVHD64.sys 6.0.9334.1: hardware-write chokepoints, call paths and write inventory

Read-only research on the Ghidra program `/audio/RTKVHD64.sys` (Ghidra server repository `firmware-shared`, image base 0x10000,
addresses as Ghidra shows them). Nothing was written to hardware. Companion files:

- `RTKVHD64-WRITE-PATHS.tsv`: one row per function that can reach a hardware write (2552 rows). Columns:
  which chokepoints it reaches, distance to the verb send, direct callers, root flag, root family and
  registration, SKU classification, WPP-executed flag, and the literal write arguments at its call sites.
- `../ghidra/RtkAmpLabels.java`, section "2026-10-13 write-path pass": 109 renames and 41 plate notes, applied
  and saved.
- Builds on `RTKVHD64-NAMES.md`, `ALC274-COEF-VERBS.md`, `RT1316-RE-CORROBORATION.md`, `../WINDOWS-TRACE.md` and
  `../VI-SENSE.md`. Those documents are not repeated here.

Evidence tags as in the label script, plus: **[api-anchored]** = the role is fixed by the WDK, PortCls or ETW API the
function is registered with or emits; **[trace-confirmed]** = the boot trace shows the write;
**[sibling]** = another customization class prints the method name from the same vtable slot.

The trace is `winout3/boot3.txt`: WPP verb stream, 3012 verbs plus COEF, amp and stream records. The capture runs for
about 3640 s with 13 D3 and 13 D0 notifications and 70 stream-state changes. WPP verb records end at 1935 s, so they
cover 9 D3/D0 cycles. It was re-decoded with `rtk etl --etw-verbs --raw-bridge` to add the ETW
`VerbTransfer` stream: 4224 events, one per transfer batch.

---

## 0. Summary

| | |
|---|---|
| Write chokepoints | (a) `Hda_TransferVerbs` 0x16e48: the only `HDAUDIO_BUS_INTERFACE.TransferCodecVerbs` call. Every hardware write goes through it. (b) `Hda_CoefUpdate` 0x1ed488 (NID 0x20) and `Hda_CoefExUpdate` 0x1edacc (any NID). (c) `RtkI2C_Write` 0x4b748, plus `RtkI2C_HoldBridge`/`ReleaseBridge`/`SetSlaveCached`. (d) `RtkAmp_AmpWrite` 0x4cb824 / `RtkAmp_AmpWriteEx` 0x4cb8f8, legacy `RtkI2C_LegacyWrite` 0x4cab8, `RtkI2C_WriteI2CLogged` 0x346c98 |
| Functions that reach a write | 2552 of 5530. COEF: 2143, bridge: 1448, amp register: 250 |
| Roots (no direct caller) | 1464: 1303 vtable slots in 159 vtables (2 of them also registered in code), 137 callbacks registered only in code, 24 unreferenced (called through computed pointers) |
| Roots live on 1462:131e | 264 (upper bound): AzX codec object 22, AzCMSI 28, AzCALC274 20, generic/PortCls/power/stream 141, callbacks 55. Another 20 belong to CWhDePop, which this boot did not create. The other 1074 roots belong to the 56 other customization classes and 26 other codec-chip classes |
| SSID gating | **Correction (2026-10-13, regmap/static/ALC274-COEF-REACHABLE.md):** seven 16-bit device-ID tables in `AzCMSI_ReadMsiInfo` (c23/28eaf4.c:3800-4347) do contain 0x131e; the earlier search looked for 32-bit values. They only set policy flags (e.g. dev+0x41b4 b0, dev+0x4294 = 0x192) and write no COEF; the big SSID switch falls to its default branch. Original text: No code compares against 0x131e. The SSID resolves to customer 8 (`AzCMSI`), project 0x81, through the vendor-wide record in `g_RtkCustomerSsidTable`. Every SSID-device-specific branch of AzCMSI is therefore off on this machine |
| Trace cross-check | All 150 distinct written (NID, verb, payload) triples, both COEF 0x10 values, all bridge COEF writes and all 44 distinct RT1316 register writes map to a chokepoint, a helper and a trigger (§6). Six verb groups are mapped only to helper level, without the emitting function |
| Writes on this SKU that Linux does not issue | Codec "reset" `0x0517ff00`; COEF-EAPD mode (COEF 0x10 b15 set, b14 toggled at D0/D3/stream); AFG GPIO restore; the per-render V/I loopback setup; RT1316 INIT/ADVANCE/PROTECTION_ON scripts and PWON/PWOF at D0/D3; plus gated paths that never ran in the trace (headset/combo-jack COEFs, AzCMSI timers, `RtkAmp_SetSilenceDetect`). See §7 |

---

## 1. Chokepoints (layer 0)

| addr | name | what it does | evidence |
|---|---|---|---|
| 0x16e48 | `Hda_TransferVerbs` | Mutex `dev+0x49b8`, then `(*(dev+0x48))->TransferCodecVerbs` (+0x20). WPP {dded930c} #0x1d per verb unless quiet. ETW 100/101/102. `VerbInfo` registry entry on error or when a transfer takes over 500 ms | api-anchored, trace-confirmed |
| 0x16bb4 | `Hda_SendVerbs(dev, n, HDAUDIO_CODEC_TRANSFER*, ?, quiet)` | 101 direct callers. Adds verbs only for codec 0x256 rev 0xb0 | code-only |
| 0x1864c | `Hda_MakeVerb(cad, nid, verb, payload)` | `(cad<<8 \| nid)<<20 + verb + payload`. Payload is range-checked (8 bits for 0x7xx/0xfxx, 16 bits otherwise) | code-only |
| 0x1ed488 | `Hda_CoefUpdate(dev, idx, val, mask, mode)` | NID 0x20 COEF write/RMW. Reads first unless cached (mode 2/3). Mode 2 skips unchanged values. Sends with **quiet = 1**: no WPP 0x1d (WPP 0x28 instead), and ETW logs only the `SET_COEF_INDEX` | string-anchored |
| 0x1edacc | `Hda_CoefExUpdate(dev, nid, idx, val, mask, …)` | Coefex RMW on any NID; NID 0x20 goes to `Hda_CoefUpdate`. Override tables at 0x196110/0x196180 when `dev+0x422c` b15 is set | string-anchored (`NodeId=%02X,coefIndex=…`) |
| 0x4b748 | `RtkI2C_Write` | Bridge transaction through COEFs 0x24-0x29 (`RTKVHD64-NAMES.md` §1) | code-only, trace-confirmed |
| 0x4c64c / 0x4c75c / 0x4c704 | `RtkI2C_HoldBridge` / `ReleaseBridge` / `SetSlaveCached` | ctrl b14 hold flag; slave COEF only on change | code-only |
| 0x4cb824 / 0x4cb8f8 | `RtkAmp_AmpWrite` / `AmpWriteEx` | Amp register write `(mgr, slave7, reg16, val)` → `RtkI2C_Write`, widths 3/1 for the RT1316 | code-only, trace-confirmed |
| 0x4cab8, 0x346c98 | `RtkI2C_LegacyWrite`, `RtkI2C_WriteI2CLogged` | Legacy AMPI op 1; `WriteI2C` logger (kill-switch `DbgDisI2C`) | code / string |

There is no second bus path. `HDAUDIO_BUS_INTERFACE` slot +0x20 is referenced only in `Hda_TransferVerbs`. The other
interface slots used are +0x60 (GetWallClockRegister), +0x88 (GetResourceInformation: CAD) and +0x70
(RegisterEventCallback → `Hda_UnsolEventCallback` 0x1d6c0). DMA-engine calls (`AzX_DmaSetState`) are not codec writes.

## 2. Helper layer (layers 1-2, collapsed in the trees)

| addr | name | verbs it emits | direct callers / call sites |
|---|---|---|---|
| 0x18690 | `Hda_SendRawVerb(dev, word)` | Any pre-built word. Skipped while `dev+0x49fc` (D3 transition) is set | 49 / 7971. 7348 of the call sites are in `FUN_0055d0b0`, a 202 KB bulk table of another codec |
| 0x11cd8 | `Hda_NodeVerb(fg, verb, nid, payload)` | Any. `SET_STREAMID` is bracketed by `codecobj+0xc00` vt +0x330/+0x338 | 210 sites |
| 0x11c98 | `Hda_NodeVerbRaw` | GET_PARAM and similar | 3 |
| 0x11e04, 0x1eb868 | `Hda_SendVerbsVirtual`, `Hda_VirtualNodeVerbs` | Emulated nodes (bit 27, NIDs 0x22/0x23 when enabled) are answered from tables or by the chip object. Not active for 0x274 | 5 / 1 |
| 0x20cb44 | `Hda_NodeSendVerbFiltered(node, verb, payload, force)` | Node-flag filter, PINCTL quirks (IN_EN 0x20; HP 0xc0 when `dev+0x41e4`) | 54 / 304 |
| 0x20e660 | `Hda_NodeSetAmpGainMute(node, dir, ch, idx, gain, mute, mode, …)` | `SET_AMP_GAIN_MUTE` with cache and step scaling. AzX vt +0x350 hook; NID 0x21 GPIO2 bracket; NID 0x17 render hook | 553 / 1960 |
| 0x21397c | `Hda_NodeMuteAllAmps` | Payload `(idx<<8)\|0x6080` per input (= 0x7080) and 0xb080 for the output | 1 |
| 0x1ea1d8 | `Hda_NodeSetPowerState(node, D1..4, force)` | `GET_POWER`, then `SET_POWER` = `(old & 0xf0) \| PS-Set`. That is why the trace shows 0x30 for a D3→D0 write | 99 / 176 |
| 0x210dcc, 0x20fb9c, 0x20f3f4, 0x2102c4, 0x20e3ac | `Hda_SetPinWidgetControl`, `Hda_SetChannelStreamId`, `Hda_SetStreamFormat`, `Hda_SetConnectSel`, `Hda_SetAmpGainMute` | PINCTL, STREAMID (+power), FORMAT, CONNECT_SEL, AMP | 604, 147, 25, 24, 44 |
| 0x211c8c | `Hda_NodeRestoreState` | Rewrites one node from its shadow: power, PINCTL, UNSOL, amps, CONNECT_SEL, DIGI_CONVERT 0x70d/0x70e, format, stream id | 4 |
| 0x2135dc, 0x21331c, 0x213588, 0x213860 | `Hda_SetGpioData`, `Hda_GpioSetBit`, `Hda_GpioMaskClearBit`, `Hda_GpioRestore` | AFG 0x715 / 0x716 / 0x717 | 190, 80, 2, 5 |
| 0x1ef084, 0x1ef130 | `Hda_GpioUnsolEnableBit`, `Hda_GpioUnsolSetMask` | AFG 0x719, then `SET_UNSOL` (tag \| 0x80) | 16, 2 |
| 0x444ea8 | `Hda_SetCodecGpioEapd(eapdObj, on, mode, force)` | COEF-EAPD (COEF 0x10 b14 on this SKU), else `SET_EAPD_BTL` on NID 0x14, else a callback. AzX slots 17/18 bracket it | 214 / 498 |
| 0x444880 | `Alc_GetCoefEapdDesc` | Builds the descriptor; for 0x274 it reads COEF 0x07 and 0x10, then **writes COEF 0x10 \| 0x8000** (mode bit) | 60 |
| 0x1ed820 | `Hda_CoefCacheRestore(dev, idx\|-1)` | Rewrites cached COEFs marked restorable, plus the coefex list | 3 |
| 0x12fb0 | `Hda_VerbPollDelay(dev, ms)` | GET_PARAM(AFG, 0) busy-wait | 12 |
| 0x2384e4, 0x23859c, 0x213790 | `Hda_GetPinSense`, `Hda_GetConfigDefault`, `Hda_GpioGetData` | reads only | |

Many writes do not go through `Hda_MakeVerb`. Callers build the word inline (`cad<<28 | 0x2050000 | idx` in
`RtkI2C_Write`, `0x0517ff00` in CommonInit) and hand it to `Hda_SendVerbs` or `Hda_SendRawVerb`. The inventories
therefore combine literal call arguments with verb-shaped immediates (`scalars`, see §8).

---

## 3. Roots and call trees

### 3.1 Object model: who dispatches to whom

```
PortCls / HDAUDIO bus
 ├─ AzDrv_DriverEntry 0x214c10 ─PcInitializeAdapterDriver→ AzDrv_AddDevice 0x214ac8 ─PcAddAdapterDevice→ AzDrv_StartDevice 0x2143c8
 │      └─ AzCommon_CommonInit 0x13038            (ETW CommonInitStart/End)
 │           ├─ AzX_DeviceConstructor 0x21be6c    codec object "AzX" at dev+0x4168, vtbl_AzX 0x155000 (158 slots)
 │           │    └─ chip object at AzX+0x528, chosen by codec id: 0x274 → AzCALC274_Constructor 0x5a4920 (vtbl 0x16a160)
 │           ├─ AzX_CreateCustomizedObjects 0x21ea64
 │           │    ├─ AzX_LookupCustomerBySsid 0x46534 → customer id (AzX+0xc74), project (AzX+0xc70)
 │           │    ├─ RtkCustomized at AzX+0xbf8: customer 8 → AzCMSI_Constructor 0x2a2950 (vtbl_AzCMSI 0x158ce0)
 │           │    └─ CWhDePop at AzX+0xc08 only if dev+0x42d8 b27 (vtbl 0x169980); others at +0xc00/+0xc10/+0xc20/+0xc38
 │           └─ RtkAmpMgr at AzX+0x1fa0 (RtkAmp_ScanAndLoad, vtbl_IRtkAmp 0x161e80)
 ├─ IAdapterPowerManagement object (vtbl_AzPwr 0x14d0b0, created in AzDrv_StartDevice)
 ├─ WaveRT miniport / streams (vt 0x14dc70, 0x14df68, 0x14da90)
 └─ Hda_UnsolEventCallback 0x1d6c0 (RegisterEventCallback) → work item → AzX_UnsolicitedCallback
```

**AzX slot N is a dispatcher for customization slot N.** For 105 of its 158 slots, the AzX function calls
`RtkCustomized->vt[N]` at the same offset, and for most of them also the hooks at +0xc00/+0xc08/+0xc20/+0xc38. Some
also call the chip object (`+0x528`) and the RtkAmp manager (`+0x1fa0`) (§5, table A). Slot names come from method
strings that sibling customization classes print in the same slot [sibling]. Examples: slot 27 `InitStateCustomized`
(AzCHuawei2/AzCHonor signature strings), 46 `UnsolicitedCallback`, 66 `ChangePowerManagementState` (`powerState`,
`PowerDeviceD3`), 24 `PinWidgetDeviceTypeChangeCustomized`, 137 `RtkSmartAmpCMD_Post`.

### 3.2 Root census

| root family | roots | vtables | live on 1462:131e? |
|---|---|---|---|
| Other OEM customization classes (158-slot, 56 vtables: AzCASUS, AzCLenovo*, AzCHuawei*, AzCHonor, AzCQuanta, AzCShanZhai, …) | 769 | 56 | no: customer ≠ 8 |
| Other codec chip classes (94-slot, 26 vtables) | 305 | 26 | no: codec id ≠ 0x274 |
| AzX codec object | 22 | 1 | yes |
| AzCMSI | 28 | 1 | yes (customer 8) |
| AzCALC274 | 20 | 1 | yes (codec 0x274) |
| CWhDePop | 20 | 1 | conditional; no evidence it exists on this boot (§4) |
| Generic vtables (PortCls miniports/streams, power, topology, DSP hubs, IRtkAmp, …) | 141 | 73 | counted as live (upper bound; includes AMD ACP and WOV-DSP classes that this Intel SKU never creates) |
| Code-registered callbacks | 137 (+2 that are also vtable slots) | – | 55 live (registrar on a live path) |
| Unreferenced (computed calls) | 24 | – | unknown. One of them (0xb17a8 → 0x247ee8) ran in the trace |

Registration APIs of the callback roots: `RtkTimer_Create` 0x4b6508 (83), `RtkThreadQueue_Start` 0x4b6878 (13),
`RtkWorkItem_Queue` 0x50b48 (10), `PsCreateSystemThread` (7), `IoRegisterPlugPlayNotification` (6),
`ExRegisterCallback`, `PoRequestPowerIrp`, `PoRegisterPowerSettingCallback`, `IoQueueWorkItem`, `PcAddAdapterDevice` (1 each),
and 27 pointer stores into objects (for example `AzX_DeviceConstructor` filling callback fields).

Model check: all 26 write-reaching functions that the trace proves ran (WPP call sites) fall in the live set, except
the one under the unreferenced root above.

The machine view is the TSV: `root_registration`, `root_family` and `sku_1462_131e` (active / cwhdepop-only /
unreferenced-root-path / other-oem-or-other-codec).

### 3.3 Trees that ran on this machine (generic helpers collapsed, `→` = calls, `⇒` = registers)

**Boot**
```
AzDrv_AddDevice ⇒ AzDrv_StartDevice 0x2143c8 (ROOT, PcAddAdapterDevice)
 └ AzCommon_CommonInit 0x13038
    ├ Hda_SendVerbs(word 0x0517ff00)                         "reset" to NID 0x51 (literal, l.229)
    ├ AzX_DeviceConstructor → AzCALC274_Constructor (timers ⇒ AzCALC274_DeferredTimer8000/3000)
    ├ AzX_CreateCustomizedObjects → AzCMSI_Constructor
    │    ├ AzCMSI_ReadMsiInfo (project 0x81)  ├ Alc_GetCoefEapdDesc → Hda_CoefUpdate(0x10, |0x8000)   COEF 0x10 = 0x8420
    │    └ ⇒ AzCMSI_EAPDTurnOnByTimerRoutine (RtkTimer_Create)
    ├ AzCommon_EnumerateWidgets 0x111ec → node ctors → Hda_NodeMuteAllAmps   0x02/0x03 0xb080, 0x07-0x09 0x7080
    ├ Hda_NodeSetPowerState(AFG, D0, force)                   0x01 SET_POWER 0x00; WPP {25adc35a}#0x15
    ├ AzX slot 10 AzX_HardWareInit → RtkCustomized/chip HardWareInit (all COEF blocks gated off, see §5)
    ├ AzX_InitStateCustomized(…) / AzCommon_RestoreWidgetControls → widget D0 sweep, pin and converter restore
    └ AzX_UnsolicitedCallback(0) ("RESTORE") → jack re-sense; then RtkAmp_SmartAmpCmd(INIT)
          → RtkAmp_RunEvent(eINIT) → RtkAmp_ExecRtkScript → RtkAmp_AmpWrite (39 RT1316 writes)
          → RtkAmp_SelectModeFromR0 → ADVANCE event (0xc090/0xc091/0xc012/0xc013)
```

**D3 / D0** (ETW PowerChange 10/11)
```
vtbl_AzPwr slot 5 AzPwr_PowerChangeState 0x18aa8 (ROOT, IAdapterPowerManagement)
 ├ D3: Hda_SetCodecGpioEapd(off) → COEF 0x10 b14 clear (0x8420)
 │     Hda_NodeSetPowerState(AFG, D3) → AzX_ChangePowerManagementState(pre) → RtkAmp_OnPowerState(D3, pre)
 │        → EAPD off, RtkAmp_SmartAmpCmd(POWEROFF) → RT1316 0xc09c = 0x70;   AFG SET_POWER 0x03
 └ D0: AzPwr_StartD0Restore 0x19614 ⇒ AzPwr_D0RestoreThread 0x19c44 → AzPwr_D0Restore 0x19c94 (WPP #0x26/#0x27)
        ├ AzX_InitStateCustomized(0) … AFG power (0x01 SET_POWER 0x30/0x00)
        ├ AzCommon_RestoreCodecState 0x1a128 → Hda_CoefCacheRestore, Hda_FgRestoreNodes, AzCommon_RestoreWidgetControls,
        │     Hda_GpioRestore (0x715/0x716/0x717 = 0)
        ├ AzX_InitStateCustomized(1) → RtkAmp_SmartAmpCmd(POWERON) → 0xc09c = 0x71
        ├ AzX_UnsolicitedCallback (re-sense), Hda_GpioUnsolSetMask
        └ AzX_AfterRestoreComplete; about 0.2/0.4 s later COEF 0x10 = 0x8420, then 0xc420 (EAPD on)
```

**Render stream** (ETW 200/202/204)
```
AzWaveRT_NewStream 0x205c4c (ROOT, vt 0x14dc70[6]) / AzWaveRTStream_SetFormat 0x20ba60 → Hda_SetStreamFormat(DAC 0x02, 0x0031)
AzX_UpdataStreamsState (slot 31) → RtkAmp_OnRenderStateChange → RtkAmp_ViSenseSetState(…, 3)
     ADC 0x07 SET_AMP 0x6017/0x5017, FORMAT 0x0031, SEL 0x24 = 2, PINCTL 0x18 = 0x20, STREAMID 0x07 = 0x30;
     RtkAmp_SmartAmpCmd(PLAY / STOP) (no DAT writes on this SKU); RtkAmp_WriteKsState
AzWaveRTStream_SetState 0x20ac74 (ROOT, vt 0x14df68): RUN → Hda_SetChannelStreamId(DAC 0x02, 0x30); STOP → 0x00, ADC 0x07 → 0x00
```

**Unsolicited / jack**: `Hda_UnsolEventCallback` (bus callback) → work item `FUN_001ef780` → `AzX_UnsolicitedCallback`
0x2b0b0 → `RtkCustomized` slot 46 (AzCMSI inherits a shared non-writing handler 0x5cc558), chip vt +0x2e0, jack-sense
queue (pins 0x14-0x1b) → `PinWidgetDeviceTypeChangeCustomized` (AzX/AzCMSI slot 24), `SoftwareModeComboJack`
(slot 86), chip slots 12/14/33/35/36 (headset/combo COEFs, §5). No plug event happened during the trace.

**Smart amp**: callers of `RtkAmp_SmartAmpCmd` on this SKU are `AzX_InitStateCustomized`, `AzX_AfterRestoreComplete`,
`RtkAmp_OnPowerState`, `RtkAmp_OnRenderStateChange` and `AzX_RtkSmartAmpCMD_Post`. The `sac` argument is the WPP
{72fe4ef6} #0x85 argument in the trace: 0 INIT, 1 PLAY, 2 STOP, 3 POWERON, 4 POWEROFF, 6 UNPAUSE_UNMUTE,
0x10 PROTECTION_ON. That matches `RTKVHD64-NAMES.md` §2 exactly. `RtkAmp_SetSilenceDetect` (IRtkAmp slot 0) never ran.

**Timers / threads on live paths** (55 callback roots): `AzCALC274_DeferredTimer8000/3000` (HP jack housekeeping),
`AzCMSI_EAPDTurnOnByTimerRoutine`, the RtkAmp R0/calibration timer `FUN_004d0f7c` and power-setting callback
`FUN_004ca8fc` (from `RtkAmp_ScanAndLoad`), `AzPwr_D0RestoreThread`, the PnP notification `FUN_000af1e4`, the
`ExRegisterCallback` callback `FUN_0001d558`, the `PoRequestPowerIrp` completion `FUN_00012ee8`, and 10 AzX callback
fields set in `AzX_DeviceConstructor` (`FUN_002274d0`, `FUN_004b5270`, `FUN_004b4e70`, `FUN_00227854`, …; some are
codec-id specific internally).

---

## 4. SKU gating (codec 0x274, SSID 1462:131e)

1. **Customer class.** `AzX_LookupCustomerBySsid` scans `g_RtkCustomerSsidTable` (0x196c70, 1316 records of 16 bytes
   `{type, customer, range, a, b, project}`) with the codec SSID (`dev+0x4574`) and the PCI SSID (`dev+0x456c`). There is no
   record for 0x1462131e. The type-3 vendor record 0x1462 (0x19b000) gives **customer 8 → AzCMSI, project 0x81**.
   (SSIDs that do have their own records get other projects: 0xcb, 0xec, 0x15b, …)
2. **No 0x131e anywhere.** Neither 0x131e nor 0x1462131e appears as an immediate or table value. AzCMSI's SSID-device
   switches (for example `AzCMSI_InitStateCustomized` writes COEF 0x4f = 0xa029, 0x50 = 0, 0x19 = 0x817, 0x20 = 0x2820
   only for device 0xa631) never select this machine. For project 0x81, `AzCMSI_Constructor` calls `AzCMSI_ReadMsiInfo`
   (`MSIInfo`, `MSI_guiType`, …), which sets policy bits and the WhDepop category.
3. **Chip class** by codec id (`dev+0x458c == 0x274`, pool tag '0274'): `AzCALC274`. Codec-id checks elsewhere
   (0x225, 0x256, 0x269c, 0x287, 0x298, 0x662, 0x668, 0x671, …) are off.
4. **CWhDePop** (`AzX+0xc08`) exists only when `dev+0x42d8` b27 (or `dev+0x4380` non-zero, set by `AzCMSI_ReadMsiInfo`
   for some MSI configurations). Its constructor and `HardWareInit` would write COEF 0x03/0x40/0x6b/0x90 and the
   `InitCoef%02x` table. **None of these indices appears in the ETW stream**, so CWhDePop was not created on this boot.
5. **Policy bits** (`dev+0x41a0…0x4300`, from INF/registry and the customization constructors) gate most COEF blocks.
   The trace is the lower bound on what they allow here. In the complete ETW batch stream, the only COEF indices touched
   are 0x00, 0x07, 0x10, 0x24, 0x26, 0x29, 0x2b, 0x6b and 0x82, and the only one written outside the bridge is 0x10.
6. **RT1316** paths need `RtkAmp_ScanAndLoad` to find 0x10ec/0x1316 at slave 0x10 (`mgr+0x1b8` V/I gate). That
   happens on this machine.

---

## 5. Per-path write inventory

### Table A: customization slots (AzX dispatcher → AzCMSI override → CWhDePop), literal call-site writes

`?` = not a constant at the call site. `~` = value carried in a callee-saved register across a call (likely, not proven).
"in trace" = WPP proves the AzX or AzCMSI slot function ran.

| slot (+off) | name | AzX dispatcher | AzCMSI override (writes) | CWhDePop (cond.) | in trace |
|---|---|---|---|---|---|
| 10 (+0x50) | HardWareInit | `224cb0` AzX_HardWareInit | `2a6314` AzCMSI_HardWareInit: COEF 0x21 &= ~0x8; COEF 0x23 = 0x9 (mask 0xfff4); COEF 0x08 b7:6 = 3; COEF 0x08 b12; SET_AMP; STREAMID | `599a60` CWhDePop_HardWareInit | |
| 12 (+0x60) | AfterRestoreComplete | `227288` AzX_AfterRestoreComplete | `2b30c0` AzCMSI_AfterRestoreComplete: coefex NID 0x5b idx 0x0a = 0x5200 | `59ce3c` CWhDePop_AfterRestoreComplete | |
| 17/18 (+0x88/+0x90) | Before/AfterSetEAPD | `23b44c` / `23b478` | default stub | default stub | |
| 19 (+0x98) | JDPlugChanged_Callback | default stub | `2b201c`: output amp mute | default stub | |
| 20 (+0xa0) | TimerCallBack | default stub | `2ae568`: amp, PINCTL | default stub | |
| 24 (+0xc0) | PinWidgetDeviceTypeChangeCustomized | `22c068` | `2aa590`: GPIO data = 1; EAPD on/off/mode | `595e1c` | |
| 27 (+0xd8) | InitStateCustomized | `22e6e4` AzX_InitStateCustomized: SET_POWER sweeps D0/D3; COEF 0x1a, 0x0d, 0x19, 0x04, 0x03, 0x0a, 0x0e/0x0f; coefex 0x5c/0xf; RtkAmp_ScanAndLoad / SmartAmpCmd | `2ab51c`: COEF 0x07 b5:4 = 2; SSID-specific COEF tables (not 0x131e); EAPD; GPIO | `597398` | yes |
| 31 (+0xf8) | UpdataStreamsState | `232b80` (RtkAmp_OnRenderStateChange, STREAMID) | `2af444`: EAPD on | `598704` | |
| 36 (+0x120) | ChangeMasterMuteState | `2333f0` | `2ae908`: output amp gain/mute | `59a578` | yes |
| 45 (+0x168) | TempDisFPJD | `233c48` | `2b0ba8` | `59d58c` | |
| 46 (+0x170) | UnsolicitedCallback | `02b0b0` AzX_UnsolicitedCallback | shared `5cc558` (no write) | default stub | yes |
| 51 (+0x198) | SpecificDetect | `235cf0` | `2afbb4`: amp mute | default stub | |
| 52 (+0x1a0) | OutputDevSetStatePost | `236b78` | `2b1ec4`: STREAMID | `59cab0` | |
| 66 (+0x210) | ChangePowerManagementState | `237bb0`: codec-id COEFs (0x08/0x05 for 0x269b/0x671/0x280/0x290; 0x0b/0x1a for 0x269c), PINCTL NID 0x12 when `dev+0x41a8` b12, chip +0x68, RtkAmp_OnPowerState | `2af724`: amp mute in/out, STREAMID 0xf, GPIO, EAPD on/off | `596d58` | (ran: called from Hda_NodeSetPowerState) |
| 73 (+0x248) | AfterImpdansRoutine | `23bc34` | `2b326c`: PINCTL, GPIO0 = 0 | default stub | |
| 86-88 | (Before/After)SoftwareModeComboJack | `23961c`, `239784`, `23a5c4` | stubs / `2b1b44` (no write) | `5a0050`: COEF 0x4a = 0x201b, 0x33 = 0x8420 | |
| 92 (+0x2e0) | ConstructAzPinComplexFin | `23a8a0` | `2b1674` (no write) | `59a2e0` | |
| 105 (+0x348) | AfterSetStreamId_DAC | `235fb4` | default stub | `59dc20`: COEF 0x03 b10 | |
| 124 (+0x3e0) | AfterRestoreWidgetControls | `22bf00` | `2b2960` (no write) | `59d068` | |
| 137 (+0x448) | RtkSmartAmpCMD_Post | `239d68` | default stub | `5a0340` | |

AzCMSI overrides at slots without a known name (labels add plate notes only):
23 `2acb54` (PINCTL; GPIO3 = 1); 25 `2aa1b4` (PINCTL; GPIO3); 28 `2ab008` (PINCTL ×2); 40 `2b24f0` (COEF 0x1a b3);
53 `2b25cc` (COEF 0x36 = 0x200 mask 0xecef; GPIO4 = GPIO3 = 1); 54 `2b2680` (COEF write 0x1110; GPIO4 = GPIO3 = 0);
64 `2acc28` (COEF 0x1a b12, COEF 0x1b b14, amps, PINCTL, GPIO, EAPD); 72 `2b3104` (PINCTL; GPIO0 = 1); 81 `2b1d18`;
83 `2b2498` (GPIO = 1); 96/123/157 (no literal writes).

### Table B: AzCALC274 chip object (vtbl 0x16a160, `AzX+0x528`)

| slot | function | literal writes | triggered by |
|---|---|---|---|
| 0 | `5a55d8` AzCALC274_HardWareInit | Gated blocks: COEF 0x70 b0=0, 0x35 b1:0=1, 0x6d b5:0=0x18→0x22, 0x38 b3, 0x3b 0x8008, 0x37 b4, 0x0c b10/b2 = 0, 0x30 b3/b15 (`AzX+0x227c` && obj+0x18); COEF 0x06, 0x31 b14, 0x10 b5, 0x6f 0x2000 (`dev+0x41c0` b0); COEF 0x1b b10 (`dev+0x42d8` b23); `AzCALC274_DoCalibrationN58` (coefex NID 0x58). Always: **COEF 0x6b read** | every D0 (trace: 9 reads of 0x6b, none of the gated writes) |
| 2 | `5a4b90` | COEF 0x06 = 0x220 (mask 0xfccf), COEF 0x30 0x8008 | |
| 4 | `5a88e8` | coefex NID 0x53 idx 0 b14 | |
| 6 / 8 | `5a8810` / `5a887c` | COEF 0x37 b4, 0x16 b9 / 0x37 b4, 0x20 b8 | |
| 12 | `5a66fc` | COEF 0x1b b11:10, 0x3b b15, 0x0e b8:6, 0x03 b1, 0x33 b11, 0x4a b5:4 / b8:6, 0x6b b15:12; coefex NID 0x57 idx 4 b2:0 = 1 / 4; amps, PINCTL | jack (HP/headset) |
| 14 | `5a5e1c` | pin config 0x411111f0 rewrite (0x71c-0x71f), COEF 0x6b = 0x5000 (b15:8), 0x1b b10; SET_POWER; PINCTL | eAfterMixerSetting / jack |
| 17 | `5a6fcc` | COEF 0x45 b12, 0x4a | jack |
| 33 | `5a7ac8` | Combo-jack type detection: COEF 0x45 b15:10 = 0xc4/0xd0/0xd4/0xe0/0xe4 (≫8), 0x49 b9:8, 0x4a b5:4/b8:6/b11:10/b15, 0x6b b4:3 and b15:12, 0x47 b3; coefex NID 0x57 idx 5 b14 | headset plug |
| 35 / 36 | `5a752c` / `5a7710` | coefex NID 0x57 idx 3 = 0xda3 / 0x9a3; amps; PINCTL | headset mic |
| 22, 86, 89-91 | `5a9530`, `5a8920`, `5a8990`, `5a8dc0`, `5a9118` | COEF b3 writes, COEF 0x30 writes, COEF 0x70 b0 | power / LDO |
| timers | `AzCALC274_DeferredTimer8000/3000` | HP jack housekeeping (VI-SENSE.md §9.3) | timer |

`Alc274_LDO1LDO2Ctrl` 0x5a9920 is the LDO switch that `HardWareInit` calls when `AzX+0x938` b0 is set.

### Table C: other literal COEF writes on live paths (upper bound, from the TSV)

Functions on live paths carry literal writes to 75 NID-0x20 COEF indices and 13 coefex (NID, index) pairs. Most are
codec-id or flag gated generic code: `AzX_HardWareInit` (COEF 0x19 = 0x8e11/0xae11, 0x08, 0x0b, 0x10 b10, 0x13 = 0xff,
0x07, 0x04), `AzX_InitStateCustomized`, `AzX_ChangePowerManagementState`, `AzX_DeviceDestructor` (COEF 0x0a b8, 0x0c b9;
pin config 0x411111f0 at unload), `RtkAmp_ScanAndLoad` (COEF 0x31 b14, 0x82, coefex NID 0x5a/0x5c for the alternate V/I
route), `RtkAmp_BindViAdcStreamTag` (COEF 0x8c, coefex 0x5c). The ETW batch stream shows that **only COEF 0x10**
(plus the bridge) was written during the capture.

### Table D: RT1316 registers (all from the DAT script except `RtkAmp_SetSilenceDetect`)

| trigger | path | registers (this boot) |
|---|---|---|
| INIT, end of boot (sac 0) | `RtkAmp_SmartAmpCmd(INIT)` → `RunEvent` → `ExecRtkScript` → `AmpWrite` | 0x0000 = 1, 0xc001 = 0x14, c003-c009, c730, c612, c00f = 0xf7, c00a = 0xd8, c00b = 0xb7, c60b/c60c/c605, c020-c025, c602/c603, d101, c093 = 0x80, c090 = 0x87, c091 = 0x11, c614-c617, c050-c054, c0a2 = 0x01, c09d = 0x80, c09c = 0x71 (39 writes) |
| mode after INIT | `RtkAmp_SelectModeFromR0` → ADVANCE (0x1001) | c090 = 0x87, c091 = 0x11, c012 = c013 = 0xf7 |
| 100 ms later (sac 6, then 0x10) | `SmartAmpCmd(PROTECTION_ON)` → section + `RtkAmp_WriteKsState` | c00b = 0xbf, c60e = 0x05 |
| D3 (sac 4) | `RtkAmp_OnPowerState` → `SmartAmpCmd(POWEROFF)` | c09c = 0x70 (×9 in the WPP window) |
| D0 (sac 3) | `AzPwr_D0Restore` → … → `SmartAmpCmd(POWERON)` | c09c = 0x71 (×8) |
| PLAY / STOP (1/2) | `RtkAmp_OnRenderStateChange` | no DAT section, no writes |
| never in trace | `RtkAmp_SetSilenceDetect` (IRtkAmp slot 0) | c093 = on ? 0x80 : 0, cf02 = on ? 0 : 0x10 |
| never in trace | `RtkAmp_FirmwareBurst`, R0 calibration (`R0_CAL_A/B`) | DAT has no calibration section for 1462:131e |

---

## 6. Trace cross-check

Each distinct write seen in the trace is mapped to (helper ← emitting function ← root, trigger). Evidence column:
**code** = the literal or formula is in the emitting function; **wpp** = a WPP call site of that function fires in
the same window; **time** = attributed by trigger timing only.

| traced write (count) | mapped path | trigger | evidence |
|---|---|---|---|
| NID 0x51 `0x7ff` 00 (1) | `AzCommon_CommonInit` inline word 0x0517ff00 → `Hda_SendVerbs` | boot | code (l.229), wpp |
| COEF 0x10 = 0x8420 (first, after COEF 0x07 and 0x10 reads) | `Alc_GetCoefEapdDesc` ← `AzCMSI_Constructor` ← `AzX_CreateCustomizedObjects` ← CommonInit | boot | code (0x274 branch: `\|0x8000`, plain write) |
| COEF 0x10 = 0xc420 / 0x8420 (10 / 18) | `Hda_SetCodecGpioEapd` (COEF-EAPD b14) ← `RtkAmp_OnPowerState` and `AzPwr_PowerChangeState` (off at D3); `AzCMSI_UpdataStreamsState` / `ChangePowerManagementState` / `AzX_InitStateCustomized` after D0 (on) | D3, D0, boot | code, wpp ({a2aebdd8} #0xd/#0x10) |
| Bridge COEFs 0x24/0x26/0x27/0x28/0x29 and reads of 0x2b | `RtkI2C_Write` / `RtkI2C_Read` ← `RtkAmp_AmpWrite` / `AmpRead` | see Table D | code |
| All 44 distinct RT1316 writes (Table D) | Table D | INIT, PROTECTION_ON, D0/D3 | code, wpp (#0x85 sac) |
| 0x02/0x03 SET_AMP 0xb080, 0x07-0x09 0x7080 (10 each) | `Hda_NodeMuteAllAmps` ← `Hda_FgRestoreNodes` / node creation in `AzCommon_EnumerateWidgets` | boot, every D0 | code (payload formula) |
| SET_POWER 0x00 on every widget 0x02-0x21 (boot sweep) | `Hda_NodeSetPowerState` ← `AzX_InitStateCustomized` (D0 sweep) / `Hda_NodeRestoreState` | boot | code, time |
| AFG 0x01 SET_POWER 0x00, 0x30 (D0), 0x03 (D3) | `Hda_NodeSetPowerState(AFG)` ← CommonInit (D0 force) / `AzPwr_PowerChangeState` / `AzPwr_D0Restore` | boot, D3, D0 | code, wpp ({25adc35a} #0x15, ETW 10) |
| Widget SET_POWER 0x30 (after D3) | `Hda_NodeRestoreState` (shadow restore; PS-Act echo) | D0 | code |
| AFG SET_GPIO 0x715/0x716/0x717 = 0 (8 each) | `Hda_GpioRestore` ← `AzCommon_RestoreCodecState` / `Hda_FgRestoreNodes` | D0 | code |
| Pin burst per pin: SET_POWER, PINCTL (0x12/13/14/15/16/18/1a = 0x00; 0x17/0x1e = 0x40; 0x19 = 0x21; 0x1b/0x1d/0x1f = 0x20), SET_UNSOL 0, SET_AMP 0x7000/0xb080/0xb000, 0x1b 0x7100/0x7180, CONNECT_SEL 0x15/0x16/0x17/0x1b = 0 | `Hda_NodeRestoreState` ← `AzCommon_RestoreWidgetControls` (pins first) ← `AzCommon_RestoreCodecState` / boot mixer setup | boot (7.00 s), every D0 | code (order: pins, then others), time |
| HP 0x21: CONNECT_SEL 1, PINCTL 0x40 → 0x40 → 0xc0 in 32 ms steps, then SET_AMP 0xb080 | Same restore; 0xc0 = HP-amp bit from the `Hda_NodeSendVerbFiltered` HP quirk (`dev+0x41e4`) | boot, D0 | code (helper), **emitting delay loop not pinned** |
| Converters 0x02/0x03/0x06-0x0a: FORMAT 0x0031, SET_POWER, STREAMID 0, SDI_SELECT 0, SET_AMP 0xb04f / 0x7017 | `Hda_NodeRestoreState` | boot, D0 | code |
| NID 0x0a DIGI_CONVERT_1 0x02 → 0x03, DIGI_CONVERT_2 0x00 | `Hda_NodeRestoreState` (0x70d/0x70e writes) | boot, D0 | code |
| CONNECT_SEL 0x22/0x23/0x24 = 0, 0x21 = 1 | `Hda_NodeRestoreState` | boot, D0 | code |
| SET_UNSOL 0x19 = 0x81, 0x21 = 0x82 | Jack enable after `AzX_UnsolicitedCallback(0)` "RESTORE" (pin complex jack setup) | boot, D0 | wpp ({2fa96212} #0x22), time |
| 0x03 SET_AMP 0xb057 (×4, 6.36-6.85 s) | `Hda_NodeSetAmpGainMute` ← volume/mute property path; WPP of `AzX_ChangeMasterMuteState` (slot 36) and slot 38 interleave | boot (endpoint volume restore) | time, **emitting function not pinned** |
| 0x02 SET_AMP 0xa045/0x9045/0xb045/0xa04f/0x904f/0xb04f | `Hda_NodeSetAmpGainMute` ← per-channel volume (KS volume property) | stream open / volume | time, **handler not pinned** |
| 0x02 FORMAT 0x0031, STREAMID 0x30/0x00 | `Hda_SetStreamFormat` / `Hda_SetChannelStreamId` ← `AzWaveRTStream_SetFormat` / `AzWaveRTStream_SetState` | render open/RUN/STOP | wpp (ETW 202/204) |
| ADC 0x07 SET_AMP 0x6017/0x5017/0x7017, FORMAT 0x0031, STREAMID 0x30/0x00; SEL 0x24 = 2; PINCTL 0x18 = 0x20 | `RtkAmp_ViSenseSetState` (+ `RtkAmp_BindViAdcStreamTag`) ← `RtkAmp_OnRenderStateChange` ← `AzX_UpdataStreamsState` | render start/stop | code, wpp (#0x71/#0x75), VI-SENSE.md §5 |
| 0x08/0x09 SET_AMP 0x7017, STREAMID 0 | `Hda_NodeRestoreState` | D0 | code |

**Unmapped:** none at the chokepoint/helper/trigger level. Function-level gaps (6 groups): the 0x03 `0xb057` volume
writes and the 0x02 per-channel gain writes (both reach `Hda_NodeSetAmpGainMute` from a KS property path whose handler
is not pinned); the HP `0x21` 0x40 → 0x40 → 0xc0 ladder (the helper is known, the loop that inserts the 32 ms steps is
not); the boot-time widget SET_POWER sweep (one of the `Hda_NodeSetPowerState` calls in `AzX_InitStateCustomized` or
`Hda_NodeRestoreState`; their order is not resolved); `SET_UNSOL 0x81/0x82` (jack-enable writer behind the RESTORE
re-sense not pinned); and the 0x1b input-index-1 amp writes (`0x7100/0x7180`, restore path assumed).

ETW-only batches (quiet sends that WPP did not log) add no new written (NID, verb) pair. The only new values are COEF
index selects for bridge batches (`0x26`, n = 5) and reads.

---

## 7. Writes this driver can issue on 1462:131e that our Linux driver does not

Linux side: upstream `alc269.c` ALC294-type paths plus the DKMS series (`rt1316-dkms/`; the quirk only adds the RT1316
side codec). Linux COEF activity is from `ALC274-COEF-VERBS.md` §1.4.

**Seen in the Windows trace:**

1. **`0x0517ff00`** (`SET_CODEC_RESET` to NID 0x51) at driver start. The ALC274 has no NID 0x51; GET_PARAM on it
   returns 0. The effect is unknown; it may be a no-op or a hidden vendor node.
2. **COEF-EAPD**: COEF 0x10 b15 set (0x8420), and b14 toggled with D0/D3 and around stream/restore (0xc420 / 0x8420).
   Linux clears b15 at every init (`alc_fill_eapd_coef`) and uses the pin EAPD verb. Known difference, `ALC274-COEF-VERBS.md` §1.1.
3. **AFG GPIO restore** (`0x715/0x716/0x717 = 0`) after every D0. All three are written as 0, so the values match
   Linux's defaults, but Linux sends no GPIO verbs on this machine.
4. **V/I loopback setup on every render start** (ADC 0x07 amps/format/stream, SEL 0x24 = 2, PINCTL 0x18 = 0x20) and
   teardown at stop. Linux does this only if the V/I capture path is opened (VI-SENSE.md §10).
5. **RT1316**:
   - INIT script at load (39 writes, including 0x0000 = 1, 0xc00b = 0xb7, 0xc093/0xc09d = 0x80, 0xc0a2 = 0x01).
   - ADVANCE mode (0xc012/0xc013 = 0xf7, 0xc090 = 0x87, 0xc091 = 0x11).
   - **PROTECTION_ON** (0xc00b = 0xbf, 0xc60e = 0x05).
   - PWON/PWOF on **D0/D3**.

   The DKMS driver runs the current mode sequence at probe, gates power at PCM prepare/cleanup (not at codec D0/D3),
   and defaults to Basic. Its README lists no protection-event or INIT-section support; `0x0000 = 1` and the PRON
   pair were not found in its feature list. Verify against `rtkampi` before relying on this.

**Code paths that can run on this SKU but did not run in the trace** (jack events, policy flips, timers):

6. **ALC274 headset / combo-jack COEFs** (chip slots 12/14/17/33/35/36): COEF 0x45 (0xc4xx-0xe4xx), 0x49, 0x4a
   (incl. b15 HP-JD reset), 0x6b b15:12/b4:3, 0x47, 0x1b, 0x3b, 0x0e, 0x33; coefex NID 0x57 idx 3/4/5; pin config
   rewrite to 0x411111f0. Linux runs these tables only with a headset-mode fixup, which 1462:131e does not have.
7. **AzCMSI**:
   - `HardWareInit`: COEF 0x21 b3, 0x23, 0x08; flag-gated.
   - `AfterRestoreComplete`: coefex NID 0x5b idx 0x0a = 0x5200.
   - Slots 53/54: COEF 0x36 = 0x200 mask 0xecef, GPIO3/GPIO4.
   - Slot 64: COEF 0x1a b12, 0x1b b14.
   - `EAPDTurnOnByTimerRoutine`: delayed EAPD on.

   No Linux counterpart.
8. **`AzCALC274_HardWareInit` gated blocks**: LDO/COEF 0x70, 0x35, 0x6d, 0x38, 0x3b, 0x37, 0x0c, 0x30; COEF 0x31 b14,
   0x6f = 0x2000; `DoCalibrationN58` (coefex NID 0x58 idx 0/9/0x15/0x18). Linux's `alc294_hp_init` uses NID 0x58 idx 0
   at boot, and Windows did **not** touch NID 0x58 in this trace. That difference runs the other way: Linux writes it,
   Windows did not.
9. **`RtkAmp_SetSilenceDetect`** (RT1316 0xc093/0xcf02) and the RtkAmp R0/calibration timers. The DAT has no
   calibration section for this SKU.
10. **Pin config rewrites** (`0x71c-0x71f`) at unload (`AzX_DeviceDestructor`: 0x411111f0) and in chip slot 14.

**Writes Linux issues that Windows did not** (for completeness, from `ALC274-COEF-VERBS.md` §1.4): COEF 0x6e = 0x0c25
and COEF 0x6b |= 0x18 (Windows only reads 0x6b), and the NID 0x58 depop procedure (`alc294_hp_init`).

---

## 8. Method and limits

- **Graph.** Ghidra references: call/jump edges and data references (`writepaths/edges.tsv`, `funcs.tsv`). 845
  functions were created at vtable/callback targets that Ghidra had not yet made functions (5530 functions now). Some
  vtables are adjacent without separators. A vtable base is the nearest preceding slot that code references, so a few
  bases are fragments, and multiple inheritance shows up as extra bases.
- **Literals.** For every call to 33 chokepoint/helper functions, argument registers and stack slots are resolved
  backwards: MOV/XOR/LEA chains, OR/ADD immediates, and callee-saved registers across calls (marked `~`).
  Verb-shaped immediates in direct `Hda_SendVerbs` callers are added. Extraction is heuristic. `?` entries need a
  manual decompile.
- **Live-path classification** is structural. Roots in the AzX / AzCMSI / AzCALC274 / generic vtables count as live,
  callbacks count as live when their registrar is on a live path, and constructors of other OEM/chip classes are not
  followed. Codec-id and policy-bit checks inside functions are not evaluated. Hence "upper bound", with the trace as the
  lower bound.
- **Trace.** WPP 0x1d logs every non-quiet verb. ETW 101 logs the first verb of every batch, which covers quiet COEF
  writes by index. WPP messages from the RTKVHD64 GUIDs were mapped to 1078 call sites (`writepaths/wppsites.tsv`).
  69 functions are proven to have run. No jack plug, S3/S4, volume-limit or calibration event is in the capture.
- **Scratch** (not in the repo): `~/.cache/claude-scratch/linux-msi-ms16v5/writepaths/`. Scripts are `WpDump.java`,
  `WpWpp.java`, `WpScal.java`, `WpReg.java` and `WpDec.java`; the generators are `master.py`, `lit.py`, `mkdoc.py`,
  `mklabels.py` and `skuinv.py`; plus `boot3-etw.txt` and `merged.txt` (WPP markers interleaved with writes).
