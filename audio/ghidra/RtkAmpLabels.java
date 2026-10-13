// Labels the RTKAMPI smart-amp manager in RTKVHD64.sys (hdxsstmsi, MS-16V5 driver
// package): types, function names, signatures and plate comments.
// Addresses assume the default image base 0x10000. Contains no Realtek data.
// Run: copy to ~/ghidra_scripts and run RtkAmpLabels on RTKVHD64.sys. Idempotent.
// Plate tags: [string-anchored] = a vendor string printed/used next to it supports the name,
// [code-only] = decompilation alone. Doc refs are audio/regmap/*.md and audio/VI-SENSE.md.
//@category RtkAmp

import ghidra.app.cmd.function.ApplyFunctionSignatureCmd;
import ghidra.app.script.GhidraScript;
import ghidra.app.util.parser.FunctionSignatureParser;
import ghidra.program.model.address.Address;
import ghidra.program.model.data.*;
import ghidra.program.model.listing.Function;
import ghidra.program.model.symbol.SourceType;
import ghidra.program.model.symbol.Symbol;

public class RtkAmpLabels extends GhidraScript {
    private static final CategoryPath CAT = new CategoryPath("/RtkAmp");

    private Function fn(long off, String name, String sig, String plate) throws Exception {
        Address a = toAddr(off);
        Function f = getFunctionAt(a);
        if (f == null) {
            f = createFunction(a, name);
        }
        if (f == null) {
            println("NO FUNCTION at " + a + " for " + name);
            return null;
        }
        f.setName(name, SourceType.USER_DEFINED);
        if (plate != null) {
            f.setComment(plate);
        }
        if (sig != null) {
            DataTypeManager dtm = currentProgram.getDataTypeManager();
            FunctionDefinitionDataType d = new FunctionSignatureParser(dtm, null).parse(f.getSignature(), sig);
            ApplyFunctionSignatureCmd cmd = new ApplyFunctionSignatureCmd(a, d, SourceType.USER_DEFINED);
            if (!cmd.applyTo(currentProgram)) {
                println("signature failed for " + name + ": " + cmd.getStatusMsg());
            }
            f.setCallingConvention("__fastcall");
        }
        println("ok " + a + " " + name);
        return f;
    }

    /** Renames only; sets the plate only when the function has none (keeps hand-written plates). */
    private Function fnKeep(long off, String name, String plate) throws Exception {
        Function f = getFunctionAt(toAddr(off));
        if (f == null) {
            println("NO FUNCTION at " + toAddr(off) + " for " + name);
            return null;
        }
        f.setName(name, SourceType.USER_DEFINED);
        if (plate != null && f.getComment() == null) {
            f.setComment(plate);
        }
        println("ok " + f.getEntryPoint() + " " + name);
        return f;
    }

