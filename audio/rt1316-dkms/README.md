# RT1316 speaker amplifier support (DKMS)

The ALC274 codec of the MSI Stealth GS66 12UHS (MS-16V5, SSID 1462:131e) drives a
hidden RT1316 smart amplifier through its internal I2C master. Upstream Linux never
touches it: firmware initialises it once and leaves it powered. This package builds
the patch series from `dkms/patches/7.0.0/` against Ubuntu's `linux-source-7.0.0`:

1. `ASoC: hdac_hda: remove the codec driver before dropping the link`: under
   SOF the codec stopped answering before the amplifier driver was unbound, so
   it could not switch the amplifier back on.
2. `ALSA: hda/realtek: add helpers for the codec-internal I2C master`: bridge
   transactions, a regmap bus and an auxiliary device per amplifier.
3. `ASoC: rt1316: validate bq-params count`: an out-of-bounds fix.
4. `ASoC: rt1316: split common code into rt1316-lib`: shared register tables.
5. `ALSA: hda: add RT1316 side codec on the Realtek codec I2C master`:
   `snd-hda-scodec-rt1316`.
6. `ALSA: hda: rt1316: add a speaker safety interlock`: the kernel half of the
   speakersafetyd contract.
7. `ALSA: hda/realtek: MSI Stealth GS66 12UHS: drive the RT1316 amplifier`: the
   quirk (`model=alc274-msi-rt1316` for other machines).
8. `ALSA: hda: rt1316: add a silence detection switch`: lets a protection daemon turn
   off the amp's silence detection, which otherwise mutes a low-frequency pilot.
9. `ALSA: hda/realtek: MS-16V5: capture the RT1316 I/V sense data`: the V/I sense
   stream as its own capture PCM, `ALC274 Alt Analog` (device 2).
10. `ASoC: Intel: skl_hda_dsp_generic: add the HDA Alt Analog link for MS-16V5`: the
   same stream under SOF (which the stock kernels select on this machine), as a third
   HDA link, BE ID 9.
11. `ASoC: SOF: pci: use the Alt Analog capture topology on MS-16V5`: selects
   `sof-hda-generic-2ch-altcap.tplg` (`../sof`), PCM 8 `HDA Alt Analog`.
12. `ALSA: hda: rt1316: notify Speaker Sample Rate changes`: lets the protection daemon
   sleep while idle instead of polling.
13. `ALSA: hda: rt1316: switch the amplifier off at system suspend`: a stream open over
   suspend left the amplifier powered through s2idle.
14. `ALSA: hda/realtek: i2c bridge: wait for START and BUSY to clear`: the bridge poll
   checked BUSY alone, so a transfer could be read back before it had started.
15. `ALSA: hda: rt1316: keep silence detection off by default`: it faded in the first
   ~200 ms of every sound after a pause.
16. `ALSA: hda: rt1316: run the vendor initialisation by default`: start from the vendor's
   register state, as Windows does.
