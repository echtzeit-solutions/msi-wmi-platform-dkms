#!/usr/bin/env bash
# Installer for the MSI notebook support in this repository.
#   ./install.sh                                list the components that apply to this machine
#   sudo ./install.sh <component>...            install them, in the order given
#   sudo ./install.sh <component>... --uninstall
# Components:
#   wmi           msi-wmi-platform driver: fans, platform profile, battery threshold (start here)
#   fan-curve     custom fan curve, applied at boot (needs wmi)
#   klc           keyboard RGB (keyboard-rgb/)
#   audio         RT1316 speaker amplifier driver (audio/rt1316-dkms)
#   i915-gmbus    suspend: unused i915 GMBUS adapters that block S0ix (Ubuntu 7.0)
#   hpet-halt     suspend: stop the firmware-started HPET (S0ix)
#   klc-usb       suspend: let the RGB controller autosuspend
#   acpi-tad      suspend: ACPI Time and Alarm Device as rtc0 (7.0)
#   pmc-blockers  suspend diagnostic: what kept Alder Lake-P out of S0ix
#   suspend       the suspend fixes above that apply here (not pmc-blockers)
# Each component also has its own installer with the same --uninstall; extra
# options (e.g. hpet-halt --force, pmc-blockers --autoload) go to that one.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/lib/common.sh"

declare -A SCRIPT=(
    [wmi]=msi-wmi-platform/install.sh
    [fan-curve]=fan-curve/install.sh
    [klc]=keyboard-rgb/msi-klc/install.sh
    [audio]=audio/rt1316-dkms/install-dkms.sh
    [i915-gmbus]=suspend/i915-gmbus/install-dkms.sh
    [hpet-halt]=suspend/hpet-halt/install.sh
    [klc-usb]=suspend/klc-usb/install.sh
    [acpi-tad]=suspend/acpi-tad-backport/install.sh
    [pmc-blockers]=suspend/pmc-blockers/install.sh
)
ORDER=(wmi fan-curve klc audio i915-gmbus hpet-halt klc-usb acpi-tad pmc-blockers)
SUSPEND_FIXES=(i915-gmbus hpet-halt klc-usb acpi-tad)
MSI_WMI_GUID=ABBC0F6E-8EA1-11D1-00A0-C90629100000

# Detection: why a component applies here, or nothing (and status 1) if it doesn't.
is_msi() { grep -qi 'Micro-Star' /sys/class/dmi/id/sys_vendor 2>/dev/null; }
is_adl_family() { is_intel_cpu_model "$INTEL_ALDERLAKE" "$INTEL_ALDERLAKE_L" "$INTEL_RAPTORLAKE_P"; }
has_alc274() { grep -qs 'Codec: Realtek ALC274' /proc/asound/card*/codec#*; }
# has_pci_id <vendor> <device> (as in sysfs: 0x8086 0x51ef)
has_pci_id() {
    local d
    for d in /sys/bus/pci/devices/*; do
        [[ $(<"$d/vendor") == "$1" && $(<"$d/device") == "$2" ]] && return 0
    done
    return 1
}
applies() {
    case $1 in
    wmi | fan-curve)
        is_msi && compgen -G "/sys/bus/wmi/devices/$MSI_WMI_GUID*" >/dev/null &&
            echo "MSI WMI platform interface present" ;;
    klc | klc-usb) has_usb_id 1038 113a && echo "SteelSeries KLC (USB 1038:113a) present" ;;
    audio) has_alc274 && echo "Realtek ALC274 codec present (the driver probes for the RT1316 itself)" ;;
    i915-gmbus)
        is_adl_family && grep -qs 'i915 gmbus' /sys/bus/i2c/devices/*/name &&
            echo "Alder/Raptor Lake with i915 GMBUS adapters (DKMS: Ubuntu 7.0 only)" ;;
    hpet-halt) is_adl_family && echo "Alder/Raptor Lake CPU" ;;
    acpi-tad) has_acpi_dev ACPI000E && echo "ACPI Time and Alarm Device (ACPI000E) present (7.0 kernels only)" ;;
    pmc-blockers)
        is_intel_cpu_model "$INTEL_ALDERLAKE_L" && has_pci_id 0x8086 0x51ef &&
            echo "Alder Lake-P PMC shared SRAM (diagnostic)" ;;
    *) return 1 ;;
    esac
}

summary() {
    local c why any=0
    echo "Components that apply to this machine:"
    for c in "${ORDER[@]}"; do
        why=$(applies "$c") || continue
        printf '  %-13s %s\n' "$c" "$why"
        any=1
    done
    ((any)) || echo "  none detected (see README.md for what each component needs)"
    echo
    if applies wmi >/dev/null; then
        echo "Start with the driver:  sudo $0 wmi"
    else
        echo "No MSI WMI platform interface found: the wmi driver does not apply here."
    fi
    echo "Install more:           sudo $0 <component>..."
    echo "Remove:                 sudo $0 <component>... --uninstall"
    echo "All components:         $0 --help"
}

parse_mode "$@"
if ((${#ARGS[@]} == 0)); then
    summary
    exit 0
fi

comps=()
for a in "${ARGS[@]}"; do
    case $a in
    suspend)
        for c in "${SUSPEND_FIXES[@]}"; do
            if [[ $MODE == uninstall ]] || applies "$c" >/dev/null; then comps+=("$c"); fi
        done ;;
    -*) die "unknown option '$a' (component options go to the component's own installer)" ;;
    *) [[ -n ${SCRIPT[$a]:-} ]] || die "unknown component '$a' (see $0 --help)"
       comps+=("$a") ;;
    esac
done
((${#comps[@]})) || die "nothing to do: none of the requested components applies here"
need_root "$@"

# uninstall in reverse order (fan-curve before the driver it needs)
if [[ $MODE == uninstall ]]; then
    rev=()
    for c in "${comps[@]}"; do rev=("$c" "${rev[@]}"); done
    comps=("${rev[@]}")
fi

for c in "${comps[@]}"; do
    s=$here/${SCRIPT[$c]}
    if [[ ! -x $s ]]; then
        if [[ $c == klc ]]; then
            echo "klc: no installer yet; follow keyboard-rgb/msi-klc/README.md"
            continue
        fi
        die "$c: $s missing"
    fi
    step "$c ($MODE)"
    if [[ $MODE == uninstall ]]; then "$s" --uninstall; else "$s"; fi
    if [[ $c == audio && $MODE == install ]]; then
        echo "audio: next, the speaker protection daemon: audio/speakersafetyd/README.md"
    fi
done
