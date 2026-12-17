//! State that `world::selection_voice` owns.

/// Techno `+0x4F8`: the next ordinary VoiceDeploy attempt is silenced. The
/// constructor clears it (`0x006F30FA`). A SlaveManager relocation sets it
/// ([`Self::suppress`], `0x006B01C4`) before the refinery's undeploy voice,
/// and the common `TechnoClass::VoiceDeploy @ 0x00708E00` clears it after
/// its attempt ([`Self::clear`], `0x00708E6A`/`0x00708EA0`), even when the
/// type has no voice. The Building resource-Archive voice (`0x00459C20`)
/// bypasses both the test and the clear. This control history is distinct
/// from the audio pending line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct DeployVoiceSuppression(bool);

impl DeployVoiceSuppression {
    /// Whether the next VoiceDeploy is silenced.
    pub const fn get(self) -> bool {
        self.0
    }

    /// The SlaveManager relocation's store (`0x006B01C4`).
    pub fn suppress(&mut self) {
        self.0 = true;
    }

    /// VoiceDeploy's clear after its attempt (`0x00708E6A`, `0x00708EA0`).
    pub fn clear(&mut self) {
        self.0 = false;
    }
}
