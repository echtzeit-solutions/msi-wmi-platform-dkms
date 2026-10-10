#!/bin/sh
# sudo ./install.sh          install the rule and apply it now
# sudo ./install.sh remove   remove it and rebind interface 1.1
set -e
rm -f /etc/udev/rules.d/61-klc-no-input-poll.rules	# old name
R=/etc/udev/rules.d/71-klc-no-input-poll.rules
for i in /sys/bus/usb/devices/*; do
	[ "$(cat $i/idVendor 2>/dev/null):$(cat $i/idProduct 2>/dev/null)" = 1038:113a ] && dev=${i##*/}
done
if [ "${1:-}" = remove ]; then
	rm -f "$R"; udevadm control --reload
	[ -n "${dev:-}" ] && { echo "$dev:1.1" > /sys/bus/usb/drivers/usbhid/bind 2>/dev/null || true; echo on > /sys/bus/usb/devices/$dev/power/control; }
	exit 0
fi
install -m 0644 "$(dirname "$0")/71-klc-no-input-poll.rules" "$R"
udevadm control --reload
[ -n "${dev:-}" ] || { echo "KLC not found"; exit 0; }
[ -e "/sys/bus/usb/devices/$dev/$dev:1.1/driver" ] && echo "$dev:1.1" > /sys/bus/usb/drivers/usbhid/unbind
echo auto > /sys/bus/usb/devices/$dev/power/control
sleep 4
echo "$dev: $(cat /sys/bus/usb/devices/$dev/power/runtime_status)"
