//! The command bar's buttons on the chrome layer: their places, tips and
//! actions.

use super::*;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::world::{PresentationMatch, PresentationMatchMut};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::ui_sound::{UiSound, play_ui_sounds};
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::command_bar::{BAR_BUTTONS, COMMAND_NAMES};

/// The thumb's index after every command.
const THUMB: usize = COMMAND_NAMES.len();

/// Where the command bar's buttons take the pointer, in frame pixels
/// (none: no button), and the thumb's id.
///
/// TabClass::Init @ 0x006D03A0 -> InitCommandBarButtons @ 0x006D0FD0 gives
/// command `i` ID 0xD6 + i, flags 5 (Team01..03 0x55, PlanningMode a toggle)
/// and places it at its ButtonList slot only when it ends before the right
/// cap, the same slots the bar draws. The hide (0xF0) and show (0xF1)
/// buttons share LENDCAP at the open and closed cap points. Closing removes
/// the command buttons (RemoveCommandBarButtons @ 0x006D04D0); here they take
/// no pointer instead. TabClass::ToggleSidebar @ 0x006D04F0 re-adds them (or
/// the show button) when the sidebar is shown; only SidebarClass::Init_Clear
/// (0x006A507C) and Init's hide-then-show (0x006A5560) pass 0, so in a
/// scenario the sidebar stays shown and its hidden branch has no effect.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CommandBarPlaces {
    pub(crate) rects: [Option<Rect>; BAR_BUTTONS],
    pub(crate) thumb_id: u16,
}

pub(crate) fn places(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
) -> CommandBarPlaces {
    let layout = crate::app::presentation::sidebar_build::command_bar::layout_and_slots(
        platform,
        renderer,
        screen,
        match_state,
        rules,
        settings,
    );
    let closed = match_state
        .match_presentation
        .sidebar().gadgets()
        .command_bar_closed;
    places_for(
        layout.as_ref(),
        closed,
        crate::app::presentation::sidebar_surface::sidebar_frame(
            platform,
            settings,
            renderer,
            screen,
            match_state.match_presentation.sidebar_layout_spec(),
        ),
    )
}

fn places_for(
    layout: Option<&(
        crate::ui::sidebar::command_bar::CommandBarLayout,
        Vec<Option<usize>>,
    )>,
    closed: bool,
    frame: sidebar::SidebarFrame,
) -> CommandBarPlaces {
    let rects = std::array::from_fn(|command| {
        let rect = layout.and_then(|(layout, slots)| {
            if command == THUMB {
                Some(layout.left_cap)
            } else {
                slots
                    .iter()
                    .position(|id| *id == Some(command))
                    .and_then(|slot| layout.slot(slot))
            }
        })?;
        let [x, y, w, h] = frame.bar_rect_to_frame_px(rect);
        Some(Rect::new(x, y, w, h))
    });
    CommandBarPlaces {
        rects,
        thumb_id: if closed { 0xF1 } else { 0xF0 },
    }
}

/// The command bar's buttons under `bar`, each also the picture it draws:
/// command `i` is `0xD6 + i` (VERA's own 0xE1..0xE4), Team01..03 take both
/// buttons (0x55), the rest the left (5); the thumb is last.
pub(super) fn build(gui: &mut Gui, bar: NodeId) -> Result<[NodeId; BAR_BUTTONS], Refused> {
    let mut nodes = [bar; BAR_BUTTONS];
    for (command, node) in nodes.iter_mut().enumerate() {
        let id = if command == THUMB { 0xF0 } else { 0xD6 + command as u16 };
        *node = drawn_button(gui, bar, id, if command < 3 { BOTH } else { LEFT })?;
    }
    Ok(nodes)
}

pub(super) fn sync(gui: &mut Gui, nodes: &[NodeId; BAR_BUTTONS], places: &CommandBarPlaces) {
    for (node, rect) in nodes.iter().zip(places.rects) {
        place(gui, *node, rect, true);
    }
    let _ = gui.set(nodes[THUMB], Prop::Id, Value::Int(i32::from(places.thumb_id)));
}

/// TabClass::AddCommandBarButtons @ 0x006D1200 gives each placed command
/// button its `Tip:*` label in this order (the first four inline, the rest
/// through ShapeButtonClass::SetToolTip 0x006D09C0), and the hide button
/// 0xF0 `Tip:ThumbOpen` last. A command without a slot has no button
/// (ShapeButtonClass::GetButton 0x006CFD40 returns NULL) and gets no tip.
const COMMAND_TIPS: [(usize, &str); COMMAND_NAMES.len()] = [
    (5, "Tip:AttackMove"),
    (7, "Tip:Beacon"),
    (10, "Tip:Cheer"),
    (4, "Tip:Deploy"),
    (6, "Tip:Guard"),
    (9, "Tip:PlanningMode"),
    (8, "Tip:Stop"),
    (0, "Tip:Team01"),
    (1, "Tip:Team02"),
    (2, "Tip:Team03"),
    (3, "Tip:TypeSelect"),
    // VERA's own buttons (`i18n/vera20k.*.ini`).
    (11, "VERA:TipZoomReset"),
    (12, "VERA:TipAttackMoveToggle"),
    (13, "VERA:TipDeselect"),
    (14, "VERA:TipAttackMoveBuildings"),
];

