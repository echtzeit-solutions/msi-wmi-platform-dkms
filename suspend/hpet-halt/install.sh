#!/usr/bin/env bash
# Install the hpet_halt DKMS module and load it at boot. It stops the HPET
# counter that the firmware leaves running and the kernel no longer uses.
#   sudo ./install.sh [--force]    install (--force: on a CPU other than Alder/Raptor Lake)
#   sudo ./install.sh --uninstall  unload and remove
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/../../lib/common.sh"

PKG=hpet-halt-dkms
LOADCONF=/etc/modules-load.d/hpet-halt.conf

parse_mode "$@"
need_root "$@"
need_dkms

if [[ $MODE == uninstall ]]; then
    rm -f "$LOADCONF"
    modprobe -r hpet_halt 2>/dev/null || true
    dkms_purge "$PKG"
    echo "Removed (the HPET stays stopped until the next reboot)."
    exit 0
fi

force=0
for a in "${ARGS[@]}"; do
    case $a in
    --force) force=1 ;;
    *) die "unknown argument '$a'" ;;
    esac
done
if ! is_intel_cpu_model "$INTEL_ALDERLAKE" "$INTEL_ALDERLAKE_L" "$INTEL_RAPTORLAKE_P"; then
    warn "not an Alder Lake / Raptor Lake-P CPU: only tested on Alder Lake-P (README.md)"
    ((force)) || die "rerun with --force to install anyway"
fi
need_headers

VER=$(dkms_conf_version "$here")
dkms_purge "$PKG"
dkms_stage "$PKG" "$VER" "$here" hpet_halt.c Makefile dkms.conf
dkms_deploy "$PKG" "$VER"

step "loading at boot: $LOADCONF"
install -m 0644 "$here/hpet-halt.conf" "$LOADCONF"
load_module hpet_halt
dmesg | grep hpet_halt | tail -2 || true
