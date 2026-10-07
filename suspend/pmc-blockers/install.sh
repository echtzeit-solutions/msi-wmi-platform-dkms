#!/usr/bin/env bash
# Build/install the pmc_blockers DKMS module and load it at boot. Run with sudo.
set -euo pipefail

PKG=pmc-blockers-dkms
SRC="$(cd "$(dirname "$0")" && pwd)"
VER="$(sed -n 's/^PACKAGE_VERSION="\(.*\)"/\1/p' "$SRC/dkms.conf")"

if [[ $EUID -ne 0 ]]; then echo "Run as root (sudo $0)"; exit 1; fi
command -v dkms >/dev/null || { echo "Install 'dkms' first"; exit 1; }

echo "==> Installing sources to /usr/src/${PKG}-${VER}"
rm -rf "/usr/src/${PKG}-${VER}"
mkdir -p "/usr/src/${PKG}-${VER}"
cp "$SRC"/{pmc_blockers.c,adlp_counters.h,Makefile,dkms.conf} "/usr/src/${PKG}-${VER}/"

echo "==> dkms add/build/install"
while read -r oldver; do
    [[ -n "$oldver" ]] && dkms remove -m "$PKG" -v "$oldver" --all </dev/null
done < <(dkms status "$PKG" 2>/dev/null | sed -n "s|^${PKG}[/, ]*\([0-9][^,: ]*\).*|\1|p" | sort -u)
dkms add     -m "$PKG" -v "$VER"
dkms build   -m "$PKG" -v "$VER"
dkms install -m "$PKG" -v "$VER"

echo "==> Load at boot: /etc/modules-load.d/pmc-blockers.conf"
install -m 0644 "$SRC/pmc-blockers.conf" /etc/modules-load.d/pmc-blockers.conf

echo "==> Loading"
modprobe pmc_blockers || { echo "modprobe failed; see dmesg (Secure Boot: enroll the DKMS MOK key)"; exit 1; }
dmesg | grep -E 'pmc_blockers' | tail -2 || true
