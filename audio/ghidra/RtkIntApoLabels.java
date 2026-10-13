// Labels the speaker-protection (SEP / APGG / DCResistance) path of the live Realtek user-mode
// APO RtkIntU642.dll (live-2026-10-13, the APO loaded on the MS-16V5), by porting names from
// RltkAPOU642.dll (ApoSpkProtLabels.java). Addresses assume the default image base 0x180000000.
// Contains no Realtek data, only addresses, names and our own descriptions.
// Run: copy to ~/ghidra_scripts and run RtkIntApoLabels on RtkIntU642.dll. Idempotent.
// Plate tags: [string-anchored] = a vendor string in the body supports the name, [code-only] =
// decompilation alone, [data] = data symbol. Port method per entry:
//   exact   = identical mnemonic/operand-type hash, unique in both programs;
//   tag     = same pool tag / float constants and same position between exact anchors;
//   feature = same model-id switch constants / registry strings as the RltkAPOU642 function.
// Doc refs: audio/SPKPROT-R0.md, audio/regmap/RT1316-RE-CORROBORATION.md.
//@category RtkApo

import ghidra.app.script.GhidraScript;
import ghidra.program.model.address.Address;
import ghidra.program.model.listing.Function;
import ghidra.program.model.symbol.SourceType;
import ghidra.program.model.symbol.Symbol;

public class RtkIntApoLabels extends GhidraScript {
    private static final String D = "SPKPROT-R0.md";
    private static final String R = "RT1316-RE-CORROBORATION.md";

    private void fn(long off, String name, long apoAddr, String how, String tag, String extra) throws Exception {
        Address a = toAddr(off);
        Function f = getFunctionAt(a);
        if (f == null) {
            f = createFunction(a, name);
        }
        if (f == null) {
            println("NO FUNCTION at " + a + " for " + name);
            return;
        }
        f.setName(name, SourceType.USER_DEFINED);
        String plate = (extra == null ? "" : extra + "\n")
            + "Ported from RltkAPOU642 " + name + " @" + Long.toHexString(apoAddr) + " (" + how + "). [" + tag + "] " + D;
        f.setComment(plate);
        println("ok " + a + " " + name);
    }

    private void glob(Address a, String name, String cmt) throws Exception {
        Symbol s = getSymbolAt(a);
        if (s == null || !s.getName().equals(name)) {
            createLabel(a, name, true, SourceType.USER_DEFINED);
        }
        if (cmt != null) {
            setEOLComment(a, cmt);
        }
    }

    /** Labels whole UTF-16LE strings (preceded by NUL or 0xcccc padding) that have references. [data] */
    private void wstr(String text, String label, String cmt) throws Exception {
        byte[] b = new byte[text.length() * 2 + 2];
        for (int i = 0; i < text.length(); i++) {
            b[2 * i] = (byte) text.charAt(i);
        }
        Address a = currentProgram.getMinAddress();
        int n = 0;
        while ((a = find(a, b)) != null) {
            short prev = getShort(a.subtract(2));
            if ((a.getOffset() & 1) == 0 && (prev == 0 || prev == (short) 0xcccc) && getReferencesTo(a).length > 0) {
                glob(a, n == 0 ? label : label + "_" + n, cmt);
                n++;
            }
            a = a.add(2);
        }
        if (n == 0) {
            println("NO STRING " + text);
        }
    }

