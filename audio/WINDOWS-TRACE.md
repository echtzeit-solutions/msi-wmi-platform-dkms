# Capturing a Windows codec-verb / V-I trace (RTKVHD64 6.0.9334.1)

Goal: boot Windows once, play audio on the speakers, and bring back an `.etl`
that shows (a) every HDA verb the Realtek driver sends, including COEF writes
on NID 0x20 (the RT1316 I2C bridge), and (b) when SmartAMP V/I sense
starts and stops (KSSTATE).

All findings are read-only static analysis. Evidence paths `modules/b000/...`
are relative to a Ghidra decompile export of `RTKVHD64.sys` (not published).
Addresses are Ghidra VAs (image base 0x10000, so RVA = VA - 0x10000).
The installed `Windows/System32/drivers/RTKVHD64.sys` has the same SHA-256 as
the analysed copy (`0422799a…b312a3`).

**Short answer:** RTKVHD64 has two usable tracing mechanisms. A **legacy WPP**
provider logs every verb, with its response, and every COEF read and write. A
**manifest ETW** provider logs `VerbTransfer` and `SetStreamState` (KSSTATE).
Enable both in one AutoLogger session. The verb data comes out as raw WPP
arguments with no TMF needed, because the argument layout is known from the
decompile (section 3).

## 1. Tracing mechanisms in RTKVHD64.sys

### 1.1 WPP (legacy WMI-style, `WmiTraceMessage`)

| Item | Value | Evidence |
|---|---|---|
| Init | DriverEntry `FUN_00214c10` resolves `WmiTraceMessage`/`WmiQueryTraceInformation` with `MmGetSystemRoutineAddress`, then calls `IoWMIRegistrationControl(&ctlblock, 0x80010001)` (WMIREG_FLAG_TRACE_PROVIDER, notify callback `FUN_00213aac`) | `00000000002135dc.c`/`0000000000214c10.c` l.~81-104 |
| **Control GUID** | **`{014d2cd1-ecf3-4931-a286-380b0a8e018e}`** (`.rdata` VA 0x14ce10, bytes `d12c4d01 f3ec 3149 a286380b0a8e018e`), stored as ControlGuid of the control block at 0x1dc2b8 | `0000000000214c10.c` (`_DAT_001dc2c0 = &DAT_0014ce10`) |
| Control block | `WPP_GLOBAL_Control` = `PTR_LOOP_001dc0b0`. `+0x18` logger handle, `+0x29` level, `+0x2c` flags byte | every trace site |
| Message flags | `0x2b` = SEQUENCE \| GUID \| TIMESTAMP \| SYSTEMINFO | wrappers `FUN_00012b14`/`FUN_00012a48` (`0000000000012acc.c`), `FUN_0002bb48` |
| Sites | 1253 `(msgno, &msgGUID)` call sites, all unique pairs, 38 distinct message GUIDs (one per source file) | grep `+ 0x18),0x..,&DAT_` |
| Flags used | `0x04` (3 sites: verb/COEF), `0x10`, `0x20` (about 1050 sites, general), `0x40`, `0x80` | grep `[0x2c] & N` |
| Levels used | almost all `3 < level` (needs ≥4); **verb/COEF sites need `4 < level` (≥5 = VERBOSE)** | same |

Verb-related WPP messages (message GUID **`{dded930c-94d8-fb68-601c-bc62a7c74514}`**, VA 0x14cdc0):

| Msg # | Where | Gate | Payload (in order, LE) |
|---|---|---|---|
| **0x1d** | `FUN_00016e48` (the only `TransferCodecVerbs` call site), one record **per verb** | flag 0x04, level ≥5, `param_5 == 0` | `u32 index_in_batch, u32 Command, u64 Response (HDAUDIO_CODEC_RESPONSE incl. IsValid etc.), u32 DrvPower (D-state), u32 OriCmd, u32 time_us, u32 NTSTATUS` (32 bytes). Disasm 0x170a0-0x170f1, call `0x12b14` |
| **0x28** | `FUN_001ed488` = **COEF write** on the vendor NID (`dev+0x40`, 0x20 here): SET_COEF_INDEX and SET_PROC_COEF in one batch | flag 0x04, level ≥5 | `u32 coefIdx, u32 setData, u32 mask&0xffff, u32 newValue, u32 mode, u32 status` (`00000000001ed02c.c` l.~570) |
| **0x29** | `FUN_001ed71c` = **COEF read** | flag 0x04, level ≥5 | `u32 status, u32 coefIdx, u32 value` (l.~763) |

