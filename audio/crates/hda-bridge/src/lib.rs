//! Realtek HDA codec I2C bridge: the vendor-COEF mailbox (NID 0x20) through
//! which the codec's internal I2C master reaches hidden smart amps. Protocol in
//! `audio/RTKAMPI-PROTOCOL.md`.

pub mod bridge;
pub mod codec;
pub mod driver;
pub mod layout;
#[cfg(any(test, feature = "testutil"))]
pub mod testing;
pub mod transport;
pub mod txn;
pub mod verb;

pub use bridge::{AmpBus, Bridge, CoefDiff, Error, Guarded, Snapshot};
pub use codec::{CodecId, identify, parse_proc_codec};
pub use driver::{BoundAmp, bound_amps, bound_amps_sysfs};
pub use layout::{BridgeLayout, Clock, Coefs, Ctrl, CtrlBits, Status, Width};
pub use transport::{Hwdep, Mock, Transport};
pub use txn::{Decoded, Decoder, Encoder, RegHiPolicy, Transaction};
pub use verb::Verb;
