# RT1316 V/I sense on Linux: feasibility (gate G4, bead linux-msi-ms16v5-8ep.1)

Verdict: **feasible with changes, confidence medium (~70%)**.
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
