//! Mind-control globals `RulesClass` reads: the capture ring anim, the
//! Mastermind overload table, the three mind-control sounds and the AI
//! capture-decision tables.
//!
//! The per-type keys (`ImmuneToPsionics=`, `MindControlRingOffset=`, a type's
//! own `MindClearedSound=`) live on `ObjectType`; the per-weapon ones
//! (`InfiniteMindControl=`) on `WeaponType`; `MindControl=` on `WarheadType`.
//! Phobos adds `[General] Convert.ResetMindControl=`, `[General] MindControl.IgnoreSize=`,
//! `MindControlLink.VisibleToHouse=` and `MultiMindControl.ReleaseVictim=`, plus
//! `[CombatDamage] Overload.ParticleSysCount=`, resolved per type with these
//! constructor defaults.
//!
//! ## Dependency rules
//! - Part of rules/ — no dependencies on sim/, render/, ui/, etc.

use crate::rules::ini_parser::{IniFile, IniSection};

/// The four `[General] AICapture*=` choice tables `DecideUnitFate
/// @ 0x004723B0` rolls against, indexed by its reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureReason {
    /// `AICaptureLowMoney=` (Rules `+0xEA0`).
    LowMoney,
    /// `AICaptureLowPower=` (Rules `+0xE84`).
    LowPower,
    /// `AICaptureWounded=` (Rules `+0xE68`).
    Wounded,
    /// `AICaptureNormal=` (Rules `+0xE4C`).
    Normal,
}

#[derive(Debug, Clone)]
pub struct MindControlRules {
    /// Rules+310; native ordered CombatDamage reader66C914..66C92E.
    pub attack_line_frames: i32,
    /// `[CombatDamage] ControlledAnimationType=` (Rules `+0x320`, read at
    /// `0x0066CA11`): the ring a captured object wears (stock `MINDANIM`),
    /// as the ordered Rules processor's AnimType factory answered it.
    pub controlled_anim: Option<String>,
    /// `[CombatDamage] PermaControlledAnimationType=` (Rules `+0x324`, read
    /// at `0x0066CA4F`): the ring an object the Psychic Dominator captured
    /// wears (`PsyDom::MindControlArea @ 0x0053B080`; stock `MINDANIMR`).
    pub perma_controlled_anim: Option<String>,
    /// `[CombatDamage] OverloadCount=` (Rules `+0xEE8`, `0x0066C7A4`): the
    /// captive counts that select each overload row.
    pub overload_count: Vec<i32>,
    /// `[CombatDamage] OverloadDamage=` (Rules `+0xF04`, `0x0066C823`).
    pub overload_damage: Vec<i32>,
    /// `[CombatDamage] OverloadFrames=` (Rules `+0xF20`, `0x0066C89D`).
    pub overload_frames: Vec<i32>,
    /// `[AudioVisual] YuriMindControlSound=` (Rules `+0x214`, `0x00669AEF`).
    pub mind_control_sound: Option<String>,
    /// `[AudioVisual] MindClearedSound=` (Rules `+0x264`, `0x0066A0D6`).
    pub mind_cleared_sound: Option<String>,
    /// Phobos `[AudioVisual] MasterMindOverloadDeathSound=` (Rules `+0x258`,
    /// `0x0066A011`).
    pub overload_sound: Option<String>,
    /// Phobos `[General] Convert.ResetMindControl=` (`Valueable<bool>`,
    /// constructor false): a converted object's old type decides whether its
    /// mind-control manager is rebuilt after the new type is applied.
    pub convert_reset_mind_control: bool,
    /// Phobos `[CombatDamage] Overload.ParticleSysCount=` (`Valueable<int>`,
    /// constructor 5): fallback system count for an overload pulse.
    pub overload_particle_system_count: i32,
    /// `[General] AICaptureLowMoney=`, `AICaptureLowPower=`,
    /// `AICaptureWounded=`, `AICaptureNormal=` (int lists, `0x006703FB..`),
    /// in [`CaptureReason`] order.
    pub ai_capture: [Vec<i32>; 4],
    /// `[General] AICaptureLowMoneyMark=` (Rules `+0xEBC`, `0x006704D8`).
    pub ai_capture_low_money_mark: i32,
    /// `[General] AICaptureWoundedMark=` (Rules `+0xEC0`, a float,
    /// `0x006704FE`). The constructor leaves both marks unset; stock authors
    /// every key of this struct.
    pub ai_capture_wounded_mark: f32,
    /// Phobos `[General] MindControl.IgnoreSize=` (`Valueable<bool>`,
    /// constructor true): when false, a non-infinite manager counts victim
    /// `MindControlSize=` instead of node count.
    pub mind_control_ignore_size: bool,
    /// Phobos `[General] MindControlLink.VisibleToHouse=`
    /// (`Valueable<AffectedHouse>`, constructor All): which houses may draw
    /// a controller's link lines.
    pub mind_control_link_visible_to_house: crate::rules::phobos_shields::AffectedHouse,
    /// Phobos `[General] MultiMindControl.ReleaseVictim=`
    /// (`Valueable<bool>`, constructor false): a multi-slot manager releases
    /// its oldest victim when a capture would exceed its size.
    pub multi_mind_control_release_victim: bool,
    /// Phobos `[General] MindControl.ThreatDelay=` (`Valueable<int>`,
    /// constructor 0): frames a freshly mind-controlled victim of the original
    /// owner's side ignores automatic targeting and retaliation.
    pub mind_control_threat_delay: i32,
    /// Phobos `[AudioVisual] RemoveMindControl.Silent=` (`Valueable<bool>`,
    /// constructor false): the global default for a warhead's
    /// `RemoveMindControl.Silent=`.
    pub remove_mind_control_silent: bool,
    /// Phobos `[AudioVisual] MindControl.Permanent.ReplaceSilent=`
    /// (`Valueable<bool>`, constructor false): silences freeing a normally
    /// controlled victim when a permanent capture takes it.
    pub mind_control_permanent_replace_silent: bool,
}

