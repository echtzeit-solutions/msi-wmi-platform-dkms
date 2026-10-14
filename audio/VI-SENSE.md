# RT1316 V/I sense on Linux: feasibility (gate G4, bead linux-msi-ms16v5-8ep.1)

Verdict: **works** (§10, 2026-10-13): live V/I on Linux once amp register `0xc091` bit 4 is set.
Original verdict: feasible with changes, confidence medium (~70%).
The codec has a dedicated capture path for the amp's I2S feedback (pin 0x18,
then selector 0x24, then ADC 0x07). Linux can already drive every widget on that
path. Today's SOF topology/machine only route one HDA capture BE, and that BE has
DSP processing on it (high-pass and volume). So you can take a quick look with
the stock stack, but a bit-exact production path needs a kernel quirk plus a
topology/machine change (or the legacy HDA driver).
It is still unproven that the amp actually sends sense data in Basic mode on
Linux. The experiment at the end checks this.

All of the following was gathered read-only. No verbs or amp registers were
written, and nothing was played.

## 1. How Windows routes V/I (RTKVHD64.sys decompile)

| Item | Value | Evidence |
|---|---|---|
| Sense pin | NID **0x18** (I2S-in pin; BIOS default 0x411111f0 = unused) | `RtkAmp_ScanAndLoad` (`modules/b000/00000000004c8398.c` ~l.815): for codec 0x274, `mgr+0x1e4 = 0x18` |
| Selector | NID **0x24** (`mgr+0x1e0 = 0x24`), connection index 2 = 0x18 | same; Linux graph: `0x24: 0x12* 0x13 0x18` |
| ADC | NID **0x07** (`mgr+0x1dc = 7`) | same; it is the only ADC that can reach 0x18 (0x07 has a single connection, to 0x24) |
| Alt. variant | if policy bits `dev+0x41b4` b19/b20 are set: ADC 0x0a (digital ADC), COEF 0x31 bit14 | same function; not expected for this SKU (the default branch is the 0x07 one) |
| Pin setup | config default written as **0x81d111f0** (fixed/internal, *Digital Other In*), verbs 0x71c..0x71f = f0 11 d1 81; pin-ctl IN. On teardown it is restored to 0x411111f0 | `0000000000224cb0.c` `FUN_00224cb0` l.1570ff; teardown `FUN_0021dd04` l.250ff |
| Selector set | `FUN_002102c4(sel, pin)`: SET_CONNECT_SEL on 0x24 | `FUN_00224cb0`, `FUN_004ccae0` |
| Stream format | WAVEFORMATEX: **2 ch, 48000 Hz, 24 valid bits in 32-bit containers** (nBlockAlign 8, 384000 B/s); ADC format via `FUN_0020f3f4(adc,48000,24,2)` | `RtkAmp_ScanAndLoad` tail (mgr+0x1c8..0x1d6); `FUN_00239f14` |
| Transport | When b19/b20 are clear, the Realtek driver **allocates its own HDA capture DMA engine** (pool tag `PAMD`) with a buffer of 4 x 10 ms (2 x at 96k). It maps the buffer by MDL into the APO, binds ADC 0x07 to that stream tag, and publishes the run state in `HKLM\SOFTWARE\Realtek\SpkProtection\KSSTATE` | `FUN_004ccae0` (l.640-760), `FUN_004cda90` |
| Registry overrides | `ExtAmp\SmartAMPVILoopbackPinId` / `...ADCId` / `I2SInPinId` (dev+0x4414/0x4418, the 0x4168 blob +0x1f60/0x1f64); per-SSID hardcodes use 0x18 with 9 or 7 | `FUN_004dcd54`, `FUN_003ee55c`, `FUN_003d30f0`. No `ExtAmp` key exists on this machine |

Amp side (DAT blob `MSI_131E`, RTKAMPI INIT): `0xc605=0xf0`, `0xc007/0xc008=0x11` and
`0xc602/3=0x07`. These match the "for IV sense" defaults in upstream `rt1316-sdw.c`
(I/V mixer at 0xc605; V/I tag selects at 0x3004/0x3005 put a 3-bit channel tag in the
sample LSBs; 2 capture channels). Windows runs the amp in **Advance** mode
(`0xc012/0xc013=0xf7`). Linux currently boots it in **Basic** mode (0xef). The
difference is bits 3/4 of these power/enable registers. Hypothesis: Advance mode
enables the sense ADCs.

Channel mapping (2 slots carrying V and I for L and R) is **not** decoded from the
binary. The likely scheme is the RT1316 tag scheme: `Lv=0, Li=2, Rv=1, Ri=3` in the
low bits (upstream SDW defaults 0x3004=0xa0, 0x3005=0xb1). Confirm it with the
experiment.

Scaling: R0 is stored as **Q24 reciprocal**, `R0_ohm = 2^24 / value`:
`RSA0_R0_L=0x0038275e -> 4.560 Ω` and `RSA0_R0_R=0x003b1420 -> 4.333 Ω`
(`HKLM\SOFTWARE\Realtek\SpkProtection`, also under the class `Settings\Drv*`).
The algorithm, temperature model and limits live in the APO (RltkAPOU642.dll), which
is fed by the `RTSPKPT` section (0x8698 bytes) of the DAT blob. That section is not
decoded here.

## 2. Linux today

* ALC274 graph (`/proc/asound/card1/codec#0`):
  * 0x18: pin, IN only, no amp, no connection list.
  * 0x24 has connections {0x12, 0x13, 0x18}, currently 0x12.
  * ADC 0x07 has no ALSA control, and its amp is muted (0x97).
  * The generic parser uses 0x08 for "Capture" and ignores 0x18 because its pin
    config is 0x411111f0.
* SOF: `sof-hda-generic-2ch.tplg` (IPC3) with machine `skl_hda_dsp_generic`.
  * HDA BEs come from `sof_board_helpers.c`: **"Analog Playback and Capture" and
    "Digital Playback and Capture" only**. There is no "Alt Analog" link, even
    though SOF exposes an `Alt Analog CPU DAI`.
  * The topology has a single HDA capture pipeline: PCM 0 "HDA Analog" (hw:1,0
    capture), HDA1.IN, then **"Highpass Capture 0" IIR and "Capture Volume"**.
    It works as a carrier, but the DSP modifies the data, so LSB tags and DC
    accuracy are not preserved.
* `hdac_hda` maps codec DAIs to codec PCMs by name ("Analog", "Digital",
  "Alt Analog"). Codec ADC 0x07 is reachable only through the codec's Analog
  capture PCM.
* If pin 0x18 got a real input config, the generic parser would find no single ADC
  that reaches both 0x19 and 0x18. It would enable `dyn_adc_switch`, and the
  "Capture Source" selection would then decide whether hw:1,0 uses 0x08 (headset
  mic) or 0x07 (V/I). That proves the path, but V/I and headset mic cannot run at
  the same time.

## 3. Changes needed for a production path

