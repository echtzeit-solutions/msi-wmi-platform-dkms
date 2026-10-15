// Labels the EQ/DRC ("voicing") paths of RTKVHD64.sys (hdxsstmsi, MS-16V5 driver package):
// DAT EQ/DRC section loaders, the FxProperties publisher that hands them to the APO, the codec
// hardware-EQ object (HWEQReverse), the Lenovo posture EQ (RTHWEQ0..4) and the EQVol codec-DSP
// object (RTEQVOLEX). Addresses assume the default image base 0x10000. Contains no Realtek data,
// only addresses, names and our own descriptions.
// Run: copy to ~/ghidra_scripts and run RtkHwEqLabels on RTKVHD64.sys. Idempotent: renames,
// plates are set when empty or appended once, labels are created once.
// Plate tags: [string-anchored] = a vendor string printed/used next to it supports the name,
// [code-only] = decompilation alone, [data] = data symbol. Doc: audio/regmap/HW-EQ.md.
//@category RtkAmp

import ghidra.app.script.GhidraScript;
import ghidra.program.model.address.Address;
import ghidra.program.model.listing.Function;
import ghidra.program.model.symbol.SourceType;
import ghidra.program.model.symbol.Symbol;

public class RtkHwEqLabels extends GhidraScript {
    private static final String DOC = " HW-EQ.md";

    /** Renames; sets the plate when empty, else appends it once (keeps hand-written plates). */
    private Function fn(long off, String name, String plate) throws Exception {
        Function f = getFunctionAt(toAddr(off));
        if (f == null) {
            f = createFunction(toAddr(off), name);
        }
        if (f == null) {
            println("NO FUNCTION at " + toAddr(off) + " for " + name);
            return null;
        }
        try {
            f.setName(name, SourceType.USER_DEFINED);
        } catch (Exception e) {
            println("rename failed for " + name + ": " + e.getMessage());
        }
        note(off, plate);
        println("ok " + f.getEntryPoint() + " " + name);
        return f;
    }

    /** Plate note without a rename. */
    private void note(long off, String text) {
        Function f = getFunctionAt(toAddr(off));
        if (f == null) {
            println("NO FUNCTION at " + toAddr(off) + " for note");
            return;
        }
        String t = text + DOC;
        String c = f.getComment();
        if (c == null) {
            f.setComment(t);
        } else if (!c.contains(t)) {
            f.setComment(c + "\n" + t);
        }
    }

    /** Label (and EOL comment) on data; does not change the data type. */
    private void glob(long off, String name, String cmt) throws Exception {
        Address a = toAddr(off);
        if (name != null) {
            Symbol s = getSymbolAt(a);
            if (s == null || !s.getName().equals(name)) {
                createLabel(a, name, true, SourceType.USER_DEFINED);
            }
        }
        if (cmt != null) {
            setEOLComment(a, cmt);
        }
    }

