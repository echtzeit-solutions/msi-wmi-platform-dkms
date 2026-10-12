// Labels the RTKAMPI smart-amp manager in RTKVHD64.sys (hdxsstmsi, MS-16V5 driver
// package): types, function names, signatures and plate comments.
// Addresses assume the default image base 0x10000. Contains no Realtek data.
// Run: copy to ~/ghidra_scripts and run RtkAmpLabels on RTKVHD64.sys.
//@category RtkAmp

import ghidra.app.cmd.function.ApplyFunctionSignatureCmd;
import ghidra.app.script.GhidraScript;
import ghidra.app.util.parser.FunctionSignatureParser;
import ghidra.program.model.address.Address;
import ghidra.program.model.data.*;
import ghidra.program.model.listing.Function;
import ghidra.program.model.symbol.SourceType;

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

    private void types() {
        DataTypeManager dtm = currentProgram.getDataTypeManager();
        EnumDataType ev = new EnumDataType(CAT, "RtkAmpEvent", 4);
        Object[][] evs = {
            {"INIT", 0x0}, {"PLAY", 0x1}, {"STOP", 0x2}, {"POWERON", 0x3}, {"POWEROFF", 0x4},
            {"PAUSE_MUTE", 0x5}, {"UNPAUSE_UNMUTE", 0x6}, {"INIT_POST", 0x7}, {"FORCE_POWEROFF", 0x8},
            {"FORCE_RESTORE", 0x9}, {"VOL_MUTE", 0xa}, {"VOL_UNMUTE", 0xb}, {"UNINSTALL", 0xc},
            {"R0_CAL_A", 0xd}, {"R0_CAL_B", 0xe}, {"R0_CAL_PRE_A", 0xf}, {"PROTECTION_ON", 0x10},
            {"PROTECTION_OFF", 0x11}, {"MODE_NONE", 0x13},
            {"BASIC_MODE", 0x1000}, {"ADVANCE_MODE", 0x1001}, {"R0_LIMITS", 0x1002},
            {"BASIC_MODE_96K", 0x1003}, {"ADVANCE_MODE_96K", 0x1004},
            {"BASIC_MODE_192K", 0x1005}, {"ADVANCE_MODE_192K", 0x1006},
            {"BASIC_MODE_TYPE2", 0x1012}, {"AMP_GLOBAL_INFO", 0x1100}};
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
        fn(0x4ca9e0, "RtkAmp_GetModeEvent",
            "RtkAmpEvent RtkAmp_GetModeEvent(RtkAmpMgr *mgr, wchar_t *name, ulonglong name_len)",
            "Mode event for the current state: BASIC_MODE (0x1000) / ADVANCE_MODE (0x1001) from advance_mode;\n"
            + "with hires_modes, 96k -> 0x1003/0x1004, 192k -> 0x1005/0x1006. Writes the mode name to name.");
        fn(0x4cab0c, "RtkAmp_ApplyModeForRate",
            "void RtkAmp_ApplyModeForRate(RtkAmpMgr *mgr, int sample_rate)",
            "Runs the mode event on every amp when it changed; sample_rate -1 forces it.");
        fn(0x4ce218, "RtkAmp_SelectModeFromR0",
            "void RtkAmp_SelectModeFromR0(RtkAmpMgr *mgr, uint rsa_index)",
            "Reads per-unit calibrated R0 RSA%x_R0_L / RSA%x_R0_R (device key, RTKAMPInfo, SpkProtection).\n"
            + "R0_L missing or force_basic -> Basic and viR0 = 1; else R0_R present -> Advance.\n"
            + "R0 encoding: ohm = 2^24 / value (MS-16V5: 0x38275e = 4.56, 0x3b1420 = 4.33).");
        fn(0x4c8398, "RtkAmp_ScanAndLoad", "int RtkAmp_ScanAndLoad(RtkAmpMgr *mgr)",
            "Scans the codec I2C bridge for amps and loads the RTKAMPI script; advance_mode defaults to 1\n"
            + "(0 if no amp was found).");
        fn(0x4ce5b4, "RtkAmp_SmartAmpCmd", "int RtkAmp_SmartAmpCmd(RtkAmpMgr *mgr, RtkAmpEvent sac)",
            "SmartAmpCMD handler. INIT: R0_CAL_PRE_A, per amp R0_CAL_A/R0_CAL_B when r0_cal_enabled, then\n"
            + "RtkAmp_SelectModeFromR0; retries (RtkSmartAmpCMD_Retry) until Advance is reached.");
        fn(0x4cb9dc, "RtkAmp_RunEvent",
            "int RtkAmp_RunEvent(RtkAmpMgr *mgr, byte slave7, RtkAmpEvent event, int check)",
            "Runs one script event; Realtek scripts via RtkAmp_ExecRtkScript, others via ExecOtherVendorScript.");
        fn(0x4cbaec, "RtkAmp_ExecRtkScript", null, "RTKAMPI script interpreter (vendor 0x10ec).");
        fn(0x4cc6d4, "RtkAmp_ExecOtherVendorScript", null, "Script interpreter for non-Realtek amps.");
        fn(0x4cb0d4, "RtkAmp_EventName", "char * RtkAmp_EventName(RtkAmpEvent event)",
            "Event id -> \"eBasicMode\"... for logging.");
        fn(0x4eb930, "RtkAmp_RegReadDword", null,
            "Reads a DWORD from the device key, falling back to RTKAMPInfo and SpkProtection keys.");
        fn(0x4ebe90, "RtkAmp_RegWriteDword", null, null);
        fn(0x4aba8, "RtkI2C_InitLayout", null,
            "Assigns the codec I2C bridge COEF layout per codec family (hda-bridge layout.rs).");
        fn(0x4b748, "RtkI2C_Write", null, null);
        fn(0x4bce8, "RtkI2C_Read", null, null);
        fn(0x12cc8, "swprintf_s_like", null, null);
    }
}