V/I sense messages (message GUID **`{72fe4ef6-f764-b9bd-a08e-4bd5a16be0e5}`**, VA 0x14b1f0, the RtkAmp/SmartAMP source file, 320 sites):

| Msg # | Function | Meaning (from VI-SENSE.md §5.1) |
|---|---|---|
| 0x71 | `FUN_004cce00` | speaker render pin state change → V/I trigger (args: state, flag, byte) |
| 0x74 / 0x75 | `FUN_004cd1ac` | V/I start/stop path (`param_4` 3/0/2) |
| 0x76 | `FUN_004cda90` | writes registry `KSSTATE` |
| 0x4d-0x4f | `RtkAmp_ScanAndLoad` | amp scan / DAT load |

All of these are flag 0x20, level ≥4 (`modules/b000/00000000004ccae0.c` l.310, 566, 596, 877).

**Coverage of the I2C bridge.** `RtkI2C_Write` (`000000000004b748.c`) has two paths:
* Path A sends one COEF register at a time through `FUN_001ed488` and polls COEF busy bit 14 through `FUN_001ed71c`. Each write is logged as WPP 0x28 and each poll as 0x29. Their inner `FUN_00016bb4(...,quiet=1)` suppresses the duplicate 0x1d records.
* Path B ("fast", `this+0xc != 0`) builds a batch of `0x205xxxxx`/`0x204xxxxx` verbs and calls `FUN_00016bb4(..., param_8)`. Almost all callers pass `param_8 = 0`, so **every batched verb gets its own 0x1d record**.
* So flag 0x04 at level 5 sees every RT1316 register access.

### 1.2 Manifest ETW provider (McGen, `EtwRegister`)

| Item | Value | Evidence |
|---|---|---|
| Provider GUID | **`{3c9fef08-fa30-4c6f-b9b6-b8329e816d5b}`** (VA 0x14cf90) | `FUN_00012850` (`0000000000012438.c` l.497) |
| Name | none in the binary. It is **not registered** in the offline SOFTWARE hive `WINEVT\Publishers` (checked), so Windows tools show it only by GUID | hivexsh |
| Manifest | `WEVT_TEMPLATE` resource in RTKVHD64.sys (parsed): 13 events, tasks `etwVerb`(1), `etwStreamOperation`(2), `etwDriverState`(3), `SmartAMPCtrls`(123, unused) | resource dump |
| Enable bits | context 0x1dc0c0: 2 bits. bit0 = level **16** ("Information", a custom value), bit1 = level 2. Keywords are all 0 | `.data` 0x1dc0c0, levels at 0x14d080 = `10 02` |

| Id | Name | Template | Logged from |
|---|---|---|---|
| 1 / 4 | CommonInitStart/End | – | `FUN_00013038` |
| 10 / 11 | PowerChange / Leave | NewDeviceState, NewSystemState, D3ExitLatency | `FUN_000186d4` |
| 100 | SendVerb | – | `FUN_00016e48` (start of every transfer) |
| **101** | **VerbTransfer** | VerbCount u32, Index u32, Command hex32, Response hex32 | `FUN_00016e48` after the transfer (`DAT_001dc240 & 1`) |
| 102 | VerbTransferError | VerbCount, Index, VerbCommand, ErrorStatus | same (`& 2`, level 2) |
| 200 / 201 | NewStream / Leave | this ptr, **pin** u32, DevName wstr | `FUN_00205c4c` |
| **202** / 203 | **SetStreamState** / Leave | streamObj ptr, **pin** u32, **streamState** (KSSTATE) | `FUN_0020ac74`, `FUN_00547dcc` |
| 204 | StreamFormat | streamObj, FormatTag, SampleRate, Channels, Bits, ValidBits, ChannelMask | `FUN_0020ba60`, `FUN_00548c78` |
| 205 | StreamClose | ObjPointer, Status | |
| (4098) | not in manifest, level 2, task 1 | u32 + 4×u64 | `FUN_001065f0` (error fallback) |