    @Override
    public void run() throws Exception {
        // ---- DAT container access ----
        fn(0x51de7c, "RtkDat_FindSection",
            "Finds the data for a UTF-16 tag (ctx = {dev, buf, size, pos, ...}), first hit wins: (1) a file override\n" +
            "<tag>.dat (\\SystemRoot\\system32\\drivers or a configured path), (2) the SSID blob's section list cached at dev+0x4120,\n" +
            "(3) a registry binary value named <tag> under the driver key (dev+0x46cc); < 0 when absent.\n" +
            "Called with RTKAMPI, RTSPKPT, RTEQEX%d, rtkhdrc%d, RTHWEQ%d, RTEQVOLEX, ... [string-anchored]");
        fn(0x51e32c, "RtkDat_Read", "Reads n bytes from the current DAT section (ctx, dst, n). [code-only]");

        // ---- EQ (APO parameters) ----
        fn(0x51ff44, "RtkEq_LoadEqEx",
            "Loads the active EQ set for index dev+0x4b94: customer hook (+0xbf8 slot 99) or DAT RTEQEX%d, else ACPI RTCF 'EQ01'\n" +
            "(dev+0x422c b27), else Acer RtkAcerM table (dev+0xfb20). Payload magic: 'EQEX' 0x200 -> dev+0x6ce0 (4 x 0x80 records),\n" +
            "'EQX3'/'EQX4' 0x2c0 -> dev+0x4ca4, 'EQX5' 0x400 -> dev+0x54e4; RTOBEQ%d 0x20 -> dev+0x4518; fallback RTHDAEQ%d\n" +
            "0x88+0x24 -> dev+0x4ba8/0x4c30. Stores the index as GlobalSettings value. Parametric data for the APO, no codec writes. [string-anchored]");
        fn(0x51fe94, "RtkEq_ValidateParamRecord",
            "Clamps one 0x80-byte parametric EQ record: u32 enable mask (b0 = pre-gain, b1..b9 = bands), pre-gain [-1200,1200]\n" +
            "(0.01 dB), u32 [50,2000] (default 500), 9 x {gain [-1200,1200] 0.01 dB, freq [1|10..80000] (default 15000),\n" +
            "Q [1..10000] (default 5000)}; an out-of-range field clears its enable bit. [code-only]");
        fn(0x51f9b4, "RtkEq_LoadAcpiRtcfEq",
            "Scans 0xf0000 for 'RSD PTR ', walks the RSDT for an ACPI table 'RTCF' and copies its 'EQ01' sub-block to\n" +
            "dev+0x3d70 (size dev+0x3d6c). MS-16V5 has no RTCF table. [code-only]");
        fn(0x51fcdc, "RtkEq_ReadSmbiosString", "Scans 0xf0000 for '_SM_' and copies an SMBIOS type-1 string (<= 12 chars) to dev+0x3d5c. [code-only]");
        fn(0x51db04, "RtkEq_GetAcpiRtcfBlob",
            "Selects a record from the RTCF EQ01 copy: mode 1 = 'EQEX'/'EQX3', 2 = 'DrcT', 0 = size 0xb0 (RTHDAEQ layout). [code-only]");
        fn(0x237650, "AzX_SelectEqIndex",
            "Sets dev+0x4b94 = EQ index, reloads rtkhdrc%d (RtkDrc_Load -> AzX+0xd24) and RTEQEX%d (RtkEq_LoadEqEx), republishes both\n" +
            "to the APO (RtkEq_PublishToApo, RtkDrc_PublishToApo) and saves the index as registry value 'MEQIdx'. [string-anchored]");
        fn(0x2374d8, "AzX_SelectEqModeBank",
            "EQMODE 0..2: copies one of three preset banks into the active EQ buffer (EQEX: dev+0x72e0/0x6ee0/0x70e0 -> 0x6ce0;\n" +
            "EQX3/4: 0x7a60/0x74e0/0x77a0 -> 0x4ca4; EQX5: 0x8d20/0x7d20/0x8520 -> 0x54e4). [code-only]");
        fn(0x2375fc, "AzX_SelectDrcModeBank", "DRCMODE 0..2: copies one of three 0x3f0 DRC banks (AzX+0x18f4/0x1114/0x1504) to AzX+0xd24. [code-only]");
        fn(0x1d784, "AzCommon_LoadEqBanks", "Init-time: RtkEq_LoadEqEx and copies of the EQMODE preset banks. [code-only]");
        fn(0x1ea1c, "RtkEq_PublishToApo",
            "Publishes the active EQ set (or a flat default when EQ is off for the current device) through RtkFx_SetEndpointProperty:\n" +
            "id 2 (PKEY {3ba0cd54-830f-4551-a6eb-f3eab68e3700},3) or id 0x68 (same GUID, pid 0x12) for the second stream.\n" +
            "Sizes 0xa4 (RTHDAEQ), 0x200 (EQEX), 0x2c0 (EQX3/4), 0x400 (EQX5). Called on init, jack/device-type change, EQMODE. [code-only]");
        fn(0x1f1d34, "RtkDrc_PublishToApo",
            "Publishes DRC set n (0..2, 0x150 bytes at AzX+0xd24+n*0x150) as id 0xc (PKEY {3ba0cd54-...},7) or 0x78 (pid 0x19). [code-only]");
        fn(0x1f4ce4, "RtkFx_SetEndpointProperty",
            "Caches an effect parameter per id and writes it as REG_BINARY {u32 vt (0x41 = VT_BLOB), u32 size, data} under\n" +
            "MMDevices\\Audio\\Render|Capture\\{endpoint}\\FxProperties (or Properties) as '{GUID},pid' from the table at 0x1da280.\n" +
            "This is the kernel -> APO parameter channel; no codec access. [string-anchored]");
        glob(0x1da280, "g_RtkFxPkeyTable", "20-byte {GUID, u32 pid} per effect id; EQ: 2 -> {3ba0cd54-...},3, 0x68 -> ,0x12; DRC: 0xc -> ,7, 0x78 -> ,0x19");

        // ---- DRC (APO parameters) ----
        fn(0x51f468, "RtkDrc_Load",
            "Loads DRC: customer hook slot 99 or DAT rtkhdrc%d / rtkhdrc (DRCMODE%d when dev+0x422c b28); payload 'DrcT', hdr 0xc,\n" +
            "size 0x348 = 0xa8 + 2 x 0x150 floats (bands of 21 floats, field +8 clamped to 1.0); fallback: 3 x 4 default bands. [string-anchored]");
        fn(0x51f410, "RtkDrc_FillDefault", "3 x 4 copies of the 0x54-byte default DRC band at 0x193510. [code-only]");
        fn(0x52297c, "RtkDat_LoadRtMbDrc", "DAT 'rtmbdrc' (0x2e4 bytes, multiband DRC parameters for the APO). [string-anchored]");
        fn(0x390f8c, "RtkDat_FindEqDrcByCodec", "Looks up '%ws%X%ws[_%d]' with RTEQ / RTDRC + codec vendor id (other-OEM class). [string-anchored]");
        fn(0x52270c, "RtkDat_LoadAcerMultiSsid", "DAT 'RtkAcerM' ('ACER', 0x5d0 records matched by SSID) -> dev+0xfb20 (EQEX/DrcT fallbacks). [string-anchored]");

        // ---- codec hardware EQ object (HWEQReverse) ----
        fn(0x47ca4, "HwEq_Init",
            "Codec hardware EQ object (AzX+0x400), from AzX_HardWareInit. Only for codec ids 0x225/0x255/0x256 (NID 0x53+0x54),\n" +
            "0x269 (COEF 0x0f b12:8 set) and 0x275 (COEF 0x10 b11:6 set); NOT 0x274. Reads the BIOS-programmed EQ coefficients\n" +
            "back from the processing COEFs (band layout tables 0x195f90..0x1960c0), converts them to (gain dB, fc, Q) with the\n" +
            "HwEq_Rev* helpers, then synthesises tables for 44.1/48/96/192 kHz (HwEq_SynthForRate). Registry Settings\\HWEQReverse_Init. [string-anchored]");
        fn(0x48c24, "HwEq_SynthForRate", "Builds a 0x80-byte COEF image for one sample rate from the reversed parameters. [code-only]");
        fn(0x487dc, "HwEq_RevBand3", "Reverses a type-3 band (three 16-bit coefficients). [code-only]");
        fn(0x49218, "HwEq_ApplyForRate",
            "On a rate change: disables the EQ (225/255/256: NID 0x53 idx 0 b14 = 0; 269: COEF 0x0f b15; 275: NID idx 0x10 b14, 0x1e b7),\n" +
            "writes every enabled band's coefficients for 48k/96k/192k/else-44.1k via Hda_CoefExUpdate, then HwEq_SetEnable. [code-only]");
        fn(0x49068, "HwEq_SetEnable", "EQ enable: 225/255/256 NID 0x53 idx 0 b14; 269 COEF 0x0f b15; 275 COEF 0x10 b14 + COEF 0x1e b7 (b11 on rev >= 6). [code-only]");
        fn(0x491ec, "HwEq_ApplyCurrentRate", "Wrapper: HwEq_ApplyForRate at the current rate. [code-only]");
        fn(0x48928, "HwEq_Restore_Destroy", "Writes the original-rate tables back, then frees the per-rate images (AzX_DeviceDestructor). [code-only]");
        fn(0x235d88, "AzX_OnStreamFormatChange",
            "AzX slot 95 (+0x2f8): customer hook, then HwEq_ApplyForRate (AzX+0x400) and RtkAmp_ApplyModeForRate for the render stream. [code-only]");
        fn(0x120e30, "HwEq_Q13ToDouble", "int16 * 2^-13 (Q2.13 coefficient). [code-only]");
        fn(0x120eb0, "HwEq_Q25ToDouble", "int32 * 2^-25 (32-bit split coefficient, band types 5/6). [code-only]");
        fn(0x120e50, "HwEq_DoubleToQ13", "round(x * 8192), saturating to int16. [code-only]");
        fn(0x121840, "HwEq_RevShelf1A", "First-order shelf (pole p, gain g): dB = 20 log10(2g+1), fc = atan((1-p)/(1+p)) fs/pi; cut divides by (2g+1). [code-only]");
        fn(0x120f30, "HwEq_RevShelf1B", "First-order shelf, cut multiplies by (2g+1) (other shelf direction). [code-only]");
        fn(0x1213e0, "HwEq_RevPeak", "Second-order peaking band (3 coefficients) -> gain dB, fc, Q. [code-only]");
        glob(0x195f90, "g_HwEqBands_ALC275", "{u16 type, u16 idx_a, idx_b, idx_c, i32 ok} x n: type1 0x11/0x12, 3 x type4 0x13-0x1b, type2 0x1c/0x1d, type3 0x31-0x33");
        glob(0x195ff0, "g_HwEqBands_ALC255", "type1 3/4, 4 x type4 8-0x13, type2 0x14/0x15, type3 5-7 (NID 0x53 and 0x54)");
        glob(0x196050, "g_HwEqBands_ALC225_256", "type1 3/4, type5/6 (32-bit hi 5,7,9 / lo 6,8,0xa), 4 x type4 0xf-0x1a, type2 0x1b/0x1c (NID 0x53 and 0x54)");
        glob(0x1960c0, "g_HwEqBands_ALC269", "type1 0x10/0x11, 3 x type4 0x12-0x1a, type2 0x1b/0x1c (vendor NID)");

        // ---- ALC274 chip object ----
        fn(0x5a88e8, "AzCALC274_SetN53EqEnable",
            "ALC274 chip slot 4: NID 0x53 idx 0 b14 = on. Same bit HwEq_SetEnable and the EQVol sequence use as the processing-EQ\n" +
            "enable on the ALC225 family; earlier label 'IdlePwrSave' was a guess. Callers are EQVol (dev+0x41e8 b7) and other-OEM\n" +
            "classes, none live on 1462:131e. [code-only]");

        // ---- Lenovo posture HW EQ (customer 0x19) ----
        fn(0x407ae4, "AzCLenovo_Factory", "Customer 0x19 factory: SSID tables pick the Lenovo class; pool tag 'LENO' -> LenovoMM_Constructor. [code-only]");
        fn(0x3ee55c, "LenovoMM_Constructor", "Lenovo multi-mode (posture) class, vt 0x15e9c0. [code-only]");
        fn(0x3f6ec0, "LenovoMM_HardWareInit",
            "Slot 10. Loads DAT RTHWEQ0..4 ('HWEQ' + u32 cmds {u8 nid, u8 coef_idx, u16 data}) into obj+0x568[i] (counts obj+0x5b8[i]),\n" +
            "logging 'NID=%02X CoeIdx=%02X CoeData=%04X' under MMLidInfo; RTKAMPI%d when RTHWEQ%d is missing. [string-anchored]");
        fn(0x3fd204, "LenovoMM_ApplyPostureEq",
            "Picks set 0..4 from lid (obj+0x554 == 1 -> 'EQ1 Close') and mode obj+0x54c (1 Laptop->0, 2 Flat->1, 3 Tablet->2, 4 Stand->3,\n" +
            "5 Tent->4) and replays its COEF list with Hda_CoefExUpdate (plain writes, no commit). Logs to MMChange. [string-anchored]");
        fn(0x3fd7f4, "LenovoMM_OnModeLidChange", "Posture/lid notification (registry MMLidInfo _LastMM/_LastLidClose) -> LenovoMM_ApplyPostureEq. [string-anchored]");
        fn(0x3f3f30, "LenovoMM_InitStateCustomized", "Slot 27; calls LenovoMM_ApplyPostureEq at init. [string-anchored: sibling class at same vtable slot]");
        glob(0x15e9c0, "vtbl_LenovoMM", "customer 0x19 class with posture EQ (RTHWEQ0..4)");

        // ---- EQVol codec-DSP object (RTEQVOLEX) ----
        fn(0x4e2208, "EqVol_Init",
            "EQVol object (pool 'EQLV', vt 0x1623e0), created only when dev+0x41e8 b7 (other-OEM, COEF 0x82 HwFeatureLevel > 5).\n" +
            "Registry EQVol\\DATBUFFERS DefFF/DefPOS (form factor / posture defaults), LoadMergedEQDAT. [string-anchored]");
        fn(0x4e63e4, "EqVol_LoadDat", "DAT RTEQVOLEX: chained 0x38-byte 'EQLV' headers + payloads. [string-anchored]");
        fn(0x4e8c20, "EqVol_WriteN53N54",
            "Writes per channel NID 0x53 (L) / 0x54 (R) idx 3, 4, 0x1b, 0x1c, 0x1d, then NID 0x53 idx 0 = saved control, then\n" +
            "idx 0 b15 set (update strobe, inferred). [code-only]");
        fn(0x4e924c, "EqVol_SetN53Enable",
            "NID 0x53 idx 0: on = (x | 0xc41c), 10 ms, (x | 0x4c1c); off = clear b11, 10 ms, clear b14; also chip slot 4. [code-only]");
        fn(0x4e9130, "EqVol_SetEnable", "Wrapper around EqVol_SetN53Enable. [code-only]");
        note(0x137748, "EQ: KS property path stores Settings\\EQ_AGC_CONTROL and toggles NID 0x53 idx 0 b14 (processing-EQ on/off) for\n" +
            "this other-OEM class. [string-anchored]");
        glob(0x1623e0, "vtbl_EqVol", "EQVol codec-DSP EQ/volume object (AzX customization list)");

        println("RtkHwEqLabels done");
    }
}
