#!/bin/sh
# DKMS install of the RT1316 amplifier support for Ubuntu 7.0 kernels.
#   sudo ./install-dkms.sh [kernelver]        sudo ./install-dkms.sh remove
# The modules are not in the initramfs; reload with
#   sudo modprobe -r snd_sof_pci_intel_tgl && sudo modprobe snd_sof_pci_intel_tgl
# or reboot.
set -e
here=$(cd "$(dirname "$0")" && pwd)
N=rt1316-hda V=0.1
K=${1:-$(ls /lib/modules | grep -E "^7\.0\.0-[0-9]+-generic$" | sort -V | tail -1)}
if [ "${1:-}" = remove ]; then
	dkms remove "$N/$V" --all || true
	rm -rf "/usr/src/$N-$V"
	exit 0
fi
# drop an earlier registration: dkms would reuse its build and module list
dkms remove "$N/$V" --all 2>/dev/null || true
rm -rf "/usr/src/$N-$V"
cp -r "$here/dkms" "/usr/src/$N-$V"
dkms add "$N/$V"
dkms build "$N/$V" -k "$K"
dkms install "$N/$V" -k "$K" --force
for m in snd-hda-codec-realtek-lib snd-hda-codec-alc269 snd-soc-rt1316-lib snd-hda-scodec-rt1316 snd-soc-hdac-hda; do
	modinfo -n -k "$K" "$m"
done
