# EC register map — MSI Stealth GS66 12UHS (MS-16V5)

Measured on BIOS `E16V5IMS.10F`, EC firmware `16V5EMS1.108`.

Consolidated from three independent sources:
- **DSDT** ACPI EC field names. The DSDT disassembly is a local dump, not in this repo; reproduce
  it with `sudo acpidump -b && iasl -d dsdt.dat` (`acpica-tools`).
- **msi-ec** ([BeardOverflow/msi-ec](https://github.com/BeardOverflow/msi-ec)), config `CONF29`
  in `msi-ec.c`, which lists the `16V5EMS1.107`/`.108` firmware.
- **MSI Center** (Windows) RE: .NET debug strings and setter logic in the decompiled managed DLLs
  (authoritative: MSI's own code prints "into EC address 0xNN" and does the bit math). The
  decompiled sources are not redistributable and are not in this repo; see
  [`msi-center-architecture.md`](msi-center-architecture.md) for how they were produced.

Access from the OS: **WMI** (MSI_System / `MSIWMIACPI2`, GUID `ABBC0F6x-8EA1-11D1`, EC-RAM base
token `FC0008`) or **HID feature reports** (`HidD_Set/GetFeature`); both reach EC RAM. The
`msi-wmi-platform` driver uses the WMI EC read/write methods (see `capability-map.md`).

Live values below were read through `ec_sys` (`modprobe ec_sys write_support=1`, then
`/sys/kernel/debug/ec/ec0/io`, 256 bytes) and checked by write → diff → restore.

## Confirmed control registers
| EC addr | Feature | Encoding (from MSI Center logic) | Corroboration |
|---|---|---|---|
| **0x98** | **Cooler Boost** | bit7: `on ? v|0x80 : v&0x7F` | msi-ec 0x98.7 ✓ |
| **0xD2** | **Shift / perf mode** (`SYSM`) | `v &= 0xC3; \|0x80 ability; \|0x40 active; low2: eco=+0, mode+=4/+1` | msi-ec 0xd2, DSDT SYSM ✓ |
| **0xD4** | **Fan mode** (auto/silent/advanced) | set in `init()` (6 sites) | msi-ec fan_mode 0xd4 ✓ |
| **0xD7** | **Charge threshold** | `percent \| 0x80` | msi-ec 0xd7 ✓, physically validated |
| **0xE8** | **Fn/Win key swap** | `Set_EC_Mem_Flag_Of_WinAndFnKeyChange` | msi-ec 0xe8 ✓ |
| **0xEB** | Super-battery / power scheme (`PSNM`, 7b) | WMI value & mask | msi-ec 0xeb, DSDT PSNM ✓ |
| **0xDB** | **USB LED / USB backlight** | `setUSBLED(status)` | isw USB backlight |
| **0x2C** | mic-mute LED (`MICL`) | bit write | DSDT MICL |
| **0x2E** | camera / webcam (`CAML`) | bit write | msi-ec webcam 0x2e, DSDT CAML |
| **0x2F** | resume-related toggle | `ResumeAutomatic()` | — |
| **0xBE / 0xD1** | status get/set (GetStatus/SetStatus) | mode/status byte | not investigated |
| **0xEC** | mode(.0)/keyboard-backlight enable(.1) (`MODS`/`KBBL`) | bit | DSDT |

## Sensors (read)
| EC addr | Field | Notes |
|---|---|---|
| 0x68 | CPU realtime temp (msi-ec) | ACPI `CPUT`@0x7C is a separate view |
| 0x80 | GPU/system temp (`SYST`) | msi-ec GPU temp ✓ |
| fan tach | CPU/GPU fan RPM (16-bit) | **RPM = 60000000 / (((Hi<<8)+Lo) × 2 × 62.5)** (= 480000 / tach) — from MSI Center `CalculateFanSpeed`; read as Data[0..1]=CPU, Data[2..3]=GPU |

## Fan curves — confirmed live
7-point tables, values are °C / % (read straight from the running EC):
- **CPU temp points @ 0x6A** = `55,60,65,70,90,95,100`
- **CPU speed points @ 0x72** = `45,50,60,65,80,85,100`
- **GPU temp points @ 0x82** = `50,60,70,82,90,93,100`
- **GPU speed points @ 0x8A** = `0,45,60,70,80,85,100` (7 entries; the leading `0x8A=0x00` is the
  silent-idle speed below the first temperature. Live: `0x8A: 00 2d 3c 46 50 55 64`.
  Cross-checked against msi-ec/MControlCenter/isw — see `register-consistency.md`.)

Matches the msi-ec CONF29 layout. Fan duty/RPM read-back is likely at 0xC9/0xCB/0xCD (live:
a0/9b/c6). For the RPM each curve value actually produces, see `fan-curve-rpm.md`.

## Live baseline snapshot
0x68=0x34 (52 °C CPU), 0xD2=0xC1 (shift comfort: ability+active+eco base), 0xD4=0x0D (fan
auto), 0x98=0x02 (boost off), 0xD7=0x80 (no charge limit). EC version string @0xA0 =
`16V5EMS1.108` (the EC firmware shipped with BIOS `E16V5IMS.10F`; covered by msi-ec CONF29).

## Live-confirmed via write → diff → restore
Controls (each writable, single-purpose, cleanly restored):
- **0x98 bit7 = Cooler Boost** (on=0x82); when set, fan duty regs 0xC9/0xCB/0xCD jump.
- **0xDB = USB backlight LED** (0x00↔0xFF)
- **0xE8 = Fn/Win swap** (bit4 / 0x10)
- **0xEC = keyboard-backlight enable** (bit1 / 0x02; `KBBL`)
- **0x2C = mic-mute LED**, **0x2D = mute LED** (base 0x04)

Dynamic sensor/fan registers (drift on their own; read-only telemetry, not controls):
**0x68** (CPU temp), **0x4A**, **0x9E**, **0xC9/0xCB/0xCD** (CPU/GPU fan duty or tach), **0xDD**,
**0xED** (~0xC5/0xC6).

Profile/power controls — writable and cleanly restored:
- **0xD2 shift**: comfort=0xC1 (base), eco=0xC2, turbo=0xC4. **Coupling:** setting eco (0xC2)
  also sets super-battery **0xEB=0x0F** (perf mode drives the power scheme).
- **0xD4 fan mode**: auto=0x0D (base), silent=0x1D, advanced=0x8D.
- **0xEB super-battery**: 0x00 off / nonzero on (0x0F seen via eco).

After all probes, every control register matched the baseline again (only sensors drift).

## Charge threshold (0xD7)
- Encoding: EC 0xD7 stores `percent | 0x80`; threshold % = `raw & 0x7F`. Valid raw 0x8A..0xE4
  = 10..100 %. Raw 0x80 = no limit (the driver reports end = 0). msi-ec CONF29 agrees
  (address 0xd7, range 0x8a..0xe4, start = end − 10 done by the hardware).
- The driver exposes only the end threshold; the EC derives start = end − 10.
- Physically validated: end = 80 % via sysfs → EC 0xD7 = 0xD0. Drained to 75 % and plugged in:
  status "Not charging", no charge to 100 %. Charging only resumes below 70 % and stops at 80 %.

## Model abstraction (how MSI Center supports many models)
MSI Center is **model-generic**: it does NOT keep per-model register tables. It uses a
**generic address-parameterised EC-RAM ABI** that every model's firmware implements:
- `InvokeWmiMethod(Methods.25, <ec_addr>, {value})` = **write EC[addr]=value** (confirmed args:
  152=0x98 boost, 210=0xD2 shift, 212=0xD4 fan mode, 232=0xE8 Fn/Win, 219=0xDB USB LED, 44/46/47).
- `Methods.16` / `Methods.22` = **read** EC block.
- Legacy fallback: `MemRwService.Read/Write("98",…)` via named pipe → `root\WMI:Q|S:MSI_System`.

Model differences are handled by: (a) `WmiMajorVersion` (firmware ABI version, not model),
(b) runtime capability flags (`IsHavingAbilityToSupportShiftMode`, `IsSupport()`, `Get_Device`
bitmap), (c) DMI `SystemProductName` + cloud manifest (`DefineBaseV1.dat` + the AES-encrypted
`PackageDataV2.dat`, keyed by marketing name) for *feature enablement only*. Register addresses
are a **line-wide convention** — no per-model/family branch in MSI's own setters (only the
WMI-version branch). The manifest was decrypted and censused (1,919 models × 21 NB components);
the CDN serves **feature-generic** packages only — **no device-specific DLL**. See
`../msi-center-manifest/` and `msi-center-architecture.md`.

**Implication:** this is the same generic WMI method interface (`ABBC0F6E`) the in-tree
`msi-wmi-platform` binds. The driver mirrors it — generic WMI read/write + a small shared address
map + capability probing — which scales to sibling boards far better than msi-ec's per-firmware
CONF tables.

## MSI Center command protocol (for reference / live tracing)
8-byte command frames, e.g. `CMD_FanCoolerBoostON = {2,0,0,9,1,7,0,1}` / `OFF …0,2`,
`CMD_FanData {2,0,0,9,1,7,0,3}`, `CMD_SetFanAdvanced {0,21}`, `CMD_SetScenarioMode {0,18}`.
These are built in the **managed** `BaseModule` and dispatched via
`DataCenter.Transfer_ToAPI("Kernel", frame)` to the **native** engine (`API_Kernel.dll` /
`*_Engine.dll`), which is where the frame → WMI/EC-register translation happens. It is **not** in
the decompilable managed layer, so pinning MSI's exact charge/fan-curve selectors would need a
Ghidra pass on `API_Kernel.dll` (low value: the values above are hardware-validated).
See `msi-center-architecture.md` for the full 3-layer model.

## Open questions
- What 0xBE / 0xD1 (status get/set) and 0x2F (resume toggle) do.
- Which of 0xC9/0xCB/0xCD is CPU vs GPU tach/duty (needs a fan-spin diff).
- The remaining WMI command domains (`Get_Debug`/`Get_AP` etc., see `feature-catalog.md`).
