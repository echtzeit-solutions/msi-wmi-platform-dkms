#!/bin/sh
# sudo ./install.sh          install the rule and apply it (replugs the KLC's input device)
# sudo ./install.sh remove
set -e
rm -f /etc/udev/rules.d/61-klc-no-input-poll.rules	# old name, ran before 70-power-switch.rules
R=/etc/udev/rules.d/71-klc-no-input-poll.rules
if [ "${1:-}" = remove ]; then
	rm -f "$R"
else
	install -m 0644 "$(dirname "$0")/71-klc-no-input-poll.rules" "$R"
fi
udevadm control --reload
# re-add the KLC so input consumers (logind, kwin) drop or pick up the device
for i in /sys/bus/usb/devices/*; do
	[ "$(cat $i/idVendor 2>/dev/null):$(cat $i/idProduct 2>/dev/null)" = 1038:113a ] || continue
	udevadm trigger --action=add "$i"
	for f in "$i"/"${i##*/}":*/0003:*/input/input*; do udevadm trigger --action=add "$f"; done
	for e in "$i"/"${i##*/}":*/0003:*/input/input*/event*; do udevadm trigger --action=change "/sys/class/input/${e##*/}"; done
	echo "${i##*/}: control=$(cat $i/power/control)"
done
