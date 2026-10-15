# Realtek hidden smart amps: tuning DB, RTKAMPI scripts, codec I2C bridge

Reverse-engineered from the Windows Realtek HD Audio driver (`RTKVHD64.sys`,
hdxsstmsi variant 6.0.9xxx, 2022) and its tuning database `RTAIODAT.DAT`;
validated against two independent Windows captures (see *Validation*).
Implemented in `crates/`: the libraries `rtaiodat`, `rtkampi`, `hda-bridge`, `rtam` and
`rtk-regs`, and the crate `rtk-tool`, whose binary is `rtk` (`cargo run -p rtk-tool -- …`, or
`cargo install --path crates/rtk-tool`). Every `rtk …` command below is that binary.

Many laptops (MSI 2021+ gaming line, Razer Blade, Tongfang, Huawei, LG, ASUS,
Clevo) put a Realtek smart amp (RT1305/RT1308/RT1316/RT1318) **behind the HDA
codec**: it is not on any host I2C bus, not in ACPI and not on SoundWire. The
codec's internal I2C master reaches it through vendor COEF registers on NID
0x20. Windows programs the amp from per-model scripts; Linux does not, so the
amp runs on power-on/BIOS defaults.

No Realtek data is committed here. Extract `RTAIODAT.DAT` from your own driver
package (Windows `DriverStore\FileRepository\hdx*.inf_*` or a Microsoft Update
Catalog "Realtek - MEDIA" cab) into the gitignored `data/` directory.

## RTAIODAT.DAT container (little endian)

| offset | field |
|---|---|
| 0x0 | magic `MDTR` |
| 0x4 | u32 file size |
| 0x8 | u32 `n_index` |
| 0xc | u32 `n_blobs` |
| 0x10 | `n_index` × 28-byte index records |
| … | `n_blobs` × 28-byte blob records, then blob payloads (contiguous to EOF) |

- **Index record:** `{u32 ssidA_first, ssidA_last, ssidB_first, ssidB_last, 0, blob, ref}`. An SSID is `vendor << 16 | device`, a zero range is unused, and `blob` equals the driver's `AIODatTableIndex` registry value.
- **Blob record:** `{u32 offset, u32 kind, u32 size, char name[16]}`.
- **Blob payload:** a sequence of sections `{UTF-16 tag[8], 12 bytes, u32 checksum @0x1c, u32 len @0x20, payload @0x24}`.
- **Tags seen:**
  - `RTKAMPI*`: amp scripts.
  - `RTSPKPT*`: speaker-protection model.
  - `RTEQEX*`, `RTKHDRC*`, `rtmbdrc`: EQ and DRC.
  - `RTMICEQ*`, `RTMICAR`: microphone.
  - `Gen3p*key`: licence keys.
  - `EDS*`.

## RTKAMPI scripts

### Modern format (payload starts `ec 10 00 00`)
- **Header:** u16 vendor 0x10ec @0, u16 amp type @4 (0x1308/0x1316/0x1318), u16 variant @6, u8 amp count @8, amp slave addresses (8-bit form) @9, @0xa, @2, @3 (zero means unused), u8 `n_sections` @0xb.
- **Directory @0xc:** `n_sections` × `{u8 slave8 (0 = all), u8, u16 first_record, u32 event}`.
- **Records:** 16 bytes `{u32 op, u32 reg, u32 val, u32 cond}` at payload offset `first_record × 16`.
  - A section opens with op 6: byte 1 holds the flags and `reg` the 4-char tag (`INIT`, `PWON`, `PWOF`, `PRON`, `PROF`, `1A48`, `1B48`, `C1R0`, `KR0A`, …).
  - It closes with op 7 (`ENDD`).
  - `cond` is a channel/variant mask.

### Legacy format (payload starts `AMPI`, RT1305)
- **Header and directory:** laid out as in the modern format, but `first` is a **byte offset**.
- **Records:** 8 bytes `{u16 op, u16 a, u16 b, u16 cond}`. The tag sits in `a, b`.
- **Bridge access:** 1-byte register, 2-byte data.
- **Content:** these scripts carry only mode/gain and R0-limit sections, with no INIT.

### Opcodes (driver interpreters FUN_004cbaec modern, FUN_004cc6d4 legacy)