1. **Kernel quirk** (in `ALC274_FIXUP_MSI_RT1316`, patch 0005):
   * Program 0x18 pin-ctl IN, 0x24 select 0x18, and ADC 0x07 unmuted and fixed
     at 48k/24-bit/2ch.
   * Expose it as a separate codec PCM named "Alt Analog" (capture only, nid 0x07),
     rather than as a generic-parser input. That avoids `dyn_adc_switch`.
   * Optionally write the Windows pin config 0x81d111f0.
   * Switch the amp to Advance mode in the rt1316 side codec.
2. **Machine driver**: add a third HDA BE (`Alt Analog CPU DAI` and
   `Alt Analog Codec DAI`) in `sof_board_helpers.c`/`skl_hda_dsp_generic`.
3. **Topology**: add a pass-through capture pipeline (host, then HDA BE, no
   IIR/volume, S32_LE 2ch 48k), for example PCM "Speaker Sense".
4. **Consumer**: a userspace protection loop (a PipeWire filter or daemon) reads
   the sense PCM, computes R = V/I, and applies a gain/limiter. Use the
   Windows-calibrated R0 (Q24 reciprocal above) as the cold reference.

Alternative test bed with no topology work: `snd_intel_dspcfg.dsp_driver=1`
(legacy snd-hda-intel). The generic parser then gives a bit-exact capture PCM,
but you **lose the DMIC** while booted that way.

## 4. Minimal experiment (NEEDS APPROVAL: codec verb writes and audible playback)

Prerequisites:
* `sudo apt install alsa-tools` (for `hda-verb`).
* Run the root steps in pane `herdr w5:p3`.
* If hw:1,0 is busy: `systemctl --user stop wireplumber pipewire pipewire-pulse`.

```sh
D=/dev/snd/hwC1D0
# 0. amp in Windows mode (writes amp regs)
audio/target/debug/rtk amp 1462:131e mode advance
# 1. start a capture on the analog BE (no sound by itself)
arecord -D hw:1,0 -f S32_LE -r 48000 -c 2 -d 20 /tmp/vi.wav &
sleep 1
FMT=$(hda-verb $D 0x08 GET_STREAM_FORMAT 0 | awk '/value/{print $3}')
CONV=$(hda-verb $D 0x08 GET_CONV 0 | awk '/value/{print $3}')
# 2. redirect the stream from ADC 0x08 to ADC 0x07 <- 0x24 <- pin 0x18
hda-verb $D 0x18 0x71c 0xf0; hda-verb $D 0x18 0x71d 0x11
hda-verb $D 0x18 0x71e 0xd1; hda-verb $D 0x18 0x71f 0x81   # Windows pin cfg 0x81d111f0
hda-verb $D 0x18 SET_PIN_WIDGET_CONTROL 0x20
hda-verb $D 0x24 SET_CONNECT_SEL 2
hda-verb $D 0x07 SET_AMP_GAIN_MUTE 0x7017                  # in L+R, 0 dB, unmuted
hda-verb $D 0x08 SET_CHANNEL_STREAMID 0
hda-verb $D 0x07 SET_STREAM_FORMAT $FMT
hda-verb $D 0x07 SET_CHANNEL_STREAMID $CONV
# 3a. SILENT step: play digital zeros to the speakers (keeps the I2S clocks and the amp running)
aplay -D hw:1,0 -f S32_LE -r 48000 -c 2 -d 5 /dev/zero
# 3b. AUDIBLE step (needs explicit OK): quiet 1 kHz tone
speaker-test -D hw:1,0 -c 2 -t sine -f 1000 -l 1     # at low master volume
wait
# 4. restore
hda-verb $D 0x07 SET_CHANNEL_STREAMID 0; hda-verb $D 0x07 SET_AMP_GAIN_MUTE 0x7097
hda-verb $D 0x24 SET_CONNECT_SEL 0; hda-verb $D 0x18 SET_PIN_WIDGET_CONTROL 0
hda-verb $D 0x18 0x71e 0x11; hda-verb $D 0x18 0x71f 0x41   # back to 0x411111f0
```

Note on PCM sharing: the capture and playback above use the same PCM device
number but different directions, which is allowed.

How to read the result:
* **Pass, step 3a**: the samples are not all zero and show a stable low-bit
  pattern (tags 0-3) or small noise, while the step-1 baseline (ADC 0x08, no
  headset mic) is about 0.
* **Pass, step 3b**: one or both channels carry a 1 kHz component that scales
  with volume. Then Vrms/Irms per speaker, times k, gives about 4.3-4.6 Ω
  (calibrate k once).
* **Fail**: all zeros with 0x07 bound. In that case:
  * Retry with the amp in Advance mode and with ADC 0x0a + COEF 0x31 bit14 (the
    other Windows branch).
  * Or capture a Windows verb trace of the `SpkProtection` KSSTATE=run
    transition.

Caveat: data captured through SOF passes the HPF and volume stages. Judge
tags/DC only from the legacy-HDA variant.

## 5. V/I start sequence (RE, 2026-10-12)

Source: the RTKVHD64.sys decompile (`modules/b000/<file>.c:line`). `mgr` is the
RtkAmp manager and `dev` is the device context (`mgr+0x168`). Short version:
**on the codec side, Windows writes nothing beyond what the section 4 experiment
already writes.** No hidden COEF and no hardcoded RT1316 register write is tied
to V/I. The only extra codec write is the alt-branch COEF 0x31 bit14, and the
amp writes come from the DAT events alone.

### 5.1 Who starts and stops it

| Step | What | Evidence |
|---|---|---|
| Gate | V/I is used only when `mgr+0x1b8 = !(dev+0x41b4 b16) && (dev+0x41b4 b0 \|\| dev+0x42f0 b12)` (speaker protection enabled). This machine has `EnableSpkProtection=1`, and `KSSTATE` exists in `HKLM\SOFTWARE\Realtek\SpkProtection` (offline hive: 0 = stopped at shutdown) | `4c8398.c:403-408`; `FUN_004cd1ac` returns at once when it is 0 (`4ccae0.c:553`) |
| NIDs | Codec 0x274: ADC 7, selector 0x24, pin 0x18, **unless** `dev+0x41b4` b19 or b20 is set. In that case ADC 0x0a, no selector, pin 0x18, plus a COEF write: NID 0x20 idx 0x31 \|= 0x4000 (once, at scan) | `4c8398.c:815-836` |
| Trigger | `FUN_004cce00` checks the speaker render pin state. When RUN (state bits 0/6/8 together with b15), it calls `FUN_004cd1ac(mgr,0,0,3)`. When it leaves RUN, it calls `FUN_004cd1ac(mgr,0,0,0)`. So **V/I runs only while a speaker render stream runs** | `4ccae0.c:300-343` |
| Stop | `param_4 == 0`: DMA state STOP (`FUN_003d27d0(dma,0)`), ADC stream tag 0 (`FUN_0020fb9c(adc,0,..)`), unmap MDLs, free DMA. The pin, selector and ADC amp are not reverted | `4ccae0.c:700-730` |
| Pause | `param_4 == 2`: DMA state PAUSE only | `4ccae0.c:738` |

