//! Verb transports: the kernel hwdep device (`/dev/snd/hwCxDy`) and a mock.

use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::path::Path;

use crate::verb::Verb;

pub trait Transport {
    /// Sends one verb and returns the codec response (0 for set-verbs).
    ///
    /// # Errors
    /// I/O errors from the underlying device.
    fn exec(&mut self, verb: Verb) -> io::Result<u32>;
}

/// `struct hda_verb_ioctl` from `include/uapi/sound/hda_hwdep.h`.
#[repr(C)]
#[derive(Debug, Default)]
struct HdaVerbIoctl {
    verb: u32,
    res: u32,
}

mod ioctl {
    nix::ioctl_readwrite!(verb_write, b'H', 0x11, super::HdaVerbIoctl);
}

/// HDA codec hwdep node; needs read/write access (group `audio`).
#[derive(Debug)]
pub struct Hwdep {
    file: File,
}

impl Hwdep {
    /// Every codec listed in `/proc/asound`: its hwdep node and vendor/device ID.
    ///
    /// # Errors
    /// `/proc/asound` unreadable.
    pub fn discover() -> io::Result<Vec<(std::path::PathBuf, u32)>> {
        let mut found = Vec::new();
        for card in std::fs::read_dir("/proc/asound")?.flatten() {
            let name = card.file_name();
            let Some(card_no) = name.to_str().and_then(|n| n.strip_prefix("card")) else {
                continue;
            };
            for codec in std::fs::read_dir(card.path())
                .into_iter()
                .flatten()
                .flatten()
            {
                let name = codec.file_name();
                let Some(addr) = name.to_str().and_then(|n| n.strip_prefix("codec#")) else {
                    continue;
                };
                let text = std::fs::read_to_string(codec.path()).unwrap_or_default();
                if let Some(id) = crate::codec::parse_proc_codec(&text) {
                    found.push((format!("/dev/snd/hwC{card_no}D{addr}").into(), id));
                }
            }
        }
        found.sort();
        Ok(found)
    }

    /// # Errors
    /// Fails if the device cannot be opened read-write.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = File::options().read(true).write(true).open(path)?;
        Ok(Self { file })
    }
}

impl Transport for Hwdep {
    fn exec(&mut self, verb: Verb) -> io::Result<u32> {
        let mut arg = HdaVerbIoctl {
            verb: verb.hwdep_word(),
            res: 0,
        };
        // SAFETY: `arg` matches the kernel's struct layout and lives across the call.
        #[expect(unsafe_code, reason = "hwdep verb ioctl")]
        unsafe { ioctl::verb_write(self.file.as_raw_fd(), &raw mut arg) }
            .map_err(io::Error::from)?;
        Ok(arg.res)
    }
}

/// Records every verb and answers from a closure; for tests and dry runs.
pub struct Mock<F: FnMut(Verb) -> u32> {
    pub log: Vec<Verb>,
    respond: F,
}

impl<F: FnMut(Verb) -> u32> Mock<F> {
    pub const fn new(respond: F) -> Self {
        Self {
            log: Vec::new(),
            respond,
        }
    }
}

impl<F: FnMut(Verb) -> u32> std::fmt::Debug for Mock<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mock")
            .field("log", &self.log.len())
            .finish_non_exhaustive()
    }
}

impl<F: FnMut(Verb) -> u32> Transport for Mock<F> {
    fn exec(&mut self, verb: Verb) -> io::Result<u32> {
        self.log.push(verb);
        Ok((self.respond)(verb))
    }
}