| op | meaning |
|---|---|
| 1 | write `reg = val` |
| 2 | modern: paged write (page register 0x6a, then the register); legacy: indirect write `0x6a = a; 0x6c = b` |
| 3 | delay (`reg`/`a` = ms; unit unconfirmed) |
| 4, 5 | write from variable / read-modify-write (flag 0x100) |
| 6, 7 | section start / end |
| 0xa–0xd, 0xf | reads, optionally logged to the registry |
| 0xe | R0 calibration: Ω = 2^24 / raw, checked against the window from `C1R0` |
| 0x10 | codec GPIO action |
| 0x11, 0x12 | write only when a calibrated R0 exists |
| 0x13 | T0 temperature check |
| 0x14 | read IC version (`RSA_ICVer`) |
| 0x15 | read overcurrent status |
| 0x80 | R0 limits, packed `reg` = per channel `upper << 8 \| lower` in Ω×10 (`0x37193719` = 2.5–5.5 Ω) |

### Events

| id | name |
|---|---|
| 0 | INIT |
| 1 | PLAY |
| 2 | STOP |
| 3 | POWERON |
| 4 | POWEROFF |
| 5 | PAUSE_MUTE |
| 6 | UNPAUSE_UNMUTE |
| 7 | INIT_POST |
| 8 | ForcePOWEROFF |
| 9 | ForceRestore |
| 0xa | Vol_MUTE |
| 0xb | Vol_UNMUTE |
| 0xc | UNINSTALL |
| 0xd–0xf | R0 calibration steps |
| 0x10 | Protection_On |
| 0x11 | Protection_Off |
| 0x1000 | BasicMode |
| 0x1001 | Advance mode (registry `RTKAMP_CurrentMode`) |
| 0x1002 | R0 limits |
| 0x1003–0x1006 | per-rate mode variants (legacy) |

## Codec I2C bridge (NID 0x20 vendor COEFs)

The driver's FUN_0004aba8 assigns per codec family:

| layout | codecs | slave | reg_hi | reg | wdata hi/lo | ctrl | rdata hi/lo | base | read | addr2 | addr4 | data2 | data4 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| alc225 | 225 256 274 287 296 300 700 | 0x24 | 0x25 | 0x26 | 0x27/0x28 | 0x29 | 0x2a/0x2b | 0x20 | 0x10 | 1 | 3 | 4 | 0xc |
| alc1220 | 1220 | 0x27 | 0x28 | 0x29 | 0x2a/0x2b | 0x2c | 0x2d/0x2e | 0x20 | 0x10 | 1 | 3 | 4 | 0xc |
| alc298 | 286 298 | 0x22 | 0x89 | 0x23 | 0x24/0x25 | 0x26 | 0x27/0x28 | 0x10 | 0x08 | 1 | 0x21 | 2 | 6 |
| alc275 | 275 | 0x37 | — | 0x38 | 0x2d/0x2e | 0x2f | 0x39/0x3a | 0x10 | 0x08 | 1 | 0x21 | 2 | 6 |

- **Control word:** `0x8000` GO | clock (param 1 → `0x3000`, … 4 → 0) | base | read | address-width code | data-width code. Bit 14 = BUSY; the driver polls it up to 50× before and after each transaction.
  - Examples: `0xb031` = alc298 write, 4-byte address, 1-byte data. `0xb011` = alc298, 2-byte address (Samsung amps). `0xb037` = alc225 read, 4-byte address, 2-byte data (RT1316 ID scan).
- **Write (driver batched path):** select the slave (COEF `slave` = 7-bit address, cached), optionally `reg_hi`, then `SET_COEF_INDEX reg` followed by four `SET_PROC_COEF`: register, data hi, data lo, control. The COEF index auto-increments after each `SET_PROC_COEF`.
  - `hda_bridge::RegHiPolicy` makes this explicit: the default `AddrFour` matches both Razer captures; `DataFour` is the literal reading of the driver. Open question: the driver writes `reg_hi` only for 4-byte *data* (FUN_0004b748 `param_5 == 3`), but the Razer captures write bank 0x89 on 4-byte-address/1-byte-data transactions.
- **Read:** slave, register (and `reg_hi`), control with the read bit, poll BUSY, then read `rdata_lo` (`rdata_hi` for >2 bytes).
- **Verbs:** codec command `nid << 20 | verb << 8 | param` (kernel traces). The hwdep `HDA_IOCTL_VERB_WRITE` ioctl (`_IOWR('H', 0x11, {u32 verb; u32 res})`) and `hda-verb` use `HDA_VERB()` = `nid << 24 | verb << 8 | param`. `SET_COEF_INDEX` = 0x500, `SET_PROC_COEF` = 0x400, `GET_PROC_COEF` = 0xc00.
- **Amp scan (read-only identification):**
  - RT1316: 7-bit slaves 0x10–0x13, register 0xc170 (= 0x10ec), then 0xc172 (device), with 4-byte address and 2-byte data.
  - RT1308: slaves 0x38–0x3b, register 0x7c.