    @Override
    public void run() throws Exception {
        final String X = "exact", T = "tag", F = "feature", CO = "code-only", SA = "string-anchored";

        // --- host side
        fn(0x180046690L, "Hda_ReadProcCoef", 0x180053180L, X, CO, "HDA verbs 0x5xxxx + 0xCxxxx via IOCTL_KS_PROPERTY.");
        fn(0x1800466e0L, "Hda_OpenVerbDevice", 0x1800531d0L, X, CO, null);
        fn(0x18007e270L, "SpkProt_LoadSpeakerParams", 0x180094bc0L, X, CO,
            "Reads per-speaker SpkProtParam blobs (VT_BLOB property keys) and pushes them to the SEP.");
        fn(0x180059b70L, "SpkProt_PublishR0AndState", 0x18006b930L, F, SA,
            "Same registry strings: (Cur_)RSA0/1_R0_L/R, (Cur_)R0_L/R_MSB/LSB, (Cur_)Check_R0L/R_ohmx10.");
        fn(0x18005d210L, "SpkProt_LoadR0Config", 0x1800708e0L, F, SA,
            "Same registry strings: RSA0/1_R0_L/R, R0_L/R_MSB/LSB, SaveCurrentR0, ClearR0.");

        // --- SEP (multi-speaker protection engine)
        fn(0x1803c7d50L, "SepChannel_New", 0x1805b4270L, T, CO, "Pool tag 'SEP0'; per-speaker block 0x930 (0x940 in RltkAPOU642).");
        fn(0x1803c7e80L, "SEP_New", 0x1805b43b0L, T, CO, "Pool tag 'SEP0'.");
        fn(0x1803c8290L, "SEP_IsEnabled", 0x1805b4820L, X, CO, null);
        fn(0x1803c82f0L, "SEP_GetStatus", 0x1805b4880L, X, CO, null);
        fn(0x1803cac60L, "SEP_SetBandLimits", 0x1805b8020L, T, CO, "Returns 0xc0000001 on bad args, as in RltkAPOU642.");
        fn(0x1803cae60L, "SEP_SetChParam14", 0x1805b8230L, X, CO, null);
        fn(0x1803cb600L, "SEP_MapFeedbackChannels", 0x1805b8950L, F, CO,
            "V/I feedback channel map. Model 0x3369 (MSI_131E): r = (int)floor(x*2^31) >> 8 & 7 of the first\n"
            + "sample (the amp's tag field, bits 10:8); with r = 0 the frame is [I0, I1, V0, V1], i.e. tag 0 = I left,\n"
            + "1 = I right, 2 = V left, 3 = V right. Same model switch (0x12e, 0x2789, 0x278a, 0x3319..0x331b,\n"
            + "0x336b, 0x1cd03d9, 0x1cd0429). Corroborates the measured tag order: " + R + " §1.");

        // --- APGG / DCResistance / temperature
        fn(0x1803cd660L, "APGG_PowerEnvelope", 0x1805ba0a0L, X, CO, null);
        fn(0x1803cdce0L, "APGG_ReleaseCoef", 0x1805ba760L, T, CO, "Same constants (1.0f, sign mask).");
        fn(0x1803ce0b0L, "DCResistance_New", 0x1805bab60L, T, CO, "Pool tag 'DCR0'.");
        fn(0x1803ce160L, "DCResistance_AllocFilters", 0x1805bac10L, X, CO, null);
        fn(0x1803ce290L, "DCResistance_Configure", 0x1805bad50L, F, CO,
            "Model 0x2789/0x278a switch (46.875 Hz pilot band instead of 17.578125 Hz).");
        fn(0x1803cf0d0L, "Temperature_FromR", 0x1805bb720L, X, CO, null);
        fn(0x1803cf100L, "Temperature_New", 0x1805bb750L, T, CO, "Pool tag 'TMP0'; alpha=0.00393, T0=25, R0=4.0.");
        fn(0x1803cf190L, "Temperature_Init", 0x1805bb7f0L, X, CO, null);
        fn(0x1803cfe70L, "GainTemperature_Process", 0x1805bc0e0L, X, CO, null);
        fn(0x1803d0550L, "GainTemperature_New", 0x1805bc7c0L, T, CO, "Pool tag 'TGN0'.");
        fn(0x1803d05d0L, "GainTemperature_Init", 0x1805bc840L, X, CO, null);
        fn(0x1803d07a0L, "GainTemperature_Coef", 0x1805bc940L, X, CO, null);

        // --- DSP primitives
        fn(0x180428e20L, "OnePole_New", 0x180642c90L, T, CO, "Pool tag 'ZPF4'.");
        fn(0x180428e70L, "OnePole_Process", 0x180642ce0L, X, CO, null);
        fn(0x180429010L, "OnePole_SetCoefs", 0x180642e80L, X, CO, null);
        fn(0x1804290a0L, "Biquad_New", 0x180642f10L, T, CO, "Pool tag 'ZPF6'.");
        fn(0x180429100L, "Biquad_Process", 0x180642f60L, X, CO, null);
        fn(0x180429640L, "Biquad_SetCoefs", 0x1806434a0L, X, CO, null);
        fn(0x18030cd20L, "RoundToInt", 0x1804960e0L, X, CO, null);
        fn(0x180315ca0L, "Vec_AbsInPlace", 0x18049e8e0L, X, CO, null);
        fn(0x18031b6c0L, "Vec_MinInPlace", 0x1804a4de0L, X, CO, null);
        fn(0x1801f45a0L, "crt_powf", 0x1802b44f0L, X, CO, "SEP_MapFeedbackChannels calls it as powf(2, 31).");
        fn(0x1801f9230L, "crt_sinf", 0x1802d66c0L, X, CO, null);
        fn(0x1801fb020L, "crt_tanf", 0x1802d7f20L, X, CO, null);

        // --- data
        wstr("SOFTWARE\\Realtek\\SpkProtection", "ws_RegPath_SpkProtection", "speaker-protection registry key [data]");
        wstr("KSSTATE", "ws_KSSTATE", "SpkProtection\\KSSTATE: V/I stream state written by RTKVHD64 [data]");
        println("RtkIntApoLabels done");
    }
}