### 5.2 Start sequence (`FUN_004cd1ac`, `param_4 == 3`), in order

| # | Verb / action | Value for 0x274 / 1462:131e | Evidence |
|---|---|---|---|
| 0 | (`dev+0x4594 == 0x245` only) 12 COEF writes on NID 0x5c | **not this codec** | `4ccae0.c:603-627` |
| 1 | ADC 0x07 amp-in L, then R, index 0: gain = amp offset (0 dB), unmuted (`FUN_0020e3ac(adc,1,{1,2},0)`) | `0x7017` equivalent (`0x5017`+`0x6017`) | `4ccae0.c:639-641` |
| 2 | ADC 0x07 SET_STREAM_FORMAT: 48000 Hz, 24 bit (`mgr+0x1d6=0x18`), 2 ch | **0x0031** | `4ccae0.c:643`, `4c8398.c:875-879` |
| 3 | Selector 0x24 SET_CONNECT_SEL to the entry for 0x18 (called twice, cached and HW) | index 2 | `4ccae0.c:651-652` |
| 4 | Pin 0x18 SET_PIN_WIDGET_CONTROL IN (`FUN_00210dcc(pin,0,2,0)`; `2` maps to bit 5) | `0x20` | `4ccae0.c:659`; encoding `2109c4.c` (`FUN_00210dcc`) |
| 5a | Transport A (`iVar8 = 1`, always when `dev+0x41b4` b0 is set): allocate a private HDA capture DMA (pool tag `PAMD`, 4x10 ms), then ADC 0x07 SET_CHANNEL_STREAMID = its tag, channel 0, then DMA RUN | `0x706` = tag<<4 | `4ccae0.c:663-694` |
| 5b | Transport B (`iVar8 = 0`: `dev+0x42f0` b12 and an SST offload render stream): **no own DMA**. ADC 0x07 SET_CHANNEL_STREAMID = `mgr+0xe4`, a tag the Intel SST bus hands out. Codec vtable +0x460 (`FUN_00239f14`) stores it, after the SST render pin asks the bus for a feedback stream (query id 0x19) whenever SST module `{7111001F-D35F-44D9-81D2-7AC685BED3D7}` is on the SPK chain (that GUID is in `hdxsstmsi.inf` `SSTPPCfg\...\SPK\EFX`) | `0x706` = SST tag | `4ccae0.c:583-589,645`; `2392f4.c:929-955`; `b6a38.c:591-618`; `b2724.c:1143-1160` |
| 6 | Registry `KSSTATE` = state | — | `FUN_004cda90` |

`FUN_0020fb9c` (stream ID) only adds a 0x705 power-state write when widget caps
bit 10 is set and some flags apply, plus a COEF idx 3 toggle for codecs
0x221/0x671/0x269b. **Neither applies here.** ADC 0x07 is already in D0
(`/proc` dump).

Pin config `0x81d111f0` (0x71c..0x71f) and hiding of 0x18/ADC from the
topology happen in `FUN_00224cb0` (l.1545-1590). That code runs only when
`dev+0x440c/0x4410` or `dev+0x4414/0x4418` (I2SInPinId/ADCForI2SIn, or
SmartAMPVILoopbackPinId/ADCId) are set. Those come from registry or per-SSID
hardcodes (HP/Lenovo SSIDs only), so **Windows probably never writes the pin
config on this SKU**. The config default is ignored by the hardware anyway. This
corrects section 1, which implied the write always happens.

### 5.3 Amp side

* `RtkAmp_ExecRtkScript` interprets only DAT records. Its one non-I2C opcode is
  0x10, a codec GPIO action, and `MSI_131E` has none. Apart from that, there
  is no hardcoded RT1316 register write in the RtkAmp code. The only literal amp
  writes (`FUN_004d1e2c`: 0x1009, 0x104, 0x322, ...) are an RT1308-style
  calibration behind the registry value `RTKAMP_DoActionA`. Not used here.
* Windows sequence on this unit (R0 stored, so Advance): INIT (39 writes,
  starting with `0x0000=0x01`) at driver load, PWON `0xc09c=0x71` on play,
  ADVANCE_MODE (`0xc090=0x87, 0xc091=0x11, 0xc012/3=0xf7`). **PRON (`0xc00b=0xbf,
  0xc60e=0x05`) is executed only on PLAY in Basic mode** (`4ce5b4.c:692-696`).
  At load, `RtkAmp_ScanAndLoad` only probes PRON/PROF with `check=1`, which
  writes nothing (`4c8398.c:919-936`; the interpreter returns early). So under
  Windows Advance, `0xc00b` stays at INIT's **0xb7**.
* Live Linux values differ from the DAT INIT targets in bit 4 of three
  registers: `0xc00b` 0xa7 vs 0xb7, `0xc091` 0x01 vs 0x11, and `0xc09c` 0x61 vs
  0x71. `0x0000` was never written. Upstream `rt1316-sdw.c` has no `0xc091`. The
  `0xc605` mixer bits are inverted switches, so 0xf0 means all four sense paths
  are on.

### 5.4 Still uncertain

* The values of `dev+0x41b4` (b0/b16/b19/b20), `dev+0x42f0` b12 and
  `dev+0x42dc` b19/b25/b27 on this machine. They are never set by explicit
  code for 1462:131e (the b0 SSID table holds only 1d05:xxxx entries), so they
  come from a bulk capability load I did not find. This leaves open which
  branch (ADC 7 vs ADC 0x0a + COEF 0x31) and which transport (PAMD vs SST
  feedback) Windows uses here.
* The codec vtable hooks around stream-ID and pin-ctl writes (+0x340/+0x348
  → sub-objects `+0xbf8/+0x528/+0xc00/+0xc08/+0xc20`) were not traced. They
  could add per-feature verbs.
* No Windows verb trace exists to confirm any of this.

### 5.5 Proposed Linux experiment delta (on top of section 4)

Order and restore steps. `I` = `SET_COEF_INDEX`, `P` = `SET_PROC_COEF`,
`G` = `GET_PROC_COEF`.

1. **Check the format (read-only).** After step 2 of section 4, read
   `hda-verb $D 0x07 GET_STREAM_FORMAT 0`. It must be **0x0031**: the 0x07 PCM
   caps list 16/20/24 bit only. If it differs, write
   `SET_STREAM_FORMAT 0x0031`. Restore: none needed.
2. **Amp exactly as on Windows.** Stop playback, then run
   `rtk amp 1462:131e --allow-init apply INIT,POWERON,ADVANCE_MODE`. This
   includes `0x0000=1`, `0xc00b=0xb7`, `0xc091=0x11`, `0xc093/0xc09d=0x80`
   and `0xc09c=0x71`. Use `--force-bridge` only if no rt1316 kernel driver is
   bound. Then confirm with `rtk probe --regdump` that `0xc091` reads 0x11
   while the capture runs. Restore: reboot, or reload the kernel driver, which
   re-inits the amp. Afterwards repeat the test once with PROTECTION_ON added
   (`0xc00b=0xbf`).
