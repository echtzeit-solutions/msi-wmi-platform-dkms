# speakersafetyd on the MS-16V5

Speaker protection for the RT1316 amp: the daemon is the `msi-ms16v5` branch
of a fork of [speakersafetyd](https://github.com/AsahiLinux/speakersafetyd)
(Asahi Linux's speaker protection daemon) that adds a resistance model
(`src/resistance.rs`: voice-coil temperature from the V/I sense data, the
algorithm of `../SPKPROT-R0.md`) and the RT1316 integration. The fork is not
public yet; until it is, this installer cannot be used without a copy of it.
It needs the RT1316 kernel modules from `../rt1316-dkms` (interlock, silence
detection and pilot tone switches, V/I sense PCM on device 2).

```sh
sudo ./install.sh [--pilot=filter|amp|none] [--silence=continuous|gated] [--force] /path/to/speakersafetyd
systemctl --user restart pipewire wireplumber
speakersafetyctl calibrate             # once, speakers cold, nothing playing
speakersafetyctl                       # status
sudo ./install.sh --uninstall /path/to/speakersafetyd
```

The checkout path is required: as the last argument, or in `SPEAKERSAFETYD_SRC`
(`sudo SPEAKERSAFETYD_SRC=… ./install.sh`). The installer builds it as the
invoking user (`cargo build --release`, with that user's `~/.cargo/bin/cargo`
or `cargo` on the `PATH`), then installs as root. It refuses to install on a
machine that is neither an MS-16V5 (codec SSID 1462:131e) nor has the RT1316
DKMS modules; `--force` overrides that.

What gets installed:

| File | Purpose |
|---|---|
| `/usr/local/bin/speakersafetyd`, `/usr/local/share/speakersafetyd/` | the daemon and machine configs |
| `/usr/local/bin/speakersafetyctl` | status, and the r0 calibration through the daemon |
| `/etc/systemd/system/speakersafetyd.service` | runs as the static `speakersafetyd` user (`/etc/sysusers.d`) |
| `/etc/udev/rules.d/95-speakersafetyd.rules` | starts the service when the V/I sense PCM of this machine appears |
| `/etc/dbus-1/system.d/org.asahilinux.SpeakerSafety1.conf` | status on the system bus (mode, coil temperatures) and `Calibrate` |
| `/usr/share/polkit-1/actions/org.asahilinux.SpeakerSafety1.policy` | who may calibrate: admin authentication |
| `/etc/pipewire/pipewire.conf.d/ms16v5-spkprot-pilot.conf` | `--pilot=filter` only: the pilot filter ("Speaker protection pilot"), a WirePlumber smart filter in front of the speaker sink |
| `/etc/default/speakersafetyd` | the daemon's pilot source and silence policy (`SPEAKERSAFETYD_ARGS`) |
| `/etc/wireplumber/wireplumber.conf.d/ms16v5-spkprot.conf` | `alsa.udev.expose-busy`: PipeWire otherwise hides the whole card while the daemon holds hw:PCH,2 |
| `/lib/firmware/updates/intel/sof-tplg/sof-hda-generic-2ch-altcap.tplg` | the SOF topology with the V/I capture PCM (`../sof`) |

The pilot (17.578 Hz) comes from one of two sources, or there is none
(`--pilot`); never both, as two pilots at the same frequency beat:

- `--pilot=filter` (default): the speaker sink stays the default and keeps
  its volume; WirePlumber links every stream to it through the pilot filter,
  which mixes in the pilot while the program has signal. The pilot scales with
  the volume, so at low volume it gets too weak for an estimate. Open
  problem: below roughly half volume the estimate reads low (the coil looks
  colder than it is), and at very low volume there is none.
- `--pilot=amp`: the RT1316 adds its own pilot (the Windows driver's
  PROTECTION_ON, c00b bit 3), about 19 mV after every volume stage, so the
  estimate holds at any volume. Needs the RT1316 driver with the
  `RT1316 Pilot Tone Switch`; the daemon switches it on and the pilot filter is
  not installed. r0 must be calibrated with this pilot.
- `--pilot=none` (or `--no-pilot`): no pilot at all; the daemon runs with
  `--no-pilot`, estimates on program content only (like the Windows driver)
  and unlocks the volume even while it has no estimate. This trades the
  fail-safe below for Windows' behaviour. Calibration still needs a pilot:
  `speakersafetyctl calibrate --pilot` plays one.

With `--pilot=filter` or `--pilot=amp`, a missing pilot (the filter not
loaded, the switch off) means no estimate, and the kernel keeps the speakers
at the capped Basic level: the fail-safe default.

Silence policy (`--silence`): `continuous` (default) keeps the amp's silence
detection off, so an amp pilot plays through digital silence and the
estimate stays live. `gated` keeps it on, as Windows does: the amp idles in
digital silence, the estimate pauses, and the unlock carries over the gap
and the few seconds the estimate needs to come back.

Calibration: `speakersafetyctl calibrate` plays a quiet 60 Hz keep-alive to
the default sink (through the pilot filter, which then adds the pilot, or to
the amp, which adds its own) and asks the daemon to measure, with silence
detection off meanwhile.
The daemon keeps the volume capped meanwhile, waits for the pilot to settle,
averages 10 s, writes `/var/lib/speakersafetyd/calibration.conf` and applies
it at once. It refuses within 5 minutes of playback that heated the
speakers (`--force` overrides) and needs admin authentication (polkit; root
is always allowed). `--pilot` plays the pilot itself, for a setup without
the pilot filter; it is refused with the amp pilot.

Status: `speakersafetyctl`, or the D-Bus interface directly:

```sh
busctl introspect org.asahilinux.SpeakerSafety1 /org/asahilinux/SpeakerSafety1/speaker/Left
```
