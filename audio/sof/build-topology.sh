#!/bin/bash
# Build the MS-16V5 SOF topology (IPC3, topology1) from a SOF checkout with
# 0001-topology1-hda-generic-*.patch applied:
#   build-topology.sh <sof checkout> [out dir]
# The stock sof-hda-generic-2ch is rebuilt first and must be byte-identical
# to the packaged one, so the variant differs from it only by the patch.
set -euo pipefail
sof=$(cd "$1" && pwd)
out=${2:-$(pwd)}
t=$sof/tools/topology/topology1
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

(cd "$work" && "$t/get_abi.sh" "$sof")
# The firmware packaged for ADL (sof-adl.ri 2.2.0) and its topologies use ABI
# 3.22.1; tags after v2.2.0 say 3.23.0.
python3 - "$work/abi.h" <<'PY'
import re, sys
p = sys.argv[1]; s = open(p).read()
s = re.sub(r"SOF_ABI_MINOR', `0x..'", "SOF_ABI_MINOR', `0x16'", s)
s = re.sub(r"SOF_ABI_PATCH', `0x..'", "SOF_ABI_PATCH', `0x01'", s)
s = re.sub(r"SOF_ABI_VERSION', `0x[0-9a-f]+'", "SOF_ABI_VERSION', `0x%x'" % (3 << 24 | 22 << 12), s)
open(p, "w").write(s)
PY

build() {	# <output name> <m4 defines...>
	local name=$1; shift
	m4 --fatal-warnings "$@" -I "$t/m4" -I "$t/common" -I "$t/platform/common" \
		-I "$t" -I "$work" "$t/common/abi.m4" "$t/sof-hda-generic.m4" > "$work/$name.conf"
	alsatplg -c "$work/$name.conf" -o "$work/$name.tplg" >/dev/null
}
defs=(-DCHANNELS=2 -DHSPROC=volume -DDYNAMIC=1 -DDEEP_BUFFER
      -DDMICPROC_FILTER1=eq_iir_coef_highpass_40hz_20db_48khz.m4
      -DDMIC16KPROC_FILTER1=eq_iir_coef_highpass_40hz_20db_16khz.m4)

build sof-hda-generic-2ch "${defs[@]}"
stock=/lib/firmware/intel/sof-tplg/sof-hda-generic-2ch.tplg
if [ -e "$stock" ]; then
	cmp -s "$work/sof-hda-generic-2ch.tplg" "$stock" ||
		{ echo "stock rebuild differs from $stock" >&2; exit 1; }
	echo "stock sof-hda-generic-2ch rebuilds byte-identical"
fi
build sof-hda-generic-2ch-altcap "${defs[@]}" -DHDA_ALT_CAPTURE
cp "$work/sof-hda-generic-2ch-altcap.tplg" "$out/"
echo "$out/sof-hda-generic-2ch-altcap.tplg"
