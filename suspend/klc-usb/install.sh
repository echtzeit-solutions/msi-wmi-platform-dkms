#!/usr/bin/env bash
# Install the udev rule that lets the SteelSeries KLC RGB controller (USB
# 1038:113a) autosuspend, and apply it to the present device.
#   sudo ./install.sh              install and apply now
#   sudo ./install.sh --uninstall  remove, rebind interface 1.1, power/control back to on
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/../../lib/common.sh"

RULE=/etc/udev/rules.d/71-klc-no-input-poll.rules
OLD_RULE=/etc/udev/rules.d/61-klc-no-input-poll.rules # earlier name of the same rule
USBHID=/sys/bus/usb/drivers/usbhid

parse_mode "$@"
need_root "$@"
need_cmd udevadm

dev=$(usb_dev_by_id 1038 113a) || dev=
intf=${dev:+/sys/bus/usb/devices/${dev##*/}:1.1} # the key interface, see README.md

if [[ $MODE == uninstall ]]; then
    rm -f "$RULE" "$OLD_RULE"
    udevadm control --reload
    if [[ -n $dev ]]; then
        [[ -e $intf/driver ]] || echo "${intf##*/}" >"$USBHID/bind" || warn "could not rebind ${intf##*/}; replug or reboot"
        echo on >"$dev/power/control"
    fi
    echo "Removed."
    exit 0
fi

step "installing $RULE"
rm -f "$OLD_RULE"
install -m 0644 "$here/71-klc-no-input-poll.rules" "$RULE"
udevadm control --reload
[[ -n $dev ]] || { echo "KLC (1038:113a) not present; the rule applies when it appears"; exit 0; }
[[ -e $intf/driver ]] && echo "${intf##*/}" >"$USBHID/unbind"
echo auto >"$dev/power/control"
sleep 4
echo "${dev##*/}: $(<"$dev/power/runtime_status")   (expected: suspended)"
