//! Only preset definitions are persistent. Player zero is local, the remaining
//! numbers select opponents in match order. House names never leave the match.
use super::{Effect, likes::LikeRule, valid_name};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub(in crate::app::cheat_panel) const MAX_PRESETS: usize = 32;
const SHARE_PREFIX: &str = "VERA20K-GIFT-1 ";
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
const MAX_FILE: u64 = 64 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::app::cheat_panel) struct Preset {
    pub gift: String,
    // An empty gift key belongs exclusively to the optional likes rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub likes: Option<LikeRule>,
    #[serde(default, skip_serializing_if = "Effect::is_units")]
    pub effect: Effect,
    pub unit: String,
    pub count: u16,
    pub player: usize,
    pub waypoint: Option<u32>,
}

impl Preset {
    pub fn valid(&self) -> bool {
        let trigger_ok = if let Some(likes) = self.likes {
            self.gift.is_empty() && likes.valid()
        } else {
            valid_name(&self.gift)
                && self.gift.trim() == self.gift
                && self
                    .gift
                    .strip_prefix('#')
                    .is_none_or(|n| n.parse::<u64>().is_ok_and(|v| v > 0 && v.to_string() == n))
        };
        trigger_ok
            && self.valid_reward()
            && self.player < 256
            && self
                .waypoint
                .is_none_or(|v| v < crate::map::waypoints::WAYPOINT_SLOT_COUNT)
    }

    pub fn code(&self) -> Option<String> {
        Some(format!(
            "{SHARE_PREFIX}{}",
            serde_json::to_string(self).ok()?
        ))
    }

    pub fn from_code(raw: &str) -> Option<Self> {
        if raw.len() > 2048 {
            return None;
        }
        let preset: Self = serde_json::from_str(raw.strip_prefix(SHARE_PREFIX)?).ok()?;
        preset.valid().then_some(preset)
    }
}

pub(super) fn starter_set() -> Vec<Preset> {
    [
        ("Rose", "E1", 5, 0),
        ("TikTok", "E2", 5, 1),
        ("Finger Heart", "HTNK", 2, 0),
        ("Lion", "ZEP", 3, 1),
    ]
    .into_iter()
    .map(|(gift, unit, count, player)| Preset {
        gift: gift.to_owned(),
        likes: None,
        unit: unit.to_owned(),
        effect: Effect::Units,
        count,
        player,
        // Waypoint numbers are map-specific and are not player indices.
        waypoint: None,
    })
    .collect()
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(super) fn load(path: &Path) -> Result<Vec<Preset>, ()> {
    use std::io::Read;
    let file = match crate::util::file_system::regular_file(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(starter_set()),
        Err(_) => return Err(()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(drop)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(());
    }
    let presets: Vec<Preset> = serde_json::from_slice(&bytes).map_err(drop)?;
    let mut unique = std::collections::HashSet::new();
    if presets.len() > MAX_PRESETS
        || !presets
            .iter()
            .all(|p| p.valid() && unique.insert(p.gift.to_lowercase()))
    {
        return Err(());
    }
    Ok(presets)
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub(super) fn load(_: &Path) -> Result<Vec<Preset>, ()> {
    Err(())
}

pub(super) fn save(path: &Path, presets: &[Preset]) -> Result<(), ()> {
    let bytes = serde_json::to_vec_pretty(presets).map_err(drop)?;
    crate::util::file_system::write_regular_atomic(path, &bytes).map_err(drop)
}
