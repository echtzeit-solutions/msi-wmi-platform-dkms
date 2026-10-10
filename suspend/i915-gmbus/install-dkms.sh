#!/bin/sh
# DKMS install of the patched i915 for Ubuntu 7.0 kernels, plus initramfs (i915 is in it).
#   sudo ./install-dkms.sh [kernelver]        sudo ./install-dkms.sh remove
set -e
here=$(cd "$(dirname "$0")" && pwd)
N=i915-gmbus-fix V=0.1
K=${1:-$(ls /lib/modules | grep -E "^7\.0\.0-[0-9]+-generic$" | sort -V | tail -1)}
if [ "${1:-}" = remove ]; then
	dkms remove "$N/$V" --all || true
	rm -rf "/usr/src/$N-$V"
	update-initramfs -u -k all
	exit 0
fi
rm -rf "/usr/src/$N-$V"
cp -r "$here/dkms" "/usr/src/$N-$V"
dkms add "$N/$V" 2>/dev/null || true
dkms build "$N/$V" -k "$K"
dkms install "$N/$V" -k "$K" --force
modinfo -n -k "$K" i915
update-initramfs -u -k "$K"
