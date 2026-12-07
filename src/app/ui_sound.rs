//! The interface sounds the active rules name ([AudioVisual] GUIMainButtonSound,
//! GenericClick, IncomingMessage, ...), returned as data. Pages, in-game input
//! and the match's message posts push a [`UiSound`] into the [`UiSounds`] sink
//! their caller handed them, in the order they used to play; the caller that
//! holds the sound player plays the sink under the active rules with
//! [`play_ui_sounds`] right after the call that filled it returns, so the
//! sounds of one event play in that event, in order.

use crate::app::process_assets::ProcessAudioCatalog;
use crate::audio::sfx::SfxPlayer;
use crate::rules::ruleset::RuleSet;
use crate::ui::shell::page::PageCue;

/// One interface sound, by the [AudioVisual] key that names it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UiSound {
    /// GUIMainButtonSound (`Rules+0x188`): an owner-draw button's press, and
    /// the in-game Repair/Sell toggle's click.
    GuiMainButton,
    /// GenericClick (`Rules+0x70C`): a list row picked.
    GenericClick,
    /// GUICheckboxSound: a checkbox toggled.
    GuiCheckbox,
    /// GUIComboOpenSound: a press on a combo's face.
    GuiComboOpen,
    /// GUIComboCloseSound: a pick or dismissal in an open combo list.
    GuiComboClose,
    /// GUIMoveInSound: a shell dialog's slide-in starts.
    GuiMoveIn,
    /// GUIMoveOutSound (`RulesClass+0x19C`): a shell dialog's slide-out starts.
    GuiMoveOut,
    /// ShellButtonSlideSound (`RulesClass+0x750`): a slide-in ends.
    ShellButtonSlide,
    /// OptionsChanged: the main menu's typed code matched.
    OptionsChanged,
    /// SellSound (`[AudioVisual]`): a unit sold back on the dropship
    /// loadout screen (PR 2270's `SellClickSound` default).
    Sell,
    /// GUITabSound: every consumed sidebar tab click, the active tab's
    /// included (Sidebar Action `0x006A7A66`), and a strip page that scrolls.
    GuiTab,
    /// ScoldSound: a strip page with no rows left to scroll.
    Scold,
    /// GUIBuildSound: a sidebar cameo or superweapon press.
    GuiBuild,
    /// GUIOpenSound: the command bar opens.
    GuiOpen,
    /// GUICloseSound: the command bar closes.
    GuiClose,
    /// IncomingMessage: a message line or a page arrives.
    IncomingMessage,
    /// MessageCharTyped: the message list types a character.
    MessageCharTyped,
    /// SystemError: a lobby or room refuses.
    SystemError,
    /// GameForming: a LAN game is listed open.
    GameForming,
    /// GameClosed: a listed LAN game is no longer open.
    GameClosed,
    /// PlayerJoined: a player joins the game room.
    PlayerJoined,
    /// PlayerLeft: a player leaves the game room; `0x750920(Rules+0x6BC)`
    /// while in a channel (`[0xB76B10]` != 0).
    PlayerLeft,
    /// GenericBeep, at a volume multiplier: the Options Sound/Voice preview.
    GenericBeep(f32),
}

impl UiSound {
    /// The sound `rules` name for this cue; `None` while the key is unset.
    pub fn sound_name(self, rules: &RuleSet) -> Option<&str> {
        let general = &rules.general;
        match self {
            Self::GuiMainButton => general.gui_main_button_sound.as_deref(),
            Self::GenericClick => general.generic_click_sound.as_deref(),
            Self::GuiCheckbox => general.gui_checkbox_sound.as_deref(),
            Self::GuiComboOpen => general.gui_combo_open_sound.as_deref(),
            Self::GuiComboClose => general.gui_combo_close_sound.as_deref(),
            Self::GuiMoveIn => general.gui_move_in_sound.as_deref(),
            Self::GuiMoveOut => general.gui_move_out_sound.as_deref(),
            Self::ShellButtonSlide => general.shell_button_slide_sound.as_deref(),
            Self::OptionsChanged => general.options_changed_sound(),
            Self::GuiTab => general.gui_tab_sound.as_deref(),
            Self::Sell => general.sell_sound.as_deref(),
            Self::Scold => general.scold_sound.as_deref(),
            Self::GuiBuild => general.gui_build_sound.as_deref(),
            Self::GuiOpen => general.gui_open_sound(),
            Self::GuiClose => general.gui_close_sound(),
            Self::IncomingMessage => general.incoming_message_sound(),
            Self::MessageCharTyped => general.message_char_typed_sound(),
            Self::SystemError => general.system_error_sound(),
            Self::GameForming => general.game_forming_sound(),
            Self::GameClosed => general.game_closed_sound(),
            Self::PlayerJoined => general.player_joined_sound(),
            Self::PlayerLeft => general.player_left_sound(),
            Self::GenericBeep(_) => general.generic_beep_sound.as_deref(),
        }
    }
}

