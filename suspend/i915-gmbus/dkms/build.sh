#!/bin/sh
# Build i915.ko for $1 from the matching Ubuntu linux-source tarball plus patches/<base>/.
#   build.sh <kernelver> <kernel_source_dir>
set -e
kver=$1 ksrc=$2
base=${kver%%-*}                         # 7.0.0
abi=$(echo "$kver" | cut -d- -f2)       # 38
tar=/usr/src/linux-source-$base/linux-source-$base.tar.bz2
[ -r "$tar" ] || { echo "missing $tar (apt install linux-source-$base)" >&2; exit 1; }
srcver=$(dpkg-query -W -f='${Version}' "linux-source-$base")
case "$srcver" in
"$base-$abi".*) ;;
*) echo "linux-source-$base is $srcver, kernel is $kver: ABI mismatch, not building" >&2; exit 1 ;;
esac
[ -d "patches/$base" ] || { echo "no patches for $base" >&2; exit 1; }

here=$(pwd)
rm -rf build && mkdir -p build/include/trace
tar -xjf "$tar" -C build --strip-components=1 \
	"linux-source-$base/drivers/gpu/drm/i915" \
	"linux-source-$base/drivers/platform/x86/intel_ips.h"
for p in patches/"$base"/*.patch; do
	patch -d build -p1 --no-backup-if-mismatch < "$p"
done
# The trace headers include ../../drivers/gpu/drm/i915/... relative to include/trace.
make -C "$ksrc" M="$here/build/drivers/gpu/drm/i915" KCFLAGS="-I$here/build/include/trace" \
	-j"$(nproc)" modules
