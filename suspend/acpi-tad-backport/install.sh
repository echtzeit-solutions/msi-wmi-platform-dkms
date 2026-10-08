#!/usr/bin/env bash
# Install the mainline acpi_tad backport (RTC class device on the ACPI AWAC) as
# DKMS, overriding the in-tree acpi_tad, and keep the CMOS RTC driver from
# probing (initcall_blacklist=cmos_init) so the AWAC is rtc0. Reboot after.
#   sudo ./install.sh          install
#   sudo ./install.sh remove   uninstall (back to in-tree acpi_tad + rtc_cmos)
set -euo pipefail

PKG=acpi-tad-backport-dkms
SRC="$(cd "$(dirname "$0")" && pwd)"
VER="$(sed -n 's/^PACKAGE_VERSION="\(.*\)"/\1/p' "$SRC/dkms.conf")"
PARAM=initcall_blacklist=cmos_init
GRUB=/etc/default/grub

if [[ $EUID -ne 0 ]]; then echo "Run as root (sudo $0)"; exit 1; fi

remove_old() {
    # previous standalone driver (suspend/rtc-awac), superseded by this backport
    rm -f /etc/modules-load.d/rtc-awac.conf
    while read -r v; do
        [[ -n "$v" ]] && dkms remove -m rtc-awac-dkms -v "$v" --all </dev/null
    done < <(dkms status rtc-awac-dkms 2>/dev/null | sed -n 's|^rtc-awac-dkms[/, ]*\([0-9][^,: ]*\).*|\1|p' | sort -u)
    while read -r v; do
        [[ -n "$v" ]] && dkms remove -m "$PKG" -v "$v" --all </dev/null
    done < <(dkms status "$PKG" 2>/dev/null | sed -n "s|^${PKG}[/, ]*\([0-9][^,: ]*\).*|\1|p" | sort -u)
    return 0
}

if [[ "${1:-}" == remove ]]; then
    remove_old
    sed -i "s/ *$PARAM//" "$GRUB"
    update-grub
    update-initramfs -u
    echo "removed; reboot to get the in-tree acpi_tad and rtc_cmos back"
    exit 0
fi

command -v dkms >/dev/null || { echo "Install 'dkms' first"; exit 1; }
remove_old

echo "==> Installing sources to /usr/src/${PKG}-${VER}"
rm -rf "/usr/src/${PKG}-${VER}"
mkdir -p "/usr/src/${PKG}-${VER}/patches"
cp "$SRC"/{acpi_tad.c,Makefile,dkms.conf} "/usr/src/${PKG}-${VER}/"
cp "$SRC"/patches/*.patch "/usr/src/${PKG}-${VER}/patches/"

echo "==> dkms add/build/install"
dkms add     -m "$PKG" -v "$VER"
dkms build   -m "$PKG" -v "$VER"
dkms install -m "$PKG" -v "$VER"
modinfo -n acpi_tad

echo "==> Kernel command line: $PARAM"
if ! grep -q "$PARAM" "$GRUB"; then
    sed -i "s/^GRUB_CMDLINE_LINUX_DEFAULT=\"\(.*\)\"/GRUB_CMDLINE_LINUX_DEFAULT=\"\1 $PARAM\"/" "$GRUB"
    update-grub
fi
grep '^GRUB_CMDLINE_LINUX_DEFAULT' "$GRUB"
update-initramfs -u
echo "==> Reboot: rtc0 becomes the ACPI TAD (cat /sys/class/rtc/rtc0/name -> acpi-tad)"
