# ALC274 (MS-16V5) vendor COEFs and verbs: a reference for Rust enums and protocol types

Codec: Realtek ALC274, vendor id `0x10ec0274`, revision `0x100004`, SSID `1462:131e`.
Read-only research done 2026-10-13. Nothing was written to hardware. `crates/rtk-regs` (`alc274`) is authoritative
where they differ; overview in `../REGISTERS.md`.

Corrections from `RTKVHD64-NAMES.md` (later the same day):
- Windows polls the control COEF for **BUSY only** (up to 50 reads, no delay) and never checks the start bit; the
  `0xb034` readbacks below are pre-polls of the next transaction. Waiting for start and busy (as `hda-bridge` now does)
  is stricter than Windows, not Windows parity.
- `0xb035` (slaves 0x38-0x3b, reg 0x7c) is the **RT1011** probe, not RT1308.
- Windows can also set bit 14 itself, as a hold flag around a firmware burst (`SmartAmpInitTime`).

Sources and the short names used below:

| tag | source |
|---|---|
| **LNX** | Linux 7.0 `sound/hda/codecs/realtek/{realtek.c,alc269.c,realtek.h}`. ALC274 goes through the "ALC294 type" (`0x10ec0234/0274/0294`). There is **no** quirk for 1462:131e, so only the generic ALC294 paths run (§1.4) |
| **WIN-T** | Windows boot trace `winout3/boot3.txt`, plus `rtk etl --raw-bridge RtkAudioTrace-boot3.etl` for the individual bridge COEF verbs |
| **WIN-D** | Partial Ghidra decompile export of RTKVHD64.sys, `co-RTKVHD64/modules/` (not published) (VA = Ghidra VA, image base 0x10000) |
| **DUMP** | Linux idle dump of NID 0x20 COEFs 0x00-0xff, `coef-before.txt` (normal Linux boot, rt1316 side codec loaded); `/proc/asound/card0/codec#0` |
| **HB** | `audio/crates/hda-bridge` (`layout.rs`, `txn.rs`, `verb.rs`, `bridge.rs`) and `audio/RTKAMPI-PROTOCOL.md`. Terminology below follows HB: slave, reg_hi, reg, wdata_hi/lo, ctrl, rdata_hi/lo, GO, BUSY, start, `Ctrl`, `Width`, `Clock` |
| **WEB** | Upstream commit 394c97f824fa "ALSA: hda/realtek - Change EAPD to verb control" (Kailang Yang, 2014): <https://android-kvm.googlesource.com/linux/+/394c97f824fa6b62351fe08b722fff2fc5188bfc>. Upstream commit dcd4f0db6141 added ALC234/274/294 to `alc_fill_eapd_coef` (4.5-stable review, <https://lore.kernel.org/patchwork/patch/682445/>, page returned 403 and was not read directly). No public Realtek COEF datasheet was found |

Confidence levels:
- **confirmed**: observed on this hardware, or in WIN-T/WIN-D and LNX agreeing.
- **from-driver-comment**: a comment or name in LNX/WIN-D.
- **inferred**: reasoned from the evidence.
- **unknown**.

Index names from other codecs (ALC282/283 tables) are only hints. Realtek moves indices between codec families: for example, "capless control 5" is 0x6b on ALC282 and 0x36 on ALC283.

---

## 0. Access primitives (all vendor NIDs)

| verb | 12-bit id / 4-bit id | payload | meaning | confidence |
|---|---|---|---|---|
| `SET_COEF_INDEX` | 4-bit `0x5` (`0x500` in hda-verb notation) | 16-bit index | select COEF index on this NID | confirmed |
| `SET_PROC_COEF` | 4-bit `0x4` (`0x400`) | 16-bit value | write the selected COEF; **the index auto-increments** afterwards | confirmed (Windows batched bridge path; LNX `alc298_lg_gram_style_coef_write`) |
| `GET_COEF_INDEX` | `0xd00` | 0 | read the index pointer | standard |
| `GET_PROC_COEF` | `0xc00` | 0 | read the selected COEF (low 16 bits of the response) | confirmed |

- Whether `GET_PROC_COEF` auto-increments on NID 0x20 is **unknown**.
  - Windows and Linux always re-select the index before each read.
  - On NID 0x51 (ALC5505), Linux reads twice without re-selecting (LSB, then MSB), so reads do auto-increment on that DSP.
- NID 0x20 Processing caps report `ncoeff=130` (0x00-0x81). Indices above that still answer: 0x82 = 0x0004, 0x88 = 0x1b90, and the rest read 0. Do not treat `ncoeff` as a bound.
- Linux serialises all COEF access with `coef_mutex` (realtek.h). Any user-space access races with it.

---

## 1. NID 0x20: vendor processing widget (main COEF file)

`wcaps 0xf00040` (Vendor Defined, ProcWidget). Columns: **Linux idle** = DUMP; **Win** = values Windows read (R) or wrote (W).

### 1.1 Indices that matter on this machine

