#!/bin/sh
# Build the RT1316 modules for $1 from the matching Ubuntu linux-source tarball
# plus patches/<base>/.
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
src=linux-source-$base
rm -rf build && mkdir -p build
tar -xjf "$tar" -C build --strip-components=1 \
	"$src/sound/hda/common" \
	"$src/sound/hda/codecs/generic.h" \
	"$src/sound/hda/codecs/helpers" \
	"$src/sound/hda/codecs/realtek" \
	"$src/sound/hda/codecs/side-codecs" \
	"$src/sound/soc/codecs/hdac_hda.c" \
	"$src/sound/soc/codecs/hdac_hda.h" \
	"$src/sound/soc/codecs/rt1316-sdw.c" \
	"$src/sound/soc/codecs/rt1316-sdw.h" \
	"$src/sound/soc/codecs/Kconfig" \
	"$src/sound/soc/codecs/Makefile" \
	"$src/sound/soc/intel/boards" \
	"$src/sound/soc/sof/sof-pci-dev.c"
# headers for the SOF machine driver and PCI glue (with --wildcards, *
# also matches /, so this takes sof/intel/*.h too)
tar -xjf "$tar" -C build --strip-components=1 --wildcards "$src/sound/soc/sof/*.h" \
	"$src/sound/soc/intel/common/*.h"
for p in patches/"$base"/*.patch; do
	patch -d build -p1 --no-backup-if-mismatch < "$p"
done
cp Kbuild.modules build/Kbuild
make -C "$ksrc" M="$here/build" -j"$(nproc)" modules