impl Default for MindControlRules {
    fn default() -> Self {
        Self {
            attack_line_frames: 0,
            controlled_anim: None,
            perma_controlled_anim: None,
            overload_count: Vec::new(),
            overload_damage: Vec::new(),
            overload_frames: Vec::new(),
            mind_control_sound: None,
            mind_cleared_sound: None,
            overload_sound: None,
            convert_reset_mind_control: false,
            overload_particle_system_count: 5,
            ai_capture: Default::default(),
            ai_capture_low_money_mark: 0,
            ai_capture_wounded_mark: 0.0,
            mind_control_ignore_size: true,
            mind_control_link_visible_to_house: crate::rules::phobos_shields::AffectedHouse::ALL,
            multi_mind_control_release_victim: false,
            mind_control_threat_delay: 0,
            remove_mind_control_silent: false,
            mind_control_permanent_replace_silent: false,
        }
    }
}

impl MindControlRules {
    /// The first matching ceiling, or the last row beyond all ceilings.
    pub fn overload_row(&self, count: i32) -> Option<usize> {
        self.overload_count
            .iter()
            .position(|&limit| count <= limit)
            .or_else(|| self.overload_count.len().checked_sub(1))
    }

    /// `attack_line_frames` is the ordered Rules processor's retained value.
    pub fn from_ini(ini: &IniFile, attack_line_frames: i32) -> Self {
        let combat = ini.section_or_empty("CombatDamage");
        let general = ini.section_or_empty("General");
        // `DifficultyClass::ReadINI_IntVector @ 0x00475D70`.
        let list = |section: &IniSection, key: &str| section.read_int_list(key).unwrap_or_default();
        Self {
            attack_line_frames,
            // The constructor's nulls; only the ordered Process owner reads
            // the two AnimTypes (`RulesTypeReferences`).
            controlled_anim: None,
            perma_controlled_anim: None,
            overload_count: list(combat, "OverloadCount"),
            overload_damage: list(combat, "OverloadDamage"),
            overload_frames: list(combat, "OverloadFrames"),
            // GlobalSoundReferences owns the reached fixed-Voc reads and
            // retained IDs. RuleSet projects those results after this parse.
            mind_control_sound: None,
            mind_cleared_sound: None,
            overload_sound: None,
            convert_reset_mind_control: crate::rules::phobos_switch::phobos_read(|| {
                general.read_phobos_bool("Convert.ResetMindControl", false)
            }),
            overload_particle_system_count: crate::rules::phobos_switch::phobos_read(|| {
                combat.read_phobos_int("Overload.ParticleSysCount", 5)
            }),
            ai_capture: [
                list(general, "AICaptureLowMoney"),
                list(general, "AICaptureLowPower"),
                list(general, "AICaptureWounded"),
                list(general, "AICaptureNormal"),
            ],
            ai_capture_low_money_mark: general.read_int("AICaptureLowMoneyMark", 0),
            // ReadDouble -> `FSTP dword [ESI+0xEC0]` (`0x00670509`).
            ai_capture_wounded_mark: general.read_float("AICaptureWoundedMark", 0.0),
            mind_control_ignore_size: crate::rules::phobos_switch::phobos_read(|| {
                general.read_phobos_bool("MindControl.IgnoreSize", true)
            }),
            mind_control_link_visible_to_house: crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::phobos_shields::read_affected_house(
                    &general,
                    "MindControlLink.VisibleToHouse",
                    crate::rules::phobos_shields::AffectedHouse::ALL,
                )
            }),
            multi_mind_control_release_victim: crate::rules::phobos_switch::phobos_read(|| {
                general.read_phobos_bool("MultiMindControl.ReleaseVictim", false)
            }),
            mind_control_threat_delay: crate::rules::phobos_switch::phobos_read(|| {
                general.read_phobos_int("MindControl.ThreatDelay", 0)
            }),
            remove_mind_control_silent: crate::rules::phobos_switch::phobos_read(|| {
                ini.section_or_empty("AudioVisual")
                    .read_phobos_bool("RemoveMindControl.Silent", false)
            }),
            mind_control_permanent_replace_silent: crate::rules::phobos_switch::phobos_read(|| {
                ini.section_or_empty("AudioVisual")
                    .read_phobos_bool("MindControl.Permanent.ReplaceSilent", false)
            }),
        }
    }

    /// The choice table for `reason`.
    pub fn ai_capture_table(&self, reason: CaptureReason) -> &[i32] {
        let index = match reason {
            CaptureReason::LowMoney => 0,
            CaptureReason::LowPower => 1,
            CaptureReason::Wounded => 2,
            CaptureReason::Normal => 3,
        };
        &self.ai_capture[index]
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn stock_keys_parse() {
        let ini = IniFile::from_str(
            "[General]\nAICaptureNormal=75,5,5,15\nAICaptureWounded=15,40,40,5\n\
             AICaptureLowPower=15,5,75,5\nAICaptureLowMoney=15,75,5,5\n\
             AICaptureLowMoneyMark=2000\nAICaptureWoundedMark=.25\n\
             [CombatDamage]\nOverloadCount=3,6,10,50\nOverloadDamage=0,50,100,500\n\
             OverloadFrames=30,60,60,60\nControlledAnimationType=MINDANIM\n\
             [AudioVisual]\nYuriMindControlSound=YuriMindControl\n\
             MasterMindOverloadDeathSound=MasterMindOverloadVoice\nMindClearedSound=MindCleared\n",
        );
        let rules = crate::rules::ruleset::RuleSet::from_ini_with_sounds_for_test(
            &ini,
            &["YuriMindControl", "MindCleared", "MasterMindOverloadVoice"],
        )
        .unwrap()
        .mind_control;
        assert_eq!(rules.controlled_anim.as_deref(), Some("MINDANIM"));
        assert_eq!(rules.overload_count, [3, 6, 10, 50]);
        assert_eq!(rules.overload_damage, [0, 50, 100, 500]);
        assert_eq!(rules.overload_frames, [30, 60, 60, 60]);
        assert_eq!(
            rules.ai_capture_table(CaptureReason::Normal),
            [75, 5, 5, 15]
        );
        assert_eq!(
            rules.ai_capture_table(CaptureReason::LowMoney),
            [15, 75, 5, 5]
        );
        assert_eq!(rules.ai_capture_low_money_mark, 2000);
        assert_eq!(rules.ai_capture_wounded_mark, 0.25);
        assert_eq!(rules.mind_cleared_sound.as_deref(), Some("MindCleared"));
    }

    #[test]
    fn phobos_globals_read_and_default() {
        let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[General]\nMindControl.IgnoreSize=no\n\
             MindControlLink.VisibleToHouse=team\nMultiMindControl.ReleaseVictim=yes\n\
             [VehicleTypes]\n0=UNIT\n1=HEX\n2=BAD\n3=CLEAR\n[UNIT]\nMindControlRangeLimit=1.5\n\
             MindControl.IgnoreSize=yes\nMindControlSize=3\n\
             MindControlLink.VisibleToHouse=enemies\nMultiMindControl.ReleaseVictim=no\n\
             [HEX]\nMindControlSize=$10\n[BAD]\nMindControlSize=oops\n\
             [CLEAR]\nMindControlLink.VisibleToHouse=none\n",
        ))
        .unwrap();
        assert!(!rules.mind_control.mind_control_ignore_size);
        assert_eq!(
            rules.mind_control.mind_control_link_visible_to_house.bits(),
            crate::rules::phobos_shields::AffectedHouse::OWNER.bits()
                | crate::rules::phobos_shields::AffectedHouse::ALLIES.bits()
        );
        assert!(rules.mind_control.multi_mind_control_release_victim);
        let unit = rules.object("UNIT").unwrap();
        assert_eq!(unit.mind_control_range_limit, 384);
        assert_eq!(unit.mind_control_ignore_size, Some(true));
        assert_eq!(unit.mind_control_size, 3);
        assert_eq!(
            unit.mind_control_link_visible_to_house,
            Some(crate::rules::phobos_shields::AffectedHouse::ENEMIES)
        );
        assert_eq!(unit.multi_mind_control_release_victim, Some(false));
        assert!(rules.mind_control_ignore_size_for(unit));
        assert!(!rules.multi_mind_control_release_victim_for(unit));
        assert_eq!(
            rules.mind_control_link_visible_to_house_for(unit),
            crate::rules::phobos_shields::AffectedHouse::ENEMIES
        );
        // Phobos `Nullable::Read` resets on `none`, so the type inherits
        // `[General]` instead of hiding every link.
        assert_eq!(
            rules.mind_control_link_visible_to_house_for(rules.object("CLEAR").unwrap()),
            rules.mind_control.mind_control_link_visible_to_house
        );
        assert_eq!(rules.object("HEX").unwrap().mind_control_size, 10);
        assert_eq!(
            rules.object("BAD").unwrap().mind_control_size,
            1,
            "Parser<int> keeps the constructor default on rejected text"
        );

        let defaults = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=UNIT\n[UNIT]\n",
        ))
        .unwrap();
        assert!(defaults.mind_control.mind_control_ignore_size);
        assert_eq!(
            defaults.mind_control.mind_control_link_visible_to_house,
            crate::rules::phobos_shields::AffectedHouse::ALL
        );
        assert!(!defaults.mind_control.multi_mind_control_release_victim);
        let unit = defaults.object("UNIT").unwrap();
        assert_eq!(
            (unit.mind_control_range_limit, unit.mind_control_size),
            (0, 1)
        );
        assert!(defaults.mind_control_ignore_size_for(unit));
    }
}
