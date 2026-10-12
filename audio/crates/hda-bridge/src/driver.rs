//! Detects a kernel driver bound to an amp on the bridge.
//!
//! The in-kernel `snd_hda_scodec_rt1316` drives the same I2C master under the
//! kernel's `coef_mutex`, which hwdep does not take; see "Concurrency" in
//! `audio/RTKAMPI-PROTOCOL.md`.

use std::io;
use std::path::{Path, PathBuf};

/// Where the kernel lists auxiliary-bus devices.
pub const AUXILIARY_DEVICES: &str = "/sys/bus/auxiliary/devices";

/// Prefix of the amp auxiliary devices the codec library registers.
const AMP_AUXDEV_PREFIX: &str = "snd_hda_codec_realtek_lib.";

/// An amp auxiliary device with a kernel driver bound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundAmp {
    /// Auxiliary device name, e.g. `snd_hda_codec_realtek_lib.rt1316-hda.1`.
    pub device: String,
    /// Bound driver's name (file name of the `driver` symlink target).
    pub driver: String,
}

/// Amp auxiliary devices under `root` that have a driver bound, sorted by name.
///
/// A missing `root` (no auxiliary bus) means nothing is bound.
///
/// # Errors
/// `root` exists but cannot be read.
pub fn bound_amps(root: &Path) -> io::Result<Vec<BoundAmp>> {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut bound = Vec::new();
    for entry in entries.flatten() {
        let device = entry.file_name().to_string_lossy().into_owned();
        if !device.starts_with(AMP_AUXDEV_PREFIX) {
            continue;
        }
        let Ok(target) = std::fs::read_link(entry.path().join("driver")) else {
            continue;
        };
        let driver = target.file_name().map_or_else(
            || target.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        bound.push(BoundAmp { device, driver });
    }
    bound.sort_by(|a, b| a.device.cmp(&b.device));
    Ok(bound)
}

/// [`bound_amps`] on the real sysfs.
///
/// # Errors
/// See [`bound_amps`].
pub fn bound_amps_sysfs() -> io::Result<Vec<BoundAmp>> {
    bound_amps(&PathBuf::from(AUXILIARY_DEVICES))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hda-bridge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_root_is_unbound() {
        assert!(
            bound_amps(Path::new("/nonexistent/auxiliary"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn reports_only_bound_amp_devices() {
        let root = scratch("bound");
        let bound = root.join("snd_hda_codec_realtek_lib.rt1316-hda.1");
        std::fs::create_dir_all(&bound).unwrap();
        symlink(
            "../../../bus/auxiliary/drivers/snd_hda_scodec_rt1316.rt1316-hda",
            bound.join("driver"),
        )
        .unwrap();
        std::fs::create_dir_all(root.join("snd_hda_codec_realtek_lib.rt1316-hda.2")).unwrap();
        let other = root.join("other_lib.foo.0");
        std::fs::create_dir_all(&other).unwrap();
        symlink("drv", other.join("driver")).unwrap();
        assert_eq!(
            bound_amps(&root).unwrap(),
            [BoundAmp {
                device: "snd_hda_codec_realtek_lib.rt1316-hda.1".into(),
                driver: "snd_hda_scodec_rt1316.rt1316-hda".into(),
            }]
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
