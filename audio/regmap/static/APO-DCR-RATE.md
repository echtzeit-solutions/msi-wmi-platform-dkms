# At what rate does the APO's DC-resistance estimator run on the MS-16V5?

Static analysis only: Ghidra checkouts plus `objdump -d` of the two DLLs in
`~/.cache/claude-scratch/linux-msi-ms16v5/ghidra-in/`. Unless a line says otherwise, it refers to the APO
that is actually loaded, **RtkIntU642.dll (live-2026-10-13)**, and paths are relative to
`ghidra/co-RtkIntU642/modules/`. Addresses use image base 0x180000000.

## Verdict

**Windows does not initialise the DCR for 12 kHz and then feed it 24 kHz data.** On this machine:

- `SEP_Init` is called with nSpk = 2, fsVI = 48000/nSpk = **24000** and decimate = **0** (a hard-wired 0 in the caller).
- APGG and DCResistance are therefore initialised at **24000 Hz**, so K = tan(π·17.578125/24000).
- The V/I ring is read as 16-byte frames. Each one is (I_L, I_R, V_L, V_R) as int32, which is two of the
  2-channel 48 kHz KS frames, so every logical signal is genuinely 24 kHz.
- The decimators are built but never used, because they are gated on the same decimate flag.

As long as the APO consumes the ring continuously, the band-pass centre is **17.578 Hz** and its bandwidth is 2 Hz.
Nothing in the static path produces 2·f0 = 35.16 Hz.

Confidence: high for the argument values and the init rate, since they come from disassembly with register tracking.
It is medium for the "continuous" claim, which depends on a runtime branch (§4).

## 1. Who calls SEP_Init, and with what

The SEP object belongs to the RtkMergeApoGfx-style owner class (ctor `FUN_180360f30`, vtables 0x18074dfc8 and
0x18074e058).

- **Creation.** `SEP_New` is called only from `FUN_180362e90`, at `c103/0000000180362e90.c:567`, and the result is
  stored at owner+0x788. This happens when flag 0x80000 of owner+0x1bc is set.
- **Ctor defaults.** The constructor (`c103/0000000180360f30.c:93-101`) sets nSpk@0x794 = 1, fsVI@0x798 = 48000
  (`movq $0xbb80`), 0x79c = 0, latency@0x7a0 = 0 and VI-buffer@0x7d0 = NULL. No direct store anywhere else writes
  these fields. They are set only through the owner's `SetParameter(PROPERTYKEY, PROPVARIANT)` on the secondary
  interface (this = owner+0x10). That is `FUN_180364ce0`, at `c103/0000000180364ce0.c:1412-1503`, and it uses
  PKEY GUID {0164807C-F2B8-4165-B88A-76086859FBE5}:

| pid | VT | Owner field | Meaning |
|---|---|---|---|
| 0 | INT | +0x794 | nSpk |
| 1 | INT | +0x798 | fsVI |
| 2 | BOOL | +0x79c | SEP_Init param_6 |
| 3 | R4 | +0x7a0 | latency ms |
| 0xb | PTR | +0x7d0 | V/I float buffer |

- **The `SEP_Init` call.** It sits in `FUN_180363840` (LockForProcess, vtable slot +0x28) at
  `c103/0000000180363840.c:574-585`. The disassembly is at 0x180364324..0x180364363:

  ```
  edx = u16 owner+0xf2 (nOut)     r8d = owner+0xf4 (fsOut)      r9d = owner+0x794 (nSpk)
  [rsp+20] = owner+0x798 (fsVI)   [rsp+28] = owner+0x79c        [rsp+30] = movss owner+0x7a0
  [rsp+38] = r13d                 ; r13d zeroed at 0x180363916, never rewritten before 0x1803644b7
  call *0x10(SEP vtbl 0x180751d78) -> FUN_1803c84a0 (= SEP_Init; vtbl slot 0x180751d88)
  ```

  So **decimate = 0 always**. The decompiler hides this as `local_a0 & 0xffffffff00000000`.