/// The command bar's registered tooltips `(id, button rect, CSF label)`, in
/// registration order. The open bar carries the command buttons and the hide
/// button (AddCommandBarButtons 0x006D1200, from ToggleSidebar 0x006D04F0,
/// Action 0x006D094D and OpenCommandBar 0x006D1610). Closing removes them
/// all and adds the show button 0xF1 `Tip:ThumbClosed` (Action 0x80F0
/// branch, CloseCommandBar 0x006D1660, ToggleSidebar's closed branch
/// 0x006D0530). The tip bounds are the button's own rectangle.
pub(crate) fn tooltips(places: &CommandBarPlaces) -> Vec<(u16, Rect, &'static str)> {
    let mut tips: Vec<_> = COMMAND_TIPS
        .iter()
        .filter_map(|&(command, label)| {
            places.rects[command].map(|rect| (0xD6 + command as u16, rect, label))
        })
        .collect();
    if let Some(rect) = places.rects[THUMB] {
        let id = places.thumb_id;
        tips.push((
            id,
            rect,
            if id == 0xF0 {
                "Tip:ThumbOpen"
            } else {
                "Tip:ThumbClosed"
            },
        ));
    }
    tips
}

/// What a command-bar click did: not ours, handled locally (open/close thumb),
/// or a command-bar slot for the `Layer::Entry` dispatcher to execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CommandBarClick {
    Ignored,
    Consumed,
    Dispatch { command: usize, right: bool },
}

/// A command-bar button fired: `id` its result id.
pub(super) fn apply(
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    id: u16,
    right: bool,
) -> CommandBarClick {
    if id == 0xF0 || id == 0xF1 {
        let opening = id == 0xF1;
        // Original gamemd.exe:
        // SidebarInput6D08F5 refuses F1 on Session+300 before its cue,
        // state or gadget changes. F0 has no defeat guard. The chrome has
        // already consumed/released the physical button.
        if opening
            && match_state
                .sim_runtime
                .runtime()
                .is_some_and(|runtime| runtime.simulation.local_player_defeated())
        {
            return CommandBarClick::Consumed;
        }
        // 6D0860/6D091A call750920 with Rules+198/+194, even when the
        // existing bar state already matches. Programmatic6D1610/6D1660
        // remain separate soundless paths. Reuse the fixed catalog/player.
        let sound = if opening {
            UiSound::GuiOpen
        } else {
            UiSound::GuiClose
        };
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            process_assets.audio_catalog(),
            &mut audio.sfx_player,
            sound.into(),
        );
        match_state
            .match_presentation
            .sidebar_mut().gadgets_mut()
            .command_bar_closed = !opening;
        return CommandBarClick::Consumed;
    }
    if !(0xD6..0xD6 + COMMAND_NAMES.len() as u16).contains(&id) {
        return CommandBarClick::Ignored;
    }
    // Original6D0660 routes these IDs by command identity. Existing action
    // owners retain gameplay authority.
    CommandBarClick::Dispatch {
        command: (id - 0xD6) as usize,
        right,
    }
}

/// The bar's pushed looks. The PlanningMode button's look (slot 9) is the
/// PlanMgr owner's mode, written every frame by
/// `sidebar_gadgets::update_sidebar_gadget_state`.
pub(super) fn publish(presentation: &mut MatchPresentationState, pressed: [bool; BAR_BUTTONS]) {
    let out = presentation.sidebar_mut().gadgets_mut();
    out.command_pressed[..9].copy_from_slice(&pressed[..9]);
    out.command_pressed[10] = pressed[10];
    // VERA's own; the attack-move toggle (12) is
    // the input's mode, written every frame like PlanningMode.
    out.command_pressed[11] = pressed[11];
    out.command_pressed[13] = pressed[13];
    // (14, the attack-move buildings mode, is the House's, like 12.)
    out.command_thumb_pressed = pressed[THUMB];
}

#[cfg(all(test, any(tests_app_presentation_chrome, tests_app_presentation)))]
mod tests {
    use super::*;
    use crate::ui::sidebar::command_bar::CommandBarLayout;

    fn layout(open: bool) -> CommandBarLayout {
        CommandBarLayout::new([800, 600], 168, [28, 32], [52, 32], [28, 32], open).unwrap()
    }