## Concurrency and ownership (for drivers and tools)
- **One owner at a time.** A bridge transaction is several COEF writes plus BUSY polls on shared registers (index pointer, slave, reg, data, ctrl). Interleaving two users corrupts both.
  - **Kernel:** hold `coef_mutex` (realtek.h; it also does `snd_hda_power_up_pm()`) for the whole transaction, not per COEF access.
  - **Userspace tools** (`rtk probe`) bypass that lock. Use them only while no driver drives the bridge (the stock 7.0 ALC274 code never touches COEF 0x24–0x2b).
  - **Guard:** `rtk probe` and `rtk amp` (except `--dry-run`) refuse to open the bridge while any `/sys/bus/auxiliary/devices/snd_hda_codec_realtek_lib.*` has a `driver` bound (`hda_bridge::bound_amps`). Read via the driver's regmap debugfs (`/sys/kernel/debug/regmap/<auxdev>-rt1316-hda/registers`), unbind/unload `snd_hda_scodec_rt1316`, or pass the global `--force-bridge` (prints a warning).
- **COEF index pointer:** neither captured nor restored by `rtk` snapshots. Every user, including the kernel's `alc_*_coef_idx` helpers, sets the index before each access.
- **No caching of slave/`reg_hi`** across lock drops in the kernel. `hda_bridge::Encoder`'s cache is a userspace convenience, invalidated on any direct COEF write.
- **Snapshot/restore is a userspace coexistence trick, not a protocol requirement.**
  - Restorable: slave, `reg_hi`, reg, write data.
  - Not restored: ctrl (writing it would start a transaction) and read data (read-only results).
  - Restore order is incidental.
- **Control word on read-back:**
  - The start bit (0x20 on the ALC225 family, 0x10 on ALC298/275) self-clears when the transaction completes. BUSY is bit 14.
  - Read-backs are statuses (`BridgeLayout::parse_status`). Only words with the start bit set are issued transactions (`parse_ctrl`). Firmware leaves its completed last transaction behind, e.g. `0xb003`.
- **Absent slaves:** no NAK is surfaced; reads return all-ones (0xffff). Always verify the chip ID (RT1316: 0xc170 = 0x10ec, 0xc172 = 0x1316) before writing.
- **Power state:** the amp keeps its state across s2idle on MS-16V5 (sentinel test). Firmware initialises it at boot; a driver should re-check a sentinel register after resume from deeper states before trusting a register cache.

