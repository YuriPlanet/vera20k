//! `0x10F`'s left-side children: its widgets through the generic painter,
//! the two labels, and the nickname combo's NewEdit inside the combo's face
//! with the drop list's rows. VERA Online shows its sign-in form, the
//! lobby's counts, and its popups
//! over them. The WOL page compositor draws them over its own backdrop and
//! chrome.

use vera20k_gui::NodeKind;

use super::gui_paint::{self, ButtonArt, EditFace, GuiStyle, HostRows};
use super::wol_lobby::{POPUP_DEPTHS, WolLobbyPaint};
use crate::app::frontend::state::FrontendState;
use crate::app::input::ime::ImeState;
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::render::bit_font::BitFont;
use crate::render::hud_paint::{HudPaint, Material};
use crate::render::shell_paint;
use crate::render::skirmish_shell_chrome::SkirmishShellChromeAtlas;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::ShellScale;
use crate::ui::shell::modal::{WolAccountFormLayout};
use crate::ui::wol_account::{
    FIRST_CAPTION, FORM_CANCEL, FORM_OK, FORM_STATUS, POPUP, WolAccountForm,
};
use crate::ui::wol_login::{
    CAPTIONS_TEXT, COUNTS_TEXT, DIALOG, HEADING_TEXT,
    LABEL_KEYS, LABELS, LoginPolicy, NICKNAME, NICKNAME_DROP,
    STATUS_TEXT, WolLoginLayout, WolLoginState,
};

/// `0x10F`'s widgets and the statics whose text the page keeps; gamemd's
/// page adds the combo's NewEdit, VERA online's has its form in its place.
pub(crate) fn paint_wol_login_children(
    ime: &ImeState,
    bit_font: &BitFont,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    login: &WolLoginState,
    layout: &WolLoginLayout,
) -> HudPaint {
    let ui = &frontend.shell_controller;
    let (gui, Some(root), Some(atlas)) = (
        ui.gui(),
        ui.root_in(DIALOG),
        frontend.skirmish_shell_chrome.as_ref(),
    ) else {
        return HudPaint::default();
    };
    let scale = layout.page.scale;
    let label = |key: &str| process_assets.csf_text(key);
    let text_of = |id: i32| {
        let id = u16::try_from(id).ok()?;
        let at = |ids: [u16; 2]| ids.iter().position(|other| *other == id);
        if let Some(index) = at(LABELS) {
            return Some(label(LABEL_KEYS[index]));
        }
        let form = login.form.as_ref()?;
        if let Some(index) = at(CAPTIONS_TEXT) {
            return Some(label(form.fields.get(index)?.label));
        }
        if let Some(index) = at(COUNTS_TEXT) {
            let (key, count) = frontend.login_info.counts().nth(index)?;
            return Some(crate::i18n::fill(&label(key), &[("count", &count)]));
        }
        match id {
            HEADING_TEXT => Some(label("VERA:OnlineWelcome")),
            STATUS_TEXT => Some(form.status.clone()),
            _ => None,
        }
    };
    let rows_of = |id| {
        (id == i32::from(NICKNAME_DROP)).then(|| {
            login
                .rows
                .iter()
                .map(|row| (row.nickname.clone(), u32::MAX))
                .collect::<HostRows>()
        })
    };
    let style = GuiStyle {
        text_of: Some(&text_of),
        rows_of: Some(&rows_of),
        ..Default::default()
    };
    if layout.policy == LoginPolicy::Account && login.form.is_some() {
        // VERA online: the welcome, the sign-in form and the counts, straight
        // over the art.
        return gui_paint::paint_gui_styled(
            ime,
            bit_font,
            frontend,
            match_state,
            process_assets,
            gui,
            root,
            scale,
            &[],
            style,
        );
    }
    // The panel holds every control but the combo's NewEdit.
    let children = gui.tree().children(root).unwrap_or_default();
    let panel = children
        .iter()
        .find(|node| gui.tree().kind(**node) == Ok(NodeKind::Panel));
    let mut paint = panel.map_or_else(HudPaint::default, |panel| {
        gui_paint::paint_gui_styled(
            ime,
            bit_font,
            frontend,
            match_state,
            process_assets,
            gui,
            *panel,
            scale,
            &[],
            style,
        )
    });
    // The combo's NewEdit has no frame of its own: its caret and text paint
    // in the face's text area, its window. ComboDrop's edit-child geometry
    // is untraced; the face's text rect stands in for it.
    if let Some(node) = ui.control(DIALOG, NICKNAME) {
        let face = |id: i32| (id == i32::from(NICKNAME)).then_some(EditFace::ComboText);
        let style = GuiStyle {
            edit_face_of: Some(&face),
            ..style
        };
        gui_paint::paint_gui_into(
            &mut paint,
            ime,
            bit_font,
            frontend,
            match_state,
            process_assets,
            Some(atlas),
            gui,
            node,
            scale,
            &[],
            style,
        );
    }
    paint
}

/// VERA online's popups on Red Alert 2's box art, as the online Create Game
/// box: a caption and edit per field, OK and Cancel, and the status line.
pub(crate) fn paint_wol_account_form(
    ime: &ImeState,
    bit_font: &BitFont,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    form: &WolAccountForm,
    layout: &WolAccountFormLayout,
    scale: ShellScale,
) -> WolLobbyPaint {
    let mut paint = WolLobbyPaint::default();
    let ui = &frontend.shell_controller;
    let (Some(atlas), Some(root)) = (frontend.skirmish_shell_chrome.as_ref(), ui.root_in(POPUP))
    else {
        return paint;
    };
    let style = GuiStyle::popup();
    let background = atlas
        .ra2_dialog_background
        .or_else(|| atlas.mode_two_dialog_background(None));
    paint.controls = shell_paint::paint_modal_sprites(
        background,
        Default::default(),
        layout.dialog,
        &[],
        scale,
        POPUP_DEPTHS,
    );
    let text_of = |id: i32| {
        let id = u16::try_from(id).ok()?;
        match id {
            FORM_OK => Some(process_assets.csf_text("GUI:OK")),
            FORM_CANCEL => Some(process_assets.csf_text("GUI:Cancel")),
            FORM_STATUS => Some(form.status.clone()),
            _ => Some(
                process_assets.csf_text(
                    form.fields
                        .get(usize::from(id.checked_sub(FIRST_CAPTION)?))?
                        .label,
                ),
            ),
        }
    };
    let ok_enabled = form.ok_enabled(ui);
    let enabled_of = |id| (id == i32::from(FORM_OK)).then_some(ok_enabled);
    let style = GuiStyle {
        text_of: Some(&text_of),
        enabled_of: Some(&enabled_of),
        ..style
    };
    let widgets = gui_paint::paint_gui_styled(
        ime,
        bit_font,
        frontend,
        match_state,
        process_assets,
        ui.gui(),
        root,
        scale,
        &[],
        style,
    );
    paint
        .controls
        .extend(widgets.lane(Material::Controls).copied());
    paint.texts = widgets.texts;
    paint
}