    #[test]
    fn command_bar_tips_follow_add_command_bar_buttons_order_and_bar_state() {
        // Retail UIMD.INI [AdvancedCommandBar] ButtonList:
        // Team01,Team02,TypeSelect,Deploy,Guard,PlanningMode.
        let slots = vec![Some(0), Some(1), Some(3), Some(4), Some(6), Some(9)];
        let native = sidebar::SidebarFrame::native(800, 600);
        let tips = tooltips(&places_for(Some(&(layout(true), slots.clone())), false, native));
        let labels: Vec<_> = tips.iter().map(|tip| (tip.0, tip.2)).collect();
        assert_eq!(
            labels,
            [
                (0xDA, "Tip:Deploy"),
                (0xDC, "Tip:Guard"),
                (0xDF, "Tip:PlanningMode"),
                (0xD6, "Tip:Team01"),
                (0xD7, "Tip:Team02"),
                (0xD9, "Tip:TypeSelect"),
                (0xF0, "Tip:ThumbOpen"),
            ]
        );
        assert_eq!(tips[3].1, Rect::new(32, 568, 52, 32));
        assert_eq!(tips[6].1, Rect::new(4, 568, 28, 32));
        assert_eq!(
            tooltips(&places_for(Some(&(layout(false), slots)), true, native)),
            [(0xF1, Rect::new(576, 568, 28, 32), "Tip:ThumbClosed")]
        );
    }

    #[test]
    fn command_bar_open_closed_and_pressed_use_the_chrome_layer() {
        // Retail UIMD.INI [AdvancedCommandBar] ButtonList:
        // Team01,Team02,TypeSelect,Deploy,Guard,PlanningMode.
        let slots = vec![Some(0), Some(1), Some(3), Some(4), Some(6), Some(9)];
        let native = sidebar::SidebarFrame::native(800, 600);
        let (mut gui, nodes) = test_layer();
        let bar = nodes.command_bar;
        sync(&mut gui, &bar, &places_for(Some(&(layout(true), slots.clone())), false, native));
        assert_eq!(rect_of(&gui, bar[0]), Some(Rect::new(32, 568, 52, 32)));
        assert!(!enabled(&gui, bar[2]), "TypeSelect has no slot of its own here");
        // The press is silent and shows pressed; the release fires.
        assert!(edge(&mut gui, 40, 570, GuiButton::Left, true).1.is_empty());
        assert_eq!(gui.pressed_in(nodes.layer), Some(bar[0]));
        assert!(gui.shows_pressed_in(nodes.layer, bar[0]));
        assert_eq!(edge(&mut gui, 40, 570, GuiButton::Left, false).1, [(0xD6, false)]);
        assert!(!gui.shows_pressed_in(nodes.layer, bar[0]));
        edge(&mut gui, 8, 570, GuiButton::Left, true);
        assert_eq!(edge(&mut gui, 8, 570, GuiButton::Left, false).1, [(0xF0, false)]);
        sync(&mut gui, &bar, &places_for(Some(&(layout(false), slots)), true, native));
        assert!(bar[..THUMB].iter().all(|node| !enabled(&gui, *node)));
        assert_eq!(rect_of(&gui, bar[THUMB]), Some(Rect::new(576, 568, 28, 32)));
        assert!(edge(&mut gui, 580, 570, GuiButton::Left, true).1.is_empty());
        assert_eq!(gui.pressed_in(nodes.layer), Some(bar[THUMB]));
        assert_eq!(edge(&mut gui, 580, 570, GuiButton::Left, false).1, [(0xF1, false)]);
        assert_eq!(gui.pressed_in(nodes.layer), None);
    }

    #[test]
    fn team_buttons_take_the_right_button_and_planning_the_left_only() {
        let slots = vec![Some(0), Some(9)];
        let native = sidebar::SidebarFrame::native(800, 600);
        let (mut gui, nodes) = test_layer();
        let bar = nodes.command_bar;
        sync(&mut gui, &bar, &places_for(Some(&(layout(true), slots)), false, native));
        let team = rect_of(&gui, bar[0]).unwrap();
        let planning = rect_of(&gui, bar[9]).unwrap();
        // Team01's 0x55 fires on a right release with the right marker.
        edge(&mut gui, team.x + 1, team.y + 1, GuiButton::Right, true);
        assert_eq!(
            edge(&mut gui, team.x + 1, team.y + 1, GuiButton::Right, false).1,
            [(0xD6, true)]
        );
        // PlanningMode's mask 5 takes no right button at all.
        edge(&mut gui, planning.x + 1, planning.y + 1, GuiButton::Right, true);
        assert_eq!(gui.pressed_in(nodes.layer), None);
        edge(&mut gui, planning.x + 1, planning.y + 1, GuiButton::Left, true);
        assert_eq!(gui.pressed_in(nodes.layer), Some(bar[9]));
        assert_eq!(
            edge(&mut gui, planning.x + 1, planning.y + 1, GuiButton::Left, false).1,
            [(0xDF, false)]
        );
    }
}
