#!/usr/bin/env bash
# Install the pmc_blockers DKMS module, a diagnostic that names what keeps an
# Alder Lake-P PCH out of S0ix (debugfs). Loaded on demand, not at boot.
#   sudo ./install.sh [--autoload]  install and load now (--autoload: also at every boot)
#   sudo ./install.sh --uninstall   unload and remove
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/../../lib/common.sh"

PKG=pmc-blockers-dkms
LOADCONF=/etc/modules-load.d/pmc-blockers.conf

parse_mode "$@"
need_root "$@"
need_dkms

if [[ $MODE == uninstall ]]; then
    rm -f "$LOADCONF"
    modprobe -r pmc_blockers 2>/dev/null || true
    dkms_purge "$PKG"
    echo "Removed."
    exit 0
fi

autoload=0
for a in "${ARGS[@]}"; do
    case $a in
    --autoload) autoload=1 ;;
    *) die "unknown argument '$a'" ;;
    esac
done
# the module itself only binds on Alder Lake-P with the 8086:51ef Shared SRAM
is_intel_cpu_model "$INTEL_ALDERLAKE_L" ||
    die "pmc_blockers only supports Alder Lake-P (CPU model $INTEL_ALDERLAKE_L)"
need_headers

VER=$(dkms_conf_version "$here")
dkms_purge "$PKG"
dkms_stage "$PKG" "$VER" "$here" pmc_blockers.c adlp_counters.h Makefile dkms.conf
dkms_deploy "$PKG" "$VER"

if ((autoload)); then
    step "loading at boot: $LOADCONF"
    install -m 0644 "$here/pmc-blockers.conf" "$LOADCONF"
else
    rm -f "$LOADCONF"
fi
load_module pmc_blockers
echo "Read: sudo cat /sys/kernel/debug/pmc_blockers/last_suspend (after a suspend)"
