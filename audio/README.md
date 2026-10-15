# Audio: RT1316 smart amplifier behind a Realtek HDA codec

The MSI Stealth GS66 12UHS (MS-16V5, codec ALC274, SSID 1462:131e) drives its speakers
through a Realtek RT1316 smart amplifier that sits **behind the HDA codec**, on the codec's
internal I2C master. It is not in ACPI, not on a host I2C bus and not on SoundWire, so
upstream Linux never touches it: firmware switches it on at boot and leaves it there. This
directory has what it takes to drive it as Windows does: kernel patches, a speaker protection
daemon, a SOF topology, PipeWire/WirePlumber configuration, and the reverse-engineering notes
and Rust tools behind them.

The same arrangement (a Realtek RT1305/1308/1316/1318 behind a Realtek HDA codec) is found in
many other laptops and tablets: MSI's 2021+ gaming line, Razer Blade, Tongfang, Huawei, LG,
ASUS, Clevo. The bridge protocol, the tuning database format, the RT1316 register map and the
driver are chip-generic; only the quirk entries and the PipeWire node names are specific to
this machine. See [Other machines](#other-machines).

## Linux vs Windows

| | Windows (Realtek driver + APO) | Stock Linux | Linux with this directory |
|---|---|---|---|
| Amp initialisation | vendor INIT script from `RTAIODAT.DAT` | firmware state | the same INIT (39 writes), as named register tables |
| Amp power | on per stream | always on | on at PCM prepare, off at cleanup; off over suspend |
| Gain | Basic, Advance (+3 dB) once speaker protection has a calibrated R0 | firmware level | Basic; Advance level unlocked only by the protection daemon |
| V/I sense (speaker voltage/current feedback) | captured by the driver for the APO | not reachable | capture PCM (device 2 on legacy HDA, PCM 8 under SOF) |
| Thermal speaker protection | APO, R0 from a 17.578 Hz pilot | none | speakersafetyd (resistance model, same estimator frequency) |
| Silence detection | on | on (fades in the first ~200 ms after a pause) | off by default, switchable |
| Voicing EQ | host-side APO curves | none | none yet (open: no Linux curve for this machine) |
| Excursion limiter | APO | none | none (out of scope so far) |

## Safety

The amplifier can drive the speakers harder than they survive for long. Two layers keep that
from happening:

- **Kernel interlock.** The RT1316 driver caps `Left/Right Speaker Volume` at the Basic level
  until the client that locked them (speakersafetyd) keeps writing the unlock word during
  playback. If the daemon stops, crashes or loses its estimate, the cap returns within 250 ms.
  `RT1316 Amp Mode` stays on Basic; Advance is meant only together with speaker protection.
- **speakersafetyd.** It estimates each voice coil's temperature from the V/I sense data and
  lowers the gain before it gets hot, as the Windows APO does. It needs a per-unit cold
  resistance (`speakersafetyctl calibrate`, speakers cold, nothing playing).

The DKMS package keeps `AUTOINSTALL` off until the hardware verification is finished (open:
hibernate/S4 resume and a full regmap comparison): rerun its installer after each kernel
update. Nothing here writes eFuses or other one-time-programmable state (see
`regmap/static/HAZARD-COEFS-EFUSE.md`).

## Install

Every installer takes no argument to install and `--uninstall` to remove, and runs as root.

1. **Kernel modules**, `rt1316-dkms/` (Ubuntu 7.0.0-N-generic kernels; other distributions
   apply the patches themselves, see its README):
   `sudo rt1316-dkms/install-dkms.sh`
2. **SOF topology**, `sof/`: the V/I capture PCM under SOF, which the stock kernels use on
   this machine. `speakersafetyd/install.sh` installs it; `sof/README.md` has the manual step.
3. **speakersafetyd**, `speakersafetyd/`: the daemon, its systemd/udev/D-Bus/polkit files,
   and the PipeWire and WirePlumber drop-ins below. Needs the daemon's source checkout (not
   public yet, see its README):
   `sudo speakersafetyd/install.sh /path/to/speakersafetyd`