| idx | name (proposed) | bit fields | Linux idle | Win | who writes | source / confidence |
|---|---|---|---|---|---|---|
| **0x00** | `ChipRev` / "coef0" | whole word is a revision/variant code. Linux masks it per codec, e.g. `coef & 0x00f0` for ALC269 variants and bit 4 for 215/245 | 0x1004 | R 0x1004 (once, at driver start) | nobody (RO in practice) | LNX `alc_get_coef0` (cached); low byte 0x04 matches revision id 0x100004: **inferred** |
| 0x07 | `Misc07` (DMIC control on ALC282) | WIN-D `FUN_00444880` reads it first as the default COEF-EAPD candidate (bit 4); not used for 0x274 | 0x8200 | R 0x8200 at every D0 (side effect of the COEF-EAPD probe) | nobody | WIN-D: **confirmed** read origin; meaning **unknown** |
| **0x10** | `AmpCtl` / COEF-EAPD | **b15 `EAPD_BY_COEF`**: 1 = master amp controlled by COEF (Windows), 0 = controlled by the pin EAPD verb (Linux). **b14 `AMP_ON`**: the amp switch while b15 = 1. b11:8 differ between ASUS states (0x0a20/0x8a20 vs 0x0420/0x8420); on ALC293, bits 10:8 are "Line1 JD"; on ALC282/283, bits 15:10 are "Capless". b5 is always 1 in every observed value | **0x0420** | W **0x8420** at driver start (RMW after two reads); b14 set (**0xc420**) after amp scan/INIT and 0.2-0.4 s after each D0; cleared (0x8420) before amp INIT and at every D3 | LNX `alc_fill_eapd_coef`: `update(0x10, 1<<15, 0)` at every init/resume. WIN: `FUN_00444880` descriptor for 0x274/0x700 = {idx 0x10, state bit 14, mode bit 15}; also `FUN_000938d8`, `FUN_000968ac`, `FUN_000a4620` toggle b14/b15 around speaker (0x17) / HP (0x21) pin changes | b15: **confirmed** as "COEF vs EAPD master-amp control". WIN-D descriptor table matches LNX `alc_fill_eapd_coef` codec by codec (0x262 idx 7 b5, 0x293 idx 0xa b13, 0x298 idx 0x10 b9, 0x668 idx 7 b13, 0x899/0x900/0x1220 idx 7 b1, 0x867/0x662d idx 4 b10, 0x274/0x700 idx 0x10 b15); WEB 394c97f8: "Windows uses COEF to control the master amp, Linux uses EAPD". b14 = COEF-side amp enable: **inferred, strong** (descriptor state bit; set/cleared exactly like an EAPD on/off around D0/D3; ASUS GX502/GU502 write 0x8a20/0x8420 with HP present (speaker path off) and 0x0a20 without). On MS-16V5 the speaker is the external RT1316 fed over I2S, so b14 most likely gates the codec's speaker-side output stage or interface; V/I works with 0x0420 or 0xc420 (VI-SENSE §10) |
| 0x1b | `LdoCtl` | **b10 `LDO1_ON`**, **b11 `LDO2_ON`** (both 1 at idle); other bits unknown | 0x4e4b | never written in the boot trace | WIN-D `Alc274::LDO1LDO2Ctrl` (`c108/005a9530.c`) sets both at HardWareInit and clears both at power-down, only when cfg+0x938 b0 is set; `005a66fc.c:190` clears b10 alone when dev+0x41a8 b6 is set | descriptor {idx 0x1b, LDO1 0x400, LDO2 0x800} hardcoded in `AzCALC274_Constructor` (`c108/005a489c.c:128`): **decompile-only + debug string**; gate off on this machine (**consistent with WIN-T**). On 255/256, Linux uses 0x1b for HP JD control: a different layout |
| 0x24-0x2b | **I2C bridge** | see §2 | 0x24=0x0010 0x25=0x0000 0x26=0xc09c 0x27=0x0000 0x28=0x0070 0x29=0xb003 0x2a=0x0000 0x2b=0x0005 | firmware left 0x24=0x0010, 0x26=0xc09c, 0x29=0xb003 | Windows RtkAmp; Linux rt1316 side codec (our patch 0002) | **confirmed** |
| 0x30 | `SilenceDetect` | b15 `SD_EN`, b14:12 `SD_LEVEL` (0 = -78 dB ... 7 = -132 dB), b10:8 `SD_TIME` (0 = 80 ms ... 6 = 5.12 s, 7 = 0.16 ms test), b3 set with b15, b1:0 status | 0x1000 (off, -84 dB, 80 ms) | – | WIN-D silence-detect init and `AzCALC274_SilenceDetectCfgGetSet`, all gated off here (need COEF 0x82 > 6 or registry `SupportSilenceDetection`); 0x70 b0 = silence detect owns the amp | names and encodings **from debug strings**; decompile-only otherwise (regmap/static/ALC274-COEF-REACHABLE.md §3) |
| 0x31 | `ViAltRoute` | **b14**: Windows switches V/I to ADC 0x0a (digital) instead of 0x07 when policy bits `dev+0x41b4` b19/b20 are set; other bits unknown | 0x8400 | not touched on this SKU | WIN-D `4c8398.c:835` `0x31 \|= 0x4000` (other codecs write the full word, e.g. 0x64c4/0x64df/0x34c4) | b14 **from-driver-code**; not active here (**confirmed** by WIN-T) |
| 0x36 | Passthrough control (ALC285 name) | ALC225 family clears b13 | 0x5757 | – | LNX for 0x225/0x285 family only. WIN-D writes 0x5757 for some SSIDs | **from-driver-comment** (other codecs) |
| **0x45** | `UajCtl` (combo-jack mode/type) | b15:12 mode: 5 = unplugged, 4 = HP/default/mic-in, d = detect & CTIA, e = OMTP. b11:8: 0 = idle, 2 = unplugged/default/detect, 6 = mic-in/CTIA/OMTP. b7:0 = 0x89. Linux `no_internal_mic_pin` sets b15:12 = 5 and clears b10 ("Mic RING SLEEVE swap") | 0x5089 | – (WIN-D UAJ code writes 0x5089 on unplug, `40325c.c:297`) | LNX headset-mode tables `coef0274` (only with a headset-mode fixup; **not active** on 131e) | **from-driver-code**; values per mode **confirmed** in LNX |
| 0x46 | `UajDetect` (result) | b7:4 = 0xf → CTIA (iPhone) headset after detection (850 ms settle) | 0x0004 | – | read only | LNX `alc_determine_headset_type`: **from-driver-code** |
| 0x49 | `UajVref`/combo-jack aux | b9:8 set to 3 in detect and default mode | 0x0049 | – | LNX headset tables | **from-driver-code** |
| **0x4a** | `JdCtl` | **b15 `HP_JD_RESET`** (pulse 1→0, "Reset HP JD"); b4 (cleared in unplugged/mic/detect, set in default); b8 (cleared when unplugged); b11:10 (pulsed 3→0 when unplugged) | 0x201b | WIN-D writes b15 (`0x4a,0x8000,mask 0x7fff`) and clears b4 | LNX `alc_combo_jack_hp_jd_restart` (fixup-only), headset tables | b15 **from-driver-comment**; others **from-driver-code** |
| 0x6b | `UajMicVref` | **b4:3 = 3: "UAJ MIC Vref control by verb"**; b15:12 = UAJ state (set to 5 when unplugged, 0 for mic-in; Windows treats `& 0xf000 == 0x5000` as "unplugged"); b11:8 cleared in default mode | 0x4278 | R 0x4278 (driver start and every D0) | LNX probe `update(0x6b, 0x18, 0x18)` (runs on this machine). WIN-D `40325c.c:306` writes the same bits (`0x18`, mask `~0x18`) | b4:3 **from-driver-comment**, set by both OSes; b15:12 **from-driver-code** |
| 0x6e | `ClassDTest3`? | value 0x0c25, meaning unknown | 0x0c25 | not written in the trace (WIN-D writes 0x0c25 only for certain SSIDs, `3fdf0c.c:2091`) | LNX `alc_fill_eapd_coef` for 0x234/0x274 at every init | **unknown** (named "class D test 3" on ALC282, a different map) |
| 0x6f | `HpDepopMode` | b3:0: 0 = manual depop, 0xb = auto | 0x0c0b | – | LNX `alc294_hp_init` (boot and S4 only) | **from-driver-comment** |
| 0x82 | `ChipInfo82`? | unknown; WIN-D writes b14:13 = 0b10 on some other codec (`0x82, 0x4000, mask 0x9fff`) | 0x0004 | R 0x0004 (once, at driver start, right after COEF 0x00) | nobody | **unknown** (likely a revision/package code, read together with 0x00) |

