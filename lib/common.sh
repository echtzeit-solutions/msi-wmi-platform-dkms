# Shared helpers for the component installers. Source it, don't run it:
#   . "$(dirname "$0")/../lib/common.sh"
# Every installer takes the same verbs: no argument installs, --uninstall removes.
# shellcheck shell=bash

die()  { echo "error: $*" >&2; exit 1; }
warn() { echo "WARNING: $*" >&2; }
step() { echo "==> $*"; }

# need_root "$@": pass the script's arguments so the hint repeats them
need_root() { [[ $EUID -eq 0 ]] || die "run as root: sudo $0${*:+ $*}"; }

# need_cmd <cmd> [install hint]
need_cmd() { command -v "$1" >/dev/null || die "'$1' not found${2:+ ($2)}"; }

need_dkms() {
    need_cmd dkms "Debian/Ubuntu: apt install dkms; Fedora: dnf install dkms; Arch: pacman -S dkms"
}

# need_headers [kver]
need_headers() {
    local k=${1:-$(uname -r)}
    [[ -d /lib/modules/$k/build ]] ||
        die "no kernel headers for $k (Debian/Ubuntu: linux-headers-$k; Fedora: kernel-devel; Arch: linux-headers)"
}

# parse_mode "$@": sets MODE=install|uninstall and ARGS=(remaining arguments)
parse_mode() {
    MODE=install ARGS=()
    local a
    for a in "$@"; do
        case $a in
        --uninstall | remove) MODE=uninstall ;;
        -h | --help) sed -n '2,/^[^#]/{/^#/s/^# \{0,1\}//p}' "$0"; exit 0 ;;
        *) ARGS+=("$a") ;;
        esac
    done
}

# dkms_conf_version <dir>: PACKAGE_VERSION from <dir>/dkms.conf
dkms_conf_version() {
    local v
    v=$(sed -n 's/^PACKAGE_VERSION="\{0,1\}\([^"]*\)"\{0,1\}$/\1/p' "$1/dkms.conf")
    [[ -n $v ]] || die "cannot read PACKAGE_VERSION from $1/dkms.conf"
    echo "$v"
}

# dkms_purge <pkg>: unregister every version of <pkg>, then drop its /usr/src copies.
# The order matters: dkms remove reads dkms.conf through the source link.
dkms_purge() {
    local pkg=$1 v
    while read -r v; do
        [[ -n $v ]] && dkms remove -m "$pkg" -v "$v" --all </dev/null
    done < <(dkms status "$pkg" 2>/dev/null | sed -n "s|^${pkg}[/, ]*\([0-9][^,: ]*\).*|\1|p" | sort -u)
    rm -rf /usr/src/"$pkg"-*
}

# dkms_stage <pkg> <ver> <srcdir> <relpath>...: copy only the listed files/dirs
dkms_stage() {
    local pkg=$1 ver=$2 src=$3 dst=/usr/src/$1-$2 f
    shift 3
    step "installing sources to $dst"
    mkdir -p "$dst"
    for f in "$@"; do
        mkdir -p "$dst/$(dirname "$f")"
        cp -r "$src/$f" "$dst/$f"
    done
}

# dkms_deploy <pkg> <ver> [dkms install options, e.g. -k KVER --force]
dkms_deploy() {
    local pkg=$1 ver=$2
    shift 2
    local kopt=()
    [[ ${1:-} == -k ]] && kopt=(-k "$2")
    step "dkms add/build/install $pkg/$ver"
    dkms add -m "$pkg" -v "$ver"
    dkms build -m "$pkg" -v "$ver" "${kopt[@]}"
    dkms install -m "$pkg" -v "$ver" "$@"
}

