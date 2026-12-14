//! VERA's Superweapons box over the skirmish page
//! (`ui::skirmish_shell::superweapons`), drawn as Game Options is: the same
//! box art, then one text-and-trackbar row per superweapon.

use super::SkirmishShellChromeAtlas;
use super::gui_paint::{ButtonArt, GuiStyle, POPUP_DEPTHS, paint_gui_with};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::types::ImeState;
use crate::app::strings::Strings;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::hud_paint::Material;
use crate::render::shell_paint;
use crate::render::shell_text::ShellTextDraw;
use crate::ui::shell::controller::DialogController;
use crate::ui::skirmish_shell::superweapons::{self, SuperweaponBox, SuperweaponLayout, sync};

/// The open box's art and rows, then its text, over the page.
#[allow(clippy::too_many_arguments)]
pub(super) fn push_superweapon_box(
    sprites: &mut Vec<SpriteInstance>,
    texts: &mut Vec<ShellTextDraw>,
    ime: &ImeState,
    bit_font: &BitFont,
    shell_art: &ShellArt,
    open: Option<&SuperweaponBox>,
    dialogs: &mut DialogController,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    atlas: &SkirmishShellChromeAtlas,
    layout: &SuperweaponLayout,
) {
    // The caller hands the open box in: a render file names no layer above its
    // own, so the shell state stays in the entry layer.
    let Some(open) = open else {
        return;
    };
    let Some(root) = sync(dialogs, open, layout) else {
        return;
    };
    let scale = layout.scale;
    sprites.extend(shell_paint::paint_modal_sprites(
        atlas
            .ra2_dialog_background
            .or_else(|| atlas.mode_two_dialog_background(None)),
        super::chrome::type3_button_frames(atlas),
        layout.dialog,
        &[],
        scale,
        POPUP_DEPTHS,
    ));
    // Row captions come from the rules' own `UIName=`, resolved by the game's
    // CSF table so the page reads as the sidebar does; a type without it keeps
    // its name.
    let captions: Vec<String> = open
        .page()
        .rows()
        .iter()
        .map(|row| {
            strings
                .table()
                .and_then(|csf| csf.get(&row.label))
                .map(str::to_owned)
                .unwrap_or_else(|| row.name.clone())
        })
        .collect();
    let text_of = |id: i32| {
        let index = superweapons::row_of_label(id)?;
        captions.get(index).cloned()
    };
    let gui = dialogs.gui();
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
            buttons: ButtonArt::ModalSliced,
            text_of: Some(&text_of),
            ..GuiStyle::default()
        },
    );
    sprites.extend(widgets.lane(Material::Controls).copied());
    texts.extend(widgets.texts);
}