### 1.2 Other indices (Linux idle values only; no evidence on ALC274)

00=1004 01=aaaa 02=88aa 03=0002 04=aa09 05=0700 06=6110 07=8200 08=a807 09=0021 0a=7770 0b=7770 0c=022b 0d=2420
0e=65c0 0f=7770 10=0420 11=7418 12=6bd0 13=645f 14=0400 15=8ccc 16=4c50 17=ff00 18=0003 19=2c11 1a=83cb 1b=4e4b
1c..1f=0 20=51ff 21=8000 22=8f00 23=88f4 2c=0f00 2d=1f4f 2e=2902 2f=e280 30=1000 31=8400 32=5aaa 33=8420 34=a30c
35=0968 36=5757 37=fe05 38=4901 39=110a 3a=0010 3b=60d9 3c=f214 3d=c2ba 3e=a928 40=8800 42=2000 43=3d90 44=4900
45=5089 46=0004 47=a47a 48=d049 49=0049 4a=201b 4b=0777 4c=065c 4d=7fff 4e=7fff 52=bf5f 53=3320 54=cc00 56=3f00
5a=1300 5b=005f 5d=1001 5e=1000 60=5554 61=ffc0 62=a000 63=d010 65=3fb1 66=1881 67=c810 68=2000 69=fff0 6a=0600
6b=4278 6e=0c25 6f=0c0b 70=8000 71=4008 73=0800 74=a28f 75=a050 76=7fe8 77=db8c 7a=2a96 7b=800f 7c=0200 7d=1600
82=0004 88=1b90, all others 0.