4. **PipeWire / WirePlumber**: `wireplumber/ms16v5-spkprot.conf` (keeps the card visible while
   the daemon holds the V/I PCM) is installed by step 3. With `--pilot=filter` (the default is
   the amplifier's own pilot) step 3 also installs `pipewire/ms16v5-spkprot-pilot.conf`, the
   pilot filter in front of the speaker sink. Then, as the desktop user:
   `systemctl --user restart pipewire wireplumber` and `speakersafetyctl calibrate`.

Reboot (or reload `snd_sof_pci_intel_tgl`) after step 1.

**Uninstall** in the reverse order: `sudo speakersafetyd/install.sh --uninstall /path/to/speakersafetyd`
(removes the daemon, the drop-ins and the topology), restart PipeWire, then
`sudo rt1316-dkms/install-dkms.sh --uninstall` and reboot.

## Documents

| File | What |
|---|---|
| `rt1316-dkms/README.md` | the kernel patch series, the driver's controls and module parameters, other distros |
| `sof/README.md` | the SOF V/I capture topology and how it is built |
| `speakersafetyd/README.md` | the protection daemon's installation, pilot sources, calibration |
| `REGISTERS.md` | overview: what each register, COEF, event and opcode does and how we know |
| `RTKAMPI-PROTOCOL.md` | `RTAIODAT.DAT`, the RTKAMPI amp scripts, the codec I2C bridge, the RTAM file, `rtk amp` |
| `VI-SENSE.md` | the RT1316 V/I sense stream: Windows path, Linux capture, slot tags, impedance |
| `SPKPROT-R0.md` | how the Windows APO measures the coil resistance R0 and limits temperature |
| `WINDOWS-TRACE.md` | how to capture a Windows codec-verb and V/I trace (ETW) |
| `regmap/RT1316-REGISTERS.md` | the full RT1316 register map with sources per register |
| `regmap/RT1316-RE-CORROBORATION.md` | independent re-check of each measured RT1316 bit against vendor code and data |
| `regmap/ALC274-COEF-VERBS.md` | ALC274 vendor COEFs and verbs the Windows driver uses |
| `regmap/RTKVHD64-NAMES.md` | names recovered for the Windows driver's functions and registry keys |
| `regmap/RTKVHD64-WRITE-PATHS.md` (+ `.tsv`) | every hardware write in the Windows driver traced to its triggers |
| `regmap/HW-EQ.md` | hardware EQ/DRC ("voicing") paths in the Windows stack |
| `regmap/DAT-CENSUS.md` | which SKUs in the tuning database carry EQ/DRC/amp/protection data |
| `regmap/static/*.md` | focused static-analysis notes (COEF reachability, APO estimator rate, eFuse hazards, thermal routing) |
| `ghidra/*.java` | Ghidra scripts that apply the recovered labels to the Windows binaries |

Raw experiment captures (register snapshots, bit experiments, loudness tests) are not
published; the documents state the findings.

## Rust crates

A Cargo workspace (`cargo build --workspace`, `cargo test --workspace`), licensed
`MIT OR Apache-2.0` (`LICENSE-MIT`, `LICENSE-APACHE`).

| Crate | What |
|---|---|
| `rtaiodat` | parser for `RTAIODAT.DAT`, Realtek's per-model tuning database |
| `rtkampi` | decoder for the RTKAMPI amp scripts in it (events, bus ops) |
| `hda-bridge` | the Realtek codec's I2C bridge (vendor COEF mailbox on NID 0x20) from userspace over hwdep; **writes to hardware** |
| `rtam` | encoder/parser for the RTAM tuning file older kernel driver versions loaded |
| `rtk-regs` | provenance-tagged register maps: RT1316, ALC274 COEFs and bridge, V/I stream |
| `etl` | minimal reader for Windows ETW `.etl` traces |
| `rtk-tool` | the command-line tool; its binary is **`rtk`** (`cargo run -p rtk-tool -- …` or `cargo install --path crates/rtk-tool`) |

`rtk` subcommands: `inventory`, `dump`, `census`, `eq` (tuning database, read-only), `emit-c`,
`emit-fw`, `fw-dump`, `oracle`, `etl`, `regs` (offline), and `probe`, `amp` (hardware).

**Hardware access** (`rtk probe`, `rtk amp`, anything on `hda-bridge`): the tool bypasses the
kernel's `coef_mutex`; use it only while no driver touches the bridge. PipeWire may keep playing
meanwhile. `ADVANCE_MODE` raises amp gain (Windows pairs it with host-side protection): keep the
volume moderate. `rtk probe` and `rtk amp` (except `--dry-run`) refuse to open the bridge while
any `/sys/bus/auxiliary/devices/snd_hda_codec_realtek_lib.*` has a `driver` bound; read through
the driver's regmap debugfs instead, unbind/unload `snd_hda_scodec_rt1316`, or pass the global
`--force-bridge`. `rtk amp` also refuses an unknown chip, widths differing from the tuning, a
tuning SSID that differs from the codec's (unless `--force-ssid`), a wrong or unidentifiable amp,
and a busy bridge.

## RTAIODAT.DAT

No Realtek data is in this repository. Most `rtk` commands and some tests need the tuning
database from a Realtek HD Audio Windows driver package:

- from an installed Windows: `Windows\System32\DriverStore\FileRepository\hdx*.inf_*\RTAIODAT.DAT`;
- or from the Microsoft Update Catalog: search "Realtek - MEDIA", download the cab, and
  extract it (`cabextract`). Version 6.0.9782.1 (2024) has the most SKUs.

Put it in `audio/data/` (gitignored) and pass `--dat PATH` or set `RTAIODAT`:

```sh
export RTAIODAT=$PWD/data/RTAIODAT.DAT
cargo run -p rtk-tool -- dump 1462:131e
RTAIODAT=$PWD/data/RTAIODAT.DAT RTAIODAT_NEW=$PWD/data/RTAIODAT-msupdate-6.0.9782.1.DAT \
    cargo test --workspace -- --ignored   # the tests against the real files
```

`RTAIODAT` is the 2022 database the MS-16V5 shipped with; `RTAIODAT_NEW` is the 2024 one
(6.0.9782.1), needed only by the tests that check the newer SKUs.

## Other machines

- **Kernel**: `rt1316-dkms/README.md`, "Other distros / other machines": how to tell whether
  a machine has a hidden amp (`rtk probe`), the `alc274-msi-rt1316` board model, and what to
  report.
- **PipeWire/WirePlumber**: the pilot filter attaches to the speaker sink by exact node name,
  one instance per name: `alsa_output.pci-0000_00_1f.3-platform-skl_hda_dsp_generic.HiFi__Speaker__sink`
  (SOF) and `alsa_output.pci-0000_00_1f.3.analog-stereo` (legacy HDA). On another machine, look
  up the speaker sink with `pw-cli ls Node` or `wpctl inspect <id>` (`node.name`) and change
  `filter.smart.target` (and the filter's `node.name`/`filter.smart.name`, to keep them
  unique) in a copy of `pipewire/ms16v5-spkprot-pilot.conf`. `wireplumber/ms16v5-spkprot.conf`
  is machine-independent.
- **speakersafetyd** needs a machine config for the speakers (resistance, thermal constants,
  the V/I PCM); the vendor values for other SKUs are in their `RTSPKPT` blobs in
  `RTAIODAT.DAT` (`SPKPROT-R0.md` §4).
