//! Glue between `rtkampi` chip facts and `hda-bridge` I/O: the bus parameters
//! of one amp slave and its identification reads.

use anyhow::{Result, bail};
use hda_bridge::{AmpBus, Bridge, Error, Transport, Width};
use rtkampi::{AmpChip, ChipId};

/// One amp slave on the bridge.
#[derive(Debug, Clone, Copy)]
pub struct Amp {
    pub chip: &'static AmpChip,
    /// Bus parameters of normal register access.
    pub bus: AmpBus,
    /// Identification registers and the (differing) data width of their reads.
    id: Option<(ChipId, AmpBus)>,
}

impl Amp {
    /// # Errors
    /// The chip's register or data widths are not supported by the bridge.
    pub fn new(chip: &'static AmpChip, slave7: u16) -> Result<Self> {
        let width = |bytes| {
            Width::from_bytes(bytes)
                .ok_or_else(|| anyhow::anyhow!("{} has unsupported bridge widths", chip.name))
        };
        let addr = width(chip.addr_bytes)?;
        let bus = AmpBus {
            slave7,
            addr,
            data: width(chip.data_bytes)?,
        };
        let id = match chip.scan {
            Some(scan) => Some((
                scan.id,
                AmpBus {
                    data: width(scan.id.data_bytes)?,
                    ..bus
                },
            )),
            None => None,
        };
        Ok(Self { chip, bus, id })
    }

    /// Like [`Self::new`], but also requires known identification registers.
    ///
    /// # Errors
    /// Unsupported widths, or no known identification registers.
    pub fn with_id(chip: &'static AmpChip, slave7: u16) -> Result<Self> {
        let amp = Self::new(chip, slave7)?;
        if amp.id.is_none() {
            bail!("{} has no known identification registers", chip.name);
        }
        Ok(amp)
    }

    /// Reads the vendor register and, if it matches, the device register.
    /// `None` when the chip's identification registers are unknown.
    ///
    /// # Errors
    /// Busy timeout or transport failure.
    pub fn read_id<T: Transport>(
        &self,
        bridge: &mut Bridge<T>,
    ) -> Result<Option<(u32, Option<u32>)>, Error> {
        let Some((id, bus)) = &self.id else {
            return Ok(None);
        };
        let vendor = bridge.amp_read(bus, id.vendor_reg)?;
        let device = match id.device_reg {
            Some(reg) if vendor == u32::from(id.vendor) => Some(bridge.amp_read(bus, reg)?),
            _ => None,
        };
        Ok(Some((vendor, device)))
    }

    /// Whether `vendor` is what this chip's vendor register reads.
    #[must_use]
    pub fn is_expected(&self, vendor: u32) -> bool {
        self.id
            .is_some_and(|(id, _)| vendor == u32::from(id.vendor))
    }
}
