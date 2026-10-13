// Labels the speaker-protection (SEP / APGG / DCResistance) path of the Realtek user-mode
// APO RltkAPOU642.dll: types, function names, signatures, globals and plate comments.
// Addresses assume the default image base 0x180000000. Contains no Realtek data, only
// addresses, names, offsets and our own descriptions. See audio/SPKPROT-R0.md.
// Run: copy to ~/ghidra_scripts and run ApoSpkProtLabels on RltkAPOU642.dll. Idempotent.
// Plate tags: [string-anchored] = a vendor string next to it supports the name, [code-only] =
// decompilation alone.
//@category RtkApo

import ghidra.app.cmd.function.ApplyFunctionSignatureCmd;
import ghidra.app.script.GhidraScript;
import ghidra.app.util.parser.FunctionSignatureParser;
import ghidra.program.model.address.Address;
import ghidra.program.model.data.*;
import ghidra.program.model.listing.Function;
import ghidra.program.model.symbol.SourceType;

public class ApoSpkProtLabels extends GhidraScript {
    private static final CategoryPath CAT = new CategoryPath("/SpkProt");
    private DataTypeManager dtm;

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
            try {
                FunctionDefinitionDataType d =
                    new FunctionSignatureParser(dtm, null).parse(f.getSignature(), sig);
                ApplyFunctionSignatureCmd cmd = new ApplyFunctionSignatureCmd(a, d, SourceType.USER_DEFINED);
                if (!cmd.applyTo(currentProgram)) {
                    println("signature failed for " + name + ": " + cmd.getStatusMsg());
                }
                f.setCallingConvention("__fastcall");
            } catch (Exception e) {
                println("signature parse failed for " + name + ": " + e.getMessage());
            }
        }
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
        return f;
    }

    /** Appends a line to a function's plate unless it is already there. */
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

    private void glob(long off, String name, DataType t, String cmt) throws Exception {
        Address a = toAddr(off);
        createLabel(a, name, true, SourceType.USER_DEFINED);
        if (t != null) {
            try {
                clearListing(a, a.add(t.getLength() - 1));
                createData(a, t);
            } catch (Exception e) {
                println("data failed at " + a + ": " + e.getMessage());
            }
        }
        if (cmt != null) {
            setEOLComment(a, cmt);
        }
    }

    /** Builds a struct of the given size; fields = {offset, type, name, comment}. */
    private StructureDataType struct(String name, int size, Object[][] fields) {
        StructureDataType s = new StructureDataType(CAT, name, size, dtm);
        for (Object[] f : fields) {
            int off = (Integer) f[0];
            DataType t = (DataType) f[1];
            s.replaceAtOffset(off, t, t.getLength(), (String) f[2], f.length > 3 ? (String) f[3] : null);
        }
        return s;
    }

    private DataType put(DataType t) {
        return dtm.addDataType(t, DataTypeConflictHandler.REPLACE_HANDLER);
    }

    public void run() throws Exception {
        dtm = currentProgram.getDataTypeManager();
        DataType F = FloatDataType.dataType;
        DataType I = IntegerDataType.dataType;
        DataType U = UnsignedIntegerDataType.dataType;
        DataType P = PointerDataType.dataType;

        DataType biquad = put(struct("Biquad", 0x28, new Object[][] {
            {0x00, P, "vtbl"},
            {0x08, F, "a1", "y += -a1*w1 (DF-II)"}, {0x0c, F, "a2"},
            {0x10, F, "b0"}, {0x14, F, "b1"}, {0x18, F, "b2"},
            {0x1c, F, "w1"}, {0x20, F, "w2"},
            {0x24, I, "shape", "-1 lowpass (b1=2b0,b2=b0), 1 b1=-2b0, 0 generic"}}));
        DataType onePole = put(struct("OnePole", 0x20, new Object[][] {
            {0x00, P, "vtbl"},
            {0x08, F, "a1", "-(1-alpha)"}, {0x0c, F, "b0"}, {0x10, F, "b1"},
            {0x14, F, "w1"}, {0x18, I, "shape"}}));
        DataType dcr = put(struct("DCResistance", 0xb0, new Object[][] {
            {0x00, P, "vtbl"},
            {0x10, new ArrayDataType(F, 12, 4), "vEnv", "|BP(BP(V))| lowpassed, 12-sample slot"},
            {0x40, new ArrayDataType(F, 12, 4), "iEnv", "|BP(BP(I))| lowpassed"},
            {0x70, I, "blockCount", "12-sample blocks since last update"},
            {0x74, I, "fill", "samples in current 12-sample slot"},
            {0x78, I, "blocksPerUpdate", "(fs/100*14)/32: 210 @48k"},
            {0x7c, F, "R", "latest V/I estimate, ohm (init 4.0)"},
            {0x80, new PointerDataType(biquad), "bpV1"}, {0x88, new PointerDataType(biquad), "bpV2"},
            {0x90, new PointerDataType(biquad), "bpI1"}, {0x98, new PointerDataType(biquad), "bpI2"},
            {0xa0, new PointerDataType(onePole), "lpV"}, {0xa8, new PointerDataType(onePole), "lpI"}}));
        DataType temp = put(struct("TemperatureEst", 0x18, new Object[][] {
            {0x00, P, "vtbl"}, {0x08, F, "alpha", "1/degC, default 0.00393"},
            {0x0c, F, "T0", "degC at R0"}, {0x10, F, "R0", "cold reference, ohm"}}));
        DataType spkParam = put(struct("SpkProtParam", 0xc0, new Object[][] {
            {0x00, I, "enable"}, {0x04, I, "excursionEnable"}, {0x08, I, "temperatureEnable"},
            {0x0c, I, "modelId", "0x2789/0x278a -> 46.875 Hz DCR band, else 17.578125 Hz"},
            {0x10, I, "algoMode", "DCR LPF shift: <50 -> 2^-13 @48k; also BTW pre-filter gate"},
            {0x14, I, "chParam14", "overwritten by host (int)"},
            {0x24, F, "xmax", "m"},
            {0x40, F, "reNominal", "ohm; R0 gate = [0.6,1.4]*reNominal"},
            {0x54, F, "releaseMs"},
            {0x5c, F, "vSenseGainDb", "V full scale = 10^(x/20) volts"},
            {0x60, F, "iSenseGainDb", "I full scale = 10^(x/20) amps"},
            {0x64, I, "excFlag64"}, {0x6c, F, "hpfHz", "BTW pre-filter, capped 150"},
            {0x84, F, "alphaTcr", "voice-coil temperature coefficient 1/degC"},
            {0x88, F, "iSenseTempCoef", "I scale = 1 + (Tamb - tRef)*coef"},
            {0x8c, F, "tRef", "degC"}}));
        DataType pilot = put(struct("SpkPilotCfg", 0x18, new Object[][] {
            {0x00, I, "pilotEnable", "1 = add 17.578125 Hz sine to every output channel"},
            {0x04, F, "pilotLevelDb", "dBFS"},
            {0x08, I, "xtalkEnable", "V->I crosstalk subtraction"},
            {0x0c, F, "xtalkCoef"}}));
        DataType rt = put(struct("SpkRuntimeCfg", 0x1c, new Object[][] {
            {0x00, I, "hold", "1 = freeze DCR/temperature (stream not RUN)"},
            {0x04, F, "storedR0", "ohm from registry"},
            {0x10, F, "ambientC", "25 default or codec sensor"}}));
        DataType status = put(struct("SpkProtStatus", 0x834, new Object[][] {
            {0x800, F, "excPrediction"}, {0x804, F, "excRmsPrediction"}, {0x808, F, "sepGainDb"},
            {0x80c, F, "R", "DCR estimate, ohm -> RSA0_R0_*"},
            {0x820, F, "tempPrediction"}, {0x824, F, "tempGainDb"}}));
        DataType apgg = put(struct("APGG", 0x9d8, new Object[][] {
            {0x00, P, "vtbl"}, {0x08, I, "fs"}, {0x0c, I, "block"},
            {0x10, P, "btwPreFilter"},
            {0x18, new PointerDataType(dcr), "dcr"}, {0x20, P, "excursion"},
            {0x28, new PointerDataType(temp), "temperature"}, {0x30, P, "gain"},
            {0x38, P, "gainTemperature"},
            {0x40, I, "hold"}, {0x44, F, "R", "latest DCR estimate"},
            {0x48, F, "T", "voice-coil temperature"}, {0x98, F, "iScale"},
            {0x9c, F, "xtalkCoef"},
            {0xb0, spkParam, "param"}, {0x170, pilot, "pilot"},
            {0x188, status, "status"}, {0x9bc, rt, "runtime"}}));
        put(struct("SepChannel", 0x940, new Object[][] {
            {0x000, spkParam, "param"}, {0x0c0, pilot, "pilot"},
            {0x0d8, status, "status"}, {0x90c, rt, "runtime"},
            {0x928, new PointerDataType(apgg), "apgg"}, {0x930, I, "fsOut"},
            {0x934, I, "viBlock"}, {0x938, F, "lastGain"}}));
        put(struct("SEP", 0x2c8, new Object[][] {
            {0x00, P, "vtbl"}, {0x08, I, "nOut"}, {0x0c, I, "fsOut"}, {0x10, I, "nSpk"},
            {0x14, I, "viRotation", "channel tag from first VI sample"},
            {0x18, I, "viDecim"}, {0x20, I, "outBlock"}, {0x24, I, "viBlock"},
            {0x34, new ArrayDataType(I, 4, 4), "pilotPhase"}, {0x44, I, "viDecimate"},
            {0x70, new ArrayDataType(P, 4, 8), "vBuf"}, {0x90, new ArrayDataType(P, 4, 8), "iBuf"},
            {0x250, new ArrayDataType(P, 4, 8), "ch"}}));

        // --- generic DSP helpers
        fn(0x180642f10L, "Biquad_New", null, "Allocates a DF-II biquad (tag 'ZPF6').");
        fn(0x1806434a0L, "Biquad_SetCoefs", "void Biquad_SetCoefs(Biquad *self, float a1, float a2, float b0, float b1, float b2)", null);
        fn(0x180642f60L, "Biquad_Process", "void Biquad_Process(Biquad *self, float *in, float *out, int n)", null);
        fn(0x180642c90L, "OnePole_New", null, "Allocates a first-order IIR (tag 'ZPF4').");
        fn(0x180642e80L, "OnePole_SetCoefs", "void OnePole_SetCoefs(OnePole *self, float a1, float b0, float b1)", null);
        fn(0x180642ce0L, "OnePole_Process", "void OnePole_Process(OnePole *self, float *in, float *out, int n)", null);
        fn(0x18049e8e0L, "Vec_AbsInPlace", "int Vec_AbsInPlace(float *buf, int n)", "Scalar |x| kernel, reached through g_pfnVecAbs.");
        fn(0x1804964a0L, "DbToLin", "float DbToLin(float db)", "exp(db*ln(10)/20)");
        fn(0x1804960e0L, "RoundToInt", "int RoundToInt(float x)", null);
        fn(0x1802d7f20L, "crt_tanf", null, null);
        fn(0x1802d66c0L, "crt_sinf", null, null);
        fn(0x1802b44f0L, "crt_powf", null, null);

        // --- DCResistance (RTTI DCResistance / DCResistanceAPI)
        fn(0x1805bab60L, "DCResistance_New", null, null);
        fn(0x1805bac10L, "DCResistance_AllocFilters", "int DCResistance_AllocFilters(DCResistance *self)", null);
        fn(0x1805bafc0L, "DCResistance_FreeFilters", "void DCResistance_FreeFilters(DCResistance *self)", null);
        fn(0x1805bacc0L, "DCResistance_Init", "int DCResistance_Init(DCResistance *self, int fs)",
           "fs must be 48000/24000/12000. Resets state, R=4.0, blocksPerUpdate=(fs/100*14)/32.");
        fn(0x1805bad50L, "DCResistance_Configure", "void DCResistance_Configure(DCResistance *self, int fs, int modelId, int algoMode)",
           "Band-pass f0 = 17.578125 Hz (46.875 Hz for model 0x2789/0x278a), Q = f0/2 (2 Hz BW), bilinear\n"
           + "with K=tan(pi f0/fs): b0=(K/Q)/d, b1=0, b2=-b0, a1=2(K^2-1)/d, a2=(1-K/Q+K^2)/d, d=1+K/Q+K^2.\n"
           + "Same coefs on V and I, two cascaded sections each. Envelope LPF alpha=2^-N, N=13 (algoMode<50)\n"
           + "else min(algoMode-46,23); N-1 at 24k, N-2 at 12k. y=alpha/2*(x+x1)+(1-alpha)*y1.");
        fn(0x1805ba830L, "DCResistance_Process", "float DCResistance_Process(DCResistance *self, float *v, float *i, int n)",
           "R0 estimator: env=LP(|BP(BP(x))|) for V and I; every blocksPerUpdate*12 samples (52.5 ms)\n"
           + "R = mean over the last 12 samples of vEnv/(iEnv+1e-10). Returns R (ohm).");
        fn(0x18028bf40L, "DCResistance_ScalarDtor", null, null);

        // --- Temperature
        fn(0x1805bb750L, "Temperature_New", null, "alpha=0.00393, T0=25, R0=4.0");
        fn(0x1805bb7f0L, "Temperature_Init", null, null);
        fn(0x1805bb830L, "Temperature_SetCoef", "void Temperature_SetCoef(TemperatureEst *self, float alpha, float T0)", null);
        fn(0x1805bb820L, "Temperature_SetR0", "void Temperature_SetR0(TemperatureEst *self, float R0)", null);
        fn(0x1805bb720L, "Temperature_FromR", "float Temperature_FromR(TemperatureEst *self, float R)",
           "T = T0 + (R/R0 - 1)/alpha");

        // --- APGG (per-speaker protection core: DCR + temperature + excursion + gain)
        fn(0x1805b9680L, "APGG_New", null, null);
        fn(0x1805b95a0L, "APGG_ctor", null, null);
        fn(0x1805b9640L, "APGG_dtor", null, null);
        fn(0x1805b9e30L, "APGG_CreateModules", "int APGG_CreateModules(APGG *self)", null);
        fn(0x1805b9ec0L, "APGG_Init", "int APGG_Init(APGG *self, int fs, int block, int gainArg)", null);
        fn(0x1805ba230L, "APGG_SetParams", "void APGG_SetParams(APGG *self, SpkProtParam *p)",
           "Copies SpkProtParam to +0xb0 and configures DCR(fs, modelId, algoMode), Temperature(alphaTcr,tRef), ...");
        fn(0x1805ba200L, "APGG_SetPilotCfg", "void APGG_SetPilotCfg(APGG *self, SpkPilotCfg *c)", null);
        fn(0x1805ba180L, "APGG_SetRuntimeCfg", "void APGG_SetRuntimeCfg(APGG *self, SpkRuntimeCfg *c)",
           "hold flag, stored R0 -> Temperature_SetR0, iScale=(ambient-tRef)*iSenseTempCoef+1");
        fn(0x1805b9820L, "APGG_Process", null,
           "I/=iScale; optional V->I crosstalk; if !hold: R=DCResistance_Process(V,I) -> +0x44 and status.R;\n"
           + "if temperatureEnable: T=Temperature_FromR(R); then excursion/gain stage.");
        fn(0x1805b9a70L, "APGG_ExcursionGain", null, null);
        fn(0x1805ba0a0L, "APGG_PowerEnvelope", null, null);
        fn(0x1805b9e10L, "APGG_GetStatus", "void APGG_GetStatus(APGG *self, SpkProtStatus *out)", null);
        fn(0x1805ba760L, "APGG_ReleaseCoef", null, null);
        fn(0x1805ba600L, "APGG_FreeModules", null, null);
        fn(0x1805ba6d0L, "APGG_FreeBuffers", null, null);

        // --- SEP (multi-speaker wrapper, RTTI SEP / SEPAPI)
        fn(0x1805b43b0L, "SEP_New", null, null);
        fn(0x1805b4270L, "SepChannel_New", null, "0x940-byte per-speaker block: param, pilot cfg, status, runtime cfg, APGG.");
        fn(0x1805b48c0L, "SepChannel_ResetApgg", null, null);
        fn(0x1805b4930L, "SepChannel_Init", null, null);
        fn(0x1805b49a0L, "SEP_Init", null,
           "nOut<=4, fsOut 48k/96k/192k, nSpk<=4, fsVI 12k..192k; VI optionally decimated to 12 kHz;\n"
           + "per-speaker APGG at fsVI with 1 ms blocks.");
        fn(0x1805b8630L, "SEP_Free", null, null);
        fn(0x1805b4820L, "SEP_IsEnabled", null, null);
        fn(0x1805b83c0L, "SEP_SetSpkParams", "void SEP_SetSpkParams(SEP *self, SpkProtParam *p, int ch)", null);
        fn(0x1805b82a0L, "SEP_SetPilotCfg", "void SEP_SetPilotCfg(SEP *self, SpkPilotCfg *c, int ch)",
           "Only writer of the pilot-tone enable; no parameter GUID in the APO dispatches here.");
        fn(0x1805b4880L, "SEP_GetStatus", "void SEP_GetStatus(SEP *self, SpkProtStatus *out, int ch)", null);
        fn(0x1805b8110L, "SEP_SetRuntimeCfg", "void SEP_SetRuntimeCfg(SEP *self, SpkRuntimeCfg *c, int ch)", null);
        fn(0x1805b8230L, "SEP_SetChParam14", null, null);
        fn(0x1805b8020L, "SEP_SetBandLimits", null, null);
        fn(0x1805b5580L, "SEP_ProcessInterleaved", null, null);
        fn(0x1805b58e0L, "SEP_ProcessPlanar", null, null);
        fn(0x1805b5db0L, "SEP_ProcessPlanarInOut", null, null);
        fn(0x1805b8950L, "SEP_MapFeedbackChannels", null,
           "Builds V/I channel pointers for the interleaved feedback (2*nSpk ch). For several models the\n"
           + "rotation comes from bits 8..10 of the first sample as 32-bit int. 0x3369, 2 spk: slot (4-r)&3=I0,\n"
           + "(5-r)&3=I1, (6-r)&3=V0, (7-r)&3=V1.");
        fn(0x1805b6d90L, "SEP_ProcessBlock", null,
           "Per 1 ms: V*=DbToLin(vSenseGainDb), I*=DbToLin(iSenseGainDb); APGG_Process per speaker; apply gains;\n"
           + "if ch0.pilot.pilotEnable: out += DbToLin(pilotLevelDb)*sin(2*pi*17.578125*n/fs); clip to +-1.");
        fn(0x1805b74b0L, "SEP_ProcessBlockV2", null, null);
        fn(0x1805b6360L, "SEP_ProcessBlockPlanar", null, null);

        // --- host side
        fn(0x180094bc0L, "SpkProt_LoadSpeakerParams", null,
           "Reads per-speaker 0xac-byte SpkProtParam blobs (VT_BLOB property keys) into obj+0x62d0 and pushes\n"
           + "them to the SEP through the RTKAPOAPI wrapper.");
        fn(0x180053180L, "Hda_ReadProcCoef", "ushort Hda_ReadProcCoef(int *dev, int nid, uint index)",
           "HDA verbs 0x5xxxx (coef index) + 0xCxxxx (get coef) via IOCTL_KS_PROPERTY.");
        fn(0x1800531d0L, "Hda_OpenVerbDevice", null, null);
        fn(0x180508c10L, "RtkFx_SetParamByGuid", null, null);

        // --- globals
        glob(0x1808144e8L, "kSpkPilotFreqHz", F, "17.578125 Hz pilot / DCR band");
        glob(0x180814548L, "kSpkPilotFreqHzAlt", F, "46.875 Hz (model 0x2789/0x278a)");
        glob(0x180772ee4L, "kDcrEps", F, "1e-10");
        glob(0x180779cc0L, "kDcrSlots", F, "12.0");
        glob(0x1806b7630L, "kR0GateLo", F, "0.6 x reNominal");
        glob(0x1806b7634L, "kR0GateHi", F, "1.4 x reNominal");
        glob(0x1809a2c68L, "g_pfnVecAbs", P, null);
        glob(0x181373ec0L, "g_SepPilotCfgDefault", pilot, "pilot disabled by default");
        glob(0x181373ee0L, "g_SepSpkParamDefault", spkParam, null);
        glob(0x181373fa0L, "g_SepStatusDefault", null, null);

        // --- GainTemperature (temperature gain law, SPKPROT-R0.md §6.1-6.3)
        final String S6 = "SPKPROT-R0.md §6";
        fn(0x1805bc7c0L, "GainTemperature_New", null,
           "Allocates the 0x38-byte temperature gain stage (tag '0TNG'), one per speaker at APGG+0x38.\n"
           + "[code-only] " + S6 + ".1");
        fn(0x1805bc840L, "GainTemperature_Init", null,
           "fs in {48k, 24k, 12k} (VI rate); gain state g (+0x0c) = 1.0. [code-only] " + S6 + ".1");
        fn(0x1805bc870L, "GainTemperature_Configure", null,
           "From APGG_SetParams: T_limit/T_warn/T_release (+0x18/+0x1c/+0x20), attack/release ms (+0x24..+0x2c),\n"
           + "gMin = 10^(-maxAttenDb/20) (record 0x58). [code-only] " + S6 + ".1-6.2");
        fn(0x1805bc0e0L, "GainTemperature_Process", null,
           "(margin, T, gainOut[], n) per 1 ms block: T>=limit+margin or NaN freeze; >=limit fast attack;\n"
           + ">=warn slow attack; >release hold; else release; step 0.375 dB. [code-only] " + S6 + ".3");
        fn(0x1805bc940L, "GainTemperature_Coef", null, "c = 1 / (fs * ms * 0.001). [code-only] " + S6 + ".1");
        fn(0x1804a4de0L, "Vec_MinInPlace", null,
           "b[i] = min(a[i], b[i]); reached through g_pfnVecMin, links speaker gains. [code-only] " + S6 + ".4");
        fn(0x1804964d0L, "LinToDb", null, "20*log10(x) (status.tempGainDb). [code-only] " + S6 + ".4");
        glob(0x18141d708L, "vtbl_GainTemperature", null, "SPKPROT-R0.md §6.1");
        glob(0x18077a42cL, "kTempGainStep", F, "10^(0.375/20) = 1.0441, hard-coded step (SPKPROT-R0.md §6.2)");
        glob(0x1809a2e18L, "g_pfnVecMin", P, "-> Vec_MinInPlace");
        glob(0x1806bc2d0L, "PKEY_SpkProt_BlobA", null, "endpoint property, RTSPKPT blob A (+0x2160), RTKAPOAPI vtbl 0xcb0/0xcb8");
        glob(0x1806bc2e8L, "PKEY_SpkProt_BlobB", null, "endpoint property, RTSPKPT blob B (+0x217c), vtbl 0xcc0..0xcd0");

        // --- notes on functions labelled above (offsets from SPKPROT-R0.md §6)
        note(0x1805ba230L, "Record 0x58 (int) = max attenuation dB (cvtdq2ps @0x1805ba417); GainTemperature_Configure at\n"
             + "0x1805ba4c7. [code-only] " + S6 + ".2");
        note(0x1805b9820L, "Calls GainTemperature_Process @0x1805b9922 (margin from APGG+0x140). [code-only] " + S6 + ".1");
        note(0x1805b6d90L, "Gain link: SEP+0xb0[i] exc gain, SEP+0xd0[i] temp gain, min over speakers via g_pfnVecMin;\n"
             + "record 0x48 band split (0 on MS-16V5). [code-only] " + S6 + ".4");

        // --- host side, names from earlier sessions (plates kept when present)
        fnKeep(0x1800708e0L, "SpkProt_LoadR0Config",
           "Loads stored R0 (RSA0/1_R0_L/R for modelId > 0x3318, else R0_*_MSB/LSB), gate [0.6,1.4]*reNominal,\n"
           + "SaveCurrentR0 (+0x6250), ClearR0 (+0x6254). [string-anchored] SPKPROT-R0.md §3");
        fnKeep(0x18006b930L, "SpkProt_PublishR0AndState",
           "R0 calibration window + KSSTATE poll + diagnostics, once per process call. [string-anchored] SPKPROT-R0.md §3");

        // --- plate on the already-labelled publisher
        Function pub = getFunctionAt(toAddr(0x18006b930L));
        if (pub != null) {
            String c = pub.getComment();
            String add = "\nCalibration window: when (R0_L==0 && ClearR0==0) || SaveCurrentR0==1, for the first 302\n"
                + "calls (+0x62bc counter) each call reads SEP status.R per speaker, gates it to [0.6,1.4]*reNominal\n"
                + "(else 0) and writes floor(2^24/R). Every 100 calls: KSSTATE (registry) ==3 && prop+0x3ad4==1\n"
                + "-> runtime cfg hold=0, R0=stored; else hold=1.";
            if (c == null || !c.contains("Calibration window")) {
                pub.setComment((c == null ? "" : c) + add);
            }
        }
        // ---------------- 2026-10-13 corroboration pass (regmap/RT1316-RE-CORROBORATION.md)
        note(0x1805b8950L, "Tag order corroborates the measured RT1316 V/I stream: model 0x3369 reads the tag from\n"
            + "sample bits 10:8; r = 0 -> tag 0 = I left, 1 = I right, 2 = V left, 3 = V right. Same code in the live\n"
            + "APO RtkIntU642 @1803cb600 (RtkIntApoLabels.java). [code-only] RT1316-RE-CORROBORATION.md §1");
        note(0x1805b6d90L, "V/I scaling uses SpkProtParam vSenseGainDb (+0x5c) / iSenseGainDb (+0x60); MSI_131E blob\n"
            + "values 23.6 / 19.4 dB match the measured full scale. [code-only + data] RT1316-RE-CORROBORATION.md §1");
        glob(0x1806b6e58L, "ws_RegPath_SpkProtection", null, "L\"SOFTWARE\\Realtek\\SpkProtection\" [data]");
        glob(0x1806b6768L, "ws_KSSTATE", null, "SpkProtection\\KSSTATE, V/I stream state from RTKVHD64 [data]");
        glob(0x1806b65a8L, "ws_RSA0_R0_L", null, "per-unit R0 (Q24 reciprocal) of amp 0 left [data]");
        println("ApoSpkProtLabels done");
    }
}
