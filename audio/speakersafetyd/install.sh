#!/usr/bin/env bash
# Install speakersafetyd (the msi-ms16v5 fork) with its MS-16V5 integration:
# the daemon and speakersafetyctl, its machine config, systemd unit, udev
# trigger, D-Bus policy, polkit action and service user, the PipeWire pilot
# drop-in and the SOF V/I capture topology. Needs the RT1316 kernel modules
# (../rt1316-dkms). Run with sudo:
#   sudo ./install.sh [--pilot=filter|amp|none] [--silence=continuous|gated] [--force] <speakersafetyd checkout>
#   sudo ./install.sh --uninstall <speakersafetyd checkout>
# The checkout can also come from SPEAKERSAFETYD_SRC (sudo -E or env on the sudo line).
# --pilot=filter (default): the PipeWire pilot filter in front of the speaker sink.
# --pilot=amp: the RT1316's own pilot (needs the driver's pilot_tone support);
#   no pilot filter, as two pilots would beat.
# --pilot=none (or --no-pilot): the daemon measures on program content and
#   keeps the volume unlocked without an estimate, like the Windows driver.
# --silence=continuous (default): the amp's silence detection off, the pilot
#   plays through digital silence. gated: on, as on Windows; the estimate
#   pauses while the amp idles.
# --force: install on a machine that is neither an MS-16V5 (codec SSID
#   1462:131e) nor has the RT1316 DKMS modules.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=../../lib/common.sh
. "$here/../../lib/common.sh"

parse_mode "$@"
pilot=filter silence=continuous force=0 src=${SPEAKERSAFETYD_SRC:-}
for a in "${ARGS[@]}"; do
    case $a in
    --no-pilot) pilot=none ;;
    --pilot=filter | --pilot=amp | --pilot=none) pilot=${a#--pilot=} ;;
    --silence=continuous | --silence=gated) silence=${a#--silence=} ;;
    --force) force=1 ;;
    -*) die "unknown option $a (see $0 --help)" ;;
    *) src=$a ;;
    esac
done
need_root "$@"

[[ -n $src ]] || die "no speakersafetyd checkout given.
Pass its path as the last argument or set SPEAKERSAFETYD_SRC. It is the msi-ms16v5
branch of a speakersafetyd fork (upstream: https://github.com/AsahiLinux/speakersafetyd);
the fork is not public yet, see README.md."
[[ -f $src/Makefile && -f $src/Cargo.toml ]] || die "$src is not a speakersafetyd checkout"
SRC=$(cd "$src" && pwd)

user=${SUDO_USER:-$(id -un)}
uhome=$(getent passwd "$user" | cut -d: -f6)

# Local install: binary and data under /usr/local, the files that the
# system daemons only look for in /etc go there.
MAKEVARS=(PREFIX=/usr/local UNITDIR=/etc/systemd/system UDEVDIR=/etc/udev/rules.d
          DBUSDIR=/etc/dbus-1/system.d SYSUSERSDIR=/etc/sysusers.d)
PILOT=/etc/pipewire/pipewire.conf.d/ms16v5-spkprot-pilot.conf
WPCONF=/etc/wireplumber/wireplumber.conf.d/ms16v5-spkprot.conf
# daemon options read by the unit
DEFAULTS=/etc/default/speakersafetyd
# the pilot sink's default-sink and speaker-volume policy, replaced by the
# smart filter: removed on install
WPPILOT=/etc/wireplumber/wireplumber.conf.d/ms16v5-spkprot-pilot.conf
WPSCRIPT=/usr/local/share/wireplumber/scripts/ms16v5-spkprot.lua
# SOF: the topology with the V/I capture pipeline (../sof)
TPLG=/lib/firmware/updates/intel/sof-tplg/sof-hda-generic-2ch-altcap.tplg
# replaced by speakersafetyctl calibrate
OLD_CALIBRATE=/usr/local/bin/ms16v5-spkprot-calibrate

if [[ $MODE == uninstall ]]; then
    step "stopping speakersafetyd"
    systemctl stop speakersafetyd.service 2>/dev/null || true
    make -s -C "$SRC" uninstall "${MAKEVARS[@]}"
    rm -f "$PILOT" "$WPCONF" "$WPPILOT" "$WPSCRIPT" "$TPLG" "$DEFAULTS" "$OLD_CALIBRATE"
    systemctl daemon-reload
    udevadm control --reload
    echo "Removed. Kept: the speakersafetyd user and /var/lib/speakersafetyd"
    echo "(calibration). Restart PipeWire to drop the pilot filter:"
    echo "  systemctl --user restart pipewire wireplumber"
    exit 0
fi

# The machine config and the PipeWire/WirePlumber drop-ins are for the MS-16V5;
# the daemon is useless without the RT1316 driver's V/I sense PCM and controls.
is_ms16v5() { grep -qs 'Subsystem Id: 0x1462131e' /proc/asound/card*/codec#*; }
has_rt1316_driver() { modinfo -n snd-hda-scodec-rt1316 >/dev/null 2>&1; }
if ! is_ms16v5 && ! has_rt1316_driver && (( !force )); then
    die "neither an MS-16V5 (codec SSID 1462:131e) nor the RT1316 kernel modules (../rt1316-dkms).
The machine config and PipeWire drop-ins are for the MS-16V5; --force installs anyway."
fi
has_rt1316_driver || warn "the RT1316 kernel modules are not installed (../rt1316-dkms); the daemon will not start until they are"
if [[ $pilot == amp ]] && ! modinfo -p snd-hda-scodec-rt1316 2>/dev/null | grep -q '^pilot_tone:'; then
    die "--pilot=amp needs an RT1316 driver with the pilot tone switch (../rt1316-dkms)"
fi

# cargo usually lives in the user's ~/.cargo/bin, which sudo's PATH lacks
cargo=$uhome/.cargo/bin/cargo
[[ -x $cargo ]] || cargo=$(command -v cargo) ||
    die "cargo not found for $user (install Rust with rustup or the distribution's cargo package)"
step "building $SRC as $user"
sudo -u "$user" -H env -C "$SRC" PATH="$(dirname "$cargo"):$PATH" "$cargo" build --release

step "installing"
make -s -C "$SRC" install "${MAKEVARS[@]}"
# the daemon holds the V/I PCM: let PipeWire use the card anyway
install -Dm0644 "$here/../wireplumber/ms16v5-spkprot.conf" "$WPCONF"
rm -f "$WPPILOT" "$WPSCRIPT"
args="--silence-policy $silence"
case $pilot in
filter)
    install -Dm0644 "$here/../pipewire/ms16v5-spkprot-pilot.conf" "$PILOT"
    args="--pilot-source filter $args" ;;
amp)
    rm -f "$PILOT"
    args="--pilot-source amp $args" ;;
