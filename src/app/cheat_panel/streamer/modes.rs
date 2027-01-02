//! Ready-to-play rule sets and the viewer-facing descriptions they generate.
//! A pack never replaces the streamer's saved editor rows.
use super::{CheatPanelData, Preset, SpawnCatalogEntry, SpawnFilter, Streamer, valid_name};
use crate::i18n::{tr, tr_fill};
use crate::util::time::{Duration, Instant};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Reinforcements,
    Audience,
    Chaos,
    Custom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Play,
    Editor,
    Activity,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    #[default]
    Units,
    Credits,
    IronCurtain,
    Storm,
    Nuke,
}

impl Effect {
    pub fn is_units(&self) -> bool {
        *self == Self::Units
    }

    pub fn label(self) -> String {
        tr(match self {
            Self::Units => "VERA:StreamUnits",
            Self::Credits => "VERA:StreamCredits",
            Self::IronCurtain => "VERA:StreamShield",
            Self::Storm => "VERA:StreamStorm",
            Self::Nuke => "VERA:StreamNuke",
        })
    }
}

impl Mode {
    /// Stable names in the local settings, independent of the UI language.
    pub fn settings_name(self) -> &'static str {
        match self {
            Self::Reinforcements => "Reinforcements",
            Self::Audience => "AudienceWar",
            Self::Chaos => "TotalChaos",
            Self::Custom => "Custom",
        }
    }

    pub const ALL: [Self; 4] = [
        Self::Reinforcements,
        Self::Audience,
        Self::Chaos,
        Self::Custom,
    ];

    pub fn title(self) -> String {
        tr(match self {
            Self::Reinforcements => "VERA:StreamReinforce",
            Self::Audience => "VERA:StreamWar",
            Self::Chaos => "VERA:StreamChaos",
            Self::Custom => "VERA:StreamCustom",
        })
    }

    pub fn description(self) -> String {
        tr(match self {
            Self::Reinforcements => "VERA:StreamHelpHost",
            Self::Audience => "VERA:StreamHelpWar",
            Self::Chaos => "VERA:StreamHelpChaos",
            Self::Custom => "VERA:StreamHelpCustom",
        })
    }

    pub(super) fn rules(self) -> Vec<Preset> {
        use Effect::*;
        // The first gift is a small, repeatable drop. Large impacts are
        // singles, irrespective of a streak. Both audience teams use the same pack.
        let entries: &[(&str, Effect, &str, u16, usize)] = match self {
            Self::Reinforcements => &[
                ("Rose", Units, "E1", 2, 0),
                ("TikTok", Units, "E2", 3, 0),
                ("Finger Heart", Units, "HTNK", 1, 0),
                ("Lion", Units, "ZEP", 2, 0),
            ],
            Self::Audience => &[
                ("Rose", Units, "E1", 2, 0),
                ("TikTok", Units, "E2", 3, 0),
                ("Finger Heart", Units, "HTNK", 1, 0),
                ("Lion", Units, "APOC", 2, 0),
            ],
            Self::Chaos => &[
                ("Rose", Credits, "", 250, 0),
                ("TikTok", Units, "HTNK", 1, 1),
                ("Finger Heart", IronCurtain, "", 1, 0),
                ("Galaxy", Nuke, "", 1, 1),
                ("Lion", Storm, "", 1, 0),
            ],
            Self::Custom => &[],
        };
        entries
            .iter()
            .map(|&(gift, effect, unit, count, player)| Preset {
                gift: gift.into(),
                likes: None,
                effect,
                unit: unit.into(),
                count,
                player,
                waypoint: None,
            })
            .collect()
    }
}

impl Preset {
    pub fn result_label(&self, catalog: &[SpawnCatalogEntry]) -> String {
        match self.effect {
            Effect::Units => {
                let name = catalog
                    .iter()
                    .find(|e| e.id.eq_ignore_ascii_case(&self.unit))
                    .map_or(self.unit.as_str(), |e| e.display_name.as_str());
                format!("{}x {name}", self.count)
            }
            Effect::Credits => format!("+{} {}", self.count, self.effect.label()),
            _ => self.effect.label(),
        }
    }