/// The sound of a shell control's cue (`ui::shell::page`): an owner-draw
/// button's GUIMainButtonSound (`Rules+0x188`), which the button procedure
/// `0x00612B70` plays on every admitted press (`0x0061374B..0x00613771`)
/// in shell and in-game dialogs alike, the checkbox and combo sounds, and
/// a list row's GenericClick.
/// RESIDUAL: a frame-type-0 (sliced PCX) text button also plays
/// GenericClick when it paints pressed after an unpressed type-0 paint
/// (`0x0061323C..0x00613289`); that paint-time cue is not ported. Every
/// in-game dialog button is type 2 or 3 (`0x0060A400`), so it is a shell
/// difference only.
impl From<PageCue> for UiSound {
    fn from(cue: PageCue) -> Self {
        match cue {
            PageCue::Button => Self::GuiMainButton,
            PageCue::ListClick => Self::GenericClick,
            PageCue::Checkbox => Self::GuiCheckbox,
            PageCue::ComboOpen => Self::GuiComboOpen,
            PageCue::ComboClose => Self::GuiComboClose,
        }
    }
}

/// The interface sounds of one event, poll or step, in the order they play.
#[derive(Debug, Default)]
pub struct UiSounds(Vec<UiSound>);

impl UiSounds {
    pub fn push(&mut self, sound: UiSound) {
        self.0.push(sound);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn as_slice(&self) -> &[UiSound] {
        &self.0
    }
}

impl From<UiSound> for UiSounds {
    fn from(sound: UiSound) -> Self {
        Self(vec![sound])
    }
}

impl Extend<UiSound> for UiSounds {
    fn extend<I: IntoIterator<Item = UiSound>>(&mut self, sounds: I) {
        self.0.extend(sounds);
    }
}

/// Plays `sounds` in order under the active `rules`: each the sound its key
/// names from the process audio `catalog`. Nothing plays for a key left
/// unset, nor while there are no rules, no sound player or no audio catalog.
pub fn play_ui_sounds(
    rules: Option<&RuleSet>,
    catalog: Option<&ProcessAudioCatalog>,
    sfx_player: &mut Option<SfxPlayer>,
    sounds: UiSounds,
) {
    let (Some(rules), Some(sfx), Some(catalog)) = (rules, sfx_player.as_mut(), catalog) else {
        return;
    };
    for sound in sounds.0 {
        let Some(sound_id) = sound.sound_name(rules) else {
            if matches!(sound, UiSound::PlayerJoined) {
                log::info!("room join cue: [AudioVisual] PlayerJoined is unset");
            }
            continue;
        };
        if matches!(sound, UiSound::PlayerJoined | UiSound::PlayerLeft) {
            log::info!("room cue {sound:?}: playing {sound_id}");
        }
        match sound {
            UiSound::GenericBeep(volume) => {
                sfx.play_sound_with_volume(sound_id, volume, catalog.sounds());
            }
            _ => {
                sfx.play_sound(sound_id, catalog.sounds());
            }
        }
    }
}

/// Moves the sounds of `events`' control cues, in order, into `sounds`
/// and returns the other events. A list row's GenericClick goes in only
/// with `list_click`; otherwise the page cues it where its list proc does.
pub fn take_page_cues(
    sounds: &mut UiSounds,
    events: Vec<crate::ui::shell::page::PageEvent>,
    list_click: bool,
) -> Vec<crate::ui::shell::page::PageEvent> {
    use crate::ui::shell::page::PageEvent;
    let mut rest = Vec::with_capacity(events.len());
    for event in events {
        match event {
            PageEvent::Cue(PageCue::ListClick) if !list_click => {}
            PageEvent::Cue(cue) => sounds.push(cue.into()),
            event => rest.push(event),
        }
    }
    rest
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::ui::shell::page::PageEvent;

    /// A shell control's cue names the sound its [AudioVisual] key holds.
    #[test]
    fn a_cue_names_the_sound_its_key_holds() {
        // The GUI sounds are read past the `[General]` gate.
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nFlightLevel=500\n[AudioVisual]\nGUIMainButtonSound=MenuClick\n\
             GUICheckboxSound=BoxClick\nGUIComboOpenSound=ListOpen\n\
             GUIComboCloseSound=ListClose\nGenericBeep=Beep\n",
        ))
        .unwrap();
        // GenericClick resolves through the sound registry, not this reader.
        rules.general.generic_click_sound = Some("RowClick".into());
        let name = |cue| UiSound::from(cue).sound_name(&rules);
        assert_eq!(name(PageCue::Button), Some("MenuClick"));
        assert_eq!(name(PageCue::ListClick), Some("RowClick"));
        assert_eq!(name(PageCue::Checkbox), Some("BoxClick"));
        assert_eq!(name(PageCue::ComboOpen), Some("ListOpen"));
        assert_eq!(name(PageCue::ComboClose), Some("ListClose"));
        assert_eq!(UiSound::GenericBeep(0.5).sound_name(&rules), Some("Beep"));
    }

    /// A shell page's cues leave their sounds in event order; a list row's
    /// GenericClick only where the page asks for it.
    #[test]
    fn page_cues_leave_their_sounds_in_order() {
        let events = || {
            vec![
                PageEvent::Cue(PageCue::Button),
                PageEvent::Activated(7),
                PageEvent::Cue(PageCue::ListClick),
                PageEvent::Cue(PageCue::Checkbox),
            ]
        };
        let mut sounds = UiSounds::default();
        let rest = take_page_cues(&mut sounds, events(), false);
        assert_eq!(rest, [PageEvent::Activated(7)]);
        assert_eq!(
            sounds.as_slice(),
            [UiSound::GuiMainButton, UiSound::GuiCheckbox]
        );
        let mut sounds = UiSounds::default();
        take_page_cues(&mut sounds, events(), true);
        assert_eq!(
            sounds.as_slice(),
            [
                UiSound::GuiMainButton,
                UiSound::GenericClick,
                UiSound::GuiCheckbox
            ]
        );
    }
}