Hints from sibling codecs, all **inferred / unknown** for ALC274:
- 0x03 is "Power Down Control" (0x0002 on 282/283, the same value here).
- 0x05 is "FIFO and filter clock" (0x0700 here, the same value 282/283 program).
- 0x63 holds headset bits 15:14 on ALC225.
- 0x67 bits 15:12 are the HP depop/JD state on 225/285.
- 0x1b is HP JD control on 255/256.

None of these is touched for 0x274 by either OS.

### 1.3 Windows COEF activity, complete for this boot (WIN-T)

Outside the bridge window, Windows **writes only COEF 0x10** (29 writes: 19× 0x8420, 10× 0xc420). It reads 0x00, 0x82 (once), 0x07, 0x6b and 0x10 (each D0). The bridge window (0x24, 0x26-0x29, 0x2b) carries all the rest. Windows never writes 0x25 or 0x27 (RT1316 registers are below 0x10000 and the data is 1 byte) and never reads 0x2a.

D0/D3 pattern of COEF 0x10:
- D3: RMW clear b14.
- D0: read 0x07, read 0x10 ×3, read 0x6b; about 200 ms later a direct write of 0x8420; about 180 ms after that, RMW set b14.

### 1.4 Linux COEF activity on this machine (LNX, no quirk)

- **Probe:** `0x6b |= 0x18`.
- **Every init/resume:** `alc_fill_eapd_coef` writes `0x6e = 0x0c25` and clears `0x10 b15`.
- **Boot and S4:** `alc294_hp_init`:
  1. HP pin 0x21 mute and pinctl 0.
  2. `0x6f[3:0] = 0` (manual depop).
  3. **coefex NID 0x58 idx 0 b15 = 1** ("HP depop procedure start").
  4. Poll **NID 0x58 idx 1 b7** (busy) up to 20 × 50 ms.
  5. `0x6f[3:0] = 0xb` (auto).

Headset-mode tables (0x45/0x46/0x49/0x4a/0x6b, coefex 0x57) run only with `alc_fixup_headset_mode*`, which this SSID does not get. Idle 0x45 = 0x5089 and 0x49 = 0x0049 confirm they never ran.

The rt1316 side codec drives the bridge (0x24-0x2b) only.

### 1.6 Static census of reachable COEF accesses (2026-10-13)

regmap/static/ALC274-COEF-REACHABLE.md traces every COEF/coefex access RTKVHD64.sys can make on this machine: apart from the bridge only 0x00 (read once), 0x82 (`HwFeatureLevel`, read once), 0x07 and 0x10 (read at start and every D0), 0x10 b15/b14 writes and 0x6b (read every D0) run, which matches the boot trace. The NID 0x58 HP depop never runs on Windows here (the ALC274 constructor sets the flag that skips it; Linux runs the same procedure in `alc294_hp_init`). Hazard indices (0x0d, 0x1a, 0x2c-0x2f, 0x6e) and the eFuse: regmap/static/HAZARD-COEFS-EFUSE.md.

### 1.5 Reset, LDO and firmware paths in the Windows driver (static, 2026-10-13)

- **No codec-wide soft reset** that clears vendor COEFs exists in `RTKVHD64.sys`. `CodecFunctionResetCnt` (`c08/00141e64.c`) only *detects* an unexpected function reset (cached value changed), counts it in the registry and runs `AzPwr_StartD0Restore`; it is gated to codec ids 0x6d6/0x6e6/0x702. `VerbTableRecover` replays the verb table and COEF cache. The only function-group reset verb (0x7ff) in the driver goes to NID 0x51 of a companion DSP object.
- **LDO power-cycle** (`LdoCtl`, above) is the closest thing to a codec power reset. It is gated off here and has not been tried; whether it powers the logic that holds the 0x0d/0x1a latches is unknown.
- `RebootToggleHPJD` (ALC700 class) pulses 0x45 b15, 0x6f b6, 0x4a b15 with 10-30 ms delays: a headphone jack-detect reset.
- **Firmware/flash code** (`Start load ALC5514 firmware`, `Start to erase flash ROM`, `$$$$$$ 552x update firmware`, `Restart firmware!`, 5679 wake-on-voice power) is for companion DSPs (ALC5514/552x/5679) this machine does not have. The ALC274 and RT1316 have no loadable firmware. The driver package ships no firmware blobs (`RTKVHD64.sys`, `hdxsstmsi.inf`, `HDXRT.CAT`, `RTAIODAT.DAT`).
- **eFuse** on coefex NID 0x5c (`ReadFromEfuse`/`WriteToEfuse`, idx 0x86/0x87/0x8f/0x90, registry `RTKAMPInfo`): open: what the eFuse holds on this machine; see `static/HAZARD-COEFS-EFUSE.md`. One-time programmable; never run the write path.
- **Latch recovery observed:** EC reset (power button 15 s) and a BIOS CMOS reset after failed POSTs (RTC reset to 2021-01-01) both restored 0x0d=0x2420 and 0x1a=0x83cb; the full 0x00-0x82 dump then matched `coef-before.txt` except the bridge read-data word 0x2b.

---

## 2. The I2C bridge (NID 0x20, ALC225-family layout)