**Limit of ETW 101:** the post-transfer loop advances by the batch size. Unless
the policy bit `dev+0x42e8` b17 forces single-verb batches, only **the first verb
of each batch** is emitted (Index 0, with `VerbCount` = batch size). A COEF write is
a 2-verb batch, so ETW shows only the `0x205…` SET_COEF_INDEX and **not the
data**. Use WPP 0x1d/0x28 for data. ETW is still the cheapest decodable
source for stream state and KSSTATE (event 202).

### 1.3 Verb send path (for mapping)

`any caller → FUN_00016bb4(dev,count,HDAUDIO_CODEC_TRANSFER[16 B],?,quiet)`
(50 callers; it adds extra verbs only for codec 0x256 rev 0xb0) `→ FUN_00016e48`.
`FUN_00016e48` takes the mutex `dev+0x49b8` and calls
`(*(dev+0x48))->TransferCodecVerbs` at offset +0x20 of HDAUDIO_BUS_INTERFACE
(`0000000000016e48.c` l.383). This is the **only** direct bus call.
It also emits WPP 0x1d per verb and ETW 100/101/102. On failure, or when a verb takes
over 500 ms, it writes `Class\{4d36e96c…}\0005\VerbInfo\NNN` strings
(errors only; the offline hive holds 4 entries from 2024-07-18, e.g.
`VerbCmd=02050010`, `02040420` = COEF idx 0x10 on NID 0x20).

### 1.4 Registry knobs (Realtek's own)