3. **Control for the retag method (no amp needed).** Plug in a headset mic and
   retag the running stream from ADC 0x08 to **ADC 0x09** (0x09 <- 0x22 <- 0x19,
   same commands as section 4 step 2 with 0x09). Mic signal on 0x09 proves that
   moving a running stream to another converter works on this codec. Then a DC
   reading on 0x07 implicates the pin 0x18 input or the amp, not the method.
   Restore: `0x09 SET_CHANNEL_STREAMID 0`.
4. **Windows order (bind before RUN, after render RUN).** Start speaker
   playback first, then capture run 1 and apply the section 4 step 2 verbs.
   Leave 0x07 bound, kill `arecord`, and start run 2 at once. As soon as it
   runs, set `0x08 SET_CHANNEL_STREAMID 0` again; with the SOF capture
   pipeline the tag usually comes back the same. ADC 0x07 is then programmed
   before the link DMA RUN, as on Windows. Restore: as in section 4 step 4.
5. **Alt branch (ADC 0x0a + COEF 0x31 bit14).** Save the COEF value:
   `hda-verb $D 0x20 I 0x31; hda-verb $D 0x20 G 0` -> `V`. Write `V|0x4000`:
   `hda-verb $D 0x20 I 0x31; hda-verb $D 0x20 P $((V|0x4000))`. Keep pin 0x18
   IN. Pin 0x1f is already IN. Bind the stream to **ADC 0x0a** with format
   0x0031 and tag `$CONV` (no selector; 0x0a <- 0x1f). Restore:
   `0x0a SET_CHANNEL_STREAMID 0`, then write `V` back to COEF 0x31.
   This COEF is not part of the I2C bridge range, but check first that the
   bridge is idle (`0x29` BUSY clear).

If all of these still give constant DC, the missing piece is outside what
RTKVHD64.sys does. The likely candidates are then (a) a codec I2S-RX
configuration that BIOS/EC or the SST DSP firmware sets on Windows (SST
transport B), or (b) the amp's DOUT never being driven in I2S mode. Then the
remaining step is a Windows verb or I2C trace of the KSSTATE 0->3 transition.

## 6. Linux experiment results (2026-10-12)

> Superseded by §10: these runs had no playback (PipeWire held the device, `aplay` failed with
> EBUSY unnoticed), so the zeros say nothing about the codec or amp.

Method: SOF analog capture (`hw:1,0`, S24_LE 48k 2ch) running on ADC 0x08; its stream
tag and format moved by hwdep verbs to the test converter, while `aplay hw:1,0` plays
5 s of digital zeros or a −30 dBFS 1 kHz tone through the RT1316 (power-gated on by
the driver). Every codec write is restored afterwards and the restore is read back.

| Variant | Result |
|---|---|
| Control: ADC 0x09 ← 0x22 ← pin 0x19 (unplugged headset pin) | analog noise continues seamlessly after the move: **moving a live stream works** |
| ADC 0x07 ← 0x24(2) ← pin 0x18 IN (with and without pin cfg 0x81d111f0) | constant ±141 per channel, zeros and tone |
| same, amp `c00b=0xbf` (PROTECTION_ON delta) | constant |
| same, playback started before the capture | constant |
| ADC 0x0a (digital) ← pin 0x1f, ± COEF 0x31 \|= 0x4000, ± DIGI_CONVERT_1 DIGEN | constant |
| all of the above after a full INIT replay (`init_replay=1`) | constant |

The ±141 constant is what the SOF capture pipeline (PGA + IIR) makes of an all-zero
converter, so **no data reaches pins 0x18 or 0x1f on Linux**, also while the amp plays
a tone. The codec side matches Windows (section 5); what is missing is upstream of the
codec: the amp's I2S data-out (TX enable/slot/format, not in the DAT events), or setup
done by the SST DSP/BIOS on Windows. Next: a Windows verb + I2C trace across the
`KSSTATE` 0→3 transition.

Side findings: `c00b` bit 4 reads back (INIT 0xb7 reads 0xb7; firmware leaves 0xa7),
unlike the `c09c` strobe bit. INIT leaves `c012/c013` at chip default 0xff (≈+6 dB over
Basic); the driver now re-applies the current mode after any INIT replay.

## 7. Windows trace (2026-10-12)

Source: one AutoLogger boot trace (section 3 of `WINDOWS-TRACE.md`): Windows
build 26200, RTKVHD64 WPP (level/flags 0xff) plus its manifest provider, QPC
clock, 220 × 64 KiB buffers, 0 events or buffers lost. Decoded with
`rtk etl <file>` (`crates/etl` reads the ETL buffers, `rtk-tool/src/etl_cmd.rs`
decodes RTKVHD64 records and replays the verb stream through the
`hda-bridge` decoder). The trace itself stays out of the repo. Times below are
seconds since boot.

### 7.1 What the trace contains

| Records | Count | Notes |
|---|---|---|
| WPP `{dded930c}` #0x1d, one per verb | 2371 | layout as in `WINDOWS-TRACE.md` §1.1; `Command == OriCmd` for all, responses plausible (`0x10ec0274`, SSID `0x1462131e`) |
| WPP #0x28 / #0x29 (COEF write / read, I2C path A) | 65 / 188 | the amp scan and every BUSY poll. Args 2 and 5 of #0x28 are 0 and `0xc0000001` on bridge writes that clearly succeed, so they are not mask/NTSTATUS as assumed |
| manifest 100 / 101 (SendVerb / VerbTransfer) | 2335 / 2334 | every 101 first-verb has a matching WPP verb record, so **no verb transfer is missing from the WPP stream** |
| manifest 202 / 200 / 204 / 10 | 90 / 16 / 16 / 8 | stream state, pin create (`RearLineOutWaveSST`, `RtStereoMixWave`), format, D-state |
| WPP `{72fe4ef6}` (RtkAmp) 0x71 / 0x75 / 0x76 / 0x85 / 0x8b / 0x4e / 0x4f | 122 / 17 / 18 / 29 / 27 / 1 / 1 | **0x74 never fires**; 0x75 marks both start and stop |
| 27 other WPP message GUIDs | ~900 | listed by `rtk etl --unknown` (raw words + UTF-16 strings) |

The I2C decode is verified by the trace itself: the scan reads `0xc170 = 0x10ec`,
`0xc172 = 0x1316` on slave 0x10 (0xffff on 0x11-0x13 and on the RT1308 slaves
0x38-0x3b), and the INIT writes match the DAT exactly. Bridge writes use the
batched path B (`0x26 reg, 0x27 hi, 0x28 lo, 0x29 = 0xb023`), polls read 0x29.

### 7.2 Every RT1316 write in the whole trace