## MS-16V5 (MSI Stealth GS66 12UHS, ALC274, SSID 1462:131e)
- **DAT entry:** `MSI_131E` (index 0x879 in the 2022 DAT) holds `RTSPKPT` + `RTKAMPI` and no codec EQ/DRC.
- **Amp:** one RT1316, stereo, 8-bit slave 0x20 (7-bit 0x10).
- **Events present:** C1R0 (2.5–5.5 Ω), INIT (39 writes), PWON/PWOF (`0xc09c` = 0x71/0x70), PRON/PROF, Basic (`0xc012/0xc013` = 0xef) and Advance (0xf7). There is no INIT_POST or calibration section. Generate them with `rtk emit-c 1462:131e`.
- **Per-unit calibration** (`HKLM\SYSTEM\…\{4d36e96c-…}\00xx\Settings\Drv*_DevType_0274_SS1462131e`): `RSA0_R0_L = 0x0038275e` (4.56 Ω), `RSA0_R0_R = 0x003b1420` (4.33 Ω). Also `RTKAMP_CurrentMode = Advance`, `EnableSpkProtection = 1`.
- **Where R0 comes from:** the speaker protection APO (`RltkAPOU642.dll`, `SpkProt_PublishR0AndState`) measures it and writes `RSA0_R0_L/R` to `HKLM\SOFTWARE\Realtek\SpkProtection` when none is stored (later measurements go to `Cur_RSA0_R0_*`; `SaveCurrentR0` / `ClearR0` control it). Encoding: ohm = 2^24 / value. It is not in the INFs, UEFI variables or an EEPROM for this model; a reinstall re-measures it. Algorithm: `SPKPROT-R0.md`.
- **Basic vs Advance:** the driver (`RtkAmp_SelectModeFromR0`) defaults to Advance after the amp scan and drops to Basic when `RSA0_R0_L` is missing (or a force-basic flag is set): Advance is only used while host-side protection has a calibrated R0. Mode events carry a numeric L/R level in `0xc012/0xc013`: across all RT1316 SKUs in both DATs Advance = Basic + 8 (0xef→0xf7, 0xe1→0xe9, 0xf2→0xfa; one SKU +5, one unchanged); chip default 0xff. Measured 2026-10-12 through the built-in DMIC (1 kHz tone at −30 and −10 dBFS, sink 40%, mode switched with the driver's `RT1316 Amp Mode`): Advance is **+3.1 dB at both input levels**, repeatable within 0.2 dB, so it is plain gain, not a limiter threshold. That is ≈0.39 dB per code (likely 0.375 dB nominal); the chip default 0xff would be ≈+6 dB over Basic. An unmatched live A/B of that 3 dB step was not reliably audible. Corroboration: the sibling Realtek amp driver upstream (`sound/soc/codecs/rt1305.c`) has its 8-bit L/R "DAC Playback Volume" at register `0x12` with `DECLARE_TLV_DB_SCALE(dac_vol_tlv, -9435, 37, 0)` over 0x00–0xff, i.e. 0.375 dB/step; on that scale Basic→Advance is 8 × 0.375 = 3.0 dB. The Windows binaries carry no dB semantics for it: RTKVHD64.sys writes `0xc012/0xc013` only as opaque DAT values (its one literal `0xc012` is a PCI subsystem-ID compare) and the APO has no 0.375 dB constant. Separate `*_96K` / `*_192K` mode events exist (0x1003–0x1006).
- **Live state under Linux vs Windows INIT** (2026-10-11): `0x0000` 0 (INIT writes 1, likely a reset), `0xc00b` 0xa7 (INIT 0xb7, protection events 0xbf), `0xc091` 0x01 (mode events 0x11), `0xc09c` 0x61 (never gated). `0xc093`/`0xc09d` differ too but are volatile status registers upstream.
- **Other SKUs** (MSI_131D/1344/13B1/12E8/1323/1345) write `0xc202–0xc217` in BASIC_MODE: two identical 8-byte groups (L/R copies of one filter) plus a tail, likely the RT1316 biquad block.
- **INF:** it carries no per-SSID codec verb tables (one generic install section). Codec-side TDM/I2S COEFs toward the amp are unknown until a WPP verb trace exists (deferred).
- **Host side:** the host-side protection (thermal + excursion, `RTSPKPT` floats) runs in the user-mode APO (`RltkAPOU642.dll`: `Excursion`, `ExcursionAPI`), not in the amp script.

## RTAM tuning file
A small firmware blob that earlier versions of the `rt1316_hda` kernel driver loaded with `request_firmware()`; since 2026-10-13 the driver uses named register tables (`rtk-regs` `rt1316::seq`) and ignores the file. The format remains for `rtk amp --fw` and other SKUs. Generated by `rtk emit-fw <SSID|NAME>` (default name `<chip>-hda-<ssid:08x>.bin`, e.g. `rt1316-hda-1462131e.bin`), inspected with `rtk fw-dump PATH`; the reference encoder and strict parser are the `rtam` crate (`Tuning::encode` / `Tuning::parse`, golden bytes in `crates/rtam/src/tests.rs`). All fields are little endian.

**Header (32 bytes)**

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | magic `"RTAM"` |
| 4 | u16 | version = 1 |
| 6 | u16 | header_len = 32 |
| 8 | u32 | total_len (whole file) |
| 12 | u32 | crc32 (IEEE 802.3 / zlib) over the whole file with this field zeroed |
| 16 | u32 | codec_ssid |
| 20 | u16 | amp_type (e.g. 0x1316) |
| 22 | u8 | addr_bytes (1..=4) |
| 23 | u8 | data_bytes (1..=4) |
| 24 | u8 | n_slaves (1..=4) |
| 25 | u8[4] | slaves7: 7-bit amp slave addresses, unused entries 0 |
| 29 | u8 | reserved = 0 |
| 30 | u16 | n_sections |

**Sections** follow back to back, each a 12-byte header and `n_items` items:

| Offset | Size | Field |
|---|---|---|
| 0 | u16 | kind: 1 = EVENT, 2 = BIQUAD, 3 = R0_LIMITS |
| 2 | u16 | reserved = 0 |
| 4 | u32 | event: the rtkampi event id for EVENT, else 0 |
| 8 | u16 | reserved = 0 |
| 10 | u16 | n_items |

**Items (12 bytes):** `u8 op, u8 flags = 0, u16 slave7, u32 reg, u32 val`.
- EVENT and BIQUAD sections (delays in one section add up to at most 500 ms): op 1 = WRITE (`slave7`, `reg`, `val`; `slave7` must be listed in the header, `reg`/`val` must fit `addr_bytes`/`data_bytes`); op 2 = DELAY_MS (`reg` = milliseconds, at most 100; `slave7` and `val` = 0).
- R0_LIMITS section: op 3 = LIMIT, `reg` = channel index, `val` = `lower_ohm_x10 | upper_ohm_x10 << 16`, `slave7` = 0.

**Limits and validation** (the parser rejects the file otherwise): total_len equals the file size and is at most 65536; at most 64 sections and 1024 items per section; version, header_len and CRC match; all reserved fields and unused slave bytes are zero; only the kinds and ops above; no trailing bytes.

**Content from `emit-fw`:** per requested event (default INIT, INIT_POST, POWERON, POWEROFF, PROTECTION_ON, PROTECTION_OFF, BASIC_MODE, ADVANCE_MODE; absent ones are skipped) one EVENT section holding the lowered bus ops (script writes expanded per target slave, delays kept), plus one R0_LIMITS section from the script's op `0x80` record (channel 0 = bytes 0/1 lower/upper, channel 1 = bytes 2/3). Ops without a confirmed bus meaning fail the run unless `--skip-unsupported` (they are then dropped with a warning). BIQUAD sections are defined and round-trip but not produced yet. For MS-16V5 (1462:131e) the file is 788 bytes.

## Live A/B
`rtk amp` applies the tuning's EVENT sequences to the running amp over the hwdep bridge, with the same ops the kernel driver would replay from the RTAM file. The ops come from `--fw FILE` (`rtam::Tuning::parse`) or, given an SSID or blob name (`--pick N` if ambiguous), from the DAT script via `rtam::Tuning::from_script`; both paths apply a `rtam::Tuning`.

```
rtk amp [--device PATH] (--fw FILE | <SSID|NAME> [--pick N]) [--json] [--force-ssid] status
rtk amp ... apply BASIC_MODE[,EVENT...] [--dry-run] [--allow-init]
rtk amp ... mode basic|advance | power on|off | protection on|off
rtk amp ... ab (mode | EVENT_A EVENT_B) [--blind]
```

- `status` reads every register the EVENT sections write and prints Mode (Basic/Advance), Power, Protection as on/off/unknown, judged on the registers where the two opposite events differ.
- `apply` runs, in one guarded session (bridge COEFs restored afterwards, `restore:` note on differences): ID check of every tuning slave, then each event's writes in order (delays slept), reading each register back and counting mismatches. `--dry-run` only prints the ops and does not touch the bridge. `INIT` needs `--allow-init` (it starts with a reset write).
- Refused: unknown chip or widths differing from the tuning, a tuning SSID that differs from the codec's (unless `--force-ssid`), wrong or unidentifiable amp, a busy bridge.

- `ab` is an interactive listening loop (needs a terminal; raw mode, no Enter): on start it checks the IDs and snapshots every register either event writes, and shows whether A, B or neither is active. Keys: `a`/`b` apply, space toggles, `o` restores the snapshot, `q`/Ctrl-C quits. Each switch prints the event and read-back mismatches. `--blind` randomly maps `a`/`b` to the two events, prints only slot names and reveals the mapping at quit. On quit, SIGINT/SIGTERM, end of input or any error the snapshot is written back in a guarded session and verified (`restored original values, verified`); the terminal mode is restored by a drop guard. `INIT` and identical events are refused; `--dry-run`/`--json` do not apply.

**Warning:** the tool bypasses the kernel's `coef_mutex`; use it only while no driver touches the bridge. PipeWire may keep playing meanwhile. `ADVANCE_MODE` raises amp gain (Windows pairs it with host-side protection): keep the volume moderate.

## Validation
`rtk oracle` aligns DAT-derived writes with captured traffic. It was run against the newer DAT from Microsoft Update Catalog Realtek MEDIA 6.0.9782.1 (2024-12-30), which has the Razer entries.
- **Razer Blade 16 2025 (1a58:300e, RT1318) vs the upstream kernel patch's captured table:** 606 of 611 INIT writes match in order by register (`--addr-only`). Value differences cluster in DSP coefficient blocks, which points to a tuning revision.
- **Razer Blade 16 2023 (1a58:3006, RT1318 ×2) vs the Litesung `hda-verb` capture:** 96 of 107 unique captured writes match exactly. The capture covers only part of INIT on the first amp.

## Open questions
- `reg_hi` gating (see above).
- The delay unit.
- Codec-side TDM COEFs.
- The `GlobalPolicy` registry blob.
- The `RTSPKPT` float layout.
- The legacy op 4/5 variable semantics.
