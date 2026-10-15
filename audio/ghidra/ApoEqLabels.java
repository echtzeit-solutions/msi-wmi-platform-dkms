// Labels the EQ/DRC parameter intake and the Intel SST offload wrapper (CSkylakePP*) in the
// Realtek user-mode APO RltkAPOU642.dll. Addresses assume the default image base 0x180000000.
// Contains no Realtek data, only addresses, names and our own descriptions.
// Run: copy to ~/ghidra_scripts and run ApoEqLabels on RltkAPOU642.dll. Idempotent.
// Plate tags: [string-anchored], [rtti-anchored] = class name from RTTI vftable symbols,
// [code-only], [data]. Doc: audio/regmap/HW-EQ.md §4.
//@category RtkApo

import ghidra.app.script.GhidraScript;
import ghidra.program.model.address.Address;
import ghidra.program.model.listing.Function;
import ghidra.program.model.symbol.SourceType;
import ghidra.program.model.symbol.Symbol;

public class ApoEqLabels extends GhidraScript {
    private static final String DOC = " HW-EQ.md";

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
        String t = plate + DOC;
        String c = f.getComment();
        if (c == null) {
            f.setComment(t);
        } else if (!c.contains(t)) {
            f.setComment(c + "\n" + t);
        }
        println("ok " + f.getEntryPoint() + " " + name);
        return f;
    }

    private void glob(long off, String name, String cmt) throws Exception {
        Address a = toAddr(off);
        Symbol s = getSymbolAt(a);
        if (s == null || !s.getName().equals(name)) {
            createLabel(a, name, true, SourceType.USER_DEFINED);
        }
        if (cmt != null) {
            setEOLComment(a, cmt);
        }
    }

    @Override
    public void run() throws Exception {
        // PROPERTYKEYs the kernel driver writes into the endpoint FxProperties (RtkFx_SetEndpointProperty).
        glob(0x1806bf160L, "PKEY_Rtk_EqParams", "{3ba0cd54-830f-4551-a6eb-f3eab68e3700},3: EQ blob (EQEX/EQX3/EQX4/EQX5/RTHDAEQ) from RTKVHD64 id 2 [data]");
        glob(0x1806bf1c0L, "PKEY_Rtk_DrcParams", "{3ba0cd54-...},7: DRC blob (DrcT band set, 0x150 bytes) from RTKVHD64 id 0xc [data]");
        glob(0x1806bf2c8L, "PKEY_Rtk_EqParams2", "{3ba0cd54-...},0x12: second-stream EQ blob (RTKVHD64 id 0x68) [data]");
        glob(0x1806bf370L, "PKEY_Rtk_DrcParams2", "{3ba0cd54-...},0x19: second-stream DRC blob (RTKVHD64 id 0x78) [data]");

        // CSkylakePP*: wrappers that push post-processing parameters to Intel SST DSP firmware modules.
        fn(0x18011eae0L, "CSkylakePPController_Init",
            "Walks IMMDevice -> IDeviceTopology parts for the SST processing node, then IKsControl::KsProperty:\n" +
            "{3a2f82dc-886f-4baa-9eb4-082b9025c536} id 6 (node id), {bae9ce37-aa99-4bc7-9bdf-4cbf3d23e1b9} id 0/1 (module list,\n" +
            "0x94-byte entries matched by module GUID -> capability bits obj+0x5c). Targets the Intel DSP, not the codec or amp. [rtti-anchored]");
        fn(0x18011da20L, "CSkylakePPDAX2_Create", "new CSkylakePPDAX2 (0x78), Init. [rtti-anchored]");
        fn(0x18011db20L, "CSkylakePPDRC_Create", "new CSkylakePPDRC (0x78), Init. No code caller (only a .pdata entry): SST DRC offload unused in this build. [rtti-anchored]");
        fn(0x18011dc20L, "CSkylakePPEQ_Create", "new CSkylakePPEQ (0x78), Init. No code caller (only a .pdata entry): SST EQ offload unused in this build. [rtti-anchored]");
        fn(0x18011dd20L, "CSkylakePPICEPower_Create", "new CSkylakePPICEPower (0x78), Init. [rtti-anchored]");
        fn(0x18011de20L, "CSkylakePPMaxxAudio_Create", "new CSkylakePPMaxxAudio (0x78), Init. [rtti-anchored]");
        fn(0x18011df20L, "CSkylakePPSEP_Create", "new CSkylakePPSEP (0x78), Init. [rtti-anchored]");
        fn(0x18011e020L, "CSkylakePPSoundAlive_Create", "new CSkylakePPSoundAlive (0x78), Init. [rtti-anchored]");
        fn(0x18011e120L, "CSkylakePPStudioSound_Create", "new CSkylakePPStudioSound (0x78), Init. [rtti-anchored]");
        fn(0x18007e550L, "SkylakePP_CreateOffloadEffects",
            "Creates the SST offload wrappers for third-party/SEP effects (DAX2, ICEPower, MaxxAudio, SEP, SoundAlive, StudioSound);\n" +
            "never CSkylakePPEQ/DRC. [code-only]");
        println("ApoEqLabels done");
    }
}