Read through `FUN_001ec480(dev, subkey, value)` under the driver's software key
`HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e96c-e325-11ce-bfc1-08002be10318}\0005\`:

| Key\Value | Effect | Use? |
|---|---|---|
| `WhDbgCtrl\DbgCoefIndexChk` (DWORD) | sets bit 24 of `blob+0x92c`, which enables a COEF-write log line in `FUN_001ed488` | optional fallback |
| `WhDbgCtrl\DbgCoefIndex` (DWORD) | copied to `blob+0x670`. Only COEF writes with this index are logged; `0xFFFFFFFF` logs all | optional |
| → output | `WhDbgInfo\Count=NNNN` = `"Time=…_coefIndex=%02X,Data=%04X,setData=%04X,dataMask=%04X"`, a ring buffer (`FUN_0023bdd4`, size `drv+0x540`; the existing hive shows 40 slots) | lossy, one registry write per COEF |
| `WhDbgCtrl\Dbg*` (78 names, e.g. `DbgSAMPCmd`, `DbgI2SCmdChk`, `DbgSetStateChk`, **`DbgDisI2C`, `DbgDisRtSmartAMP`**) | assorted behaviour switches, read once at init (`000000000003edb0.c`, `0000000000285de0.c`, `0000000000337fd0.c`). Some *disable* amp features | **do not touch** |
| `Settings\TimeoutBreak` | `DbgBreakPoint()` on verb timeout (`0000000000016e48.c` l.~590) | **never set** (bugchecks without a debugger) |
| `ExtAmp\Log` | MAX98373 ext-amp logger (`FUN_004db5b4`). No `ExtAmp` key on this machine | n/a |

There are no `Debug*`/`Trace*`/`Log*` knobs that control WPP or ETW. Both are
enabled only from outside by an ETW session. The 22 `DbgPrint`s are unrelated
(push-button, thread queue).

### 1.5 RltkAPOU642.dll (APO, runs in audiodg.exe)

| Mechanism | GUID | Notes |
|---|---|---|
| WPP (user-mode, `RegisterTraceGuidsW`/`TraceMessage`) | **`{2f227417-8412-4609-940a-7c6434ef8f59}`** (VA 0x1806a0858) | flags 0x1/0x2/0x4, levels up to 5 (`all.c` l.88003) |
| Manifest (`EventRegister`) | **`{0bf22e4e-e08a-40e6-bb5d-49cf9c2bb6b4}`** (VA 0x1806a4f18) | 62 events, all APO process/lock/format timing (GFX/LFX/REC), level 4. Not registered in WINEVT |
| TraceLogging | none (no `ETW0` blob) | |

RtkIntU642.dll imports the same APIs (not analysed further).

## 2. HDA bus side on this install (offline hives, ControlSet001)

`SYSTEM\Select\Current = 1` → **ControlSet001**.

| Device | Service / binary | Evidence |
|---|---|---|
| PCI `VEN_8086&DEV_51C8&SUBSYS_131E1462` (`3&11583659&1&FB`) | **IntcAudioBus** (oem330.inf), `DriverStore\FileRepository\intcaudiobus.inf_amd64_f391fa5ae776e58c\IntcAudioBus.sys` | `Enum\PCI\…\Service` |
| `INTELAUDIO\FUNC_01&VEN_10EC&DEV_0274&SUBSYS_1462131E&REV_1000\5&e5833a4&0&0001` | **IntcAzAudAddService** = `system32\drivers\RTKVHD64.sys` (oem372.inf), class key `{4d36e96c…}\0005` | `Enum\INTELAUDIO\…` |
| `INTELAUDIO\DSP_CTLR…DEV_0222` | IntcOED | |
| DMIC / USB children | IntcDMic, IntcUSB | |
| HDAudBus.sys | **not bound** (in DriverStore only) | |

So verbs go RTKVHD64 → IntcAudioBus via the `HDAUDIO_BUS_INTERFACE(_V2)`
direct-call interface. There is no IRP or IOCTL, so no in-box kernel provider
(I/O, KS, PortCls) can observe them.

| Binary | ETW / WPP | Verb logging? |
|---|---|---|
| IntcAudioBus.sys | Manifest **"Intel-SST-BUS"** `{b28427d2-a745-43ba-8aec-ffe3b94f97d3}` (registered in WINEVT, channel `Intel-SST-BUS/Debug`): 23 events, only DriverEntry/AddDevice/PnP/D0-D3/ISR. Also WPP with In-flight Recorder (`WppAutoLogStart`, `imp_WppRecorderReplay`). Likely control GUID `{2c20ed53-da32-4838-b4f5-6f20b6cd57e8}` (VA 0x14002f788, stored into a control block at 0x140033488). | **No** verb events in the manifest. WPP content unknown (no TMF) |
| hdaudbus.sys (unused) | TraceLogging `Microsoft.Windows.Audio.HdAudBus` (3 events: GraphicsPowerInterfaceArrival/Removal, GraphicsPowerEnabled) + WPP/IFR. No "Microsoft-Windows-HDAudio" manifest | No |

## 3. AutoLogger proposal

Session name `RtkAudioTrace`. Write the keys from an elevated prompt **inside Windows**.
`CurrentControlSet` = ControlSet001. Do not edit the hive from Linux; it is mounted read-only.
The exact values are listed at the end of this section.

Procedure:
1. Admin `cmd`: run the `reg add` lines below.
2. **Restart** (not Shut down). `HiberbootEnabled=1` (Fast Startup is on), so a
   shutdown followed by power-on resumes the kernel and does **not** re-run driver init.
   A restart does a full boot. Optionally run `powercfg /h off` first.
3. Log in and check that the session runs: `logman query RtkAudioTrace -ets`.
4. Play audio on the **internal speakers** for about 30 s (V/I starts only while a speaker
   render stream is in RUN). Stop playback and wait 5 s. Optionally plug and unplug headphones
   once and adjust the volume.
5. `logman stop RtkAudioTrace -ets` (flushes and closes the file).
6. Disable for later boots: `reg add "HKLM\SYSTEM\CurrentControlSet\Control\WMI\Autologger\RtkAudioTrace" /v Start /t REG_DWORD /d 0 /f`.
7. Full shutdown: `shutdown /s /t 0`.
8. On Linux: mount the Windows partition read-only and copy
   `Windows/System32/LogFiles/WMI/RtkAudioTrace.etl` from it.

Without step 5 the AutoLogger session runs until shutdown, and the last buffers
are flushed only if shutdown is clean. Step 5 is the reliable way to close the file.

**Reboot-free alternative (also good for a quick sanity test):**
```
logman start RtkLive -ets -o C:\RtkLive.etl -mode sequential -max 1024 -bs 64 -nb 32 128 ^
  -p {014d2cd1-ecf3-4931-a286-380b0a8e018e} 0xff 0xff
