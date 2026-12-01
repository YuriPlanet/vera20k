//! The Ares handlers of the stock superweapon Types (`src/Misc/SWTypes/`):
//! their SWTypeExt reads and their Activate bodies, through the production
//! rules reader and launch transaction.

use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_targeting::TargetMask;

/// SW_PsychicDominator::Initialize (10070990) and LoadFromINI (10070A40),
/// SW_GeneticMutator's (10072090, 10072100), and the common `SW.Deferment`.
#[test]
fn ares_dominator_and_mutator_read_their_handler_keys() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[Animations]\n0=RING\n[RING]\nRate=1\n\
         [SuperWeaponTypes]\n0=Dom\n1=Mut\n\
         [Dom]\nType=PsychicDominator\nDominator.FirstAnimHeight=300\n\
         Dominator.ControlAnim=RING\nDominator.FireAtPercentage=40\n\
         Dominator.PermanentCapture=no\nSW.Deferment=6\n\
         [Mut]\nType=GeneticConverter\nMutate.Explosion=yes\nMutate.IgnoreCyborg=yes\n\
         SW.AffectsTarget=land\n",
    ))
    .process_with_fixed_art(&IniFile::empty())
    .unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    let dom = rules.super_weapon_metadata("Dom").unwrap();
    let fields = dom.launch().dominator();
    assert_eq!(
        (
            fields.first_anim_height,
            fields.second_anim_height,
            fields.fire_at_percentage,
            fields.control_anim.clone(),
            fields.first_anim.clone(),
        ),
        (300, 0, Some(40), Some(Some("RING".to_owned())), None)
    );
    assert_eq!(
        (
            fields.capture,
            fields.ripple,
            fields.capture_mind_controlled,
            fields.capture_perma_mind_controlled,
            fields.capture_immune_to_psionics,
            fields.permanent_capture,
        ),
        (true, true, true, true, false, false)
    );
    assert_eq!(dom.launch().deferment(), Some(6));
    let dominator = rules.super_weapon("Dom").unwrap();
    assert_eq!(
        dominator
            .ares_messages()
            .label(crate::rules::superweapon_type::AresSuperWeaponMessage::Abort),
        "Msg:DominatorActive"
    );
    let kinds = |mask: TargetMask| {
        [TargetMask::INFANTRY, TargetMask::UNIT, TargetMask::BUILDING]
            .map(|kind| mask.intersects(kind))
    };
    assert_eq!(kinds(dom.targeting().affects_target()), [true, true, false]);
    let mutator = rules.super_weapon_metadata("Mut").unwrap();
    let mutate = mutator.launch().mutate();
    assert_eq!(
        (
            mutate.explosion,
            mutate.ignore_cyborg,
            mutate.ignore_not_human,
            mutate.kill_natural
        ),
        (Some(true), true, false, true)
    );
    assert!(
        mutator
            .targeting()
            .affects_target()
            .intersects(TargetMask::LAND)
            && kinds(mutator.targeting().affects_target()) == [true, true, true],
        "LoadFromINI adds every Techno to the authored land"
    );
    assert_eq!(rules.super_weapon("Mut").unwrap().presentation.height, 5);
}
