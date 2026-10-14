#!/usr/bin/env bash
# Install speakersafetyd (the msi-ms16v5 fork) with its MS-16V5 integration:
# the daemon and speakersafetyctl, its machine config, systemd unit, udev
# trigger, D-Bus policy, polkit action and service user, and the PipeWire
# pilot drop-ins. Needs the RT1316 kernel modules (../rt1316-dkms). Run with sudo:
#   sudo ./install.sh [--no-pilot] [path to the speakersafetyd checkout]
#   sudo ./install.sh --uninstall [path]
# --no-pilot: no pilot sink; the daemon measures on program content and keeps
# the volume unlocked without an estimate, like the Windows driver.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
user="${SUDO_USER:-$(id -un)}"
uhome="$(getent passwd "$user" | cut -d: -f6)"

uninstall=0 pilot=1
while [[ "${1:-}" == --* ]]; do
    case "$1" in
    --uninstall) uninstall=1 ;;
    --no-pilot) pilot=0 ;;
    *) echo "unknown option $1" >&2; exit 1 ;;
    esac
    shift
done
SRC="$(cd "${1:-${SPEAKERSAFETYD_SRC:-$uhome/src-laptop/speakersafetyd}}" && pwd)"

if [[ $EUID -ne 0 ]]; then echo "Run as root (sudo $0)"; exit 1; fi

# Local install: binary and data under /usr/local, the files that the
# system daemons only look for in /etc go there.
MAKEVARS=(PREFIX=/usr/local UNITDIR=/etc/systemd/system UDEVDIR=/etc/udev/rules.d
          DBUSDIR=/etc/dbus-1/system.d SYSUSERSDIR=/etc/sysusers.d)
PILOT=/etc/pipewire/pipewire.conf.d/ms16v5-spkprot-pilot.conf
WPCONF=/etc/wireplumber/wireplumber.conf.d/ms16v5-spkprot.conf
WPPILOT=/etc/wireplumber/wireplumber.conf.d/ms16v5-spkprot-pilot.conf
# daemon options read by the unit
DEFAULTS=/etc/default/speakersafetyd
# default sink and speaker volume policy (WirePlumber searches XDG_DATA_DIRS)
WPSCRIPT=/usr/local/share/wireplumber/scripts/ms16v5-spkprot.lua
# SOF: the topology with the V/I capture pipeline (../sof)
TPLG=/lib/firmware/updates/intel/sof-tplg/sof-hda-generic-2ch-altcap.tplg
# replaced by speakersafetyctl calibrate
OLD_CALIBRATE=/usr/local/bin/ms16v5-spkprot-calibrate

if (( uninstall )); then
    echo "==> Stopping speakersafetyd"
    systemctl stop speakersafetyd.service 2>/dev/null || true
    make -s -C "$SRC" uninstall "${MAKEVARS[@]}"
    rm -f "$PILOT" "$WPCONF" "$WPPILOT" "$WPSCRIPT" "$TPLG" "$DEFAULTS" "$OLD_CALIBRATE"
    systemctl daemon-reload
    udevadm control --reload
    echo "Removed. Kept: the speakersafetyd user and /var/lib/speakersafetyd"
    echo "(calibration). Restart PipeWire to drop the pilot sink:"
    echo "  systemctl --user restart pipewire wireplumber"
    exit 0
fi

echo "==> Building $SRC as $user"
sudo -u "$user" -H bash -lc "cd '$SRC' && cargo build --release"

echo "==> Installing"
make -s -C "$SRC" install "${MAKEVARS[@]}"
# the daemon holds the V/I PCM: let PipeWire use the card anyway
install -Dm0644 "$here/../wireplumber/ms16v5-spkprot.conf" "$WPCONF"
if (( pilot )); then
    install -Dm0644 "$here/../pipewire/ms16v5-spkprot-pilot.conf" "$PILOT"
    install -Dm0644 "$here/../wireplumber/ms16v5-spkprot-pilot.conf" "$WPPILOT"
    install -Dm0644 "$here/../wireplumber/ms16v5-spkprot.lua" "$WPSCRIPT"
    rm -f "$DEFAULTS"
else
    rm -f "$PILOT" "$WPPILOT" "$WPSCRIPT"
    echo "SPEAKERSAFETYD_ARGS=--no-pilot" > "$DEFAULTS"
fi
install -Dm0644 "$here/../sof/sof-hda-generic-2ch-altcap.tplg" "$TPLG"
rm -f "$OLD_CALIBRATE"

echo "==> Service user, units, udev"
systemd-sysusers
systemctl daemon-reload
udevadm control --reload
# dbus-daemon picks up the new policy on reload
systemctl reload dbus.service 2>/dev/null || true

# the V/I PCM: device 2 on legacy HDA, device 8 under SOF
if grep -qx 0x131e /sys/bus/pci/devices/0000:00:1f.3/subsystem_device &&
   { [ -e /proc/asound/PCH/pcm2c ] || [ -e /proc/asound/sofhdadsp/pcm8c ]; }; then
    echo "==> Starting speakersafetyd"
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
if (( pilot )); then
    echo "  wpctl status            # \"Speakers (protection pilot)\" is the default (ms16v5-spkprot.lua)"
    echo "  # the raw speaker sink is held at 100 %: use the pilot sink's volume"
else
    echo "  # no pilot: the daemon measures on program content (Windows behaviour)"
fi
echo "  speakersafetyctl calibrate   # once, speakers cold, nothing playing"
echo "  speakersafetyctl             # status"