# load_module <module>: (re)load and explain the usual Secure Boot failure
load_module() {
    local m=$1
    step "loading $m"
    if ! modprobe -r "$m" 2>/dev/null && lsmod | grep -q "^${m}\b"; then
        warn "$m is in use and could not be reloaded; reboot to pick up the new module"
        return 0
    fi
    if ! modprobe "$m"; then
        echo "modprobe $m failed. With Secure Boot on, the DKMS signing key is probably not" >&2
        echo "enrolled ('Key was rejected by service' in dmesg). Enroll it and reboot:" >&2
        echo "  sudo mokutil --import /var/lib/dkms/mok.pub" >&2
        echo "(Ubuntu may use /var/lib/shim-signed/mok/MOK.der instead.)" >&2
        command -v mokutil >/dev/null && mokutil --sb-state >&2
        return 1
    fi
    local f
    f=$(modinfo -F filename "$m" 2>/dev/null || true)
    [[ $f == */updates/* ]] || warn "$m resolved to '$f', not the DKMS copy under updates/"
}

# initramfs_update: rebuild the initramfs of every installed kernel with the distro tool
initramfs_update() {
    if command -v update-initramfs >/dev/null; then update-initramfs -u -k all
    elif command -v dracut >/dev/null; then dracut --regenerate-all --force
    elif command -v mkinitcpio >/dev/null; then mkinitcpio -P
    else warn "no initramfs tool found; rebuild your initramfs manually"
    fi
}

# kcmdline_add|kcmdline_remove <param>: persistent kernel command line via the distro tool
kcmdline_add() { _kcmdline add "$1"; }
kcmdline_remove() { _kcmdline remove "$1"; }
_kcmdline() {
    local op=$1 p=$2 g=/etc/default/grub
    if command -v grubby >/dev/null; then
        if [[ $op == add ]]; then grubby --update-kernel=ALL --args="$p"
        else grubby --update-kernel=ALL --remove-args="$p"; fi
    elif command -v kernelstub >/dev/null; then
        if [[ $op == add ]]; then kernelstub -a "$p"; else kernelstub -d "$p"; fi
    elif [[ -f $g ]]; then
        if [[ $op == add ]]; then
            grep -Eq "^GRUB_CMDLINE_LINUX_DEFAULT=\"([^\"]* )?${p}( |\")" "$g" ||
                sed -i "s/^GRUB_CMDLINE_LINUX_DEFAULT=\"\(.*\)\"/GRUB_CMDLINE_LINUX_DEFAULT=\"\1 $p\"/" "$g"
        else
            sed -i "/^GRUB_CMDLINE_LINUX_DEFAULT=/s/ *${p}//" "$g"
        fi
        if command -v update-grub >/dev/null; then update-grub
        elif command -v grub-mkconfig >/dev/null; then grub-mkconfig -o /boot/grub/grub.cfg
        elif command -v grub2-mkconfig >/dev/null; then grub2-mkconfig -o /boot/grub2/grub.cfg
        fi
    else
        warn "unknown boot loader: ${op} '$p' on the kernel command line yourself"
    fi
}

# Hardware detection, by chip rather than by board where the fix is silicon-generic.
has_acpi_dev() { compgen -G "/sys/bus/acpi/devices/$1:*" >/dev/null; }
# usb_dev_by_id <vid> <pid> (lowercase hex, no 0x): print the first matching sysfs device path
usb_dev_by_id() {
    local d
    for d in /sys/bus/usb/devices/*; do
        [[ -r $d/idVendor && -r $d/idProduct ]] || continue
        [[ $(<"$d/idVendor"):$(<"$d/idProduct") == "$1:$2" ]] && { echo "$d"; return 0; }
    done
    return 1
}
has_usb_id() { usb_dev_by_id "$@" >/dev/null; }
# is_intel_cpu_model <decimal model>...: family 6 CPU of one of these models
is_intel_cpu_model() {
    local fam model m
    grep -q '^vendor_id.*GenuineIntel' /proc/cpuinfo || return 1
    fam=$(awk -F': ' '/^cpu family/{print $2; exit}' /proc/cpuinfo)
    model=$(awk -F': ' '/^model\t/{print $2; exit}' /proc/cpuinfo)
    [[ $fam == 6 ]] || return 1
    for m in "$@"; do [[ $model == "$m" ]] && return 0; done
    return 1
}
INTEL_ALDERLAKE=151 INTEL_ALDERLAKE_L=154 INTEL_RAPTORLAKE_P=186
is_ubuntu() { [[ -r /etc/os-release ]] && grep -qx 'ID=ubuntu' /etc/os-release; }