| t (s) | Phase | Writes (slave 0x10) | DAT event |
|---|---|---|---|
| 6.621 | scan | reads only (above) | – |
| 6.637-6.661 | driver init | the 39 INIT writes, same order and values, ending `0xc09c=0x71` | INIT |
| 6.662-6.664 | driver init | `c090=87 c091=11 c012=f7 c013=f7` | ADVANCE_MODE |
| 6.759 | 95 ms later | `c00b=bf c60e=05`, then KSSTATE=0 | PROTECTION_ON (= PROTECTION_OFF, identical bytes) |
| 33.67, 58.37, 251.43, 260.25 | AFG to D3 (idle) | `c09c=70` | POWEROFF |
| 43.62, 60.55, 252.36, 263.35 | AFG back to D0 | `c09c=71` | POWERON |

There are **no amp writes at render PLAY/STOP, PAUSE, or at any V/I start/stop**,
and **no amp write that is not in a DAT event**. Advance mode is applied
(confidence high). The protection bytes are also applied at boot, under Advance,
so section 5.3's "`0xc00b` stays 0xb7 under Windows Advance" is wrong: it is
**0xbf** (whether the driver ran PRON or PROF cannot be told, the bytes are equal).

### 7.3 V/I start and stop (9 starts, 8 stops)

Every start looks like the one at 18.65 s (first speaker stream after boot):

| t (s) | Record |
|---|---|
| 18.6377 | pin create `RearLineOutWaveSST` (render pin 0) |
| 18.6536-.6548 | DAC 0x02 format `0x0031` (×3), event 204: 48000 Hz, 2 ch, 24 in 32 bit |
| 18.6548 | RtkAmp 0x71 `[0x8001 0 0xa]` (pin state with b15 \| b0), 0x75, 0x85 `[1]` |
| 18.6550-.6559 | ADC 0x07 `SET_AMP_GAIN_MUTE 0x6017`, `0x5017` (R then L, 0 dB, unmuted; read back 0x17) |
| 18.6561 | ADC 0x07 `SET_STREAM_FORMAT 0x0031` (read back) |
| 18.6565-.6572 | selector 0x24 `SET_CONNECT_SEL 2` (×2, read back 2) |
| 18.6573-.6577 | pin 0x18 `GET_PINCTL` 0 → `SET_PINCTL 0x20` (later starts only read it, it is already 0x20) |
| 18.6579 / .6598 | WPP `{1582ac8d}` #0xa `[0 3 0xa 0]`, #0x10 `[0 0 48000 2 24 32]`: private capture DMA, tag 3, 10 ms (inferred) |
| 18.7005 | ADC 0x07 `SET_CHANNEL_STREAMID 0x30` (**input stream tag 3, channel 0**) |
| 18.7048 | 0x76 KSSTATE = 3 |
| 18.7051-.8214 | render ACQUIRE, PAUSE, **RUN**; DAC 0x02 `SET_CHANNEL_STREAMID 0x30` |

Stop (22.024-22.045): render PAUSE, ACQUIRE, STOP, DAC 0x02 stream 0, 0x71
`[0 0 0xa]`, 0x75, 0x85 `[2]`, ADC 0x07 `SET_CHANNEL_STREAMID 0`, `{1582ac8d}`
#0xb (DMA free), KSSTATE = 0, stream close. Pin, selector and ADC amp stay as
they are.

So, confidence high:
* Windows uses **ADC 0x07 ← 0x24 (index 2) ← pin 0x18**, format 0x0031, its own
  HDA input stream (tag 3). Not ADC 0x0a; COEF 0x31 and the pin config
  (`0x71c`-`0x71f`) are never written.
* V/I starts when the render pin gets its format (≈120-230 ms **before** render
  RUN) and stops only at render STOP/close. Render PAUSE does not stop it
  (e.g. 52.2 s, 62.4-82.2 s).
* Within ±50 ms of every start or stop there is **no COEF write and no amp
  register write**, except the D0-resume POWERON (`c09c=0x71`) 2 ms before the
  start at 60.554 s, which belongs to the resume. Section 5.2 predicted this
  sequence correctly.
* After a D3/D0 cycle the driver restores pin 0x18 = 0x20, 0x24 = 2 and ADC
  0x07's tag itself (e.g. 43.64, 60.55, 252.37).

### 7.4 Comparison with the Linux experiment (section 6)

| Item | Windows | Linux experiment |
|---|---|---|
| amp INIT / Advance / `c00b=bf, c60e=05` | yes / yes / yes | yes (INIT replay) / yes / yes |
| amp writes at V/I start | none | none |
| pin 0x18 / sel 0x24 / ADC 0x07 amp / format | 0x20 / 2 / 0x?017 / 0x0031 | same |
| stream | own HDA input stream, tag 3, bound before DMA RUN | SOF capture tag moved onto 0x07 |
| COEF 0x10 | `0x0420` at power-on, set to **0x8420** at driver start (5.44 s); bit 14 set (**0xc420**) after amp INIT and ≈0.2-0.4 s after each D0, cleared before INIT and before D3 | not known |

Codec writes outside the DAT events, i.e. the only codec-side candidates left:

1. **COEF 0x10 bit 15** (set once at driver start) and **bit 14** (set after the
   amp is initialised / powered). These are the only non-bridge COEF writes in
   the whole trace. Not tied to V/I in time: one V/I start (60.55 s) ran with
   bit 14 still clear, and bit 14 was set 0.37 s later. Meaning unknown.
2. A verb `0x7ff` to NID 0x51 as the very first verb (5.375 s). `GET_PARAM` on
   NID 0x51 returns 0, so it is probably a no-op or a hidden reset.
3. During init (6.633 s) pin 0x18 is set to 0x20 for 33 ms alongside a
   `{1582ac8d}` DMA format probe, then set back to 0.

Other COEF values Windows read (for comparison with Linux): 0x00 = 0x1004,
0x82 = 0x0004, 0x07 = 0x8200, 0x6b = 0x4278.

Conclusion: the Windows driver does nothing on the codec or the amp at V/I time
that the Linux experiment did not do. If V/I data is still zero on Linux, the
cause is (a) COEF 0x10 bits 14/15, (b) a COEF that Linux's `patch_realtek`
init writes and Windows never does (Windows writes no other COEF), or (c)
outside the codec verb stream (Intel bus/DSP side). Next step (read-only first):
read COEF 0x00, 0x07, 0x10, 0x6b, 0x82 on Linux and compare with the values
above. If 0x10 differs, set bits 15 and 14 (`0xc420`) and repeat the section 6
capture.

Not decoded: the meaning of RtkAmp 0x75/0x85/0x8b arguments, 0x71's third
word (0xa), the `{1582ac8d}` records (named from their arguments only), and
the ~25 other WPP sources (no TMF; the decompile checkout was not available to
map them). Whether Windows itself receives non-zero V/I data cannot be seen in
this trace.

Reproduce: `cd audio && cargo run -q -p rtk-tool -- etl RtkAudioTrace.etl`
(`--unknown` for all records, `--raw-bridge` for the bridge COEF verbs,
`--etw-verbs` for event 101, `--counts` for the record table).

### 7.5 Linux follow-up (2026-10-12)

