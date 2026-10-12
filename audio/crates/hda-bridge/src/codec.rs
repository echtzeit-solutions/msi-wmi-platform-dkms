//! Codec identification with get-verbs only (no state changes).

use std::io;

use serde::Serialize;

use crate::transport::Transport;
use crate::verb::Verb;

const GET_PARAMETER: u16 = 0xf00;
const PARAM_VENDOR_ID: u16 = 0x00;
const GET_SUBSYSTEM_ID: u16 = 0xf20;
/// Audio function group node on Realtek codecs.
const AFG_NID: u8 = 0x01;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CodecId {
    /// `vendor << 16 | device`, e.g. `0x10ec_0274`.
    pub vendor_device: u32,
    /// Subsystem ID of the audio function group, e.g. `0x1462_131e`.
    pub subsystem: u32,
}

/// Vendor/device ID from a `/proc/asound/cardN/codec#M` file.
#[must_use]
pub fn parse_proc_codec(text: &str) -> Option<u32> {
    text.lines()
        .find_map(|l| l.strip_prefix("Vendor Id: 0x"))
        .and_then(|h| u32::from_str_radix(h.trim(), 16).ok())
}

/// Reads the vendor/device and subsystem IDs.
///
/// # Errors
/// Transport failures.
pub fn identify(transport: &mut impl Transport) -> io::Result<CodecId> {
    Ok(CodecId {
        vendor_device: transport.exec(Verb::new(0, GET_PARAMETER, PARAM_VENDOR_ID))?,
        subsystem: transport.exec(Verb::new(AFG_NID, GET_SUBSYSTEM_ID, 0))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::Mock;

    #[test]
    fn parses_proc_codec() {
        let text =
            "Codec: Realtek ALC274\nAddress: 0\nVendor Id: 0x10ec0274\nSubsystem Id: 0x1462131e\n";
        assert_eq!(parse_proc_codec(text), Some(0x10ec_0274));
        assert_eq!(parse_proc_codec("Codec: x\n"), None);
    }

    #[test]
    fn identifies_with_get_verbs() {
        let mut t = Mock::new(|v: Verb| match (v.nid, v.cmd >> 8) {
            (0, 0xf00) => 0x10ec_0274,
            (1, 0xf20) => 0x1462_131e,
            _ => 0,
        });
        let id = identify(&mut t).unwrap();
        assert_eq!(
            id,
            CodecId {
                vendor_device: 0x10ec_0274,
                subsystem: 0x1462_131e
            }
        );
        assert!(t.log.iter().all(|v| v.cmd >> 8 >= 0xf00), "only get-verbs");
    }
}
