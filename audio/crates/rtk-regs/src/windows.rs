//! The Windows-side protocol around the amplifier: registry values, IOCTLs and properties.
//!
//! The driver (RTKVHD64.sys), the APO (RltkAPOU642.dll, in audiodg.exe) and the service exchange
//! these. Linux does not speak this protocol; it is documented so Windows state can be read
//! (e.g. from an offline hive) and so the R0 encodings stay in one place.
//!
//! `%x` in a name is the amp index (`RSA0`, `RSA1`), `%ws` the channel (`L`, `R`).

use crate::Sources;
use crate::s::{D, I, M, T, X};

/// Who writes a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Writer {
    /// The kernel driver.
    Driver,
    /// The speaker-protection APO in audiodg.exe.
    Apo,
    /// Driver and APO.
    Both,
    /// Set by an administrator or vendor tool; read by the driver.
    Config,
}

/// How a value is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// DWORD `floor(2^24 / R)`: speaker DC resistance as a Q24 reciprocal.
    R0Q24Reciprocal,
    /// DWORD ohm x 10.
    OhmX10,
    /// DWORD, raw register value or count.
    Raw,
    /// DWORD flag (0/1).
    Flag,
    /// DWORD, a KS stream state (0 stop, 3 run).
    KsState,
    /// String.
    Text,
}

/// A registry value.
#[derive(Debug, Clone, Copy)]
pub struct RegistryValue {
    pub name: &'static str,
    /// `SpkProtection` = `HKLM\SOFTWARE\Realtek\SpkProtection`; `RTKAMPInfo` =
    /// `...\Services\Realtek\Audio\RTKAMPInfo`; `Settings` = the class driver key's
    /// `Settings\Drv*_DevType_*` subkey.
    pub key: &'static str,
    pub writer: Writer,
    pub encoding: Encoding,
    pub doc: &'static str,
    pub src: Sources,
}

/// Converts an `R0Q24Reciprocal` DWORD to ohms.
#[must_use]
pub fn r0_ohm(q24: u32) -> Option<f64> {
    (q24 != 0).then(|| f64::from(1u32 << 24) / f64::from(q24))
}

/// Converts ohms to the `R0Q24Reciprocal` encoding.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "R0 of a speaker is a few ohms; the result fits"
)]
pub fn r0_q24(ohm: f64) -> u32 {
    (f64::from(1u32 << 24) / ohm).floor() as u32
}