17. `ALSA: hda: rt1316: add a switch for the amplifier's pilot tone`: the amp's own
   17.578 Hz pilot (the vendor's PROTECTION_ON), for a protection daemon.

The series is maintained as commits on the `audio-rt1316` branch of
`~/src-laptop/linux-audio` (a worktree of the mainline clone) and exported with
`git format-patch`; patch 0007 differs between 7.0 and 7.3 (its table entries).

Eight modules land in `/updates/dkms`: `snd-hda-codec-realtek-lib`,
`snd-hda-codec-alc269`, `snd-soc-rt1316-lib`, `snd-hda-scodec-rt1316`,
`snd-soc-hdac-hda`, `snd-soc-intel-sof-board-helpers`, `snd-soc-skl_hda_dsp` and
`snd-sof-pci`. The rebuilt realtek lib and hdac_hda keep the exported symbol CRCs
of the distribution kernel, so the in-tree `alc*` and SOF modules still load
against them. The rebuilt SOF board helpers do not: `struct sof_card_private`
gains a field, so other Intel SOF machine drivers would fail their symbol
version checks against them. That is fine on the MS-16V5, whose only machine
driver (`skl_hda_dsp_generic`) is rebuilt with them.

```sh
sudo apt install linux-source-7.0.0 dkms
sudo ./install-dkms.sh            # build + install for the newest 7.0.0 kernel
sudo ./install-dkms.sh remove
```

`AUTOINSTALL` is off until the verification ladder (bead E2f) has passed.

## What the driver does

- Checks the chip ID (0x10ec/0x1316) through the bridge before anything else.
- Switches the amplifier on at PCM prepare and off at cleanup (Windows does the
  same; Linux otherwise keeps it on all the time). Mixer control
  `RT1316 Power Gating Switch`, module parameter `power_gating`.
- Mixer controls `RT1316 DAC Volume Ramp`, `RT1316 Isense Switch`,
  `RT1316 Vsense Switch`, and `RT1316 Amp Mode` (Basic/Advance gain presets
  0xef/0xf7, the vendor values for this machine). Advance is meant for use with speaker protection
  (Windows enables it only with calibrated speaker resistance); leave it on Basic.
- Speaker safety interlock (the speakersafetyd contract): `Left/Right Speaker
  Volume` (0.375 dB/step, 0 dB = Advance level) are capped at the Basic level
  until the client that locked them writes `0xdec1be15` to `Speaker Volume
  Unlock` at least every 250 ms of playback. `Speaker Sample Rate` reports the
  speaker rate while playing. Module parameter `interlock=0` removes the cap.
- Sets up the I/V sense output at probe (`DAI_CTRL1`, `IV_TX_CTRL`). Firmware leaves
  `0xc091` bit 4 clear, which holds the I/V sense output (codec ADC 0x07 loopback) at
  zero; see `../VI-SENSE.md` §10.
- Runs the vendor's complete INIT (39 writes) on probe and after a state loss, as
  Windows does at driver load; `full_init=0` keeps the firmware state instead.
- `RT1316 Silence Detect Switch` (default off; `silence_detect=1` keeps it on, as firmware
  leaves it). With it on, the amp mutes its output after about half a second of digital
  silence: the first ~200 ms of the next sound fade in (muted ~140 ms, then a ramp), and a
  low tone alone (e.g. a 17.6 Hz R0 pilot) never reaches the speaker. Off takes two
  registers (`0xc093` bit 7 clear, `0xcf02` bit 4 set).
- `RT1316 Pilot Tone Switch` (default off; module parameter `pilot_tone`): `0xc00b`
  bit 3, the vendor's PROTECTION_ON. The amp adds a 17.578 Hz tone of about 19 mV
  (measured 18.7 mV) to the speaker output after every gain stage, so its level does
  not depend on the volume; speakersafetyd measures the coil resistance from it
  (`pilot_source = amp`). Silence detection mutes it with the rest of the output.
  Never together with a pilot mixed into the stream: the two would beat.
- V/I sense capture on device 2 (`arecord -D hw:<card>,2 -f S32_LE -r 48000 -c 2`):
  2-channel frames alternating (I left, I right), (V left, V right), slot tags in bits 9:8.
- Writes the register cache back if the amplifier lost its state over suspend.
- Register access for debugging: `/sys/kernel/debug/regmap/*rt1316*`.

## Register values

The driver needs no tuning file. Its INIT, power, mode and sense tables are named
register writes (`rt1316_init_seq`, `rt1316_sense_tx_seq`), with the names and the
provenance from `../crates/rtk-regs` (`rt1316::seq` is the same table in Rust, and
`cargo test -p rtk-tool named_sequences` checks it against the vendor DAT). Earlier
versions loaded `realtek/rt1316-hda-<ssid>.bin`; an installed copy is now ignored and
can be removed.
