//! Saved local view facts, independent of window, renderer and input devices.
//! Compiled in `vera20k-sim-base`, below the simulation, so the client's
//! interface reads them without depending on the simulation crate.
//!
//! Active-retail authorities: ScenarioSave689310/Load689470 (four cell
//! bookmarks), MiscSave67F82A/Load67FA2A (ordered selection),
//! MouseLoad5BE117..123 (Follow target) and the Display
//! cursor modes below. The committed Tactical center is the separate
//! `SavedTacticalView`. Original executed
//! bookmark controls live in tools/spatial_oracle/native_id_snapshot.json.
//! This record is VERA's local view payload, not a description of the native
//! SAV byte layout.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::sim::intern::InternedId;

/// Neutral type identity shared by the retained sidebar and its save envelope.
/// The kind matters: a SuperWeapon and an object never share a cameo entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SavedCameoId {
    Object(InternedId),
    SuperWeapon(InternedId),
    /// Appended to preserve the original save discriminants. A legacy
    /// Object is resolved against the loaded rules before the strip is used.
    ClassifiedObject(crate::sim::production_types::BuildTypeId),
}

/// Mouse5BE715/5BE092 preserves Power's semantic state in its raw display
/// stream. Geometry is derived; Sidebar NoInit6A4F8E/94 overwrites slide start
/// and duration. Flash keeps its raw signed timer words across process exit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPowerBar {
    pub counts_surplus_output_drain: [i32; 3],
    pub cached_output: i32,
    pub cached_drain: i32,
    pub flashes_remaining: i32,
    pub flash_timer: [i32; 2],
    pub animating: bool,
}

/// Neutral transport for the client-owned RadarEvent array. Native
/// Save6607D0/Load660840 copy live records; PostLoad6851DF->660C50 clears
/// the separate Spacebar ring, so that ring is deliberately absent here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRadarEvents {
    pub events: Vec<SavedRadarEvent>,
    pub last_advanced_frame: Option<u64>,
}

/// Animation scalars retain their binary32 bits without moving presentation
/// decisions into sim. The render owner validates and hydrates this record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRadarEvent {
    pub event_type: crate::sim::radar_event_type::RadarEventType,
    pub cell: (u16, u16),
    pub radar_pixel: (i32, i32),
    pub created_frame: u64,
    pub radius: u32,
    pub rotation: u32,
    pub rotation_speed: u32,
    pub fade: u32,
    pub fade_speed: u32,
    pub expanding: bool,
    pub needs_draw: bool,
    pub phase_started_frame: Option<u64>,
}

/// The radar housing and its movie mode as a load reads them back:
/// `RadarClass::Load @ 0x006568A0` reads Mode, State, PendingMode and
/// MovieStage, and `MouseClass::Load @ 0x005BDF70` reads the Display body,
/// AnimFrame, its timer words and TacticalMapAvailable included, at
/// `0x005BE092`. The render owner validates and hydrates this record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRadarHousing {
    pub phase: SavedRadarPhase,
    pub frame: u8,
    /// The housing timer's raw words: the start bucket and its duration.
    pub timer: [i32; 2],
    pub movie: Option<SavedRadarMovie>,
    /// TacticalMapAvailable, which Mode 3 and 4 also hold as PendingMode.
    pub available: bool,
}

/// Native housing State 0..5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SavedRadarPhase {
    Offline,
    Opening,
    Online,
    Closing,
    MovieOpening,
    MovieRestoring,
}

/// Mode 4's MovieStage 1 and 2, then Mode 3. Stage 0 never lasts past the
/// pass that admits the clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SavedRadarMovie {
    WaitAnnouncement,
    WaitStreams,
    Playback,
}

/// RESIDUAL: `MouseClass::Load @ 0x005BDF70` reads the whole 0x556C-byte Display
/// body at `0x005BE092`, ScrollClass's and MouseClass's own fields with it; VERA keeps
/// none of those, and the one difference a player could meet is that an edge-scroll
/// glide under way at the save does not carry on after the load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedLocalView {
    /// Raw signed CellStruct words preserved in the app's u16 bit-pattern form.
    view_bookmarks: [[u16; 2]; 4],
    selection_order: Vec<u64>,
    /// App projection of the serialized Simulation Select queue. No command
    /// payload is duplicated here; admission checks the existing queue owner.
    selection_order_pending: bool,
    follow_target: Option<u64>,
    modes: SavedCursorModes,
    /// The save coordinator attaches the Power owner's projection after the
    /// input owner supplies its own facts. App loads require this payload.
    power_bar: Option<SavedPowerBar>,
    radar_events: Option<SavedRadarEvents>,
    /// Absent when no radar housing was built.
    radar_housing: Option<SavedRadarHousing>,
    /// MouseClass::Save5BE6D0 (5BE715) / Load5BDF70 (5BE092) retain
    /// CreditsClass+4 (Mouse+5520).
    /// None preserves the client's not-yet-observed counter, rather than
    /// replacing an initialized display with the simulation's wallet balance.
    credits_counter: Option<i32>,
    /// Local Cell104/108/10A value history. Anim+FC remains in its existing
    /// snapshot envelope, and process ColorScheme cache state is not saved.
    lighting: Option<crate::map::lighting::SavedCellLighting>,
}