### 2.1 Index map (ALC225 family: 225 256 274 287 296 300 700; HB `layout::ALC225`)

| idx | HB name | width | meaning | confidence |
|---|---|---|---|---|
| 0x24 | `slave` | 16 (7 bits used) | 7-bit I2C target address (RT1316 = 0x10). Cached by Windows | confirmed |
| 0x25 | `reg_hi` | 16 | register address bits 31:16 for 4-byte addresses | from-driver-code (WIN-D); never written on this machine (all addresses < 0x10000) |
| 0x26 | `reg` | 16 | register address bits 15:0 (or the whole 1/2-byte address) | confirmed |
| 0x27 | `wdata_hi` | 16 | write data bits 31:16 | confirmed (Windows writes 0 in its batch) |
| 0x28 | `wdata_lo` | 16 | write data bits 15:0 | confirmed |
| 0x29 | `ctrl` | 16 | control/status word (§2.2) | confirmed |
| 0x2a | `rdata_hi` | 16, RO | read data bits 31:16 (4-byte reads only) | from-driver-code |
| 0x2b | `rdata_lo` | 16, RO | read data bits 15:0. 0xffff for an absent slave (no NAK flag) | confirmed |

Other families for comparison (HB, WIN-D `FUN_0004aba8`):
- ALC1220: shifted by +3 (0x27-0x2e).
- ALC286/298: slave 0x22, reg_hi **0x89**, reg 0x23, wdata 0x24/0x25, ctrl 0x26, rdata 0x27/0x28, with DEFAULT ctrl bits.
- ALC275: slave 0x37, reg 0x38, wdata 0x2d/0x2e, ctrl 0x2f, rdata 0x39/0x3a.

Upstream Linux users that independently confirm the ALC225 layout:
- `alc287_alc1318_playback_pcm_hook` (Lenovo ALC287 + ALC1318): `0x24=0x13, 0x25=0, 0x26=0xc203, 0x28=0x04/0x84, 0x29=0xb023`.
- `helpers/hp_x360.c` (ALC295): `0x24=0x12, 0x26=reg8, 0x28=data16, 0x29=0xb024`.
- `alc256_fixup_set_coef_defaults` resets `0x24=0, 0x26=0, 0x29=0x3000`, which is the power-on idle value of ctrl.
- `alc285_fixup_hp_envy_x360` replays a Windows snapshot including `0x29=0xb014`. That value has no start bit, so it is a status rather than a transaction.

The ALC298 layout is confirmed by the Samsung amp code (`0x23/0x25`, then `0x26=0xb011`), LG Gram (`0x23` plus three auto-increment `SET_PROC_COEF`, then `0xb011`), and Huawei MBX (`0x26=0xb000/0xf000/0xb010`).

### 2.2 Control word (0x29), ALC225 family

| bits | field | values | confidence |
|---|---|---|---|
| 15 | `GO` (HB). It stays 1 in the completed status (0xb003), and Huawei/ALC298 code writes 0xb000 with no start bit, so it acts more like **master enable** than a trigger | 1 in every transaction | confirmed value; "enable" reading **inferred** |
| 14 | `BUSY` (RO) | 1 while the bus transfer runs (0xf023, 0xf035, 0xf037 read back) | confirmed |
| 13:12 | `Clock`: driver param 1..4 maps to 3..0 | always 3 (param 1); 0x3000 = idle default | from-driver-code; other speeds untested |
| 11:6 | – | always 0 | unknown |
| 5 | `start` (self-clearing) | write 1 to start; reads back 0 when the transaction is done | confirmed |
| 4 | `read` | 1 = read | confirmed |
| 3:2 | data width code | 0 = 1 B, 1 = 2 B (0x04), 3 = 4 B (0x0c) | confirmed for 1 and 2 B; 4 B from-driver-code |
| 1:0 | address width code | 0 = 1 B, 1 = 2 B (0x01), 3 = 4 B (0x03) | confirmed for 1, 2 and 4 B |

The width codes are clean 2-bit fields on this family. HB's `parse_ctrl` search works, but a field decode is possible too.

On the DEFAULT family (298/275) the encoding is different:
- start = b4, read = b3.
- Data codes: 2 B = 0x02, 4 B = 0x06.
- Address codes: 2 B = 0x01, 4 B = 0x21 (b5 and b0).

Words seen on this machine:

| word | decode | where |
|---|---|---|
| `0xb023` | write, addr 4 B, data 1 B | every RTKAMPI write (62×), batched path; also upstream ALC287+ALC1318 |
| `0xb037` | read, addr 4 B, data 2 B | RT1316 ID scan (`0xc170`/`0xc172`) and Windows script reads (5×) |
| `0xb034` | read, addr 1 B, data 2 B | legacy RT1305-style probe of regs 0x7c/0x70 on slaves 0x10-0x13 (8×) |
| `0xb035` | read, addr 2 B, data 2 B | RT1308 probe of reg 0x7c on slaves 0x38-0x3b (4×) |
| `0xb033` | read, addr 4 B, data 1 B | Linux rt1316 regmap reads (our driver/`rtk`), not in the Windows trace |
| `0xb003` / `0xb014` / `0xb015` / `0xb017` | the same words with start cleared, i.e. **done** status | after each transaction; `0xb003` is what firmware leaves |
| `0xf023` / `0xf035` / `0xf037` | start and BUSY set: in progress | first post-write poll |
| `0xb034` read back | start set, BUSY not yet set | seen 3×. **Use the start bit, not BUSY alone, as the done flag** |