    pub fn valid_reward(&self) -> bool {
        match self.effect {
            Effect::Units => {
                valid_name(&self.unit)
                    && self.unit.trim() == self.unit
                    && (1..=super::MAX_UNITS).contains(&self.count)
            }
            Effect::Credits => {
                self.unit.is_empty() && (1..=5000).contains(&self.count) && self.waypoint.is_none()
            }
            _ => self.unit.is_empty() && self.count == 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app::cheat_panel) struct GuideLine {
    pub gift: String,
    pub result: String,
    pub recipient: String,
    pub color: Option<[u8; 3]>,
}

impl GuideLine {
    pub fn text(&self) -> String {
        if self.recipient.is_empty() {
            return self.gift.clone();
        }
        format!("{}  >  {}  /  {}", self.gift, self.result, self.recipient)
    }
}

#[derive(Default)]
pub(in crate::app::cheat_panel) struct Guide {
    pub lines: Vec<GuideLine>,
    pub index: usize,
    pub hidden: bool,
    pub preview: bool,
    pub(super) next: Option<Instant>,
}

impl Guide {
    pub const ROWS: usize = 5;

    pub fn change_page(&mut self, delta: i8) {
        let pages = self.lines.len().div_ceil(Self::ROWS);
        if pages > 1 {
            let page = self.index / Self::ROWS;
            self.index =
                (page as isize + delta as isize).rem_euclid(pages as isize) as usize * Self::ROWS;
            self.next = None;
        }
    }

    pub fn tick(&mut self, now: Instant, active: bool) -> bool {
        if self.lines.is_empty() {
            self.next = None;
            self.index = 0;
            return std::mem::take(&mut self.preview);
        }
        if !active && !self.preview {
            self.next = None;
            return false;
        }
        if self.next.is_some_and(|next| now < next) {
            return false;
        }
        if self.next.is_some() {
            self.index = (self.index + 1) % self.lines.len();
            // Finish one full rotation, including the last page of custom
            // rules. A slow render cannot eat the preview's last entries.
            if self.preview && self.index == 0 {
                self.preview = false;
                self.next = None;
                return true;
            }
        }
        self.next = Some(now + Duration::from_secs(if self.preview { 3 } else { 5 }));
        true
    }

    pub fn current(&self) -> Option<&GuideLine> {
        self.lines.get(self.index)
    }
}

impl Streamer {
    pub fn active_rows(&self) -> &[Preset] {
        if self.mode == Mode::Custom {
            &self.rows
        } else {
            &self.pack
        }
    }

    pub fn guide_visible(&self) -> bool {
        self.guide.preview || (self.active() && !self.guide.hidden)
    }

    /// Only user choices and successful preset edits change the next game's mode.
    pub(super) fn choose_mode(&mut self, mode: Mode) {
        self.select_mode(mode);
        self.mode_to_save = Some(mode);
    }

    pub fn select_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.pack = mode.rules();
        self.guide.preview = false;
        self.guide.next = None;
        self.guide.index = 0;
        self.guide_dirty = true;
    }

    pub fn guide_text(&self) -> String {
        self.guide
            .lines
            .iter()
            .map(GuideLine::text)
            .collect::<Vec<_>>()
            .join("  |  ")
    }

    pub fn blocked_reason(&self) -> Option<String> {
        if self.game_paused {
            return Some(tr("VERA:StreamGamePaused"));
        }
        if self.mode == Mode::Audience && !self.opponent_ready {
            return Some(tr("VERA:StreamTwoSides"));
        }
        if self.guide.lines.is_empty() {
            return Some(tr("VERA:StreamNoRules"));
        }
        None
    }
}

impl CheatPanelData {
    pub(super) fn update_guide(&mut self) {
        let stream = &mut self.streamer;
        if !stream.guide_dirty || !stream.initialized {
            return;
        }
        let houses = &self.snapshot.houses;
        stream.opponent_ready = stream.duel && stream.player(1, houses).is_some();
        let now = Instant::now();
        let mut lines = Vec::new();
        for p in stream.active_rows() {
            if p.effect == Effect::Units
                && !self.catalog.iter().any(|entry| {
                    entry.category != SpawnFilter::Building
                        && entry.id.eq_ignore_ascii_case(&p.unit)
                })
            {
                continue;
            }
            let Some(player) = stream.player(p.player, houses) else {
                continue;
            };
            if !stream.waypoints.contains(&p.waypoint) {
                continue;
            }
            let public = match (stream.mode, p.player) {
                (Mode::Audience, _) => tr("VERA:StreamYourTeam"),
                (_, 0) => tr("VERA:StreamHost"),
                _ => Streamer::seat_label(p.player),
            };
            let recipient = if let Some(n) = p.waypoint {
                tr_fill("VERA:StreamAt", &[("player", &public), ("n", &n)])
            } else {
                public
            };
            lines.push(GuideLine {
                gift: stream.trigger_label(p),
                result: if stream.cooling(p.effect, now) {
                    tr("VERA:StreamRecharging")
                } else {
                    p.result_label(&self.catalog)
                },
                recipient,
                color: (stream.mode != Mode::Audience).then_some(player.color_rgb),
            });
        }
        if stream.mode == Mode::Audience && !stream.opponent_ready {
            lines.clear();
        } else if stream.mode == Mode::Audience && !lines.is_empty() {
            lines.insert(
                0,
                GuideLine {
                    gift: tr("VERA:StreamJoin"),
                    result: String::new(),
                    recipient: String::new(),
                    color: None,
                },
            );
        }
        stream.guide.lines = lines;
        stream.guide.index = 0;
        stream.guide.next = None;
        stream.guide_dirty = false;
        self.touch();
    }
}