Linux codec COEFs at idle: 0x00=0x1004, 0x07=0x8200, 0x6b=0x4278, 0x82=0x0004 (as on
Windows) and **0x10=0x0420** (Windows runs 0xc420). §6 capture repeated with the tone
on ADC 0x07 ← 0x24 ← pin 0x18: COEF 0x10 = 0x8420 → constant; 0xc420 → constant;
0xc420 plus the amp's PROTECTION_ON bytes (`c00b=0xbf`, `c60e=0x05`, as Windows applies
at boot) → constant. All restored afterwards (`c00b` back to 0xa7, COEF 0x10 to 0x0420).

So every codec verb, codec COEF and amp register write Windows makes around V/I has
now been reproduced on Linux without data on ADC 0x07. Remaining differences are
outside those writes: the capture transport (Windows binds ADC 0x07 to stream tag 3 on
its own HDA capture DMA; Linux reuses the SOF analog-capture link stream), the order
relative to the render stream (Windows binds when the render pin gets its format, before
RUN), Advance gain at boot, and anything the Intel bus driver / SST DSP does on the
link. Next candidates: legacy snd-hda-intel boot (`snd_intel_dspcfg.dsp_driver=1`, no
SOF pipeline, raw capture PCM) to rule the SOF capture path in or out.

### 7.6 Without SOF (legacy snd-hda-intel, 7.3-rc6, 2026-10-12)

> Superseded by §10 (same PipeWire/EBUSY problem; the gate is amp `0xc091` bit 4).

Same experiment on the legacy HDA driver (no DSP pipeline; capture S32_LE on `hw:0,0`, RT1316
side codec bound): control move to ADC 0x09 shows live noise; **ADC 0x07 ← 0x24 ← pin 0x18
returns exact digital zeros** while the speakers play the tone, with COEF 0x10 at 0x0420 or
0xc420, and also when the amp's INIT + POWERON + BASIC_MODE is replayed **during** playback
(link clocks running, as Windows re-inits at stream start). So the SOF pipeline is not the
cause (its ±141 was its rendering of zeros): pin 0x18 receives no data on Linux. Remaining
suspects are outside every register write Windows makes: the amp's data-out (TX) never
starting, or codec I2S-in setup done by firmware/BIOS on Windows boot paths we do not see.

## 8. SmartAmp KsProperty interface (RE, 2026-10-12)

Prompted by the service-side RE (`RtkAudUService64.exe`, claude-mem obs. 4871-4873,
decompiled in an earlier session; its checkout under
`~/.cache/claude-scratch/linux-msi-ms16v5/ghidra-in/svc1020/` did not survive a reboot and
was not re-imported here): the service talks to the driver through two custom KsProperty
sets, `PROPERTY_CUSTOMIZED_RTKAMP_PARAMS` (write: R0 limits/T0) and
`PROPERTY_CUSTOMIZED_RTKAMP_STATE` (read: live R0_L/R0_R), via
`CDriverPropertyClient::KsPropertyOfDevice_KSP_RTK`, plus `PROPERTY_CUSTOMIZED_SwitchOffloadSpk`.
Question: is this interface itself part of the V/I data path (so Linux's lack of it would
explain the ADC-0x07 silence in §6/§7.6), or is it a separate calibration-bookkeeping channel?

### 8.1 What this is, on the driver side

| Item | Finding | Status |
|---|---|---|
| String `PROPERTY_CUSTOMIZED_BGInformR0CalFinish` | found once, as a WPP trace literal inside `FUN_00285650` (`RTKVHD64.sys`) | confirmed |
| `FUN_00285650`'s real role | entry 9 of a function-pointer table at `0x157f30` whose other entries are per-codec-variant unsolicited/GPIO callbacks (e.g. `AzCHuawei::ChangeMasterMuteState` at `0x27e384`, a jack-plug/GPIO2 debounce handler at `0x280f10`, a stub returning 0 at `0x2a7a8`). It is **not** a `KSPROPERTY_ITEM` Get/Set dispatcher; the "KSPROPERTY-shaped struct" read from `param_2+0x18` in it is this callback's own event-argument block, not a property request | confirmed (table entries decompiled; all are unsolicited-response/GPIO handlers, nothing property-set-shaped) |
| What `FUN_00285650`'s BGInformR0CalFinish branch does | logs the WPP trace, then calls a notification vtable method (`param_1[0]+0x1b8`) with `param_1+0xb4`. No codec verb, no amp register write, no DMA/stream call anywhere in the function | confirmed |
| What consumes stored R0 afterward | `RtkAmp_SelectModeFromR0` (`0x4ce218`): reads `RSA%x_R0_L/R` from the registry (written by the APO, see §3 of `SPKPROT-R0.md`) and sets `mgr->advance_mode` (Basic vs Advance). No capture-path write | confirmed, matches earlier labeling |
| Where the actual KsProperty Get/Set table lives | not located. The driver almost certainly has a `KSPROPERTY_ITEM[]`/automation-table elsewhere (PortCls miniport property-set registration), but it wasn't found by walking data-xrefs from the one string literal that survived into this binary's WPP strings; the table at `0x157f30` was a dead end (a different, GPIO-callback table that happens to share one string). Not pursued further given the answer below didn't need it | not decoded |

### 8.2 Verdict

**This KsProperty interface is a calibration-value exchange channel, not part of the raw
V/I data path, confidence high.** Every function reachable from the one confirmed property
string touches only registry values and the Basic/Advance mode flag. The actual R0 estimate
it reports through `PROPERTY_CUSTOMIZED_RTKAMP_STATE` is computed entirely by the APO's
`DCResistance`/`SEP` pipeline from the same ADC-0x07 loopback audio already covered in
`SPKPROT-R0.md` §1-2 — i.e. the service's job is to *read back* an R0 the APO already
derived from V/I audio, not to *enable* that audio. This also closes one of
`SPKPROT-R0.md`'s open questions implicitly: the property interface is downstream of the
APO's own calibration math, not an alternate or hidden source of R0.

So this does **not** explain why ADC 0x07 is silent on Linux (§6, §7.6): that gap is still
upstream of the codec, as already concluded (amp I2S data-out, or SST/BIOS-side I2S-RX setup
not visible in `RTKVHD64.sys`'s own verb stream). Lower-confidence side note: an AMD-platform
code path in the same binary (`AMD_DSP::UpdateSmartAmpLoopbackStreamState`, `0x10a4a8`, and
`AMD_DSP::SmartAMPProcessThread`, `0x10faf4` — dead code on this Intel ADL-P machine, kept
only as an architectural reference) shows a worker thread owning a private HDA capture DMA on
the loopback ADC and pushing level data to a DSP object via a vtable call carrying a GUID
`{0x40efbea0-1c8e-9ac4-db38-e1d528bceeb6}`-shaped blob. That is the AMD analogue of the
Intel "Transport B" SST feedback path (`FUN_00239f14`, codec vtable `+0x460`) already flagged
in §5.2 as *not traced*; if a further session wants to keep chasing the ADC-silence question
inside `RTKVHD64.sys` rather than at the firmware/BIOS/SST level, that untraced Intel function
is the better lead than the KsProperty interface this section covers.

## 9. Tracing the Intel "Transport B" feedback function (RE, 2026-10-12)

Followed up on §8.2's lead: fully decompiled `FUN_00239f14` (renamed
`RtkAmp_ViAdcStreamStateChanged`) and everything it calls, to settle whether the codec vtable
hooks flagged as "not traced" in §5.4 do anything beyond the already-documented ADC bind verb.