### 2.3 Sequences (Windows, WIN-T + `RtkI2C_Write` `FUN_0004b748`)

**Write, batched path ("path B")**:
1. If the slave changed: `I 0x24, P slave`.
2. `[I 0x25, P reg_hi]` (only when needed).
3. `I 0x26, P reg, P wdata_hi, P wdata_lo, P ctrl`, relying on index auto-increment. This is one 6-verb HDA batch.
4. Then poll `I 0x29, G` until start = 0 and BUSY = 0.

On this machine the batch is `I26 P reg P 0 P val P b023`, and the completion poll about 0.5 ms later reads `0xb003`.

Before each transaction the driver also pre-polls ctrl for "not busy", up to 50 times.

**Single path ("path A", used for the amp scan)**: each COEF goes as its own `I idx, P val` pair (logged as WPP #0x28). For reads: `I24 P slave` (if changed), `I26 P reg`, `I29 P ctrl(read)`, poll `I29 G` until done, then `I2b G` (and `I2a G` for 4-byte data). 0x27/0x28 are not written for reads.

**Absent slave**: status completes normally and data reads 0xffff, with no NAK bit. Always ID-check the slave (RT1316: `0xc170` = 0x10ec, `0xc172` = 0x1316).

**Firmware residue**: UEFI leaves `0x24=0x10, 0x26=0xc09c, 0x29=0xb003`: its last transaction was a 1-byte write to RT1316 `0xc09c` (the amp power register of PWON/PWOF). COEFs survive the HDA link reset and warm reboots.

### 2.4 Cross-check against hda-bridge

| item | HB | evidence | verdict |
|---|---|---|---|
| ALC225 index map and ctrl bits | `ALC225`, `ALC225_CTRL` | WIN-T, upstream ALC287/ALC295 users | consistent |
| `CTRL_GO` 0x8000, `CTRL_BUSY` 0x4000, clock bits 13:12 | yes | WIN-T | consistent. Consider renaming/documenting GO as "enable" |
| done = start cleared (`parse_status`) | yes | 0xb034 read back with BUSY = 0 but not done | `parse_status` is consistent. **But `Bridge::wait_idle` (`bridge.rs`) tests only BUSY.** Right after a GO write it can return while start is still set and BUSY has not yet risen (WIN-T: 0xb034 three times), and then read stale `rdata`. Windows polls BUSY only as well, and got away with it: the 3 cases were absent slaves reading 0xffff. Recommendation: treat done as `START == 0 && BUSY == 0` after a transaction, and BUSY-only for the pre-poll |
| `RegHiPolicy::AddrFour` default | writes 0x25 for every 4-byte address | Windows **never** wrote 0x25 in 62 4-byte-address writes. Firmware/idle 0x25 = 0, so the result is the same. Razer captures do write it | harmless here; the literal Windows behaviour is closer to `DataFour`/"only if hi != cached" |
| Encoder batching via auto-increment | yes | WIN-T path B | consistent |
| Read fetch: `rdata_lo`, and `rdata_hi` for 4 B | yes | WIN-T (2-byte reads read only 0x2b) | consistent |
| Statuses 0xb014/0xb015 | decodable as done reads with addr 1/2 B | WIN-T | add a test vector |

---

## 3. Other vendor/hidden nodes and non-standard verbs

| NID | what | verbs used | on this machine | source / confidence |
|---|---|---|---|---|
| **0x51** | **ALC5505 companion DSP** slot. Linux probes `GET_PARAMETER(0x51, 0)`; if it returns `0x10ec5505`, it runs the DSP init (COEFs on 0x51 with index = `reg >> 1`, 32-bit values as LSB then MSB) | Windows' **first verb is `0x51 SET_CODEC_RESET (0x7ff) 0`** ("Function reset" in LNX `alc5505_dsp_init`), then `GET_PARAMETER(0x51, 0)` | GET_PARAM returns 0: **no DSP present**. The reset is a no-op: all 256 COEFs unchanged (`coef-after-reset.txt`) | LNX: **confirmed** |
| 0x57 | coefex: Direct Drive HP amp | idx 3 (HP amp control, full words 0x8aa6/0x09a3/0x0da3 on 255/256); **idx 5 b14** ("Direct Drive HP Amp control, set to verb control"; ALC274 headset tables clear it when unplugged and set it for mic-in); idx 4 b2:0 power level (1 low, 4 high, on 255/256) | not touched (no headset fixup). Windows UAJ code (`40325c.c:300`) clears idx 5 b14 | from-driver-comment |
| **0x58** | coefex: HP depop engine | **idx 0 b15 = start depop**; idx 1 b7 = depop busy (ALC294 path). ALC285 uses idx 0 0x7880/0xf888, idx 0x0f = 0xf049, idx 3 b7:4 = 0xc | Linux `alc294_hp_init` at boot and S4 | from-driver-comment; **confirmed** to run on this machine |
| 0x5a | coefex idx 0: GPIO3 drive on ALC287 (0x954f high / 0x554f default) | – | not used | from-driver-comment (ALC287 only) |
| 0x53 | coefex idx 1 AGC MUX (ALC283), idx 2 b15 pulse (ALC256) | – | not used | from-driver-comment |
| 0x5c | coefex block written by Windows only when the codec is **0x245** (12 writes at V/I start: 0x7d=f08b 0x7e=9d9f 0x7f=e8a8 0x81=bfd6 0x4d=4000 0x02=3740 0x0f=0003 0x78=4300 0x00=b982 0x5c=2e3b 0x79=2f41 0x10=418a), plus idx 0x10/0x8c toggles in another 0x245-only branch | – | **not this codec** | WIN-D `4ccae0.c:603-627`: confirmed gate |
| 0x04 0x05 0x0b-0x11 0x1c 0x25 | Vendor Defined widgets, `wcaps 0xf00000`, no caps | Windows only `GET_PARAMETER 9` | unused | DUMP |
| 0x20 | vendor processing widget | COEF verbs only, plus `GET_PARAMETER 9` = 0xf00040 | §1/§2 | confirmed |

All Windows verbs on the AFG and widgets are otherwise standard HDA. A few appear with unusual payloads:

| verb | payload | meaning | confidence |
|---|---|---|---|
| AFG 0x01 `SET_GPIO_DATA` (0x715) / `SET_GPIO_MASK` (0x716) / `SET_GPIO_DIR` (0x717) | 0 (8× each) | all 4 codec GPIOs disabled/low | confirmed |
| `SET_POWER_STATE` (0x705) | `0x30` on the AFG and most widgets (alongside 0x00 = D0 and 0x03 = D3); the AFG reads back `0x233` (PS-Act D3, PS-Set D3, b9 ClkStopOK) | bits 5:4 of the set payload are undefined in HDA 1.0a. Likely D0 plus a vendor/later-ECR flag | **unknown** |
| pin `SET_UNSOL` (0x708) | 0x81 (0x19), 0x82 (0x21) | enable, tags 1/2 | standard |
| `SET_DIGI_CONVERT_1` (0x70d) on ADC 0x0a | 0x02, then 0x03 | DigEn + ? | standard |

### 3.1 Standard verbs on the V/I path (VI-SENSE.md, WIN-T)

| step | node | verb | payload | decode |
|---|---|---|---|---|
| pin in | 0x18 (Pin, `wcaps 0x400481`, IN + Detect, cfg 0x411111f0 N/A) | `SET_PIN_WIDGET_CONTROL` 0x707 | **0x20** | IN_EN (b5), no VREF. Restored to 0x00 on Windows only during init probes |
| power | 0x18 / 0x07 | `SET_POWER_STATE` 0x705 | 0x00 (or 0x30, see above) | D0 |
| selector | 0x24 (Audio Selector, conns `0x12* 0x13 0x18`) | `SET_CONNECT_SEL` 0x701 | **2** | selects pin 0x18 (Windows sends it twice: cached and HW) |
| ADC gain | 0x07 (Audio Input, conn = 0x24 only; Amp-In ofs 0x17, 0x3f steps, 0.75 dB/step) | `SET_AMP_GAIN_MUTE` (4-bit verb 0x3) | **0x7017** (or 0x6017 = L, 0x5017 = R) | b15 out = 0, b14 in = 1, b13 L, b12 R, b11:8 idx 0, b7 mute = 0, gain 0x17 = 0 dB. `0x7080` = muted (init) |
| ADC format | 0x07 | `SET_STREAM_FORMAT` (4-bit 0x2) | **0x0031** | b15 PCM; b14 base 48 kHz; b13:11 mult ×1; b10:8 div /1; b6:4 = 011 → 24-bit; b3:0 = 1 → 2 channels. So 48 kHz, 24-bit, stereo. Data arrives as S32_LE, 24 valid bits, with tags in b9:8 (I L/R, V L/R) |
| SDI | 0x07 | `SET_SDI_SELECT` 0x704 | 0 | |
| stream | 0x07 | `SET_CHANNEL_STREAMID` 0x706 | **0x30** at start / 0x00 at stop | stream tag 3, channel 0 |
| alt route | 0x0a (digital ADC from pin 0x1f) + COEF 0x31 b14 | – | – | not used on this SKU |

The V/I gate itself is on the amp: RT1316 `0xc091` b4 must be set (`0x11`). Codec COEF 0x10 does not affect V/I (VI-SENSE §10).

Speaker DAC routing on Windows: DAC 0x02 drives pin 0x17 (`0x17 SET_CONNECT_SEL 0`) and DAC 0x03 drives HP pin 0x21 (`SET_CONNECT_SEL 1`). Linux uses the opposite. Either works for V/I.

---

## 4. Unknowns that matter, ranked, with safe ways to resolve them

"Read-only" below means no change to codec or amp state. A COEF read needs `SET_COEF_INDEX`, which only moves the index pointer: every user re-selects the index before each access, but it still races the kernel's `coef_mutex`. Prefer kernel tracepoints or do it while no driver is bound.

1. **COEF 0x10 b14 (and b11:8): exact function.** It matters for an `AmpCtl` enum and for whether Linux should mirror Windows' 0xc420.
   - Resolve statically in WIN-D: callers of `FUN_00444880` (`FUN_003114ec`, `FUN_00597398`, `FUN_0059b958`), and how `+0x14/+0x18/+0x1c` and `+0x68` are used afterwards (the EAPD on/off path).
   - Also read `FUN_000938d8` / `FUN_000968ac` gates: `dev+0x4574` looks like an SSID device and holds HP values, so they may not run here.
   - Live, read-only: `GET_EAPD_BTLENABLE` (0xf0c) on 0x14/0x17/0x21, and compare with COEF 0x10 read under the `hda:hda_send_cmd`/`hda_get_response` tracepoints across idle, playback and runtime suspend.
2. **Bridge ctrl b11:6 and error reporting**, for complete enums and error handling.
   - Statically: decompile `FUN_0004aba8`/`FUN_0004b748` timeout and error branches. Does Windows test any status bit besides 14 and start?
   - The trace shows no NAK bit (an absent slave reads 0xffff with a normal done status).
3. **`reg_hi` (0x25) gating**: Windows never writes it here; Razer captures do.
   - Read `FUN_0004b748` `param_5==3` branch and the read path.
   - On this machine, also confirm 0x25 = 0 in every snapshot (it is in DUMP).
4. **Whether `GET_PROC_COEF` auto-increments on NID 0x20** (needed for an efficient bulk-read encoder). A one-time check while no driver is bound: `I 0x00; G; G` should give 0x1004 then 0xaaaa if reads auto-increment, or 0x1004 twice if not.
5. **Linux-only COEF writes vs the UEFI state**: 0x6e = 0x0c25, 0x10 b15 cleared, 0x6b b4:3, 0x6f/NID 0x58 depop. Their effect on this board is unknown.
   - `RUNBOOK-vi-coef.md` step B: boot with `modprobe.blacklist=snd_hda_codec_alc269`, dump COEFs (`coef-uefi.txt`), and diff against `coef-before.txt`.
   - That tells whether 0x6e/0x6b were already at these values from UEFI.
6. **COEF 0x00 / 0x82 encodings** (chip revision vs package/SKU). Find the WIN-D consumer of the 0x82 read: it happens right after 0x00 at driver start, so search the CommonInit callers of `FUN_001ed71c(..., 0x82, ...)`. That function is not in the decompiled 66 %, so finish the Ghidra sweep first.
7. **`SET_POWER_STATE` payload 0x30**. Decode the WIN-D power function `FUN_000186d4` and the PoFx path. It does not matter for the COEF protocol.
8. **Clock field values 0-2** (bus speed). Statically: does any per-SSID policy pass param ≠ 1? Live testing would need bus writes, so it is not read-only. Skip.
9. **0x6b b15:12 / UAJ state machine on 274**. Only relevant if headset-mic support is added: read 0x6b/0x45/0x46 with the tracepoints while plugging a headset.

Low value / settled:
- NID 0x51 `0x7ff`: ALC5505 function reset, a no-op here.
- NID 0x5c block: codec 0x245 only.
- COEF 0x31 b14: alt V/I route, not used.
- COEF 0x07 read: an incidental part of the COEF-EAPD probe.

---

## 5. Suggested Rust shapes

```rust
#[repr(u8)] pub enum VendorNid { Coef = 0x20, Alc5505Dsp = 0x51, HpAmp = 0x57, HpDepop = 0x58, Gpio3 = 0x5a, Alc245Vi = 0x5c }
#[repr(u16)] pub enum Coef20 {
    ChipRev = 0x00, Misc07 = 0x07, AmpCtl = 0x10, // b15 EAPD_BY_COEF, b14 AMP_ON
    I2cSlave = 0x24, I2cRegHi = 0x25, I2cReg = 0x26, I2cWdataHi = 0x27, I2cWdataLo = 0x28,
    I2cCtrl = 0x29, I2cRdataHi = 0x2a, I2cRdataLo = 0x2b,
    ViAltRoute = 0x31, UajCtl = 0x45, UajDetect = 0x46, UajAux = 0x49, JdCtl = 0x4a,
    UajMicVref = 0x6b, Coef6e = 0x6e, HpDepopMode = 0x6f, ChipInfo82 = 0x82,
}
// I2cCtrl (ALC225 family): EN/GO 15, BUSY 14 (RO), CLK 13:12, START 5 (self-clearing),
// READ 4, DATA_W 3:2 {0:1B,1:2B,3:4B}, ADDR_W 1:0 {0:1B,1:2B,3:4B}. Done = !START && !BUSY.
pub enum VendorVerb { CodecReset /*0x7ff*/, SetCoefIndex /*0x5*/, SetProcCoef /*0x4*/, GetCoefIndex /*0xd00*/, GetProcCoef /*0xc00*/ }
```
