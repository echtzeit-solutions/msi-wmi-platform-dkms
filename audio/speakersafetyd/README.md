# speakersafetyd on the MS-16V5

Speaker protection for the RT1316 amp: the daemon is the `msi-ms16v5` branch
of the speakersafetyd fork (`~/src-laptop/speakersafetyd`); it needs the
RT1316 kernel modules from `../rt1316-dkms` (interlock, silence detection
switch, V/I sense PCM on device 2).

```sh
sudo ./install.sh [path to the speakersafetyd checkout]
systemctl --user restart pipewire wireplumber
speakersafetyctl calibrate             # once, speakers cold, nothing playing
speakersafetyctl                       # status
sudo ./install.sh --uninstall
```

What gets installed:

| File | Purpose |
|---|---|
| `/usr/local/bin/speakersafetyd`, `/usr/local/share/speakersafetyd/` | the daemon and machine configs |
| `/usr/local/bin/speakersafetyctl` | status, and the r0 calibration through the daemon |
| `/etc/systemd/system/speakersafetyd.service` | runs as the static `speakersafetyd` user (`/etc/sysusers.d`) |
| `/etc/udev/rules.d/95-speakersafetyd.rules` | starts the service when the V/I sense PCM of this machine appears |
| `/etc/dbus-1/system.d/org.asahilinux.SpeakerSafety1.conf` | status on the system bus (mode, coil temperatures) and `Calibrate` |
| `/usr/share/polkit-1/actions/org.asahilinux.SpeakerSafety1.policy` | who may calibrate: admin authentication |
| `/etc/pipewire/pipewire.conf.d/ms16v5-spkprot-pilot.conf` | the pilot sink ("Speakers (protection pilot)"), default by priority |
| `/etc/wireplumber/wireplumber.conf.d/ms16v5-spkprot.conf` | `alsa.udev.expose-busy`: PipeWire otherwise hides the whole card while the daemon holds hw:PCH,2 |

Use the pilot sink's volume and keep the hardware sink at 100 %: the pilot
is mixed in after the pilot sink's volume, so its level at the speaker
then stays fixed. Without the pilot (another sink chosen, or the chain not
loaded) the daemon gets no estimate and the kernel keeps the speakers at
the capped Basic level.

Calibration: `speakersafetyctl calibrate` plays silence to the default sink
(the pilot sink, so the pilot plays alone) and asks the daemon to measure.
The daemon keeps the volume capped meanwhile, waits for the pilot to settle,
averages 10 s, writes `/var/lib/speakersafetyd/calibration.conf` and applies
it at once. It refuses within 5 minutes of playback that heated the
speakers (`--force` overrides) and needs admin authentication (polkit; root
is always allowed). `--pilot` plays the pilot itself, for a setup without
the pilot sink.

Status: `speakersafetyctl`, or the D-Bus interface directly:

```sh
busctl introspect org.asahilinux.SpeakerSafety1 /org/asahilinux/SpeakerSafety1/speaker/Left
```