logman update trace RtkLive -ets -p {3c9fef08-fa30-4c6f-b9b6-b8329e816d5b} 0xffffffffffffffff 0xff
pnputil /restart-device "INTELAUDIO\FUNC_01&VEN_10EC&DEV_0274&SUBSYS_1462131E&REV_1000\5&e5833a4&0&0001"
(play audio) ... logman stop RtkLive -ets
```
The device restart re-runs codec init, including the RTKAMPI amp INIT, while the session is
running. A cold boot can still differ (BIOS state), so the AutoLogger is the reference capture.

### What the data looks like and how to decode it

* **Manifest events (provider 3c9fef08…)** are standard `EVENT_HEADER` records
  (provider GUID, Id, Level, Task, Opcode) with the flat payloads from §1.2. The
  manifest is not registered, so Windows `tracerpt` will not name them. On Linux,
  decode them directly from Id plus the template table above.
* **WPP records (control 014d2cd1…)** are not decodable by `tracefmt` without the
  TMF/PDB (Realtek does not ship them). It prints only "Unknown(N) GUID=…". Each
  record still carries the **message GUID, message number, sequence, timestamp,
  thread/process id and the raw argument bytes** (MessageFlags 0x2b). A small
  Linux parser for the ETL buffer and `MESSAGE_TRACE_HEADER` is needed. Whether
  existing Python ETL libraries handle WPP message records was not verified.
  Check the header layout against the first few records.
* **Mapping IDs to code:** every WPP site passes literal `(msgno, &msgGUID)`. All 1253
  pairs are unique, so `grep -n '0x18),0x<msgno>,&DAT_<guid VA>' modules/b000/*.c`
  gives exactly one function. The argument layout is the `(ptr,len)` list in the
  wrapper it calls (e.g. `FUN_00012b14` = 4,4,8,4,4,4,4; `FUN_00012a48` = 6×4;
  `FUN_0002bb48` = 3×4). A script over the decompile can emit the full
  `(GUID,#) → function, arg sizes` table. The three verb/COEF messages are spelled out in §1.1.
  The verb `Command` format is `cad<<28 | nid<<20 | verb` (e.g. `0x02050010` = NID 0x20 SET_COEF_INDEX 0x10).

## 4. Alternatives if WPP is unusable

1. **ETW manifest only** (fully decodable): KSSTATE/stream/power from 202/200/204/10
   plus the first verb of every batch (101). Not enough for COEF data.
2. **Realtek registry COEF watch** (`WhDbgCtrl\DbgCoefIndexChk=1`,
   `DbgCoefIndex=0xFFFFFFFF`): COEF writes from `FUN_001ed488` (I2C path A only)
   go to the `WhDbgInfo` ring of about 40 entries. Lossy and wraps. Fine for spot checks only.
3. **`VerbInfo`**: errors and timeouts only.
4. **Kernel debugger** (KDNET, `bcdedit /debug on`; BitLocker may ask for the recovery key):
   `bp RTKVHD64+0x6e48` (`FUN_00016e48`) or a breakpoint on the IntcAudioBus
   TransferCodecVerbs and log the transfer array. Authoritative but heavy.
5. Intel side: enabling Intel-SST-BUS / IntcAudioBus WPP adds D-state timing context only.
   No verb data is known there.

## Registry writes (summary)

Hive `HKLM\SYSTEM`. Key `CurrentControlSet\Control\WMI\Autologger\RtkAudioTrace`
(ControlSet001 on this install).

REQUIRED

| Key | Value | Type | Data |
|---|---|---|---|
| `…\RtkAudioTrace` | Start | REG_DWORD | 1 |
| `…\RtkAudioTrace` | Guid | REG_SZ | `{4407fd25-f081-4add-a65e-1de94e8a8f31}` (any fresh GUID) |
| `…\RtkAudioTrace` | FileName | REG_SZ | `%SystemRoot%\System32\LogFiles\WMI\RtkAudioTrace.etl` |
| `…\RtkAudioTrace` | LogFileMode | REG_DWORD | 0x1 (sequential: keeps boot, stops at max) |
| `…\RtkAudioTrace` | MaxFileSize | REG_DWORD | 1024 (MB) |
| `…\RtkAudioTrace` | BufferSize | REG_DWORD | 64 (KB) |
| `…\RtkAudioTrace` | MinimumBuffers | REG_DWORD | 32 |
| `…\RtkAudioTrace` | MaximumBuffers | REG_DWORD | 128 |
| `…\RtkAudioTrace\{014d2cd1-ecf3-4931-a286-380b0a8e018e}` | Enabled | REG_DWORD | 1 |
| same | EnableLevel | REG_DWORD | 0xFF (needs ≥5) |
| same | EnableFlags | REG_DWORD | 0xFF (minimum 0x24 = verbs/COEF + V/I) |
| `…\RtkAudioTrace\{3c9fef08-fa30-4c6f-b9b6-b8329e816d5b}` | Enabled | REG_DWORD | 1 |
| same | EnableLevel | REG_DWORD | 0xFF (needs 0 or ≥16) |

OPTIONAL

| Key | Value | Type | Data | Why |
|---|---|---|---|---|
| `…\RtkAudioTrace` | FlushTimer | REG_DWORD | 1 | flush every second |
| `…\RtkAudioTrace` | ClockType | REG_DWORD | 1 | QPC timestamps (default) |
| `…\RtkAudioTrace` | FileMax | REG_DWORD | 3 | keep older boots' files instead of overwriting (behaviour per MS docs, unverified here) |
| `…\{3c9fef08-…}` | MatchAnyKeyword | REG_QWORD | 0xFFFFFFFFFFFFFFFF | harmless; all events have keyword 0 |
| `…\RtkAudioTrace\{2f227417-8412-4609-940a-7c6434ef8f59}` | Enabled / EnableLevel / EnableFlags | DWORD | 1 / 5 / 0x7 | APO WPP (spk-protection side, raw only) |
| `…\RtkAudioTrace\{0bf22e4e-e08a-40e6-bb5d-49cf9c2bb6b4}` | Enabled / EnableLevel / MatchAnyKeyword | DWORD/DWORD/QWORD | 1 / 0xFF / 0xFFFFFFFFFFFFFFFF | APO timing events |
| `…\RtkAudioTrace\{b28427d2-a745-43ba-8aec-ffe3b94f97d3}` | Enabled / EnableLevel / MatchAnyKeyword | DWORD/DWORD/QWORD | 1 / 0xFF / 0xFFFFFFFFFFFFFFFF | Intel-SST-BUS D0/D3 context |
| `…\RtkAudioTrace\{2c20ed53-da32-4838-b4f5-6f20b6cd57e8}` | Enabled / EnableLevel / EnableFlags | DWORD | 1 / 5 / 0xFFFFFFFF | IntcAudioBus WPP (GUID inferred, content unknown) |

`reg add` form (REQUIRED part):
```
set K=HKLM\SYSTEM\CurrentControlSet\Control\WMI\Autologger\RtkAudioTrace
reg add %K% /v Start /t REG_DWORD /d 1 /f
reg add %K% /v Guid /t REG_SZ /d {4407fd25-f081-4add-a65e-1de94e8a8f31} /f
reg add %K% /v FileName /t REG_SZ /d "%SystemRoot%\System32\LogFiles\WMI\RtkAudioTrace.etl" /f
reg add %K% /v LogFileMode /t REG_DWORD /d 1 /f
reg add %K% /v MaxFileSize /t REG_DWORD /d 1024 /f
reg add %K% /v BufferSize /t REG_DWORD /d 64 /f
reg add %K% /v MinimumBuffers /t REG_DWORD /d 32 /f
reg add %K% /v MaximumBuffers /t REG_DWORD /d 128 /f
reg add %K%\{014d2cd1-ecf3-4931-a286-380b0a8e018e} /v Enabled /t REG_DWORD /d 1 /f
reg add %K%\{014d2cd1-ecf3-4931-a286-380b0a8e018e} /v EnableLevel /t REG_DWORD /d 255 /f
reg add %K%\{014d2cd1-ecf3-4931-a286-380b0a8e018e} /v EnableFlags /t REG_DWORD /d 255 /f
reg add %K%\{3c9fef08-fa30-4c6f-b9b6-b8329e816d5b} /v Enabled /t REG_DWORD /d 1 /f
reg add %K%\{3c9fef08-fa30-4c6f-b9b6-b8329e816d5b} /v EnableLevel /t REG_DWORD /d 255 /f
```
In `cmd`, `%SystemRoot%` expands when the command runs and the value is stored as a
literal path. That is fine here (or use `/t REG_EXPAND_SZ` with `^%SystemRoot^%`).