/// The values, by key.
#[rustfmt::skip]
pub static REGISTRY: &[RegistryValue] = &[
    RegistryValue {
        name: "RSA%x_R0_%ws",
        key: "SpkProtection",
        writer: Writer::Both,
        encoding: Encoding::R0Q24Reciprocal,
        doc: "Calibrated speaker resistance. With none stored, the APO measures it in a ~3 s burst after a stream opens (writes 0x400000 = 4.0 ohm, then 0, then converging values) and stops writing once it locks. Also mirrored to the Settings key.",
        src: M.with(T).with(D),
    },
    RegistryValue {
        name: "KSSTATE",
        key: "SpkProtection",
        writer: Writer::Driver,
        encoding: Encoding::KsState,
        doc: "V/I capture stream state, published by the driver at V/I start (3) and stop (0).",
        src: M.with(T).with(D),
    },
    RegistryValue {
        name: "EnableSpkProtection",
        key: "SpkProtection",
        writer: Writer::Driver,
        encoding: Encoding::Flag,
        doc: "Protection active; seen flipping 0 -> 1 some 46 s into a stream in one session and staying 0 in another.",
        src: M.with(D),
    },
    RegistryValue {
        name: "DrvTEST",
        key: "SpkProtection",
        writer: Writer::Driver,
        encoding: Encoding::Raw,
        doc: "Changes every boot; not a timestamp. Meaning unknown.",
        src: M,
    },
    RegistryValue {
        name: "RSA%x_R0_%ws_ohmX10",
        key: "RTKAMPInfo",
        writer: Writer::Driver,
        encoding: Encoding::OhmX10,
        doc: "2^24 * 10 / R0 (script and RT1011 paths).",
        src: D.with(X),
    },
    RegistryValue {
        name: "RSA%x_R0_%ws_LowerLimitOhm / _UpperLimitOhm",
        key: "RTKAMPInfo",
        writer: Writer::Driver,
        encoding: Encoding::OhmX10,
        doc: "R0 gate from the AMP_EXTRAINFO event's op-0x80 record (default 25..55 = 2.5..5.5 ohm).",
        src: D.with(X),
    },
    RegistryValue {
        name: "RSA%x_R0_%ws_VBatteryVoltage / _ClockDetect / _T0 / _OCP / _OCP_Value",
        key: "RTKAMPInfo",
        writer: Writer::Driver,
        encoding: Encoding::Raw,
        doc: "Register reads logged by RTKAMPI ops 0xc / 0xd / 0x13 / 0x15 (R0 paths of amp types 0x1011/0x1308; not used by RT1316 scripts).",
        src: D.with(X),
    },
    RegistryValue {
        name: "RSA%x_R0_%ws_SlaveAddress / RSA%x_AmpType / Count_DrvScannedAmps",
        key: "RTKAMPInfo",
        writer: Writer::Driver,
        encoding: Encoding::Raw,
        doc: "Amp scan results (slave7, script header amp type, counts).",
        src: D.with(X),
    },
    RegistryValue {
        name: "RTKAMP_CurrentMode",
        key: "Settings",
        writer: Writer::Driver,
        encoding: Encoding::Text,
        doc: "\"Basic\" or \"Advance\" (Advance only once an R0 is stored).",
        src: M.with(D),
    },
    RegistryValue {
        name: "SaveCurrentR0 / ClearR0 / R0_FROM_WMI / KR0BYDAT / R0_ForceKOneTime",
        key: "SpkProtection / RTKAMPInfo",
        writer: Writer::Config,
        encoding: Encoding::Flag,
        doc: "Calibration control: save the live R0, clear it, take R0 from WMI, calibrate by DAT script, force one calibration.",
        src: D.with(X),
    },
    RegistryValue {
        name: "Check_R0%wsohmx10 / R0_%ws_MSB / R0_%ws_LSB (Cur_ prefixed variants)",
        key: "SpkProtection",
        writer: Writer::Both,
        encoding: Encoding::Raw,
        doc: "R0 split for the Intel SST path (high/low 16 bits, ohm x 10). Not used on MS-16V5.",
        src: D.with(X).with(I),
    },
];

/// Vendor device IOCTLs (name table in RTKVHD64.sys).
#[rustfmt::skip]
pub static IOCTLS: &[(u32, &str, Sources)] = &[
    (0x0022_044c, "IOCTL_AMP_SET_CHANNEL_MAPPING", D.with(X)),
    (0x0022_0450, "IOCTL_AMP_SET_SPEAKER_MUTE", D.with(X)),
    (0x0022_0480, "IOCTL_AMP_HANDLE_INTERRUPT", D.with(X)),
];

/// Vendor KS property names used between the service and the driver (calibration bookkeeping,
/// not part of the V/I data path; VI-SENSE §8).
#[rustfmt::skip]
pub static KS_PROPERTIES: &[(&str, Sources)] = &[
    ("PROPERTY_CUSTOMIZED_RTKAMP_PARAMS", D),
    ("PROPERTY_CUSTOMIZED_RTKAMP_STATE", D),
    ("PROPERTY_CUSTOMIZED_SwitchOffloadSpk", D),
    ("PROPERTY_CUSTOMIZED_BGInformR0CalFinish", D.with(X)),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r0_round_trip() {
        // Windows calibration values (FINDINGS-3): 0x387818 = 4.533 ohm.
        let ohm = r0_ohm(0x0038_7818).expect("non-zero");
        assert!((ohm - 4.533).abs() < 1e-3, "{ohm}");
        assert_eq!(r0_q24(4.0), 0x0040_0000);
        assert_eq!(r0_ohm(0), None);
    }
}