### 9.1 What the function does

`RtkAmp_ViAdcStreamStateChanged(dev, newStreamTag)` is called on every codec stream-state
change (confirmed: this is the "Codec vtable +0x460" callback from §5.2 step 5b). Body, in
order:

| Step | Action | On this hardware (ALC274, 1462:131e) |
|---|---|---|
| 1 | If `dev+0x4418` (`ADCForI2SIn`/`SmartAMPVILoopbackADCId` registry override) is set: reconfigure the alt ADC (mute/unmute, format, stream tag) | **inactive** — no `ExtAmp` registry key on this machine (§1) |
| 2 | Call `RtkAmp_BindViAdcStreamTag` (`0x4c6a94`) on `dev+0x1f98` | **active** — this is the real work, see 9.2 |
| 3 | Cache the raw stream-tag byte at `dev+0x1fa0+0xe4`, with two WPP trace calls around it | bookkeeping only, no hardware effect |
| 4 | If `dev+0xbf8 != 0`: call its vtable `+0x460` | **dead** — `dev+0xbf8` is never written to a non-null value anywhere in this binary (grepped the full decompile of the one constructor that touches the field, `AzX_DeviceConstructor`/`0x21be6c`, and the one destructor, `AzX_DeviceDestructor`/`0x21dd04`; both only ever write 0 to it). So this branch never fires on any SKU this driver supports, as far as static analysis shows |
| 5 | If `dev+0x528 != 0`: call its vtable `+0x250` | **inert** — `dev+0x528` is non-null (it's the per-codec extension object, `AzCALC274_Constructor`/`0x5a4920`'s result), but ALC274's vtable slot `+0x250` is never overridden: it resolves to the shared default stub at `0x2bdf8`, which is literally `ret 0` |

### 9.2 `RtkAmp_BindViAdcStreamTag` (`0x4c6a94`)

Selects ADC 0x07 (field `+0x174==2`, the ALC274 case) or an alternate NID (`+0x174==1`, a
different codec — gated by `dev+0x4594==0x245`, same condition as the unrelated NID-0x5c block
in §5.2 step 0) and issues `SET_CHANNEL_STREAMID` with the new tag. That's it — this is exactly
the verb the real ETL trace shows at every V/I start/stop (§7.3: `ADC 0x07 SET_CHANNEL_STREAMID
0x30`). The `+0x174==1` branch additionally toggles COEF idx `0x10` bit 8 and idx `0x8c` bit 14
on NID `0x5c` on unbind, but that branch doesn't execute for ALC274.

### 9.3 `AzCALC274_Constructor` (`0x5a4920`) and its two deferred timers

The ALC274 extension object (allocated once, stored at `dev+0x528`) hardcodes `dev+0x1f60 =
0x18` — the V/I sense pin NID — plus `dev+0x1f68=0x17`, `dev+0x1f6c=0x15`, `dev+0x2098=0x1b`,
`dev+0x20a0=0x1b` (other fixed pin NIDs, not V/I-related). It also arms two deferred-timer
callbacks (`0x5a934c` at an 8000-unit delay, `0x5a9410` at 3000): decompiled both, and they are
generic headphone-jack depop/click-avoidance housekeeping (a COEF bit toggle gated on a widget
flag, and an event-signal/semaphore release gated on a different capability bit) — unrelated to
the amp or V/I.

### 9.4 Verdict

**Confirmed, high confidence: `RtkAmp_ViAdcStreamStateChanged` and the ALC274 extension object
do nothing beyond the single `SET_CHANNEL_STREAMID` verb already captured in the real Windows
trace.** Both of the codec-vtable hook chains flagged as unknown in §5.4 resolve to dead
branches for this exact codec/SKU (one never-populated field, one never-overridden default
stub). This closes §5.4's open item and removes the last unexamined code path inside
`RTKVHD64.sys` around the V/I start sequence.

