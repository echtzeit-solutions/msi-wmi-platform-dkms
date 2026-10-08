#!/usr/bin/env bash
# Build/install the rtc_awac DKMS module, load it at boot and keep the CMOS RTC
# driver from probing (initcall_blacklist=cmos_init). Run with sudo; reboot after.
#   sudo ./install.sh          install
#   sudo ./install.sh remove   uninstall (restores the CMOS RTC)
set -euo pipefail

PKG=rtc-awac-dkms
SRC="$(cd "$(dirname "$0")" && pwd)"
VER="$(sed -n 's/^PACKAGE_VERSION="\(.*\)"/\1/p' "$SRC/dkms.conf")"
PARAM=initcall_blacklist=cmos_init
GRUB=/etc/default/grub

if [[ $EUID -ne 0 ]]; then echo "Run as root (sudo $0)"; exit 1; fi

if [[ "${1:-}" == remove ]]; then
    rm -f /etc/modules-load.d/rtc-awac.conf
    dkms remove -m "$PKG" -v "$VER" --all </dev/null || true
    sed -i "s/ *$PARAM//" "$GRUB"
    update-grub
    echo "removed; reboot to get the CMOS RTC back"
    exit 0
fi

command -v dkms >/dev/null || { echo "Install 'dkms' first"; exit 1; }

echo "==> Installing sources to /usr/src/${PKG}-${VER}"
rm -rf "/usr/src/${PKG}-${VER}"
mkdir -p "/usr/src/${PKG}-${VER}"
cp "$SRC"/{rtc_awac.c,Makefile,dkms.conf} "/usr/src/${PKG}-${VER}/"

echo "==> dkms add/build/install"
while read -r oldver; do
    [[ -n "$oldver" ]] && dkms remove -m "$PKG" -v "$oldver" --all </dev/null
done < <(dkms status "$PKG" 2>/dev/null | sed -n "s|^${PKG}[/, ]*\([0-9][^,: ]*\).*|\1|p" | sort -u)
dkms add     -m "$PKG" -v "$VER"
dkms build   -m "$PKG" -v "$VER"
dkms install -m "$PKG" -v "$VER"

echo "==> Load at boot: /etc/modules-load.d/rtc-awac.conf"
install -m 0644 "$SRC/rtc-awac.conf" /etc/modules-load.d/rtc-awac.conf

echo "==> Kernel command line: $PARAM"
if ! grep -q "$PARAM" "$GRUB"; then
    sed -i "s/^GRUB_CMDLINE_LINUX_DEFAULT=\"\(.*\)\"/GRUB_CMDLINE_LINUX_DEFAULT=\"\1 $PARAM\"/" "$GRUB"
    update-grub
fi
grep '^GRUB_CMDLINE_LINUX_DEFAULT' "$GRUB"
echo "==> Reboot to switch rtc0 from rtc_cmos to rtc-awac"