/// The Display's armed cursor modes. MouseLoad5BDF70 reads the whole Display
/// body at 5BE083 and swizzles the placement product and type at
/// 5BE101/5BE112, so Repair +11B0, Sell +11B1, the selected Super +11B8 and
/// the placement +11A4/+11A8/+11AC all survive a load.
///
/// RESIDUAL (kept by the maintainer): beacon mode (+11B4, owned by
/// `app::input::beacon`) is in the same body and survives a native load too;
/// VERA saves no beacon field, so a save made while placing a beacon loads with
/// the mode off. Saving it would change this layout and refuse older saves.
/// Ares' power mode (+11B2, `app::input::power_mode`) is left out for the
/// same reason: a save made in it loads with the mode off.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedCursorModes {
    pub repair: bool,
    pub sell: bool,
    /// Retained VERA wire field, written false and ignored on restoration.
    /// Active YR PlanMgr at AC4CF4 is not saved. This is not an owner for the
    /// distinct legacy Display waypoint byte at +11B3.
    pub planning: bool,
    pub targeting: Option<SavedTargeting>,
    /// TabClass IsCommandBarOpen (+0x5544) is in the same raw Mouse body;
    /// TabClass::NoInit 5BE9B0 and the postload Init 6D03A0 /
    /// ToggleSidebar 6D04F0 keep it, so a load shows the bar as saved.
    #[serde(default)]
    pub command_bar_closed: bool,
    /// UpdateFoundationCenter's latch in the same Display body: the
    /// foundation's top-left Cell (+0x1174) and whether the whole foundation
    /// was visible there (+0x1181). `None` is the constructor's null Cell.
    #[serde(default)]
    pub foundation: Option<((u16, u16), bool)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SavedTargeting {
    /// The type, the factory's held product (absent after its pointer
    /// expired) and that House, by name.
    BuildingPlacement {
        type_id: String,
        product_id: Option<u64>,
        owner: String,
    },
    /// The selected superweapon's type.
    SuperWeapon(String),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SavedLocalViewError {
    #[error("saved selection repeats object {object_id}")]
    DuplicateSelectionReference { object_id: u64 },
    #[error("saved {field} references absent object {object_id}")]
    MissingEntityReference { field: &'static str, object_id: u64 },
    #[error("saved selection order does not match its simulation selection timeline")]
    SelectionTimelineMismatch,
    #[error("saved {field} names unknown {name}")]
    UnknownName { field: &'static str, name: String },
    #[error("saved local view has no Power bar state")]
    MissingPowerBar,
    #[error("saved Power bar has invalid {field}")]
    InvalidPowerState { field: &'static str },
    #[error("saved local lighting has invalid {field}")]
    InvalidLighting { field: &'static str },
}

impl SavedLocalView {
    pub fn new(
        view_bookmarks: [[u16; 2]; 4],
        selection_order: Vec<u64>,
        selection_order_pending: bool,
        follow_target: Option<u64>,
        modes: SavedCursorModes,
    ) -> Result<Self, SavedLocalViewError> {
        let saved = Self {
            view_bookmarks,
            selection_order,
            selection_order_pending,
            follow_target,
            modes,
            power_bar: None,
            radar_events: None,
            radar_housing: None,
            credits_counter: None,
            lighting: None,
        };
        saved.validate_structure()?;
        Ok(saved)
    }

    /// Also called after deserialization, before any app state is mutated.
    /// Object references and queued selection are validated against the new
    /// world by the input owner, after that world's own restore validation.
    pub fn validate_structure(&self) -> Result<(), SavedLocalViewError> {
        let mut selected = BTreeSet::new();
        for &object_id in &self.selection_order {
            if !selected.insert(object_id) {
                return Err(SavedLocalViewError::DuplicateSelectionReference { object_id });
            }
        }
        Ok(())
    }

    pub fn view_bookmarks(&self) -> [[u16; 2]; 4] {
        self.view_bookmarks
    }

    pub fn selection_order(&self) -> &[u64] {
        &self.selection_order
    }

    pub fn selection_order_pending(&self) -> bool {
        self.selection_order_pending
    }

    pub fn follow_target(&self) -> Option<u64> {
        self.follow_target
    }

    pub fn modes(&self) -> &SavedCursorModes {
        &self.modes
    }

    pub fn set_power_bar(&mut self, power_bar: SavedPowerBar) {
        self.power_bar = Some(power_bar);
    }

    pub fn take_power_bar(&mut self) -> Option<SavedPowerBar> {
        self.power_bar.take()
    }

    pub fn set_radar_events(&mut self, radar_events: SavedRadarEvents) {
        self.radar_events = Some(radar_events);
    }

    pub fn take_radar_events(&mut self) -> Option<SavedRadarEvents> {
        self.radar_events.take()
    }

    pub fn set_radar_housing(&mut self, housing: Option<SavedRadarHousing>) {
        self.radar_housing = housing;
    }

    pub fn take_radar_housing(&mut self) -> Option<SavedRadarHousing> {
        self.radar_housing.take()
    }

    pub fn set_credits_counter(&mut self, displayed: Option<i32>) {
        self.credits_counter = displayed;
    }

    pub fn take_credits_counter(&mut self) -> Option<i32> {
        self.credits_counter.take()
    }

    pub fn set_lighting(&mut self, lighting: crate::map::lighting::SavedCellLighting) {
        self.lighting = Some(lighting);
    }

    pub fn take_lighting(&mut self) -> Option<crate::map::lighting::SavedCellLighting> {
        self.lighting.take()
    }

    pub fn into_local_input(self) -> (Vec<u64>, bool, Option<u64>) {
        (
            self.selection_order,
            self.selection_order_pending,
            self.follow_target,
        )
    }
}

#[cfg(all(test, tests_sim_base))]
mod tests {
    use super::*;

    #[test]
    fn new_and_validate_structure_reject_duplicate_selection_ids() {
        let err = SavedLocalView::new(
            [[0, 0]; 4],
            vec![11, 22, 11],
            false,
            None,
            SavedCursorModes::default(),
        )
        .expect_err("duplicate selection id must be rejected");
        assert_eq!(
            err,
            SavedLocalViewError::DuplicateSelectionReference { object_id: 11 }
        );
    }

    #[test]
    fn new_preserves_accessors_and_optional_payload_round_trips() {
        let bookmarks = [[1, 2], [3, 4], [5, 6], [7, 8]];
        let modes = SavedCursorModes {
            repair: true,
            command_bar_closed: true,
            ..SavedCursorModes::default()
        };
        let mut view = SavedLocalView::new(bookmarks, vec![4, 9], true, Some(9), modes.clone())
            .expect("unique selection ids");
        assert_eq!(view.view_bookmarks(), bookmarks);
        assert_eq!(view.selection_order(), &[4, 9]);
        assert!(view.selection_order_pending());
        assert_eq!(view.follow_target(), Some(9));
        assert_eq!(view.modes(), &modes);

        let power = SavedPowerBar {
            counts_surplus_output_drain: [1, 2, 3],
            cached_output: 200,
            cached_drain: 100,
            flashes_remaining: 0,
            flash_timer: [0, 0],
            animating: false,
        };
        view.set_power_bar(power.clone());
        assert_eq!(view.take_power_bar(), Some(power));
        assert_eq!(view.take_power_bar(), None);

        view.set_credits_counter(Some(1250));
        assert_eq!(view.take_credits_counter(), Some(1250));
        assert_eq!(view.take_credits_counter(), None);

        let radar_events = SavedRadarEvents {
            events: Vec::new(),
            last_advanced_frame: Some(42),
        };
        view.set_radar_events(radar_events.clone());
        assert_eq!(view.take_radar_events(), Some(radar_events));
        assert_eq!(view.take_radar_events(), None);

        let housing = SavedRadarHousing {
            phase: SavedRadarPhase::Online,
            frame: 12,
            timer: [10, 5],
            movie: Some(SavedRadarMovie::Playback),
            available: true,
        };
        view.set_radar_housing(Some(housing));
        assert_eq!(view.take_radar_housing(), Some(housing));
        assert_eq!(view.take_radar_housing(), None);

        assert_eq!(view.into_local_input(), (vec![4, 9], true, Some(9)));
    }

    #[test]
    fn deserialized_local_view_validates_duplicates_and_defaults_optional_cursor_fields() {
        let mut interner = crate::sim::intern::StringInterner::new();
        let id = interner.intern("SHARED");
        assert_ne!(SavedCameoId::Object(id), SavedCameoId::SuperWeapon(id));

        let legacy_modes: SavedCursorModes = serde_json::from_str(
            r#"{"repair":false,"sell":true,"planning":false,"targeting":null}"#,
        )
        .expect("deserialize legacy cursor modes");
        assert!(legacy_modes.sell);
        assert!(!legacy_modes.command_bar_closed);
        assert_eq!(legacy_modes.foundation, None);

        let payload = r#"{
            "view_bookmarks": [[0,0],[0,0],[0,0],[0,0]],
            "selection_order": [3, 8, 3],
            "selection_order_pending": false,
            "follow_target": null,
            "modes": {"repair":false,"sell":false,"planning":false,"targeting":null},
            "power_bar": null,
            "radar_events": null,
            "radar_housing": null,
            "credits_counter": null,
            "lighting": null
        }"#;
        let deserialized: SavedLocalView =
            serde_json::from_str(payload).expect("serde accepts raw fields");
        assert_eq!(
            deserialized.validate_structure(),
            Err(SavedLocalViewError::DuplicateSelectionReference { object_id: 3 })
        );
    }
}
