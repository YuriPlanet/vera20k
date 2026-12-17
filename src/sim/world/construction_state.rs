//! State that `world::world_spawn::construction` owns.

use crate::rules::object_type::ObjectType;

fn default_true() -> bool {
    true
}

/// `Crushable=` and `DeployedCrushable=`, copied when the object is built for
/// the crush passes (natively read through the type pointer). Only the
/// shared type projection writes them.
///
/// Nothing reads the `DeployedCrushable=` copy: the deploy completion
/// re-reads the type's key (`0x00520B3B`, `0x00520B9A`) and stamps the
/// object's crush immunity byte instead. The copy stays because saves carry
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CrushableFacts {
    /// `Crushable=`: a crusher may crush the object.
    crushable: bool,
    /// `DeployedCrushable=`: a deployed infantryman stays crushable by a
    /// regular crusher; `no` (low-silhouette infantry) blocks it. Unread
    /// (see the type doc).
    #[serde(default = "default_true")]
    deployed_crushable: bool,
}

impl Default for CrushableFacts {
    /// The object before the stamp: not crushable, crushable when deployed.
    fn default() -> Self {
        Self {
            crushable: false,
            deployed_crushable: true,
        }
    }
}

impl CrushableFacts {
    /// Copy the type's facts.
    pub fn stamp(obj: &ObjectType) -> Self {
        Self {
            crushable: obj.crushable,
            deployed_crushable: obj.deployed_crushable,
        }
    }

    /// `Crushable=`.
    pub const fn crushable(self) -> bool {
        self.crushable
    }

    /// Install a fixture's `Crushable=`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_crushable_for_test(&mut self, value: bool) {
        self.crushable = value;
    }
}
