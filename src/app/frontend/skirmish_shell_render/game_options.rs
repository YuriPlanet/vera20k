//! VERA's Game Options box over the skirmish page
//! (`ui::skirmish_shell::game_options`), drawn as the room draws its own
//! (`multiplayer_setup.rs`): the online lobby's box art, its type-3 OK,
//! then its sliders and checkboxes.

use super::SkirmishShellChromeAtlas;
use super::chrome::type3_button_frames;
use super::gui_paint::{ButtonArt, GuiStyle, POPUP_DEPTHS, paint_gui_with};
use super::text::button_label_color_for_disabled;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::types::ImeState;
use crate::app::strings::Strings;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::hud_paint::Material;
use crate::render::shell_paint;
use crate::render::shell_text::ShellTextDraw;
use crate::ui::shell::controller::DialogController;
use crate::ui::skirmish_shell::SkirmishShellState;
use crate::ui::skirmish_shell::game_options::{GameOptionsControl, GameOptionsLayout, sync};

/// The open box's art and controls, then its text, over the page: the
/// box's widgets ([`crate::ui::skirmish_shell::game_options::sync`]) through
/// the shared painter, its OK first.
pub(super) fn push_game_options_box(
    sprites: &mut Vec<SpriteInstance>,
    texts: &mut Vec<ShellTextDraw>,
    ime: &ImeState,
    bit_font: &BitFont,
    shell_art: &ShellArt,
    shell: &SkirmishShellState,
    dialogs: &mut DialogController,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    atlas: &SkirmishShellChromeAtlas,
    layout: &GameOptionsLayout,
) {
    // The Superweapons page is the top dialog while it is open. Syncing Game
    // Options under it would push Game Options over the page, and the page's
    // own sync would push the page again, on every redraw.
    if shell.superweapons().is_some() {
        return;
    }
    let Some(open) = shell.game_options() else {
        return;
    };
    let Some(root) = sync(dialogs, &open, layout) else {
        return;
    };
    let gui = dialogs.gui();
    let ok_id = GameOptionsControl::Ok.id();
    let ok = gui.find_id(root, ok_id);
    // OK shows pushed while its press holds it.
    let ok_pressed = ok.is_some_and(|ok| gui.pressed() == Some(ok));
    let scale = layout.scale;
    sprites.extend(shell_paint::paint_modal_sprites(
        atlas
            .ra2_dialog_background
            .or_else(|| atlas.mode_two_dialog_background(None)),
        type3_button_frames(atlas),
        layout.dialog,
        &[],
        scale,
        POPUP_DEPTHS,
    ));
    let text_of = |id: i32| (id == ok_id).then(|| strings.label("GUI:OK", "OK"));
    let pressed_of = |id: i32| (id == ok_id).then_some(ok_pressed);
    let ok_style = GuiStyle {
        buttons: ButtonArt::Modal,
        text_of: Some(&text_of),
        pressed_of: Some(&pressed_of),
        rgb: button_label_color_for_disabled(false),
        ..Default::default()
    };
    if let Some(ok) = ok {
        let ok = paint_gui_with(
            ime,
            bit_font,
            shell_art,
            dialogs,
            rules,
            strings,
            atlas,
            gui,
            ok,
            scale,
            &[],
            ok_style,
        );
        sprites.extend(ok.lane(Material::Controls).copied());
        texts.extend(ok.texts);
    }
    let superweapons_id = GameOptionsControl::Superweapons.id();
    let profiles_id = GameOptionsControl::Profiles.id();
    let prev_id = GameOptionsControl::PrevPage.id();
    let next_id = GameOptionsControl::NextPage.id();
    let art_of = |id: i32| {
        if id == superweapons_id || id == profiles_id || id == prev_id || id == next_id {
            Some(ButtonArt::ModalSliced)
        } else {
            None
        }
    };
    let widgets = paint_gui_with(
        ime,
        bit_font,
        shell_art,
        dialogs,
        rules,
        strings,
        atlas,
        gui,
        root,
        scale,
        &[],
        GuiStyle {
            art_of: Some(&art_of),
            grey_disabled_sliced_buttons: true,
            ..Default::default()
        },
    );
    sprites.extend(widgets.lane(Material::Controls).copied());
    texts.extend(widgets.texts);
}
