#!/usr/bin/env bash
# Install the mainline acpi_tad backport (RTC class device on the ACPI Time and
# Alarm Device, ACPI000E) through DKMS, overriding the in-tree acpi_tad, and keep
# the CMOS RTC driver from probing (initcall_blacklist=cmos_init) so the TAD
# becomes rtc0. Builds for 7.0 kernels only; read README.md before booting others.
#   sudo ./install.sh              install, then reboot
#   sudo ./install.sh --uninstall  back to the in-tree acpi_tad and rtc_cmos, then reboot
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/../../lib/common.sh"

PKG=acpi-tad-backport-dkms
PARAM=initcall_blacklist=cmos_init

parse_mode "$@"
need_root "$@"
need_dkms

# rtc-awac, the standalone driver this backport replaced
remove_rtc_awac() {
    rm -f /etc/modules-load.d/rtc-awac.conf
    dkms_purge rtc-awac-dkms
}

if [[ $MODE == uninstall ]]; then
    remove_rtc_awac
    dkms_purge "$PKG"
    step "kernel command line: removing $PARAM"
    kcmdline_remove "$PARAM"
    initramfs_update
    echo "Removed. Reboot to get the in-tree acpi_tad and rtc_cmos back."
    exit 0
fi

has_acpi_dev ACPI000E ||
    die "no ACPI Time and Alarm Device (ACPI000E) on this machine; this package does not apply"
kver=$(uname -r)
need_headers "$kver"
[[ $kver == 7.0.* ]] ||
    die "kernel $kver: this package builds for 7.0 only (BUILD_EXCLUSIVE_KERNEL); see README.md"

VER=$(dkms_conf_version "$here")
remove_rtc_awac
dkms_purge "$PKG"
dkms_stage "$PKG" "$VER" "$here" acpi_tad.c Makefile dkms.conf patches
dkms_deploy "$PKG" "$VER"
modinfo -n acpi_tad

step "kernel command line: adding $PARAM"
kcmdline_add "$PARAM"
initramfs_update
echo "Reboot. Then: cat /sys/class/rtc/rtc0/name   # acpi-tad ACPI000E:00"