- **Where the values come from.** They are set by the SpkProt host code. `SpkProt_LoadR0Config` (`18005d210`) calls
  the API-object wrappers (vtable 0x18074e200, slots +0xab8/+0xac0/+0xac8/+0xad0/+0xb10, thunks
  0x180372040/060/1f60/1fd0/2020) that forward to the PKEYs above. In `b000/000000018005d210.c:846-961`, with the
  disassembly at 0x18005e581..0x18005e615:
  - With modelId (`+0x61f4`) ≥ 0x3319, mode = 2 (RSA path). Then nSpk = modelId − 0x3367 when modelId ≥ 0x3369.
    **For 0x3369 that gives nSpk = 2.** Values below 1 become 2, and model 0x1cd03d9 gives 4.
  - `fsVI = (mode == 2) ? 48000 / nSpk : 48000` (`mov $0xbb80,%eax; cltd; idiv %r12d`). **That is 24000.**
  - `SetParam(pid2, TRUE)`, `SetParam(pid3, 20.0f)` (0x41a00000), `SetNumSpk(2)`, `SetFsVI(24000)`.
  - fsVI is a constant derived from the model ID. It is not read from a KS pin format, the registry or the RTSPKPT
    record.
- **The VI buffer.** `FUN_18007d200` allocates it as `maxFrames·nSpk·2·4` bytes (0x18007d5ec..d603) and hands it to
  the SEP through pid 0xb (slot +0xb10 at 0x18007d658).
- **RltkAPOU642 is identical in shape.** There the call is at `co-RltkAPOU642/modules/c131/0000000180507020.c:758-768`,
  disassembly 0x180508018..0x18050805e. Decimate = r12d, which is zeroed at 0x180507193 and never rewritten. The
  fsVI = 48000/nSpk logic is at 0x180072718..0x180072743.

## 2. From APGG init to DCResistance_Init

`SEP_Init` in RtkInt is `FUN_1803c84a0` (`c107/00000001803c8340.c:146` onward). It is not labelled yet.

- **Accepted rates.** fsOut must be 48k, 96k or 192k, and fsVI must be 48k, 24k or 12k (line 320). The decimate flag
  is stored at SEP+0x40 (line 324).
- **Rate per speaker** (lines 452-462): `fs = fsVI`, except when `param_8 != 0` and fsVI is 48k or 24k, in which case
  fs = 12000. With param_8 = 0, **fs = 24000**. The call is `APGG->Init(fs=24000, blk=fs/1000=24, latency·fs/1000=480)`.
- **APGG to DCR.** `APGG_Init` is `FUN_1803cd3c0` (APGG vtable 0x180751e78 +0x10, `c107/00000001803cd3c0.c`). It
  stores fs at APGG+8 and calls `DCR(APGG+0x18)->Init(fs)`. The DCR member is created in `FUN_1803cd320`.
- **DCR Init** is `FUN_1803ce210` (DCR vtable 0x180751f20 +0x10, `c107/00000001803cd3c0.c:877-885`). It accepts only
  48000, 24000 or 12000 and calls `DCResistance_Configure(this, fs, 0, 0)`.
- **DCR Configure** (`c107/00000001803cd3c0.c:933-935`) evaluates `tanf(17.578125·2π/fs/2)`.
- **Reconfiguration.** The only other Configure call is `APGG(+0x18)->Configure(APGG+8 = same fs, modelId, algoMode)`
  at `c107/00000001803cd3c0.c:370`. The rate does not change.
- **Result:** the DCR is configured for **fs = 24000 Hz**, so N = 13 − 1 = 12 and blocksPerUpdate = (240·14)/32 = 105.
- **RltkAPOU642 behaves the same here.** Its APGG fs = (decimate ? 12000 : fsVI) = 24000
  (`co-RltkAPOU642/modules/c135/00000001805b48c0.c:378-385`).

## 3. How the V/I data is consumed

**Ring read** (`FUN_18007d680`, `c36/000000018007d200.c`):

- The ring is a driver-shared buffer. Its mapping comes from KS property set
  {3DEAF321-54BD-4DC5-8C97-E6A666304E22}, id 0xd, GET (`FUN_1800a4340`) and is stored at +0x2b0/+0x2c0.
- The frame size is `nSpk << 3` = **16 bytes** (line 453).
- The converter copies `iVar3` frames × (2·nSpk = 4) int32 into the float VI buffer with a 2^-31 scale
  (`DAT_18068f1b0(..., 0x1f)`, line 675).
- 16 bytes is exactly two 2-channel int32 KS frames, (I_L, I_R) followed by (V_L, V_R). One SEP frame is therefore
  [I0, I1, V0, V1] at 24 kHz.
- `SEP_MapFeedbackChannels` uses the tag bits to fix the rotation.

**SEP process.** This is owner `Process` (`FUN_180361270`, `c103/0000000180360f30.c:640-646`), calling SEP vtable
+0x50 = `FUN_1803c9210`:

