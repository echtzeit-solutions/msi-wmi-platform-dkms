#!/usr/bin/env bash
# DKMS install of the RT1316 amplifier support (Ubuntu 7.0 -generic kernels only).
#   sudo ./install-dkms.sh [kernelver]     build + install for kernelver (default: newest 7.0.0-N-generic)
#   sudo ./install-dkms.sh --uninstall     remove every version
# The modules are not in the initramfs; reload with
#   sudo modprobe -r snd_sof_pci_intel_tgl && sudo modprobe snd_sof_pci_intel_tgl
# or reboot. Other distributions: see README.md, "Other distros".
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=../../lib/common.sh
. "$here/../../lib/common.sh"

PKG=rt1316-hda
BASE=7.0.0
FLAVOUR="^${BASE//./\\.}-[0-9]+-generic\$"
TARBALL=/usr/src/linux-source-$BASE/linux-source-$BASE.tar.bz2

parse_mode "$@"
need_root "$@"
need_dkms

if [[ $MODE == uninstall ]]; then
    dkms_purge "$PKG"
    echo "Removed. Reboot (or reload snd_sof_pci_intel_tgl) to go back to the distribution modules."
    exit 0
fi

# The patches are against Ubuntu's linux-source-$BASE and build.sh checks its ABI
# against the kernel; anything else cannot work, so say so before touching DKMS.
unsupported() {
    die "$1
This package supports Ubuntu with a $BASE-N-generic kernel and linux-source-$BASE only.
On another distribution or kernel, apply dkms/patches/$BASE/ to your own kernel tree
(README.md, \"Other distros / other machines\")."
}
is_ubuntu || unsupported "not Ubuntu (/etc/os-release)"
if (( ${#ARGS[@]} )); then
    K=${ARGS[0]}
else
    K=$(find /lib/modules -mindepth 1 -maxdepth 1 -printf '%f\n' | grep -E "$FLAVOUR" | sort -V | tail -1 || true)
fi
[[ -n $K ]] || unsupported "no $BASE-N-generic kernel under /lib/modules"
[[ $K =~ $FLAVOUR ]] || unsupported "kernel $K is not a $BASE-N-generic kernel"
[[ -r $TARBALL ]] || unsupported "missing $TARBALL (apt install linux-source-$BASE)"
need_headers "$K"

V=$(dkms_conf_version "$here/dkms")
# an earlier registration would make dkms reuse its build and module list
dkms_purge "$PKG"
dkms_stage "$PKG" "$V" "$here/dkms" dkms.conf build.sh Kbuild.modules patches
dkms_deploy "$PKG" "$V" -k "$K" --force

for m in snd-hda-codec-realtek-lib snd-hda-codec-alc269 snd-soc-rt1316-lib snd-hda-scodec-rt1316 snd-soc-hdac-hda; do
    modinfo -n -k "$K" "$m"
done
echo "Installed for $K. Reboot, or reload: sudo modprobe -r snd_sof_pci_intel_tgl && sudo modprobe snd_sof_pci_intel_tgl"