    /** Renames; sets the plate when empty, else appends it once (keeps hand-written plates). Used by the write-path pass. */
    private Function fnKeepW(long off, String name, String plate) throws Exception {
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

    /** Plate note without a rename, for functions whose overall role the docs do not settle. */
    private void note(long off, String text) {
        Function f = getFunctionAt(toAddr(off));
        if (f == null) {
            println("NO FUNCTION at " + toAddr(off) + " for note");
            return;
        }
        String c = f.getComment();
        if (c == null) {
            f.setComment(text);
        } else if (!c.contains(text)) {
            f.setComment(c + "\n" + text);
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

    /** Labels a UTF-16LE string by content (only whole strings: preceded by NUL or 0xcccc padding). [data] */
    private int wstr(String text, String label, String cmt) throws Exception {
        byte[] b = new byte[text.length() * 2 + 2];
        for (int i = 0; i < text.length(); i++) {
            b[2 * i] = (byte) text.charAt(i);
        }
        Address a = currentProgram.getMinAddress();
        int n = 0;
        while ((a = find(a, b)) != null) {
            short prev = getShort(a.subtract(2));
            boolean whole = (a.getOffset() & 1) == 0 && (prev == 0 || prev == (short) 0xcccc);
            if (whole && getReferencesTo(a).length > 0) {
                glob(a.getOffset(), n == 0 ? label : label + "_" + n, cmt);
                n++;
            }
            a = a.add(2);
        }
        if (n == 0) {
            println("NO STRING " + text);
        }
        return n;
    }

    private void types() {
        DataTypeManager dtm = currentProgram.getDataTypeManager();
        EnumDataType ev = new EnumDataType(CAT, "RtkAmpEvent", 4);
        Object[][] evs = {
            {"INIT", 0x0}, {"PLAY", 0x1}, {"STOP", 0x2}, {"POWERON", 0x3}, {"POWEROFF", 0x4},
            {"PAUSE_MUTE", 0x5}, {"UNPAUSE_UNMUTE", 0x6}, {"INIT_POST", 0x7}, {"FORCE_POWEROFF", 0x8},
            {"FORCE_RESTORE", 0x9}, {"VOL_MUTE", 0xa}, {"VOL_UNMUTE", 0xb}, {"UNINSTALL", 0xc},
            {"R0_CAL_A", 0xd}, {"R0_CAL_B", 0xe}, {"R0_CAL_PRE_A", 0xf}, {"PROTECTION_ON", 0x10},
            {"PROTECTION_OFF", 0x11}, {"SACMD_COUNT", 0x12}, {"SACMD_INVALID", 0x13},
            // 0x1002 is eAMP_EXTRAINFO (was R0_LIMITS; RTKVHD64-NAMES.md §2/§6), carries op 0x80 R0 limits
            {"BASIC_MODE", 0x1000}, {"ADVANCE_MODE", 0x1001}, {"AMP_EXTRAINFO", 0x1002},
            {"BASIC_MODE_96K", 0x1003}, {"ADVANCE_MODE_96K", 0x1004},
            {"BASIC_MODE_192K", 0x1005}, {"ADVANCE_MODE_192K", 0x1006},
            {"BASIC_MODE_TYPE1", 0x1010}, {"ADVANCE_MODE_TYPE1", 0x1011},
            {"BASIC_MODE_TYPE2", 0x1012}, {"ADVANCE_MODE_TYPE2", 0x1013},
            {"BASIC_MODE_TYPE3", 0x1014}, {"ADVANCE_MODE_TYPE3", 0x1015},
            {"ROTATE_MODE_0D", 0x1020}, {"ROTATE_MODE_90D", 0x1021},
            {"ROTATE_MODE_180D", 0x1022}, {"ROTATE_MODE_270D", 0x1023},
            {"AMP_GLOBAL_INFO", 0x1100}};
        for (Object[] e : evs) {
            ev.add((String) e[0], ((Integer) e[1]).longValue());
        }
        DataType evT = dtm.addDataType(ev, DataTypeConflictHandler.REPLACE_HANDLER);

        StructureDataType ent = new StructureDataType(CAT, "RtkAmpEntry", 0x10);
        ent.replaceAtOffset(0x0, ByteDataType.dataType, 1, "slave7", "7-bit I2C address behind the codec bridge");
        ent.replaceAtOffset(0x1, ByteDataType.dataType, 1, "n_speakers", "speakers driven by this amp");
        ent.replaceAtOffset(0x4, DWordDataType.dataType, 4, "amp_type", "e.g. 0x1316 RT1316, 0x1305 RT1305");
        ent.replaceAtOffset(0xc, DWordDataType.dataType, 4, "flags", "bit1: Advance applied after R0 calibration");
        DataType entT = dtm.addDataType(ent, DataTypeConflictHandler.REPLACE_HANDLER);

        StructureDataType mgr = new StructureDataType(CAT, "RtkAmpMgr", 0x268);
        mgr.replaceAtOffset(0x08, PointerDataType.dataType, 8, "adapter", "used by the RTKAMPInfo registry helpers");
        mgr.replaceAtOffset(0x14, DWordDataType.dataType, 4, "force_basic", "non-zero: never select Advance");
        mgr.replaceAtOffset(0x50, DWordDataType.dataType, 4, "advance_mode",
            "0 Basic, 1 Advance; Advance only with stored per-unit R0 (RSA%x_R0_L/R)");
        mgr.replaceAtOffset(0x70, new ArrayDataType(entT, 4, 0x10), 0x40, "amps", "scanned amps");
        mgr.replaceAtOffset(0xb0, DWordDataType.dataType, 4, "amp_count", "Count_DrvScannedAmps");
        mgr.replaceAtOffset(0xc8, DWordDataType.dataType, 4, "r0_cal_enabled", "run R0_CAL_A/B during INIT");
        mgr.replaceAtOffset(0x168, PointerDataType.dataType, 8, "dev", "device context (+0x4168 codec object)");
        mgr.replaceAtOffset(0x180, DWordDataType.dataType, 4, "hires_modes", "use *_96K/*_192K mode events by rate");
        mgr.replaceAtOffset(0x184, DWordDataType.dataType, 4, "ext_mode_handler", "mode via codec object vtable +0x428");
        mgr.replaceAtOffset(0x190, DWordDataType.dataType, 4, "sample_rate", "rate the current mode was applied for");
        mgr.replaceAtOffset(0x1a0, evT, 4, "cur_mode_event", "last applied mode event");
        mgr.replaceAtOffset(0x258, ByteDataType.dataType, 1, "init_state", "0 not initialised, 0xb done");
        mgr.replaceAtOffset(0x260, PointerDataType.dataType, 8, "script", "RTKAMPI script; first u16 = vendor (0x10ec)");
        dtm.addDataType(mgr, DataTypeConflictHandler.REPLACE_HANDLER);
    }

    @Override
    public void run() throws Exception {
        types();
        final String N = "RTKVHD64-NAMES.md ";
        final String V = "VI-SENSE.md ";
        final String C = "ALC274-COEF-VERBS.md ";

        // ---------------- RtkAmp manager (smart-amp business logic)
        fn(0x4ca9e0, "RtkAmp_GetModeEvent",
            "RtkAmpEvent RtkAmp_GetModeEvent(RtkAmpMgr *mgr, wchar_t *name, ulonglong name_len)",
            "Mode event for the current state: BASIC_MODE (0x1000) / ADVANCE_MODE (0x1001) from advance_mode;\n"
            + "with hires_modes, 96k -> 0x1003/0x1004, 192k -> 0x1005/0x1006. Writes the mode name to name.\n"
            + "[string-anchored] L\"Basic\"/L\"Advance\"/L\"Basic_96k\"..., " + N + "§2");
        fn(0x4cab0c, "RtkAmp_ApplyModeForRate",
            "void RtkAmp_ApplyModeForRate(RtkAmpMgr *mgr, int sample_rate)",
            "Runs the mode event on every amp when it changed; sample_rate -1 forces it. [code-only]");
        fn(0x4ce218, "RtkAmp_SelectModeFromR0",
            "void RtkAmp_SelectModeFromR0(RtkAmpMgr *mgr, uint rsa_index)",
            "Reads per-unit calibrated R0 RSA%x_R0_L / RSA%x_R0_R (device key, RTKAMPInfo, SpkProtection).\n"
            + "R0_L missing or force_basic -> Basic and viR0 = 1; else R0_R present -> Advance.\n"
            + "R0 encoding: ohm = 2^24 / value. [string-anchored] " + V + "§8.1");
        fn(0x4c8398, "RtkAmp_ScanAndLoad", "int RtkAmp_ScanAndLoad(RtkAmpMgr *mgr)",
            "Amp scan + RTKAMPI script load: slaves 0x10-13 legacy rd 0x7c/0x70 (1305/1308/1006), 0x38-3b rd 0x7c\n"
            + "(RT1011), then 0x10-13 rd 0xc170/0xc172 (RT1316) when mgr+0x1b8 (V/I gate = !(dev+0x41b4 b16) &&\n"
            + "(b0 || dev+0x42f0 b12)). V/I NIDs mgr+0x1dc/1e0/1e4 = 7/0x24/0x18, or ADC 0xa + COEF 0x31|=0x4000\n"
            + "when dev+0x41b4 b19/b20. Reads KR0BYDAT, R0_ForceKOneTime, writes Count_DrvScannedAmps.\n"
            + "[string-anchored] registry names; register values code-only. " + N + "§4, " + V + "§5.1");
        fn(0x4ce5b4, "RtkAmp_SmartAmpCmd", "int RtkAmp_SmartAmpCmd(RtkAmpMgr *mgr, RtkAmpEvent sac)",
            "SmartAmpCMD handler; sac == DAT event id. INIT: R0_CAL_PRE_A, per amp R0_CAL_A/R0_CAL_B when\n"
            + "r0_cal_enabled, then RtkAmp_SelectModeFromR0; retries (RtkSmartAmpCMD_Retry) until Advance.\n"
            + "PROTECTION_ON/OFF -> RtkAmp_WriteKsState. [string-anchored] " + N + "§2, " + V + "§5.3");
        fn(0x4cb9dc, "RtkAmp_RunEvent",
            "int RtkAmp_RunEvent(RtkAmpMgr *mgr, byte slave7, RtkAmpEvent event, int check)",
            "Runs one script event (dir.event == event, dir u8@0 slave selector: 0 all, else sel>>1 == slave7);\n"
            + "payload u16[0] 0x10ec -> ExecRtkScript, else legacy AMPI. [code-only] " + N + "§3");
        fn(0x4cbaec, "RtkAmp_ExecRtkScript", null,
            "RTKAMPI interpreter (vendor 0x10ec, 16-byte records); op table " + N + "§3.2. Section flags: 0x100 prev-op,\n"
            + "0x200 skip if mgr+0x178 (render active)==0, 0x400 skip if !=0, 0x800 skip if RtkAmp_ScriptExtGate;\n"
            + "record cond &3/&4 vs mgr+0xb8. Ops 0xa/0xb -> g_RtkAmp_R0Hi/Lo. Unknown op aborts. [code-only]");
        fn(0x4cc6d4, "RtkAmp_ExecLegacyAmpiScript", null,
            "Legacy AMPI interpreter (8-byte records, dir offset in bytes); was RtkAmp_ExecOtherVendorScript,\n"
            + "renamed: it is the legacy format, not another vendor. [code-only] " + N + "§3");
        fn(0x4cb0d4, "RtkAmp_EventName", "char * RtkAmp_EventName(RtkAmpEvent event)",
            "Event id -> \"eBasicMode\"... name table (\"e\" prefix). [string-anchored] " + N + "§2");
        fn(0x4eb930, "RtkAmp_RegReadDword", null,
            "Reads a DWORD from the device key, falling back to RTKAMPInfo and SpkProtection keys. [string-anchored]");
        fn(0x4ebe90, "RtkAmp_RegWriteDword", null,
            "Writes a DWORD under ...\\Services\\Realtek\\Audio\\RTKAMPInfo. [string-anchored] " + N + "§4");
        fn(0x47a30, "RtkAmp_SACmdName", null,
            "Second event-name table: SACmd id -> \"BasicMode\"... (no \"e\" prefix; has SACmdCount 0x12,\n"
            + "SACmdINVALID 0x13). [string-anchored] " + N + "§2");
        fn(0x4cb2e8, "RtkAmp_GetR0Limits", null,
            "Scans dir for event 0x1002 (eAMP_EXTRAINFO) op 0x80: bytes [lowL, upL, lowR, upR] ohm*10, 0xff = none;\n"
            + "default 0x19..0x37. [code-only] " + N + "§3.2, §4");
        fn(0x4cb824, "RtkAmp_AmpWrite", null,
            "Amp register write (mgr, slave7, ushort reg, val) -> RtkI2C_Write with widths mgr+0x268/+0x26c\n"
            + "(3/1 for RT1316 = ctrl 0xb023). Script addresses are 16-bit. [code-only] " + N + "§1.2, §3.2");
        fn(0x4cb8f8, "RtkAmp_AmpWriteEx", null,
            "Amp register write variant used by script ops 4/5 (prev-op mode). [code-only] " + N + "§1.2, §3.2");
        fn(0x4cba2c, "RtkAmp_AmpRead", null,
            "Amp register read (mgr, slave7, reg, u32 *out) -> RtkI2C_Read. [code-only] " + N + "§3.2");
        fn(0x4cf344, "RtkAmp_ScriptExtGate", null,
            "External gate for section flag 0x800 (two queried values both non-zero -> 1). [code-only] " + N + "§3.1");
        fn(0x4cca04, "RtkAmp_QueryRenderPinState", null,
            "Port query for the speaker render pin: pins 0, 0x12 -> bit0; 0xc-0xd -> bit6; plus bit15.\n"
            + "Result feeds mgr+0x178 (render active). [code-only] " + N + "§3.1");
        fn(0x4cce00, "RtkAmp_OnRenderStateChange", null,
            "Sets mgr+0x178 from RtkAmp_QueryRenderPinState; RUN -> RtkAmp_ViSenseSetState(mgr,0,0,3), leaving RUN\n"
            + "-> (...,0). Reads SpkProtection\\R0_FROM_WMI (skips RSA copy). [code-only] " + V + "§5.1, " + N + "§4");
        fn(0x4cd1ac, "RtkAmp_ViSenseSetState", null,
            "V/I capture start/stop (param_4: 3 run, 2 pause, 0 stop); returns at once when mgr+0x1b8 == 0.\n"
            + "Start: ADC 0x07 gain/format 0x0031, sel 0x24=2, pin 0x18 IN, private PAMD DMA, stream tag; KSSTATE.\n"
            + "[code-only, trace-confirmed] " + V + "§5.1-5.2, §7.3");
        fn(0x4ccae0, "RtkAmp_CopyR0ToDriverKey", null,
            "Copies RSA0/1_R0_L/R (+_ohmX10) from HKLM\\Software\\Realtek\\SpkProtection into the driver key\n"
            + "(dev+0x46cc). [string-anchored] (strings in body; not named in the docs)");
        fn(0x4cda90, "RtkAmp_WriteKsState", null,
            "Writes HKLM\\Software\\Realtek\\SpkProtection\\KSSTATE (V/I stream state read by the APO).\n"
            + "[string-anchored] " + V + "§5.2 step 6");
        fn(0x4cdb80, "RtkAmp_SetEnableSpkProtection", null,
            "Writes SpkProtection\\EnableSpkProtection: 1/0, -1 when mgr+0x1b8 set but mode != 10, -3 restore;\n"
            + "signals events at +0x180/+0x198. [string-anchored] SPKPROT-R0.md §6.5");
        fn(0x4ca3e8, "RtkAmp_R0FromUefi", null,
            "Imports R0 from UEFI (UEFI_VAR_R0, UEFI_FT_UefiVar_H/L): RSA%01x_R0_%ws = 0xa000000/ohmX10, _T0.\n"
            + "[string-anchored] " + N + "§4");
        fn(0x4d1e2c, "RtkAmp_R0Cal_RT1011", null,
            "RT1011 R0 calibration (behind RTKAMP_DoActionA): R0 = rd(0x1560)<<16 | rd(0x1562), VBatteryVoltage\n"
            + "rd(0x31f), ClockDetect rd(0x20). Not used on MS-16V5. [string-anchored] " + N + "§4-5, " + V + "§5.3");
        fn(0x4d0ff4, "RtkAmp_R0Cal_RT1305", null,
            "Legacy RT1305/1308 R0 calibration: indirect AMP_55/AMP_56 reads, AMP_4E/4F write-back.\n"
            + "[string-anchored] " + N + "§4-5");
        fn(0x4c7968, "RtkAmp_WriteSstR0Values", null,
            "Writes R0_L_MSB/LSB, Check_R0L_ohmx10, LchR0ForSST (Cur_ variants when mgr+0x18 != 0) for the\n"
            + "Intel SST path. [string-anchored] " + N + "§4");
        note(0x4bf5a4, "Forced one-time R0 cal path (R0_ForceKOneTime, with FUN_004eb9d4); reads SpkProtection\\DrvTEST.\n"
            + "[code-only] " + N + "§4");
        note(0x4eb9d4, "Writes RSA0_R0_L (driver key + SpkProtection); part of the R0_ForceKOneTime path.\n"
            + "[string-anchored] " + N + "§4");
        note(0x4cf3e0, "Caller of RtkAmp_R0Cal_RT1305 (legacy R0); reads Ignore_AmpID%02x, DrvTEST. [code-only] " + N + "§4");
        fn(0x4dcd54, "RtkAmp_LoadExtAmpSettings", null,
            "Reads ExtAmp registry settings (supportTAS2770/MAX98373, SmartAMPVILoopbackPinId/ADCId -> dev+0x4414/\n"
            + "0x4418, ForceConfigI2SOut, bI2SbyStream). [string-anchored] " + V + "§1, " + N + "§5");
        fn(0x4de2a4, "RtkAmp_DoPowerSavingWithI2SClk", null,
            "I2S clock power saving: pin (mgr+0x104) SET_PIN_WIDGET_CONTROL 0x20 / 0x00 = \"I2S CLK Enabled/Disabled\".\n"
            + "[string-anchored] " + N + "§5");
        fn(0xbdbb4, "RtkAmp_FirmwareBurst", null,
            "SmartAmpInitTime firmware burst (records 0xfd burst, 0xfe delay), bracketed by RtkI2C_HoldBridge /\n"
            + "RtkI2C_ReleaseBridge. [string-anchored] name; semantics code-only. " + N + "§1.3, §5");
        fnKeep(0x239f14, "RtkAmp_ViAdcStreamStateChanged",
            "Codec vtable +0x460: on stream-state change rebinds the V/I ADC stream tag (RtkAmp_BindViAdcStreamTag).\n"
            + "[code-only] " + V + "§9.1");
        fnKeep(0x4c6a94, "RtkAmp_BindViAdcStreamTag",
            "SET_CHANNEL_STREAMID on ADC 0x07 (+0x174==2) or the 0x245 alt NID. [code-only] " + V + "§9.2");

        // ---------------- codec I2C bridge
        fn(0x4aba8, "RtkI2C_InitLayout", null,
            "Assigns the bridge COEF layout per codec family (0x274 -> 0x225 family: 0x24..0x2b; ALC1220 +3).\n"
            + "[code-only] " + N + "§1.1, " + C + "§2.1");
        fn(0x4b748, "RtkI2C_Write", null,
            "Bridge write (bridge, slave8, clock 1..4, addr_w, data_w, count, u16 rec[4]*, quiet). Pre-polls ctrl\n"
            + "b14 (BUSY) only, <=50x, no post-poll; bridge+0x160 -> dummy-verb wait. [code-only] " + N + "§1.2-1.3");
        fn(0x4bce8, "RtkI2C_Read", null,
            "Bridge read (bridge, slave8, clock, addr_w, reg32, data_w, u32 *out, quiet); BUSY pre/post poll,\n"
            + "timeout returns 0. [code-only] " + N + "§1.2-1.3");
        fn(0x4c704, "RtkI2C_SetSlaveCached", null,
            "Writes the slave COEF (+0x1c) only when it differs from cached bridge+0x158. [code-only] " + N + "§1.1");
        fn(0x4c64c, "RtkI2C_HoldBridge", null,
            "Waits <=10x for ctrl b14 clear, then sets b14 (software \"bridge held\"). [code-only] " + N + "§1.3");
        fn(0x4c75c, "RtkI2C_ReleaseBridge", null, "Clears ctrl b14 (mask 0xffffbfff). [code-only] " + N + "§1.3");
        fn(0x4cab8, "RtkI2C_LegacyWrite", null,
            "Legacy AMPI op 1 write (slave, u8 reg, u16 data). [code-only] " + N + "§3.2");
        fn(0x4cb80, "RtkI2C_LegacyRead", null,
            "Legacy read, ctrl 0xb034 (addr 1 B, data 2 B); scan of regs 0x7c/0x70. [code-only] " + N + "§1.2, §4");
        fn(0x346c98, "RtkI2C_WriteI2CLogged", null,
            "WriteI2C(slave, reg16, data8) logger -> RtkI2C_Write(...,1,2,1,1) (ctrl 0xb021); skipped when\n"
            + "obj+0x314 (WhDbgCtrl\\DbgDisI2C) != 0. [string-anchored] " + N + "§1.1-1.2");
        note(0x337fd0, "Loads WhDbgCtrl debug values; DbgDisI2C -> obj+0x314 (I2C write kill-switch). [string-anchored] " + N + "§1.1");
        fn(0xe437c, "RtkIni_ParseRTSdWSetting", null,
            "RTSdWSetting.ini parser; [I2C_BASE] I2C*_Idx and [I2C_CTL] keys (SoundWire/tool config, not applied to\n"
            + "the HDA bridge as far as found). [string-anchored] " + N + "§1.1");
        fn(0xe86e0, "RtkIni_ParseSetI2CScript", null,
            "Parses SetI2C:/SetSlave lines (CtlRegIdx, SlaveIDIdx, ... ClockSelValue). [string-anchored] " + N + "§1.1");

        // ---------------- HDA / codec helpers
        fn(0x1ed488, "Hda_CoefUpdate", null,
            "COEF write/RMW (dev, idx, value, mask, cachemode) on NID 0x20; mask 0 = plain write else old&mask|value;\n"
            + "logs coefIndex=%02X,Data=%04X,... [string-anchored] " + N + "§1.3");
        fn(0x1ed71c, "Hda_CoefRead", null, "COEF read on NID 0x20 (WPP #0x29). [code-only] " + N + "§1.3");
        fn(0x1eddc8, "Hda_CoefExRead", null,
            "Vendor coefex read (dev, nid, idx, ...), e.g. NID 0x58 idx 0x15. [code-only] " + N + "§5");
        fn(0x20e3ac, "Hda_SetAmpGainMute", null, "SET_AMP_GAIN_MUTE (node, in/out, L/R mask, idx). [code-only] " + V + "§5.2");
        fn(0x20f3f4, "Hda_SetStreamFormat", null, "SET_STREAM_FORMAT (node, rate, bits, ch). [code-only] " + V + "§1, §5.2");
        fn(0x20fb9c, "Hda_SetChannelStreamId", null,
            "SET_CHANNEL_STREAMID (+ optional power-state write). [code-only] " + V + "§5.1-5.2");
        fn(0x2102c4, "Hda_SetConnectSel", null, "SET_CONNECT_SEL on a selector to the entry for a pin. [code-only] " + V + "§1");
        fn(0x210dcc, "Hda_SetPinWidgetControl", null, "SET_PIN_WIDGET_CONTROL (2 -> IN_EN b5). [code-only] " + V + "§5.2");
        fn(0x2135dc, "Hda_SetGpioData", null, "Codec GPIO set (gpioIndex, dataBit, m_Invert). [string-anchored] " + N + "§5");
        fn(0x3d27d0, "AzX_DmaSetState", null, "HDA DMA engine state (0 = STOP). [code-only] " + V + "§5.1");
        fn(0x12d08, "Rtk_DelayMs", null, "KeDelayExecutionThread(-10000*ms); script op 3. [code-only] " + N + "§3.2");
        fn(0x444ea8, "Hda_SetCodecGpioEapd", null,
            "Codec GPIO/EAPD switch (index = low nibble, on = high nibble != 0); script op 0x10. [code-only] " + N + "§3.2");
        fn(0x444880, "Alc_GetCoefEapdDesc", null,
            "COEF-EAPD descriptor per codec (0x274/0x700: idx 0x10, state b14, mode b15; reads COEF 0x07 first);\n"
            + "matches Linux alc_fill_eapd_coef. [code-only] " + C + "§1.1");
        note(0x938d8, "Toggles COEF 0x10 b14/b15 (COEF-EAPD) around speaker/HP pin changes. [code-only] " + C + "§1.1");
        note(0x968ac, "Toggles COEF 0x10 b14/b15 (COEF-EAPD) around speaker/HP pin changes. [code-only] " + C + "§1.1");
        note(0xa4620, "Toggles COEF 0x10 b14/b15 (COEF-EAPD) around speaker/HP pin changes. [code-only] " + C + "§1.1");
        fn(0x59dea4, "Alc_IntelPowerSavingSetting", null,
            "eIntelPowerSaving{Main,Secondary}OutputDevRunState: COEF 0x03 b10 RMW / b9 test, COEF 0x33/0x35/0x3b b1.\n"
            + "[string-anchored] " + N + "§5");
        fn(0x5a4f6c, "AzCALC274_DoCalibrationN58", null,
            "DoCalibration: coefex NID 0x58 idx 0x09/0x15/0x18. [string-anchored] " + N + "§5 (doc cites the\n"
            + "module file 0x5a489c; the string is in this function)");
        note(0xbf96c, "DRE check: coefex 58[00]=0xf888, poll b15, read 58[0x15] \"Coef15(%duA)\". [string-anchored] " + N + "§5");
        note(0x1109b4, "DRE check: coefex 58[00]=0xf888, poll b15, read 58[0x15] \"Coef15(%duA)\". [string-anchored] " + N + "§5");
        note(0x5913f8, "InitCoef%02x table (0x11 COEF writes) and CWhDePop I2SoutJDHiddenIndex/Default. [string-anchored] " + N + "§5");
        note(0x224cb0, "V/I pin 0x18 config 0x81d111f0 + topology hiding, only with I2SInPinId/SmartAMPVILoopback overrides.\n"
            + "[code-only] " + V + "§1, §5.2");
        fn(0x4f13fc, "Rtk_IoctlName", null,
            "IOCTL code -> name table (IOCTL_DSP_* 0x220410..0x220448, IOCTL_AMP_SET_CHANNEL_MAPPING 0x22044c,\n"
            + "_SET_SPEAKER_MUTE 0x220450, _HANDLE_INTERRUPT 0x220480). [string-anchored] " + N + "§5");

        // ---------------- device / codec objects (names from earlier sessions, kept)
        fnKeep(0x21be6c, "AzX_DeviceConstructor", null);
        fnKeep(0x21dd04, "AzX_DeviceDestructor", "Device destructor; restores pin config 0x411111f0 on teardown. [code-only] " + V + "§1");
        fnKeep(0x5a4920, "AzCALC274_Constructor",
            "ALC274 extension object (dev+0x528): dev+0x1f60 = 0x18 (V/I pin), arms two deferred timers. [code-only] " + V + "§9.3");
        fn(0x5a934c, "AzCALC274_DeferredTimer8000", null, "HP jack depop housekeeping timer (8000 units). [code-only] " + V + "§9.3");
        fn(0x5a9410, "AzCALC274_DeferredTimer3000", null, "HP jack housekeeping timer (3000 units). [code-only] " + V + "§9.3");
        fnKeep(0x285650, "UnsolHandler_BGInformR0CalFinish",
            "Entry 9 of g_AzC_UnsolCallbackTable; PROPERTY_CUSTOMIZED_BGInformR0CalFinish WPP + notify. [string-anchored] " + V + "§8.1");
        fn(0x27e384, "AzCHuawei_ChangeMasterMuteState", null,
            "Unsolicited callback table entry. [string-anchored] \"AzCHuawei::ChangeMasterMuteState,Mute=%d\" " + V + "§8.1");
        fn(0x280f10, "AzC_UnsolCaplessJDGpio2", null,
            "Unsolicited jack-plug/GPIO2 debounce handler. [string-anchored] " + V + "§8.1");
        fnKeep(0x10a4a8, "AMD_DSP_UpdateSmartAmpLoopbackStreamState", null);
        fnKeep(0x10faf4, "AMD_DSP_SmartAmpProcessThread", null);
        fn(0x12cc8, "swprintf_s_like", null, null);

        // ---------------- data
        glob(0x1dc4e0, "g_RtkAmp_R0Hi", "R0 high word: script op 0xa reads, 0x11 writes back (RTKVHD64-NAMES.md §3.2)");
        glob(0x1dc4e4, "g_RtkAmp_R0Lo", "R0 low word: script op 0xb reads, 0x12 writes back (RTKVHD64-NAMES.md §3.2)");
        glob(0x1dc520, "g_RtkAmp_RsaPrefix", "last formatted RSA%01x_R0_%ws (PFX for ops 0xc..0x15)");
        glob(0x157f30, "g_AzC_UnsolCallbackTable", "per-codec-variant unsolicited/GPIO callbacks (VI-SENSE.md §8.1)");
        glob(0x5dd790, null, "script op 0xc");
        glob(0x5dd7e0, null, "script op 0xd");
        glob(0x5dd7c0, null, "script op 0xf");
        glob(0x5dd820, null, "script op 0x13 (type 0x1011)");
        glob(0x5dd800, null, "script op 0x14");
        glob(0x5dd830, null, "script op 0x15");
        glob(0x5dd840, null, "script op 0x15 raw");
        glob(0x5d1150, null, "op 0xe R0 store / RtkAmp_SelectModeFromR0");
        // ---------------- 2026-10-13 corroboration pass (RT1316-RE-CORROBORATION.md)
        final String R = "RT1316-RE-CORROBORATION.md ";
        fn(0x4c9a44, "RtkAmp_SetSilenceDetect", null,
            "IRtkAmp vtable slot 0 (vtbl_IRtkAmp 0x161e80). Per scanned amp: RT1308 -> reg 0x09 (Linux\n"
            + "rt1308.h RT1308_SIL_DET) = 0x61030000 | (on ? 0x80000000 : 0); RT1316 -> 0xc093 = on ? 0x80 : 0,\n"
            + "then 0xcf02 = on ? 0x00 : 0x10. Only literal RT1316 register writes in the driver besides the ID\n"
            + "scan. Skipped when codec obj +0x22c8 set. [code-only + sibling] " + R + "§2.1");
        fn(0x4c9c18, "RtkAmp_SilenceDetectCfg_RT1308", null,
            "Get/Set (L\"Get\"/L\"Set\" WPP arg) of RT1308 reg 0x09 SIL_DET fields into a caller struct\n"
            + "(+0x10 bitfield); RT1308 amps only, no RT1316 path. [code-only + sibling] " + R + "§2.1");
        fn(0x4c9fd8, "RtkAmp_CheckAndStoreR0", null,
            "IRtkAmp slot 3: channel 2..5 -> (Cur_)RSA0/1_R0_L/R; ohmX10 = 2^24/R0*10 checked against\n"
            + "RtkAmp_GetR0Limits (default 0x19..0x37 = 2.5..5.5 ohm, 0xff = none); out of range -> stores 0;\n"
            + "writes driver key + HKLM\\Software\\Realtek\\SpkProtection. [string-anchored] " + N + "§4");
        glob(0x161e80, "vtbl_IRtkAmp", "RtkAmpMgr vtable (set in RtkAmp_ScanAndLoad): SetSilenceDetect, ?, "
            + "CopyR0ToDriverKey, CheckAndStoreR0, SetEnableSpkProtection");
        glob(0x5dd240, "ws_Set", "L\"Set\" (RtkAmp_SilenceDetectCfg_RT1308 WPP arg)");
        glob(0x5dd250, "ws_Get", "L\"Get\" (RtkAmp_SilenceDetectCfg_RT1308 WPP arg)");
        wstr("RTKAMP_CurrentMode", "ws_RTKAMP_CurrentMode", "mode string value (REGISTERS.md §7)");
        wstr("KSSTATE", "ws_KSSTATE", "SpkProtection\\KSSTATE: V/I stream state 0/3 (REGISTERS.md §7)");
        wstr("EnableSpkProtection", "ws_EnableSpkProtection", "SpkProtection value (SPKPROT-R0.md §6.5)");
        wstr("KR0BYDAT", "ws_KR0BYDAT", "RTKAMPInfo: R0 calibration by DAT script (" + N + "§4)");
        wstr("R0_FROM_WMI", "ws_R0_FROM_WMI", "SpkProtection: skip RSA copy (" + N + "§4)");
        wstr("SmartAmpInitTime", "ws_SmartAmpInitTime", "firmware burst timing (" + N + "§1.3)");
        wstr("\\Registry\\Machine\\Software\\Realtek\\SpkProtection", "ws_RegPath_SpkProtection", "speaker-protection registry key");
        wstr("RTKAMPInfo", "ws_RTKAMPInfo", "driver-key subkey for script logs / limits (" + N + "§4)");
        wstr("Count_DrvScannedAmps", "ws_Count_DrvScannedAmps", "amp scan result (" + N + "§4)");
        wstr("Count_DrvScannedSpeakers", "ws_Count_DrvScannedSpeakers", "amp scan result (" + N + "§4)");
        wstr("R0_ForceKOneTime", "ws_R0_ForceKOneTime", "forced one-time R0 cal (" + N + "§4)");
        wstr("RSA%01x_AmpType", "ws_RSA_AmpType_fmt", "script header amp type per amp (" + N + "§4)");
        wstr("DrvTEST", "ws_DrvTEST", "SpkProtection\\DrvTEST (opaque)");
        wstr("SaveCurrentR0", "ws_SaveCurrentR0", "calibration control (REGISTERS.md §7)");
        wstr("ClearR0", "ws_ClearR0", "calibration control (REGISTERS.md §7)");
        wstr("Ignore_AmpID%02x", "ws_Ignore_AmpID_fmt", "per-amp ignore flag (legacy R0 path)");
        // ---------------- 2026-10-13 write-path pass (RTKVHD64-WRITE-PATHS.md): every hardware-write chokepoint,
        // the helper layer, the dispatch objects (AzX codec object, RtkCustomized = AzCMSI on 1462:*, CWhDePop,
        // ALC274 chip object) and the roots of the paths that apply to codec 0x274 / SSID 1462:131e.
        // Extra tags: [api-anchored] = role fixed by the WDK/PortCls/ETW API it is registered with or calls,
        // [trace-confirmed] = the Windows boot trace shows the write, [string-anchored: sibling class at same
        // vtable slot] = the slot name is printed by another customization class in the same slot.
        fnKeepW(0x16e48, "Hda_TransferVerbs", "WRITE CHOKEPOINT (a): the only call of HDAUDIO_BUS_INTERFACE.TransferCodecVerbs (dev+0x48 -> +0x20), under mutex\n" +
            "dev+0x49b8. Emits WPP {dded930c} #0x1d per verb unless quiet, ETW 100/101/102; VerbInfo registry entry on error or >500 ms.\n" +
            "[api-anchored] [trace-confirmed] WINDOWS-TRACE.md §1.2-1.3, RTKVHD64-WRITE-PATHS.md §1");
        fnKeepW(0x16bb4, "Hda_SendVerbs", "Hda_SendVerbs(dev, count, HDAUDIO_CODEC_TRANSFER[16 B]*, ?, quiet) -> Hda_TransferVerbs. 101 direct callers; adds verbs only\n" +
            "for codec 0x256 rev 0xb0. quiet=1 (Hda_CoefUpdate) suppresses WPP 0x1d, ETW 101 still logs the first verb. [code-only] RTKVHD64-WRITE-PATHS.md §1");
        fnKeepW(0x1864c, "Hda_MakeVerb", "Command word = (cad<<8|nid)<<20 + verb + payload; payload must fit 8 bits for 0x7xx/0xfxx verbs, 16 bits otherwise\n" +
            "(-1 on overflow). [code-only] RTKVHD64-WRITE-PATHS.md §1");
        fnKeepW(0x18690, "Hda_SendRawVerb", "Sends one pre-built command word; skipped while dev+0x49fc (D3 transition) is set. 7971 call sites, mostly bulk\n" +
            "per-codec tables of other codecs (FUN_0055d0b0 alone has 7348). [code-only] RTKVHD64-WRITE-PATHS.md §2");
        fnKeepW(0x11cd8, "Hda_NodeVerb", "Hda_NodeVerb(fgObj, verb, nid, payload) -> Hda_MakeVerb -> Hda_SendVerbsVirtual; SET_STREAMID (0x706) is bracketed by\n" +
            "codecobj+0xc00 vt +0x330/+0x338. Returns the response. [code-only] RTKVHD64-WRITE-PATHS.md §2");
        fnKeepW(0x11c98, "Hda_NodeVerbRaw", "(fgObj, verb, nid): verb word without payload range check -> Hda_SendVerbsVirtual; used for GET_PARAM. [code-only]");
        fnKeepW(0x11e04, "Hda_SendVerbsVirtual", "Gives Hda_VirtualNodeVerbs the batch first; real verbs go to Hda_SendVerbs. [code-only] RTKVHD64-WRITE-PATHS.md §2");
        fnKeepW(0x1eb868, "Hda_VirtualNodeVerbs", "Emulated nodes: verbs with bit 27 set or NIDs 0x22/0x23 (when fgObj+0x98) are answered from tables or\n" +
            "forwarded to the chip object (codecobj+0x528 vt +0x1e8); SET_AMP on emulated nodes is rescaled. Not used for 0x274 NIDs\n" +
            "in the trace. [code-only]");
        fnKeepW(0x12fb0, "Hda_VerbPollDelay", "Busy-wait of n ms by repeatedly sending GET_PARAM(AFG, 0) (0x...f0000); used between bridge polls. [code-only]");
        fnKeepW(0x1edacc, "Hda_CoefExUpdate", "WRITE CHOKEPOINT (b): coefex RMW on any NID (dev, nid, idx, value, mask, ...); NID 0x20 forwards to Hda_CoefUpdate.\n" +
            "SET_COEF_INDEX (0x5xxxx) + SET_PROC_COEF (0x4xxxx); table overrides at DAT_00196110/00196180 when dev+0x422c b15. [string-anchored] (NodeId=%02X,coefIndex=...) RTKVHD64-WRITE-PATHS.md §1");
        note(0x1ed488, "WRITE CHOKEPOINT (b): all NID 0x20 COEF writes; RMW reads first unless cachemode 2/3 with a cached value;\n" +
            "mode 2 skips unchanged values. Sends with quiet=1 (no WPP 0x1d; WPP 0x28 instead). RTKVHD64-WRITE-PATHS.md §1");
        fnKeepW(0x20cb44, "Hda_NodeSendVerbFiltered", "(node, verb, payload, force): drops verbs per node flags (node+0x448, dev+0x41f0 b21), PINCTL quirks (IN_EN 0x20,\n" +
            "HP 0xc0 when dev+0x41e4), AzX slot 42 (+0x150) 0x19/0x1a bracket on two pins, then Hda_NodeVerb. [code-only] RTKVHD64-WRITE-PATHS.md §2");
        fnKeepW(0x20e660, "Hda_NodeSetAmpGainMute", "(node, dir, ch, idx, gain, mute, mode, ...): builds SET_AMP_GAIN_MUTE 0x3xxxx with cache and step scaling;\n" +
            "AzX vt +0x350 pre/post hook; NID 0x21 GPIO2 bracket when dev+0x4240 b28; NID 0x17 -> RtkAmp render hook (dev+0x41b4 b11). [code-only] RTKVHD64-WRITE-PATHS.md §2");
        fnKeepW(0x1ea1d8, "Hda_NodeSetPowerState", "(node, D 1..4, force): GET_POWER then SET_POWER 0x705 with payload = (old byte & 0xf0) | PS-Set, so a D3->D0\n" +
            "write reads 0x30 in traces. Calls AzX_ChangePowerManagementState pre/post, chip vt +0x60, RtkAmp_OnPowerState;\n" +
            "HP depop for codec 0x668/0x269c. WPP {25adc35a} #0x15. [code-only] [trace-confirmed] RTKVHD64-WRITE-PATHS.md §3.3");
        fnKeepW(0x2384e4, "Hda_GetPinSense", "GET_PIN_SENSE (0xf09) -> presence bit. Read only. [code-only]");
        fnKeepW(0x23859c, "Hda_GetConfigDefault", "GET_CONFIG_DEFAULT (0xf1c); 0x411111f0 on error. Read only. [code-only]");
        fnKeepW(0x21331c, "Hda_GpioSetBit", "(gpio, idx, enable, data): updates mask/dir/data shadow and sends 0x716/0x717/0x715 on the AFG; codec 0x287 COEF 0x10,\n" +
            "0x298 COEF 0x35 side effects. [code-only]");
        fnKeepW(0x213588, "Hda_GpioMaskClearBit", "Clears one GPIO mask bit (SET_GPIO_MASK 0x716). [code-only]");
        fnKeepW(0x213860, "Hda_GpioRestore", "Rewrites GPIO dir (0x717), data (0x715), mask (0x716) from the shadow; traced as SET_GPIO 0x715/0x716/0x717 = 0\n" +
            "after each D0 on this SKU. [code-only] [trace-confirmed]");
        fnKeepW(0x213790, "Hda_GpioGetData", "GET_GPIO_DATA (0xf15), or COEF 0x10 b14 for codec 0x256 GPIO3. Read only. [code-only]");
        fnKeepW(0x21397c, "Hda_NodeMuteAllAmps", "Node amp init: SET_AMP_GAIN_MUTE payload (idx<<8)|0x6080 per input (=0x7080) and 0xb080 for the output; the\n" +
            "traced 0x02/0x03 0xb080 and 0x07-0x09 0x7080 at enumeration. [code-only] [trace-confirmed]");
        fnKeepW(0x1ef084, "Hda_GpioUnsolEnableBit", "Sets one bit of SET_GPIO_UNSOLICITED_RSP_MASK (0x719), then SET_UNSOL on the AFG (tag|0x80). [code-only]");
        fnKeepW(0x1ef130, "Hda_GpioUnsolSetMask", "Writes SET_GPIO_UNSOLICITED_RSP_MASK (0x719) mask, then SET_UNSOL on the AFG. [code-only]");
        note(0x444ea8, "EAPD switch (eapdObj=dev+0x45a8, on, mode, force). Variants: COEF-EAPD (RMW COEF obj[5], bit obj[6]; on this SKU COEF 0x10 b14,\n" +
            "traced 0x8420 <-> 0xc420), EAPD verb 0x70c on NID 0x14, or a callback. AzX slots 17/18 (BeforeSetEAPD/AfterSetEAPD) bracket it. [trace-confirmed] RTKVHD64-WRITE-PATHS.md §3.5");
        fnKeepW(0x214c10, "AzDrv_DriverEntry", "Calls PcInitializeAdapterDriver(.., AzDrv_AddDevice). [api-anchored]");
        fnKeepW(0x214ac8, "AzDrv_AddDevice", "PcAddAdapterDevice(.., AzDrv_StartDevice, ..). [api-anchored]");
        fnKeepW(0x2143c8, "AzDrv_StartDevice", "PortCls StartDevice callback (registered by AzDrv_AddDevice): AzCommon_CommonInit, creates the IAdapterPowerManagement\n" +
            "object (vt 0x14d0b0) and miniports. ROOT. [api-anchored] [trace-confirmed] RTKVHD64-WRITE-PATHS.md §3");
        fnKeepW(0x13038, "AzCommon_CommonInit", "Codec bring-up (ETW CommonInitStart/End 1/4): literal CODEC_RESET word 0x0517ff00, GET_PARAM 0/2, SSID (0xf20),\n" +
            "AzX_DeviceConstructor, AzX_CreateCustomizedObjects, widget enumeration, AFG D0, AzX HardWareInit, ExRegisterCallback.\n" +
            "[api-anchored] (ETW manifest) [trace-confirmed] RTKVHD64-WRITE-PATHS.md §3.1");
        fnKeepW(0x111ec, "AzCommon_EnumerateWidgets", "Widget enumeration: GET_PARAM sweep, node objects, Hda_NodeMuteAllAmps; COEF 0x80 write when present. [code-only] [trace-confirmed]");
        fnKeepW(0x18aa8, "AzPwr_PowerChangeState", "IAdapterPowerManagement power callback (vt 0x14d0b0 slot 5; ETW PowerChange 10/11): EAPD off, D3 entry/exit,\n" +
            "AFG and widget power, GPIO restore, codec recovery. ROOT. [api-anchored] (ETW) [trace-confirmed] RTKVHD64-WRITE-PATHS.md §3.3");
        fnKeepW(0x18a18, "AzPwr_PowerChangeNotify", "vt 0x14d0b0 slot 6: logs WPP #0x21, forwards to dev+0x48f8 vt +0x38; type 1 -> FUN_0001647c (resume work). ROOT. [code-only]");
        fnKeepW(0x19c44, "AzPwr_D0RestoreThread", "System thread started by AzPwr_StartD0Restore; runs AzPwr_D0Restore. ROOT. [api-anchored] [trace-confirmed]");
        fnKeepW(0x19614, "AzPwr_StartD0Restore", "Called from AzPwr_PowerChangeState on D0: AFG verb check (Recover\\ErrorCount on failure), PsCreateSystemThread(AzPwr_D0RestoreThread). [api-anchored]");
        fnKeepW(0x19c94, "AzPwr_D0Restore", "D0 restore (WPP {dded930c} #0x26/#0x27 at every D0 in the trace): EAPD/GPIO objects, AzX_InitStateCustomized(0),\n" +
            "AFG power, chip/AzX slot 13, AzCommon_RestoreCodecState, AzX_InitStateCustomized(1), AzX_UnsolicitedCallback (re-sense),\n" +
            "Hda_GpioUnsolSetMask, AzX_AfterRestoreComplete. [code-only] [trace-confirmed] RTKVHD64-WRITE-PATHS.md §3.3");
        fnKeepW(0x1a128, "AzCommon_RestoreCodecState", "Hda_CoefCacheRestore(-1), Hda_FgRestoreNodes, AzCommon_RestoreWidgetControls, Hda_GpioRestore. [code-only] [trace-confirmed]");
        fnKeepW(0x1eac20, "Hda_FgRestoreNodes", "Per function group: Hda_NodeMuteAllAmps, Hda_NodeRestoreState per node, Hda_GpioRestore. [code-only]");
        fnKeepW(0x1ead00, "AzCommon_RestoreWidgetControls", "Pins first, then the other widgets, through Hda_NodeRestoreState; AzX slot 122 (+0x3d0) may veto a node, slot 124\n" +
            "(+0x3e0, AfterRestoreWidgetControls) after each; per-codec order tables (0x280/0x290/0x671/0x269c). Source of the traced\n" +
            "per-pin SET_POWER/PINCTL/UNSOL/AMP/CONNECT_SEL bursts. [code-only] [trace-confirmed]");
        fnKeepW(0x211c8c, "Hda_NodeRestoreState", "Rewrites one node from its shadow: power, PINCTL, UNSOL, amps, CONNECT_SEL, DIGI_CONVERT 1/2 (0x70d/0x70e;\n" +
            "traced on NID 0x0a), stream format/id. [code-only] [trace-confirmed]");
        fnKeepW(0x1ed820, "Hda_CoefCacheRestore", "(dev, idx or -1): rewrites cached COEFs whose entry is marked restorable and the coefex list (dev+0x30). [code-only]");
        fnKeepW(0x1d6c0, "Hda_UnsolEventCallback", "HDAUDIO_BUS_INTERFACE.RegisterEventCallback (+0x70) target: queues unsolicited responses; does not write\n" +
            "directly (AzX_UnsolicitedCallback does). ROOT. [api-anchored]");
        fnKeepW(0x46534, "AzX_LookupCustomerBySsid", "Scans g_RtkCustomerSsidTable (0x196c70, 16-byte records {type, customer, range, a, b, project}) with the codec SSID\n" +
            "(dev+0x4574) and PCI SSID (dev+0x456c); 1462:131e matches the type-3 vendor record 0x1462 -> customer 8 (MSI), project 0x81. [code-only] RTKVHD64-WRITE-PATHS.md §4");
        fnKeepW(0x21ea64, "AzX_CreateCustomizedObjects", "Customization factory: customer id (codecobj+0xc74) selects the RtkCustomized class (+0xbf8; 8 = AzCMSI,\n" +
            "pool tag 'MSI'); optional CWhDePop (+0xc08) when dev+0x42d8 b27, others at +0xc10/+0xc18. [code-only] RTKVHD64-WRITE-PATHS.md §4");
        fnKeepW(0x2a2950, "AzCMSI_Constructor", "AzCMSI (vt 0x158ce0, customer 8); project 0x81 -> AzCMSI_ReadMsiInfo; arms EAPDTurnOnByTimer timer. [string-anchored] RTKVHD64-WRITE-PATHS.md §4");
        fnKeepW(0x28eaf4, "AzCMSI_ReadMsiInfo", "Reads MSIInfo / MSI_guiType / MSI_UWPguiType / MSI_guiSubType and WhDbgCtrl values; sets WhDepop category\n" +
            "(dev+0x4380) and policy bits. [string-anchored]");
        fnKeepW(0x5913f8, "CWhDePop_Constructor", "CWhDePop (vt 0x169980, at codecobj+0xc08): InitCoef%02x table (0x11 COEF writes), I2SoutJDHidden*. Not evidenced\n" +
            "on this SKU (no COEF 0x03/0x40 traffic in the boot trace). [string-anchored] RTKVHD64-WRITE-PATHS.md §4");
        fnKeepW(0x2b2408, "AzCMSI_EAPDTurnOnByTimerRoutine", "Timer (RtkTimer_Create from AzCMSI_Constructor): SetEAPD=1 after EAPDTurnOnPeriod. ROOT. [string-anchored]");
        fnKeepW(0x2b2898, "AzCMSI_ReadMsiRegistry", "Reads \\Registry\\Machine\\Software\\MSI values. [string-anchored]");
        fnKeepW(0x4b6508, "RtkTimer_Create", "Allocates a timer object (tag 'tIkW', KeInitializeTimerEx + worker) for a callback; 83 write-reaching roots\n" +
            "are registered through it. [code-only]");
        fnKeepW(0x4b6878, "RtkThreadQueue_Start", "PsCreateSystemThread worker queue (ThreadQueue) for a callback. [api-anchored]");
        fnKeepW(0x50b48, "RtkWorkItem_Queue", "IoAllocateWorkItem + IoQueueWorkItem for a callback. [api-anchored]");
        fnKeepW(0x2bdf8, "AzCust_DefaultNop", "Default customization slot (shared by most classes); returns without hardware access. [code-only]");
        fnKeepW(0x4d674, "AzCust_DefaultNotSupported", "Default customization slot (shared); returns a status, no hardware access. [code-only]");
        fnKeepW(0x4ce348, "RtkAmp_OnPowerState", "(mgr, D, nid, pre): D0 post -> restart V/I (RtkAmp_ViSenseSetState(..,3)); D3 pre -> EAPD off when dev+0x41b4 b8,\n" +
            "per-amp bridge reset, RtkAmp_SmartAmpCmd(POWEROFF). Called from Hda_NodeSetPowerState and AzX_ChangePowerManagementState. [code-only] RTKVHD64-WRITE-PATHS.md §3.6");
        fnKeepW(0x224cb0, "AzX_HardWareInit", "AzX (codec object dev+0x4168, vt 0x155000) slot 10 (+0x50): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. Pin/mixer hardware init (WhDbgCtrl knobs, pin config overrides, COEF table per codec/policy). literal writes: NID ? SET_CONFIG_DEF_1 payload ?; node SET_CONFIG_DEF_0 payload 0xf0; node SET_CONFIG_DEF_1 payload 0x11; node SET_CONFIG_DEF_2 payload 0xd1; node SET_CONFIG_DEF_3 payload 0x81; SET_AMP(node) dir=0x1 ch=0x3 idx=0x0 gain=~0 mute=~0. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x227288, "AzX_AfterRestoreComplete", "AzX (codec object dev+0x4168, vt 0x155000) slot 12 (+0x60): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x23b44c, "AzX_BeforeSetEAPD", "AzX (codec object dev+0x4168, vt 0x155000) slot 17 (+0x88): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x23b478, "AzX_AfterSetEAPD", "AzX (codec object dev+0x4168, vt 0x155000) slot 18 (+0x90): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x22c068, "AzX_PinWidgetDeviceTypeChangeCustomized", "AzX (codec object dev+0x4168, vt 0x155000) slot 24 (+0xc0): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=? gain=? mute=~0x1; SET_POWER(node) D0 force=0x0; SET_STREAMID(node) 0x0,0x0,?; SET_PINCTL(node) args 0x0,0x0,0x0; SET_PINCTL(node) args 0x0,0x1,0x0; SET_PINCTL(node) args 0x0,0x0,?. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x22e6e4, "AzX_InitStateCustomized", "AzX (codec object dev+0x4168, vt 0x155000) slot 27 (+0xd8): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. Codec state machine (eBeforePowerDown/eBeforMixerSettimg/eAfterMixerSetting...): mixer and pin restore, SET_POWER sweeps,\n" +
            "RtkAmp_ScanAndLoad / SmartAmpCmd(INIT). literal writes: NID ? SET_PINCTL payload 0x0; NID ? SET_CONFIG_DEF_3 payload ?; SET_AMP(node) dir=0x1 ch=0x3 idx=0x0 gain=0 mute=0x1; SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=0 mute=~0x1; SET_POWER(node) D0 force=0x1; SET_POWER(node) D3 force=0x1. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x232b80, "AzX_UpdataStreamsState", "AzX (codec object dev+0x4168, vt 0x155000) slot 31 (+0xf8): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. Stream-state hook: RtkAmp_OnRenderStateChange, SET_STREAMID. literal writes: SET_STREAMID(node) 0x0,0x1,?; SET_STREAMID(node) ?,0x1,?. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2333f0, "AzX_ChangeMasterMuteState", "AzX (codec object dev+0x4168, vt 0x155000) slot 36 (+0x120): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x233c48, "AzX_TempDisFPJD", "AzX (codec object dev+0x4168, vt 0x155000) slot 45 (+0x168): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2b0b0, "AzX_UnsolicitedCallback", "AzX (codec object dev+0x4168, vt 0x155000) slot 46 (+0x170): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. Unsolicited-response dispatcher (L\"RESTORE\" when called with 0): RtkCustomized slot 46, chip vt +0x2e0, jack-sense queue for\n" +
            "pins 0x14-0x1b. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x235cf0, "AzX_SpecificDetect", "AzX (codec object dev+0x4168, vt 0x155000) slot 51 (+0x198): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x236b78, "AzX_OutputDevSetStatePost", "AzX (codec object dev+0x4168, vt 0x155000) slot 52 (+0x1a0): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x237bb0, "AzX_ChangePowerManagementState", "AzX (codec object dev+0x4168, vt 0x155000) slot 66 (+0x210): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. Power-state hook (D, nid, pre/post): fans out to RtkCustomized/+0xc00/+0xc08/+0xc20/+0xc38 slot 66, chip vt +0x68,\n" +
            "RtkAmp_OnPowerState (+0x1fa0), +0x1f98 object; codec-id gated COEFs (0x269b/0x671/0x290/0x280/0x269c). literal writes: NID ? SET_UNSOL payload ?; COEF 0x8 = 0x1c mask 0xffffffe3; COEF 0xb = ? mask 0xfff3; COEF 0x1a = 0x100 mask 0xf8ff; SET_PINCTL(node) args 0x0,?,0x0. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x23bc34, "AzX_AfterImpdansRoutine", "AzX (codec object dev+0x4168, vt 0x155000) slot 73 (+0x248): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x23961c, "AzX_SoftwareModeComboJack", "AzX (codec object dev+0x4168, vt 0x155000) slot 86 (+0x2b0): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x239784, "AzX_BeforeSoftwareModeComboJack", "AzX (codec object dev+0x4168, vt 0x155000) slot 87 (+0x2b8): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x23a5c4, "AzX_AfterSoftwareModeComboJack", "AzX (codec object dev+0x4168, vt 0x155000) slot 88 (+0x2c0): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x23a8a0, "AzX_ConstructAzPinComplexFin", "AzX (codec object dev+0x4168, vt 0x155000) slot 92 (+0x2e0): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x23a7e0, "AzX_BeforeVistaPinComplexAddOrChange", "AzX (codec object dev+0x4168, vt 0x155000) slot 94 (+0x2f0): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x235fb4, "AzX_AfterSetStreamId_DAC", "AzX (codec object dev+0x4168, vt 0x155000) slot 105 (+0x348): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2363a4, "AzX_BeforeEnableHWAccess", "AzX (codec object dev+0x4168, vt 0x155000) slot 112 (+0x380): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x22bf00, "AzX_AfterRestoreWidgetControls", "AzX (codec object dev+0x4168, vt 0x155000) slot 124 (+0x3e0): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x239d68, "AzX_RtkSmartAmpCMD_Post", "AzX (codec object dev+0x4168, vt 0x155000) slot 137 (+0x448): dispatcher, calls RtkCustomized (+0xbf8) and other hook\n" +
            "objects at the same slot. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2a6314, "AzCMSI_HardWareInit", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 10 (+0x50) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. literal writes: COEF 0x21 = 0x0 mask 0xfffffff7; COEF 0x23 = 0x9 mask 0xfffffff4; COEF 0x8 = 0xc0 mask 0xffffff3f; COEF 0x8 = 0x1000 mask 0xefff; SET_AMP(nid-level) args 0x2,0x3,0x0,?; SET_STREAMID(node) 0xe,0x1,?. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2b30c0, "AzCMSI_AfterRestoreComplete", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 12 (+0x60) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. literal writes: NID 0x5b idx 0xa = 0x5200 mask ?. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2b201c, "AzCMSI_JDPlugChanged_Callback", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 19 (+0x98) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=0 mute=0x1. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2ae568, "AzCMSI_TimerCallBack", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 20 (+0xa0) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=?NEG mute=?OR; SET_PINCTL(node) args ?,?,?. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        note(0x2acb54, "AzCMSI (vt 0x158ce0) slot 23 (+0xb8) override, role unnamed. literal writes: SET_PINCTL(node) args 0x0,0x1,0x0; GPIO data idx=0x3 val=0x1. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2aa590, "AzCMSI_PinWidgetDeviceTypeChangeCustomized", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 24 (+0xc0) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. literal writes: GPIO data idx=? val=0x1; EAPD on=? mode=0x0 force=0x0; EAPD on=0x0 mode=0x1 force=0x0; EAPD on=0x1 mode=0x0 force=0x0. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        note(0x2aa1b4, "AzCMSI (vt 0x158ce0) slot 25 (+0xc8) override, role unnamed. literal writes: SET_PINCTL(node) args 0x0,0x1,?; SET_PINCTL(node) args 0x0,0x0,0x0; GPIO data idx=0x3 val=?. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2ab51c, "AzCMSI_InitStateCustomized", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 27 (+0xd8) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. literal writes: SET_AMP(node) dir=? ch=0x3 idx=? gain=? mute=?; SET_AMP(node) dir=? ch=0x3 idx=0x0 gain=? mute=?; SET_AMP(node) dir=? ch=0x3 idx=0x0 gain=? mute=[dword ptr [RDI + 0x60]]; SET_POWER(node) ? force=0x0; COEF 0x7 = 0x20 mask 0xffffffcf; COEF 0x4f = 0xa029 mask none(write). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        note(0x2ab008, "AzCMSI (vt 0x158ce0) slot 28 (+0xe0) override, role unnamed. literal writes: SET_PINCTL(node) args 0x0,0x1,0x0; SET_PINCTL(node) args 0x0,0x2,0x0. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2af444, "AzCMSI_UpdataStreamsState", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 31 (+0xf8) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. literal writes: EAPD on=0x1 mode=0x0 force=0x0. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2ae908, "AzCMSI_ChangeMasterMuteState", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 36 (+0x120) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=0 mute=?; SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=~0 mute=~0; SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=?SETZ mute=~?; SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=?SETZ mute=?OR; EAPD on=? mode=0x0 force=0x0. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        note(0x2b24f0, "AzCMSI (vt 0x158ce0) slot 40 (+0x140) override, role unnamed. literal writes: COEF 0x1a = ? mask 0xfffffff7. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2b0ba8, "AzCMSI_TempDisFPJD", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 45 (+0x168) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2afbb4, "AzCMSI_SpecificDetect", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 51 (+0x198) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=~0 mute=~0x1. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2b1ec4, "AzCMSI_OutputDevSetStatePost", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 52 (+0x1a0) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. literal writes: SET_STREAMID(node) ?,0x1,?. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        note(0x2b25cc, "AzCMSI (vt 0x158ce0) slot 53 (+0x1a8) override, role unnamed. literal writes: COEF 0x36 = 0x200 mask 0xffffecef; GPIO data idx=0x4 val=0x1; GPIO data idx=0x3 val=0x1. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5");
        note(0x2b2680, "AzCMSI (vt 0x158ce0) slot 54 (+0x1b0) override, role unnamed. literal writes: COEF ? = 0x1110 mask none(write); GPIO data idx=0x4 val=0x0; GPIO data idx=0x3 val=0x0. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5");
        note(0x2acc28, "AzCMSI (vt 0x158ce0) slot 64 (+0x200) override, role unnamed. literal writes: SET_AMP(node) dir=0x1 ch=0x3 idx=0x1 gain=0 mute=0x1; SET_AMP(node) dir=0x2 ch=0x1 idx=0x0 gain=~0 mute=~0; COEF 0x1a = 0x1000 mask 0xffffefff; COEF 0x1b = 0x4000 mask 0xffffbfff; SET_PINCTL(node) args 0x0,0x0,0x0; GPIO data idx=? val=0x1. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2af724, "AzCMSI_ChangePowerManagementState", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 66 (+0x210) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=0 mute=0x1; SET_AMP(node) dir=0x1 ch=0x3 idx=0x0 gain=0 mute=0x1; SET_STREAMID(node) 0xf,0x1,?; GPIO data idx=? val=0x0; GPIO data idx=? val=0x1; EAPD on=0x0 mode=0x0 force=0x0. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        note(0x2b3104, "AzCMSI (vt 0x158ce0) slot 72 (+0x240) override, role unnamed. literal writes: SET_PINCTL(node) args ?,0x1,0x4; GPIO data idx=0x0 val=0x1. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2b326c, "AzCMSI_AfterImpdansRoutine", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 73 (+0x248) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. literal writes: SET_PINCTL(node) args ?,0x1,0x0; GPIO data idx=0x0 val=0x0. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        note(0x2b1d18, "AzCMSI (vt 0x158ce0) slot 81 (+0x288) override, role unnamed. literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=~0 mute=~0x1; SET_PINCTL(node) args 0x0,0x1,0x0. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5");
        note(0x2b2498, "AzCMSI (vt 0x158ce0) slot 83 (+0x298) override, role unnamed. literal writes: GPIO data idx=? val=0x1. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2b1674, "AzCMSI_ConstructAzPinComplexFin", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 92 (+0x2e0) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        note(0x2b01c4, "AzCMSI (vt 0x158ce0) slot 96 (+0x300) override, role unnamed. no literal write args (writes via helpers/parameters). ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5");
        note(0x2b29c4, "AzCMSI (vt 0x158ce0) slot 123 (+0x3d8) override, role unnamed. no literal write args (writes via helpers/parameters). ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x2b2960, "AzCMSI_AfterRestoreWidgetControls", "AzCMSI (vt 0x158ce0, active on 1462:*) slot 124 (+0x3e0) override. Gated by project (0x81 on this SKU), SSID device and\n" +
            "policy bits. no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        note(0x2a60d8, "AzCMSI (vt 0x158ce0) slot 157 (+0x4e8) override, role unnamed. no literal write args (writes via helpers/parameters). ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x599a60, "CWhDePop_HardWareInit", "CWhDePop (vt 0x169980, conditional) slot 10 (+0x50). literal writes: COEF 0x40 = 0x0 mask 0xffffefff; COEF 0x3 = ? mask 0xfffffff3; COEF 0x3 = ? mask 0xffffffcf; COEF 0x3 = 0xf600 mask 0xffff09ff; COEF 0x6b = 0xf000 mask 0xffff0fff. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x59ce3c, "CWhDePop_AfterRestoreComplete", "CWhDePop (vt 0x169980, conditional) slot 12 (+0x60). literal writes: COEF 0x40 = 0x0 mask 0xffffefff. ROOT (vtable). [string-anchored] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x595e1c, "CWhDePop_PinWidgetDeviceTypeChangeCustomized", "CWhDePop (vt 0x169980, conditional) slot 24 (+0xc0). literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=~0 mute=~0x1; COEF 0x66 = ? mask 0xffffffe7. ROOT (vtable). [string-anchored] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x597398, "CWhDePop_InitStateCustomized", "CWhDePop (vt 0x169980, conditional) slot 27 (+0xd8). literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=~0 mute=~0x1; SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=? mute=?; SET_POWER(node) ? force=0x0; COEF 0xf = 0x800 mask 0xfffff7ff; COEF 0x10 = 0x0 mask 0xfffffcff; COEF 0x10 = 0x1820 mask none(write). ROOT (vtable). [string-anchored] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x598704, "CWhDePop_UpdataStreamsState", "CWhDePop (vt 0x169980, conditional) slot 31 (+0xf8). no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x59a578, "CWhDePop_ChangeMasterMuteState", "CWhDePop (vt 0x169980, conditional) slot 36 (+0x120). no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x59d58c, "CWhDePop_TempDisFPJD", "CWhDePop (vt 0x169980, conditional) slot 45 (+0x168). no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x59cab0, "CWhDePop_OutputDevSetStatePost", "CWhDePop (vt 0x169980, conditional) slot 52 (+0x1a0). no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored] RTKVHD64-WRITE-PATHS.md §5");
        note(0x59fee8, "CWhDePop (vt 0x169980, conditional) slot 59 (+0x1d8), role unnamed. no literal write args (writes via helpers/parameters). ROOT (vtable). [code-only]");
        note(0x5983e0, "CWhDePop (vt 0x169980, conditional) slot 64 (+0x200), role unnamed. literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=~0 mute=~0x1; SET_PINCTL(node) args 0x1,0x1,0x0. ROOT (vtable). [code-only]");
        fnKeepW(0x596d58, "CWhDePop_ChangePowerManagementState", "CWhDePop (vt 0x169980, conditional) slot 66 (+0x210). literal writes: SET_AMP(node) dir=? ch=? idx=0x0 gain=? mute=?; COEF 0xf = 0x800 mask 0xfffff7ff; SET_STREAMID(node) 0xe,0x1,?; SET_STREAMID(node) ?,0x1,?; SET_PINCTL(node) args ?,?,0x0. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x5a0050, "CWhDePop_SoftwareModeComboJack", "CWhDePop (vt 0x169980, conditional) slot 86 (+0x2b0). literal writes: COEF 0x4a = 0x201b mask none(write); COEF 0x33 = 0x8420 mask none(write). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x5a00dc, "CWhDePop_AfterSoftwareModeComboJack", "CWhDePop (vt 0x169980, conditional) slot 88 (+0x2c0). literal writes: COEF ? = 0x7778 mask none(write). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x59d2d4, "CWhDePop_BeforeVistaPinComplexAddOrChange", "CWhDePop (vt 0x169980, conditional) slot 94 (+0x2f0). no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored] RTKVHD64-WRITE-PATHS.md §5");
        note(0x596514, "CWhDePop (vt 0x169980, conditional) slot 96 (+0x300), role unnamed. no literal write args (writes via helpers/parameters). ROOT (vtable). [code-only]");
        note(0x59d6c4, "CWhDePop (vt 0x169980, conditional) slot 104 (+0x340), role unnamed. literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=~0 mute=~0x1; SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=~0 mute=~0; COEF 0x3 = 0x0 mask 0xfffffbff. ROOT (vtable). [code-only]");
        fnKeepW(0x59dc20, "CWhDePop_AfterSetStreamId_DAC", "CWhDePop (vt 0x169980, conditional) slot 105 (+0x348). literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=? mute=?; COEF 0x3 = 0x400 mask 0xfffffbff. ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        note(0x59d068, "CWhDePop (vt 0x169980, conditional) slot 123 (+0x3d8), role unnamed. no literal write args (writes via helpers/parameters). ROOT (vtable). [code-only]");
        fnKeepW(0x59d068, "CWhDePop_AfterRestoreWidgetControls", "CWhDePop (vt 0x169980, conditional) slot 124 (+0x3e0). no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored: sibling class at same vtable slot] RTKVHD64-WRITE-PATHS.md §5");
        fnKeepW(0x5a0340, "CWhDePop_RtkSmartAmpCMD_Post", "CWhDePop (vt 0x169980, conditional) slot 137 (+0x448). no literal write args (writes via helpers/parameters). ROOT (vtable). [string-anchored] RTKVHD64-WRITE-PATHS.md §5");
        note(0xbf808, "CWhDePop (vt 0x169980, conditional) slot 157 (+0x4e8), role unnamed. no literal write args (writes via helpers/parameters). ROOT (vtable). [code-only]");
        fnKeepW(0x5a55d8, "AzCALC274_HardWareInit", "ALC274 chip object (vt 0x16a160) slot 0, runs each D0: COEF 0x6b read always; LDO/COEF 0x70,0x35,0x6d,0x38,0x3b,0x37,\n" +
            "0x0c,0x30 block (codecobj+0x227c), COEF 0x06/0x31/0x10/0x6f (dev+0x41c0 b0), COEF 0x1b b10 (dev+0x42d8 b23), DoCalibrationN58.\n" +
            "Only the COEF 0x6b read is in the boot trace. ROOT (vtable). [string-anchored: sibling class at same vtable slot] [trace-confirmed] RTKVHD64-WRITE-PATHS.md §5.3");
        fnKeepW(0x5a9920, "Alc274_LDO1LDO2Ctrl", "LDO1/LDO2 power control (\"Alc274::LDO1LDO2Ctrl,_PowerOn=%d\"). [string-anchored]");
        note(0x5a4b90, "ALC274 chip object (vt 0x16a160) slot 2 (+0x10). literal writes: COEF 0x6 = 0x220 mask 0xfffffccf; COEF 0x30 = 0x8008 mask 0xffff7ff7. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a88e8, "ALC274 chip object (vt 0x16a160) slot 4 (+0x20). literal writes: NID 0x53 idx 0x0 = ? mask 0xffffbfff. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x523514, "ALC274 chip object (vt 0x16a160) slot 5 (+0x28). no literal write args (writes via helpers/parameters). ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a8810, "ALC274 chip object (vt 0x16a160) slot 6 (+0x30). literal writes: COEF 0x37 = ? mask 0xffffffef; COEF 0x16 = ? mask 0xfffffdff. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x523490, "ALC274 chip object (vt 0x16a160) slot 7 (+0x38). no literal write args (writes via helpers/parameters). ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a887c, "ALC274 chip object (vt 0x16a160) slot 8 (+0x40). literal writes: COEF 0x37 = ? mask 0xffffffef; COEF 0x20 = ? mask 0xfffffeff. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a66fc, "ALC274 chip object (vt 0x16a160) slot 12 (+0x60). literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=~0 mute=~0x1; SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=? mute=?XCHG; SET_AMP(node) dir=0x2 ch=? idx=0x0 gain=? mute=?; SET_AMP(node) dir=0x2 ch=0x2 idx=0x0 gain=? mute=?; COEF 0x1b = 0x0 mask 0xfffff3ff; COEF 0x3b = 0x8000 mask 0xffff7fff. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a5e1c, "ALC274 chip object (vt 0x16a160) slot 14 (+0x70). literal writes: node SET_CONFIG_DEF_0 payload 0xf0; node SET_CONFIG_DEF_1 payload 0x11; node SET_CONFIG_DEF_2 payload 0x11; node SET_CONFIG_DEF_3 payload 0x41; SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=0 mute=0x1; SET_POWER(node) ? force=0x0. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a6fcc, "ALC274 chip object (vt 0x16a160) slot 17 (+0x88). literal writes: COEF 0x45 = 0x0 mask 0xffffefff; COEF 0x4a = ? mask 0xfffffe3f; COEF ? = 0x0 mask 0xfffffff7; COEF 0x4a = 0x0 mask 0xfffffeff. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a9530, "ALC274 chip object (vt 0x16a160) slot 22 (+0xb0). literal writes: COEF ? = 0x0 mask 0xfffffff7; COEF ? = 0x8 mask 0xfffffff7. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a7ac8, "ALC274 chip object (vt 0x16a160) slot 33 (+0x108). literal writes: COEF 0x47 = ? mask 0xfffffff7; COEF 0x45 = 0xc400 mask 0xffff03ff; COEF 0x4a = 0x20 mask 0xffffffcf; COEF 0x6b = 0x0 mask 0xffff0fff; COEF 0x6b = 0x18 mask 0xffffffe7; COEF 0x4a = 0x80 mask 0xfe3f. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a752c, "ALC274 chip object (vt 0x16a160) slot 35 (+0x118). literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=? mute=?; SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=? mute=0x1; NID 0x57 idx 0x3 = 0xda3 mask ?; SET_PINCTL(node) args 0x0,0x0,0x0. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a7710, "ALC274 chip object (vt 0x16a160) slot 36 (+0x120). literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=~0 mute=~0; SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=~0 mute=~0x1; NID 0x57 idx 0x3 = 0xda3 mask ~0; NID 0x57 idx 0x3 = 0x9a3 mask ~0; SET_PINCTL(node) args 0x1,0x1,0x0; SET_PINCTL(node) args 0x0,0x0,0x0. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a79a4, "ALC274 chip object (vt 0x16a160) slot 51 (+0x198). literal writes: SET_AMP(node) dir=0x2 ch=0x3 idx=0x0 gain=? mute=0x1. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a7a20, "ALC274 chip object (vt 0x16a160) slot 52 (+0x1a0). literal writes: SET_PINCTL(node) args 0x0,?,?. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a8920, "ALC274 chip object (vt 0x16a160) slot 86 (+0x2b0). literal writes: COEF ? = 0x0 mask none(write). ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a8990, "ALC274 chip object (vt 0x16a160) slot 89 (+0x2c8). literal writes: COEF 0x30 = ? mask none(write). ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a8dc0, "ALC274 chip object (vt 0x16a160) slot 90 (+0x2d0). literal writes: COEF 0x30 = ? mask none(write). ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a9118, "ALC274 chip object (vt 0x16a160) slot 91 (+0x2d8). literal writes: COEF 0x70 = 0x0 mask 0xfffffffe; SET_PINCTL(node) args 0x0,0x1,0x0; SET_PINCTL(node) args 0x0,0x0,0x0. ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        note(0x5a4b54, "ALC274 chip object (vt 0x16a160) slot 93 (+0x2e8). no literal write args (writes via helpers/parameters). ROOT (vtable). [code-only] RTKVHD64-WRITE-PATHS.md §5.3");
        fnKeepW(0x205c4c, "AzWaveRT_NewStream", "IMiniportWaveRT::NewStream (vt 0x14dc70 slot 6; ETW 200 NewStream). ROOT. [api-anchored] (ETW) [trace-confirmed]");
        fnKeepW(0x20ac74, "AzWaveRTStream_SetState", "WaveRT stream SetState (vt 0x14df68; ETW 202 SetStreamState): KSSTATE changes, RtkAmp_ViSenseSetState. ROOT.\n" +
            "[api-anchored] (ETW) [trace-confirmed] RTKVHD64-WRITE-PATHS.md §3.4");
        fnKeepW(0x20ba60, "AzWaveRTStream_SetFormat", "Stream format (ETW 204 StreamFormat). [api-anchored] (ETW)");
        glob(0x196c70, "g_RtkCustomerSsidTable", "16-byte records {type, customer, range, a, b, project}; 1462:* -> customer 8 (AzCMSI), project 0x81");
        glob(0x158ce0, "vtbl_AzCMSI", "RtkCustomized for customer 8 (MSI)");
        glob(0x155000, "vtbl_AzX", "codec object dev+0x4168; slots forward to RtkCustomized (+0xbf8) at the same offset");
        glob(0x169980, "vtbl_CWhDePop", "optional customization at codecobj+0xc08 (dev+0x42d8 b27)");
        glob(0x16a160, "vtbl_AzCALC274", "chip object codecobj+0x528 for codec 0x274");
        glob(0x14d0b0, "vtbl_AzPwr", "IAdapterPowerManagement object created in AzDrv_StartDevice");
        println("RtkAmpLabels done");
    }
}
