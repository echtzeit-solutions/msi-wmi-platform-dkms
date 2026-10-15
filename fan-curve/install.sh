#!/usr/bin/env bash
# Install the msi-fan-curve service: applies /etc/msi-fan-curve.conf to the
# msi-wmi-platform hwmon at boot (the EC then runs the curve itself).
#   sudo ./install.sh              install, keep an existing /etc/msi-fan-curve.conf, apply now
#   sudo ./install.sh --uninstall  remove the service, hand the fans back to the EC's auto mode
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/../lib/common.sh"

BIN=/usr/local/bin/msi-fan-curve
CONF=/etc/msi-fan-curve.conf
UNIT=/etc/systemd/system/msi-fan-curve.service

parse_mode "$@"
need_root "$@"
need_cmd systemctl

if [[ $MODE == uninstall ]]; then
    step "removing msi-fan-curve"
    systemctl disable --now msi-fan-curve.service 2>/dev/null || true
    rm -f "$UNIT" "$BIN"
    systemctl daemon-reload
    for h in /sys/class/hwmon/hwmon*; do
        [[ $(cat "$h/name" 2>/dev/null) == msi_wmi_platform ]] || continue
        for e in "$h"/pwm[0-9]_enable; do
            [[ -w $e ]] && echo 2 >"$e"
        done
        echo "fans back on EC auto control ($h)"
    done
    [[ -e $CONF ]] && echo "kept $CONF (delete it yourself if you no longer want it)"
    exit 0
fi

step "installing $BIN and $UNIT"
install -m 0755 "$here/msi-fan-curve" "$BIN"
install -m 0644 "$here/msi-fan-curve.service" "$UNIT"
if [[ -e $CONF ]]; then
    echo "keeping the existing $CONF (example: $here/msi-fan-curve.conf)"
else
    install -m 0644 "$here/msi-fan-curve.conf" "$CONF"
fi
systemctl daemon-reload
step "enabling and applying"
systemctl enable msi-fan-curve.service
systemctl restart msi-fan-curve.service ||
    die "applying the curve failed: journalctl -u msi-fan-curve (is msi-wmi-platform loaded?)"
echo "Tune $CONF, then: sudo systemctl restart msi-fan-curve"
