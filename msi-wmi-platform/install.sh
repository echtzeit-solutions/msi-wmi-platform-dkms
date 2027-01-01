#!/usr/bin/env bash
# Install the msi-wmi-platform DKMS module (fans, fan curve, platform profile,
# battery charge threshold) so it overrides the in-tree driver and rebuilds on
# kernel updates. Needs kernel >= 6.15.
#   sudo ./install.sh              build, install and load
#   sudo ./install.sh --uninstall  remove the DKMS module, load the in-tree one
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/../lib/common.sh"

PKG=msi-wmi-platform-dkms
MOD=msi_wmi_platform
MIN_KVER=6.15 # power_supply extensions + the new platform_profile API

parse_mode "$@"
need_root "$@"

if [[ $MODE == uninstall ]]; then
    need_dkms
    step "removing $PKG"
    modprobe -r "$MOD" 2>/dev/null || warn "$MOD is in use; the in-tree module takes over after a reboot"
    dkms_purge "$PKG"
    # the in-tree driver, if this kernel has one
    modprobe "$MOD" 2>/dev/null && echo "loaded the in-tree $MOD ($(modinfo -F filename "$MOD"))"
    exit 0
fi

kver=$(uname -r)
need_dkms
need_headers "$kver"
printf '%s\n%s\n' "$MIN_KVER" "${kver%%-*}" | sort -V -C ||
    die "kernel $kver is too old: this driver needs >= $MIN_KVER and will not compile on older kernels"
if lsmod | grep -q '^msi_ec\b'; then
    warn "msi-ec is loaded. It writes the same EC registers (shift mode, fan mode) and will fight this driver; blacklist one of them."
fi

# The shipped .c must match base.c + patches-upstream/ (single source of truth).
if command -v patch >/dev/null; then
    make -s -C "$here" verify
else
    warn "'patch' not found, skipping the source drift check"
fi

VER=$(dkms_conf_version "$here")
[[ -z $(dkms status "$PKG/$VER" 2>/dev/null) ]] || dkms remove -m "$PKG" -v "$VER" --all -c "$here/dkms.conf"
dkms_purge "$PKG"
dkms_stage "$PKG" "$VER" "$here" msi-wmi-platform.c firmware_attributes_class.h Makefile dkms.conf
dkms_deploy "$PKG" "$VER" --force # --force: override the in-tree module
load_module "$MOD"

cat <<EOF

Done. Verify:
  sensors | grep -A6 msi_wmi_platform      # fans + pwm
  cat /sys/firmware/acpi/platform_profile_choices
  ls /sys/class/power_supply/BAT*/charge_control_end_threshold

Next: ../fan-curve (custom fan curve), ../keyboard-rgb (RGB), ../suspend.
Please report success or failure on other MSI models: see 'Trying this on
another MSI notebook' in the top-level README.
EOF
