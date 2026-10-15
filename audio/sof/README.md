# SOF: the RT1316 V/I sense capture on the MS-16V5

The stock kernels select the SOF driver on this machine: the firmware's NHLT lists a
2-channel DMIC array, and on Alder Lake that means SOF. Under SOF a codec stream reaches
userspace only through a machine-driver link and a topology pipeline. The ALC274's
alternate analog capture, which carries the RT1316 V/I sense data, had neither.

| Piece | Where |
|---|---|
| Machine-driver link "Alt Analog Playback and Capture" (BE ID 9, DMI quirk) | kernel patch `ASoC: Intel: skl_hda_dsp_generic: add the HDA Alt Analog link for MS-16V5` |
| Topology selection by DMI | kernel patch `ASoC: SOF: pci: use the Alt Analog capture topology on MS-16V5` |
| Pass-through capture pipeline, PCM 8 "HDA Alt Analog" | `0001-topology1-hda-generic-*.patch` (SOF v2.2.9, topology1 `HDA_ALT_CAPTURE`) |
| Built topology | `sof-hda-generic-2ch-altcap.tplg`, installed to `/lib/firmware/updates/intel/sof-tplg/` |

The kernel patches are 0010/0011 of `../rt1316-dkms/dkms/patches/7.0.0/` (those patch files are
the source of truth). The codec DAI, the SOF CPU DAI and the
DAPM routes for the Alt stream were already upstream; only the link and the pipeline were
missing.

The pipeline has no volume or processing, so the samples and the slot tags in bits 9:8 arrive
as on legacy HDA (`../VI-SENSE.md`). Tested: 440 Hz at -30 dBFS reads |Z| L 5.12 / R 4.96 ohm,
slot tags intact. The V/I data is all zero when the amp sees no signal: with its silence
detection on (`RT1316 Silence Detect Switch`), or when the speaker sink is muted.

## Installing

`../speakersafetyd/install.sh` installs the prebuilt topology (and `--uninstall` removes it). By
hand:

```sh
sudo install -Dm0644 sof-hda-generic-2ch-altcap.tplg /lib/firmware/updates/intel/sof-tplg/sof-hda-generic-2ch-altcap.tplg
```

It takes effect after a reboot or a reload of the SOF driver. Without the patched kernel (patch
0011) nothing selects it, so it is inert on other machines.

## Building the topology

```sh
git clone --branch v2.2.9 https://github.com/thesofproject/sof
git -C sof am ../0001-topology1-hda-generic-*.patch
./build-topology.sh sof .
```

The script first rebuilds the stock `sof-hda-generic-2ch` and checks it is byte-identical
to the packaged file (ABI pinned to 3.22.1, the packaged `sof-adl.ri` 2.2.0), so the variant
differs only by the patch. This is IPC3, what the stock kernels run on ADL; an IPC4
(topology2) variant does not exist yet.
