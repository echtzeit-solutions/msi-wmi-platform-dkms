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

Five modules land in `/updates/dkms`: `snd-hda-codec-realtek-lib`,
`snd-hda-codec-alc269`, `snd-soc-rt1316-lib`, `snd-hda-scodec-rt1316` and
`snd-soc-hdac-hda`. The rebuilt realtek lib and hdac_hda keep the exported
symbol CRCs of the distribution kernel, so the in-tree `alc*` and SOF modules
still load against them.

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
  `RT1316 Vsense Switch`, and `RT1316 Amp Mode` (Basic/Advance) when the tuning
  file has both sequences. Advance is meant for use with speaker protection
  (Windows enables it only with calibrated speaker resistance); leave it on Basic.
- Speaker safety interlock (the speakersafetyd contract): `Left/Right Speaker
  Volume` (0.375 dB/step, 0 dB = Advance level) are capped at the Basic level
  until the client that locked them writes `0xdec1be15` to `Speaker Volume
  Unlock` at least every 250 ms of playback. `Speaker Sample Rate` reports the
  speaker rate while playing. Module parameter `interlock=0` removes the cap.
- Runs the current mode sequence at probe. Firmware leaves `0xc091` bit 4 clear, which
  holds the I/V sense output (codec ADC 0x07 loopback) at zero; see `../VI-SENSE.md` §10.
- Writes the register cache back if the amplifier lost its state over suspend.
- Register access for debugging: `/sys/kernel/debug/regmap/*rt1316*`.

## Tuning file

Optional per-model sequences come from `realtek/rt1316-hda-<ssid>.bin` in the
firmware search path. It is generated from your own Windows driver package and
must not be redistributed:

```sh
cd ../ && cargo run -q --offline -p rtk-tool -- --dat data/RTAIODAT.DAT emit-fw 1462:131e
sudo install -D -m644 rt1316-hda-1462131e.bin /lib/firmware/realtek/rt1316-hda-1462131e.bin
```

Without it the driver uses plain power on/off values (`0xc09c` = 0x71/0x70).
Module parameters: `tuning=<name>` overrides the file name, `init_replay=1`
replays the INIT sequence on probe and after a state loss.