none)
    rm -f "$PILOT"
    args="--no-pilot $args" ;;
esac
echo "SPEAKERSAFETYD_ARGS=$args" > "$DEFAULTS"
install -Dm0644 "$here/../sof/sof-hda-generic-2ch-altcap.tplg" "$TPLG"
rm -f "$OLD_CALIBRATE"

step "service user, units, udev"
systemd-sysusers
systemctl daemon-reload
udevadm control --reload
# dbus-daemon picks up the new policy on reload
systemctl reload dbus.service 2>/dev/null || true

# the V/I PCM: device 2 on legacy HDA, device 8 under SOF
if grep -qx 0x131e /sys/bus/pci/devices/0000:00:1f.3/subsystem_device 2>/dev/null &&
   { [[ -e /proc/asound/PCH/pcm2c ]] || [[ -e /proc/asound/sofhdadsp/pcm8c ]]; }; then
    step "starting speakersafetyd"
    systemctl restart speakersafetyd.service
    sleep 2
    systemctl --no-pager --lines=8 status speakersafetyd.service || true
else
    echo "No V/I sense PCM: the RT1316 kernel modules (under SOF also the altcap"
    echo "topology, effective after a driver reload or reboot) are not active."
    echo "The daemon starts by itself (udev) once they are."
fi

echo
echo "Next, as $user:"
echo "  systemctl --user restart pipewire wireplumber   # loads the PipeWire/WirePlumber drop-ins"
case $pilot in
filter)
    echo "  # the speaker sink is the default again; streams to it pass the pilot filter:"
    echo "  wpctl status            # \"Speaker protection pilot\" filter, speaker sink default"
    echo "  # if another sink is still the default (e.g. the old pilot sink was):"
    echo "  #   wpctl set-default <id of the Speaker sink>" ;;
amp)
    echo "  # the amplifier adds the pilot; the pilot filter is gone after the restart:"
    echo "  wpctl status            # no \"Speaker protection pilot\" filter"
    echo "  # recalibrate: r0 from the PipeWire pilot does not carry over" ;;
none)
    echo "  # no pilot: the daemon measures on program content (Windows behaviour)" ;;
esac
echo "  speakersafetyctl calibrate   # once, speakers cold, nothing playing"
echo "  speakersafetyctl             # status"