Combined with §8's KsProperty result, **RTKVHD64.sys and RltkAPOU642.dll are now exhausted as
leads for the ADC-0x07 silence** (§6/§7.6): everything either replicates a verb already
reproduced on Linux, is calibration bookkeeping downstream of the APO, or is dead code on this
platform/codec. What remains unexplained is, by elimination, outside these two binaries —
most likely the Intel audio DSP/SST driver's or firmware's I2S-RX configuration for the
speaker-feedback link, or something the BIOS/EC sets up at boot that never appears as an HDA
verb. Getting further needs one of: a Windows I2S/SNDW bus trace (different driver than
RTKVHD64.sys), decompiling the Intel SST/cAVS Windows driver itself, or accepting the gap and
building Linux speaker protection on a synthetic/estimated R0 instead of live V/I telemetry
(the approach `SPKPROT-R0.md`'s "Linux daemon recipe" already sketches).

### 7.7 The Intel DSP is not the gap (2026-10-13)

A Windows-side conclusion proposed that the missing piece is the Intel SST/cAVS driver's
I2S-RX setup for a speaker feedback link. Refuted on two counts:
- The firmware NHLT (the table the DSP driver uses for every I2S/SSP port) has three
  endpoints: SSP2 render + capture with device type 0 (Bluetooth) and the PDM DMIC array.
  There is no speaker/amp or feedback I2S endpoint, so V/I cannot reach the DSP over SSP; it
  has to come through the codec (ADC 0x07), which is what RTKVHD64 binds. `hdxsstmsi.inf`
  `SSTPPCfg` only lists APO CLSIDs allowed on the SST chains, no ports or feedback routing.
- On the legacy snd-hda-intel driver (no DSP in the path, §7.6) ADC 0x07 also reads exact
  zeros; nothing on the DSP side can change what the codec converter receives from pin 0x18.
Answered in §10: amp `0xc091` bit 4, and the earlier runs had no playback.

## 10. V/I sense works on Linux (2026-10-13)

**Gate: RT1316 register `0xc091` bit 4.** With `c091 = 0x01` (what firmware leaves, and what
the kernel driver kept, since it runs no INIT or mode event at probe by default) the amp drives
exact zeros on its sense output. With `c091 = 0x11` (written by Windows at driver load, in INIT and
in both BASIC_MODE and ADVANCE_MODE) ADC 0x07 carries live V/I. A/B in one session, legacy
snd-hda-intel, card 0, playback audible both times: `vi-c091-01` zeros, `vi-c091-11` data. Nothing
else is needed: the §4 codec path (pin 0x18 IN, 0x24 sel 2, ADC 0x07 unmuted, format 0x0031),
any amp gain (`c012/c013` 0xe7/0xef/0xf7/0xff all give data, they only scale it), COEF 0x10 either
way, speaker on DAC 0x02 or 0x03.

Why the earlier experiments missed it: §6, §7.5 and §7.6 did replay INIT/mode (so `c091 = 0x11`),
but **PipeWire held the playback device and `aplay hw:N,0` failed with EBUSY**; `vi_exp2.py`
did not log aplay's stderr. Without playback the amp sends nothing, so every run read zeros. The
script now logs `rc` and stderr; stop PipeWire (`systemctl --user stop pipewire.socket
pipewire-pulse.socket pipewire pipewire-pulse wireplumber`) before such runs. The Windows trace was
right all along (§7.2): `c091 = 0x11` is set once at driver load, not at V/I start.

### 10.1 Format (confirmed)

2 ch S32_LE at 48 kHz, 24 valid bits. Each sample carries a tag in bits 8-9 (the LSBs of the
24-bit word): ch0 alternates tag 0 / tag 2, ch1 tag 1 / tag 3, frame by frame. With the APO's map
(`SEP_MapFeedbackChannels`, r = 0: `[I0, I1, V0, V1]`): **tag 0 = I left, 1 = I right, 2 = V left,
3 = V right**, each at 24 kHz; V comes one 48 kHz frame after I. Scale: R = 1.622 × V/I
(`vSenseGainDb` 23.6, `iSenseGainDb` 19.4). The "upstream SDW" guess in §1 (`Lv=0`) was wrong.

### 10.2 Measurement

Stepped tones 200 Hz-2 kHz at −30 dBFS, impedance per tone from per-sample time-stamped phasors,
fit of `Z = Re + jωLe + Res/(1 + jQms(f/fs − fs/f))` (numpy grid over fs/Qms, linear LSQ):

| | Re (R0) | fs | Qms | Res | Le |
|---|---|---|---|---|---|
| Left | **4.607 ± 0.036 Ω** | 763 Hz | 4.0 | 3.2 Ω | 146 µH |
| Right | **4.380 ± 0.053 Ω** | 723 Hz | 4.8 | 3.5 Ω | 143 µH |

Windows R0 over six calibrations: L 4.540 (sd 0.013), R 4.329 (sd 0.019) Ω, so Linux reads
+1.5 % / +1.2 % (a few °C of voice-coil warming after the tones would explain part of it).
The fit depends on the V-to-I sample timing within a tag group, which is not pinned down (the
1 kHz phase moved by ~2 frames between runs): V stamped one frame earlier fits as well (rms 0.110
vs 0.113 Ω) and gives L 4.684 / R 4.449 Ω; one frame later fits clearly worse (rms 0.19-0.22 Ω,
4.43 / 4.21 Ω). So Linux R0 = **L 4.61-4.68, R 4.38-4.45 Ω, +1.5 to +3 % vs Windows**. Settling
the timing (a delay estimate from the motional phase, or the APO's `SEP_MapFeedbackChannels`
rotation handling) would narrow it. The APO's
17.578 Hz band looked unusable here (a −35 dBFS 17.6 Hz pilot gave V of ~3 counts vs ~200
expected), but that was a silence gate, not a filter, see §10.4: low frequencies pass once the
chain is awake.

Tools (scratch, `~/.cache/claude-scratch/linux-msi-ms16v5/`): `vi_exp2.py` (capture + redirect),
`vi_demux.py` (per-window V, I, |Z| at one frequency), `vi_sweep2.py` + `vi_fit.py` (sweep and
fit), `ampr.py`/`ampw.py` (amp registers over the bridge), `sweep2_s32.wav`.

### 10.3 Driver consequence

`snd-hda-scodec-rt1316` must leave `c091 = 0x11`: run the current mode event (BASIC_MODE or
ADVANCE_MODE, both write it) at probe and after state loss, not only when `init_replay=1` or when
the mode control changes.

### 10.4 No low cut: a silence gate (2026-10-14)

Stepped tones (0.6 s, 30 ms fades) through PipeWire and with `aplay -D hw:0,0` (PipeWire stopped),
V/I recorded from `hw:0,2`, 10 s of digital silence before the first tone. In **ascending** order
(17.6 Hz first) everything below ~62 Hz looked cut: −16..−21 dB at 60 Hz, −44..−49 dB at 50 Hz,
flat from 70 Hz. That looked like a steep high-pass and was the same at 44.1/48/96 kHz, per
speaker, at −30 and −12 dBFS, with the vendor INIT, and with the speaker on DAC 0x02 as on
Windows. It is not a filter:

- **Descending order** (1 kHz first, then down to 17.6 Hz, same file format and level): flat
  within 1 dB down to 17.6 Hz, |Z| 4.4-5.0 Ω at every step.
- The Windows calibration tone (`bass60.wav`, 40 Hz at −10.5 dBFS from the start of the stream)
  arrives at full level (V 0.0108 V, |Z(40 Hz)| L 4.70 / R 4.51 Ω).

So after a stretch of digital silence the chain sits in a silent state that a low-frequency tone
alone does not end, while ≥70 Hz at −30 dBFS does; once awake it stays awake through low tones
(the 60 ms of fades between steps do not re-arm it). The earlier 17.6 Hz pilot test started from
silence, hence its −36 dB. Music is not affected. It is the RT1316 silence detection, confirmed by toggling it: `c093` = 0x00 alone
changes nothing (ascending sweep still gated), `c093` = 0x00 plus `cf02` = 0x10, the pair the
Windows driver writes (`RtkAmp_SetSilenceDetect`) around R0 calibration, makes the ascending sweep
from silence flat from 17.6 Hz to 1 kHz (within 0.7 dB, |Z| 4.1-4.8 Ω). Restored to 0x80 / 0x00
afterwards. So silence detection keeps the output muted after silence until content of roughly
70 Hz or more arrives; a pure low pilot never opens it. An R0 measurement on Linux must turn it
off as Windows does; the driver exposes it as `RT1316 Silence Detect Switch` (kernel patch 0008).
With the switch off, |Z| at 17.6 Hz reads L 4.59 / R 4.31 Ω, against Windows' calibrated R0 of
4.54 / 4.33 Ω. After switching it back on, the mute did not re-arm for a sweep started 2 s later
but did after a 20 s pause. The DC drift
of the sense path after power-up (τ ≈ 0.35 s, identical in V and I) is real and separate.

Windows' estimator replayed on the Linux capture of `bass60.wav`: at its decompiled 17.578 Hz band
R = 3.27 ± 0.90 / 2.74 ± 0.87 Ω (per 52.5 ms update); with the band at 35.16 Hz (twice f0, as if the
estimator were initialised for 12 kHz and fed 24 kHz) 4.48 ± 0.69 / 4.38 ± 0.50 Ω, within ~1 % of
Windows' 4.54 / 4.33 Ω; at 40 Hz 4.65 ± 0.19 / 4.50 ± 0.08 Ω. Static analysis of the live APO
(regmap/static/APO-DCR-RATE.md) says Windows configures the estimator for 24 kHz and feeds it
24 kHz, so its band is at 17.578 Hz (decimate flag always 0); the 35 Hz match above is not
explained by a rate mismatch. Data: scratch
`lowcut/`.
