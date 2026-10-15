#!/usr/bin/env bash
# DKMS install of i915 with the two GMBUS patches, built from Ubuntu's
# linux-source-7.0.0 for Ubuntu 7.0.0-*-generic kernels, plus the initramfs
# (i915 is in it). Other distros and kernels: README.md, "Other distros / your
# own kernel".
#   sudo ./install-dkms.sh [kernelver]   default: newest installed 7.0.0-*-generic
#   sudo ./install-dkms.sh --uninstall   back to the stock i915
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/../../lib/common.sh"

PKG=i915-gmbus-fix
BASE=7.0.0
OTHER="see README.md, 'Other distros / your own kernel'"

parse_mode "$@"
need_root "$@"
need_dkms

if [[ $MODE == uninstall ]]; then
    dkms_purge "$PKG"
    initramfs_update
    echo "Removed; the stock i915 is used from the next boot."
    exit 0
fi

is_ubuntu || die "this DKMS package needs Ubuntu's linux-source-$BASE; $OTHER"
if ((${#ARGS[@]})); then
    K=${ARGS[0]}
else
    K=
    while read -r d; do K=${d##*/}; done < <(
        for d in /lib/modules/"$BASE"-*-generic; do [[ -d $d ]] && echo "$d"; done | sort -V)
    [[ -n $K ]] || die "no $BASE-*-generic kernel installed; $OTHER"
fi
[[ $K =~ ^${BASE//./\\.}-[0-9]+-generic$ ]] ||
    die "kernel $K is not an Ubuntu $BASE-*-generic kernel; $OTHER"
need_headers "$K"
tarball=/usr/src/linux-source-$BASE/linux-source-$BASE.tar.bz2
[[ -r $tarball ]] || die "missing $tarball: apt install linux-source-$BASE"
abi=${K#"$BASE"-}
abi=${abi%-generic}
srcver=$(dpkg-query -W -f='${Version}' "linux-source-$BASE")
[[ $srcver == "$BASE-$abi".* ]] ||
    die "linux-source-$BASE is $srcver but the kernel is $K (ABI $abi): update both to the same ABI first"

VER=$(dkms_conf_version "$here/dkms")
dkms_purge "$PKG"
dkms_stage "$PKG" "$VER" "$here/dkms" dkms.conf build.sh patches
dkms_deploy "$PKG" "$VER" -k "$K" --force # --force: override the in-tree i915
modinfo -n -k "$K" i915
update-initramfs -u -k "$K"
echo "Reboot into $K. Then 'modinfo -n i915' points to updates/dkms, and"
echo "'grep -H . /sys/bus/i2c/devices/*/name | grep gmbus' lists only buses an HDMI connector uses."
