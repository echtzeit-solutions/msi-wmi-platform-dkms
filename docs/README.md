# Documentation index

Start with [`hardware-support.md`](hardware-support.md): what works, on which machines, and
which component provides it. Each component directory also has its own README with install
instructions.

## For users

| Document | What it covers |
|---|---|
| [`hardware-support.md`](hardware-support.md) | The feature matrix: status, component and "applies to" for every feature |
| [`fan-curve-rpm.md`](fan-curve-rpm.md) | What RPM each fan-curve value gives, including the EC's ~3000 RPM floor |
| [`upstream-state.md`](upstream-state.md) | Which parts are headed for mainline / OpenRGB, and how far each has got |

## For contributors and reviewers

| Document | What it covers |
|---|---|
| [`review-guide.md`](review-guide.md) | Reviewer notes for the `msi-wmi-platform` patch series |
| [`hw-test-protocol.md`](hw-test-protocol.md) | Hardware checklist for every driver feature, with the MS-16V5 results |

## Reverse-engineering notes: EC and MSI Center

| Document | What it covers |
|---|---|
| [`capability-map.md`](capability-map.md) | DSDT/WMI interfaces, the `Get_Device` presence bitmap, and how MSI Center gates control features |
| [`feature-catalog.md`](feature-catalog.md) | Every firmware feature → EC register → Linux interface, and the `WMAM` dispatch table |
| [`ec-register-map.md`](ec-register-map.md) | EC control and sensor registers, live-validated, with encodings |
| [`ec-ram-map.md`](ec-ram-map.md) | All 256 bytes of the host-visible EC RAM: DSDT field names plus RE'd registers |
| [`register-consistency.md`](register-consistency.md) | Our register map compared with msi-ec, MControlCenter and isw |
| [`msi-center-architecture.md`](msi-center-architecture.md) | How MSI Center (Windows) is layered and decides which features a model gets |

## Reverse-engineering notes: audio (in `audio/`)

| Document | What it covers |
|---|---|
| [`../audio/REGISTERS.md`](../audio/REGISTERS.md) | The audio control surface: RT1316 amplifier registers, ALC274 vendor COEFs, and how each bit was established |
| [`../audio/RTKAMPI-PROTOCOL.md`](../audio/RTKAMPI-PROTOCOL.md) | Realtek's hidden smart-amp support: tuning database, RTKAMPI scripts, codec I2C bridge |
| [`../audio/SPKPROT-R0.md`](../audio/SPKPROT-R0.md) | How the Windows Realtek APO measures the speakers' DC resistance (R0) |
| [`../audio/VI-SENSE.md`](../audio/VI-SENSE.md) | Getting the RT1316 voltage/current sense data on Linux |
| [`../audio/WINDOWS-TRACE.md`](../audio/WINDOWS-TRACE.md) | How to capture a codec-verb / V-I trace under Windows for comparison |

The firmware dumps these notes were made from (DSDT, EC firmware image, decompiled MSI Center
and Realtek binaries) are not in this repo. Where it matters, each note says how to reproduce
the dump on your own machine.
