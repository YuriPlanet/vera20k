//! A touch screen's quantity menu on a build card: build one, five or ten,
//! build endlessly, hold or cancel. A finger swiped left from a card of the
//! touch HUD's Build drawer opens it (`TouchHud.kt`, command `cameoMenu`),
//! as does one swiped left from a cameo of the original sidebar
//! (`input::touch_sidebar`).
//!
//! Not native: gamemd's sidebar takes one left or right click at a time
//! (`SelectClass::Action @ 0x006AAD00`). Every choice is made of the same
//! input a mouse gives, so other players, replays and the sync hash see
//! nothing but ordinary clicks: the first copy is the cameo's own left press
//! (it also resumes a held build), more copies are plain PRODUCE events
//! (`commands::queue_build_by_type`, as Shift-Click Batch Queue issues them),
//! endless is the Ctrl + left click repeat (`build_repeat`), hold is SUSPEND
//! and cancel ABANDON_ALL. The factory's own `[General]
//! MaximumQueuedObjects=` and build-limit checks still decide every copy.
//! `dispatch::apply_cameo_menu` carries a choice out.

// Its callers are the touch HUD and the original sidebar's touch controls,
// both Android's; the menu's rules stay testable everywhere.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use crate::app::input::build_repeat;
use crate::sim::production::ProductionCategory;

/// One choice of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CameoMenuAction {
    /// Build this many more.
    Build(u32),
    /// Keep building until held or cancelled (`build_repeat`).
    Endless,
    /// Hold the running build and end an endless one.
    Hold,
    /// Cancel every build of the type and end an endless one.
    Cancel,
}

/// The menu's rows, top to bottom.
pub(crate) const ACTIONS: [CameoMenuAction; 6] = [
    CameoMenuAction::Build(1),
    CameoMenuAction::Build(5),
    CameoMenuAction::Build(10),
    CameoMenuAction::Endless,
    CameoMenuAction::Hold,
    CameoMenuAction::Cancel,
];

/// Whether the menu offers `action` for a type of `category`: a structure
/// strip builds one at a time, so more than one and endless are the mobile
/// strips' (ships too, which Ctrl + left click does not repeat), and only with
/// the player's `[VERA] ShiftQueue=` on (`batch`), like Shift-click's batch
/// and Ctrl-click's endless build.
pub(crate) fn offers(category: ProductionCategory, action: CameoMenuAction, batch: bool) -> bool {
    let mobile = build_repeat::repeats(category) || category == ProductionCategory::Ship;
    match action {
        CameoMenuAction::Build(n) if n > 1 => batch && mobile,
        CameoMenuAction::Endless => batch && mobile,
        _ => true,
    }
}

/// Whether cancelling `type_id` also drops the building waiting to be placed
/// (`placing`): only when it is that type, so cancelling a queued Barracks
/// leaves a ready Power Plant in the player's hand.
pub(crate) fn cancel_drops_placement(placing: Option<&str>, type_id: &str) -> bool {
    placing == Some(type_id)
}

/// The production strip `type_id` builds on, in `rules`.
pub(crate) fn category(
    rules: Option<&crate::rules::ruleset::RuleSet>,
    type_id: &str,
) -> Option<ProductionCategory> {
    rules
        .and_then(|rules| rules.object(type_id))
        .map(crate::sim::production::category_for_object)
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

    #[test]
    fn structures_get_one_at_a_time_and_no_endless_build() {
        for action in ACTIONS {
            assert!(
                offers(ProductionCategory::Infantry, action, true),
                "{action:?}"
            );
        }
        let building = ProductionCategory::Building;
        assert!(offers(building, CameoMenuAction::Build(1), true));
        assert!(offers(building, CameoMenuAction::Hold, true));
        assert!(offers(building, CameoMenuAction::Cancel, true));
        assert!(!offers(building, CameoMenuAction::Build(5), true));
        assert!(!offers(building, CameoMenuAction::Endless, true));
    }

    #[test]
    fn batches_and_endless_build_need_the_shift_queue_option() {
        let infantry = ProductionCategory::Infantry;
        assert!(offers(infantry, CameoMenuAction::Build(1), false));
        assert!(offers(infantry, CameoMenuAction::Hold, false));
        assert!(offers(infantry, CameoMenuAction::Cancel, false));
        assert!(!offers(infantry, CameoMenuAction::Build(5), false));
        assert!(!offers(infantry, CameoMenuAction::Build(10), false));
        assert!(!offers(infantry, CameoMenuAction::Endless, false));
    }

    #[test]
    fn cancel_drops_only_its_own_building_placement() {
        assert!(cancel_drops_placement(Some("GAPOWR"), "GAPOWR"));
        assert!(!cancel_drops_placement(Some("GAPOWR"), "GAPILE"));
        assert!(!cancel_drops_placement(None, "GAPILE"));
    }
}