- `nVI = nOutFrames · fsVI / fsOut` (gcd-reduced), which is 240 for a 480-frame 48 kHz period.
- `SEP_ProcessInterleaved` (`c107/00000001803c8340.c` from line 877) deinterleaves `min(nVI, fsVI/1000 = 24)` frames
  of 4 channels per 1 ms block.
- The decimators at SEP+0x2f0/+0x2f8 run only if `SEP+0x40 (decimate) != 0` (line 877). With decimate = 0 they never
  run, and nothing is divided by the factor of 2 (lines 886 and 905).
- `FUN_1803c98a0` (SEP_ProcessBlock) passes the V and I vectors at full length (`param_7` samples) to
  `APGG->Process` (+0x40).

**Rates.** The DCR sees 24 samples per 1 ms block at a true per-signal rate of 24 kHz, and it was initialised for
24 kHz. **The two rates match.**

## 4. Effective band-pass centre, and the caveats

| Case | Init fs | Data rate per signal | Centre |
|---|---|---|---|
| FIFO path, `owner+0x2d0 != 0` | 24000 | 24000, contiguous | **17.578 Hz** |
| Direct path, `owner+0x2d0 == 0`: reads 2× real time, SEP uses only the first half of each chunk | 24000 | 24000 within each chunk, 50 % gated | 17.578 Hz in filter time ≈ **8.8 Hz** of real input. Tones at f appear near 2f (phase jumps of 2πf·10 ms every 10 ms). |

- **Which ring path runs is decided at runtime.** `FUN_18007d200` at 0x18007d2b6..0x18007d346 sets 0x2d0 = 1 in
  these cases:
  - ring % (N·16) == 0 and ring/(N·16) == 2;
  - (owner+0x328 & 0xff) is in mask 0x63f7c;
  - ring/(N·16) < 2.

  The ring size and the 0x328 byte are not known statically.
- **Neither path gives 2·f0.** To get the band at 35.16 Hz, the DCR would have to be configured for 12 kHz while the
  data runs at 24 kHz, or configured for 24 kHz with data at 48 kHz. That would need decimate = 1 or fsVI = 12000,
  and the code supplies neither.
- **The one alternative that would give 2·f0** is outside the APO. It would apply if the driver's shared ring held
  4 × int32 per 48 kHz frame, so that each signal were really 48 kHz, rather than the 2-channel alternating stream
  seen on Linux. The APO would then still treat it as 24 kHz. This cannot be settled from the APO. The next place to
  look is the RTKVHD64 handler for {3DEAF321…} id 0xd, which returns the 0x18-byte ring descriptor. Note that the
  `c20/0000000000233c48.c` handler for id 0xd is a 4-byte GET, so it is a different path.
- **RltkAPOU642 has one real rate trap, but it does not apply here.** Decimation there is enabled when
  fsOut ≠ 48000, while APGG still runs at fsVI. With fsOut of 96k or 192k and fsVI = 24k, the data is decimated to
  12 kHz but the DCR stays at 24 kHz, so the centre moves to **0.5·f0**, not 2·f0. RtkIntU642 does not have this
  trap, because its decimation is gated on the decimate flag.

### What is decompile-only inference

- The vtable slot names, the reading of the SetParam PKEY fields, and the assumption that the 16-byte ring frame
  equals two KS frames.
- The ring-path analysis, which comes from the decompile of a function whose decompile partly failed
  (`by-address.tsv` flags it). It was cross-read with the disassembly.

The argument values in §1 and the zero decimate register were verified in raw disassembly.

## Suggested follow-ups

- Recheck the Linux replay assumptions. With fs = 24000, the Windows filter has K = tan(π·17.578/24000), so a match
  at 35 Hz points to something else. Candidates are the V/I scaling, the ring contents (§4), or the R0 that Windows
  stored not coming from this estimator.
- Label RtkInt: `SEP_Init` = 0x1803c84a0, `SEP_ProcessInterleaved` = 0x1803c9210, `SEP_ProcessBlock` = 0x1803c98a0,
  `APGG_Init` = 0x1803cd3c0, `DCResistance_Init` = 0x1803ce210, `APGG_New` = 0x1803cc210,
  `APGG_CreateMembers` = 0x1803cd320, `SpkProt_ReadViRing` = 0x18007d680, `SpkProt_SetupViRing` = 0x18007d200,
  owner `SetParameter` = 0x180364ce0.
