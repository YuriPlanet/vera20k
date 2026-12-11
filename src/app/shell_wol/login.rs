//! `0x10F`'s app adapter: creation from `0x00787010` (after the server list),
//! its widgets on the shell's GUI tree, the pointer and keys into
//! [`WolLoginState`], and its close.

use vera20k_gui::{Key, NodeKind, NodeSpec, Prop, Value};

use super::leaf::{self, Pointer};
use super::service::{self, WolServiceRequest};
use super::{WolEffects, WolPage, WolRuntime, WolShellOwners, WolSlide, WolVisit};
use crate::app::frontend::online_owners::{WolAccountOwner, WolArtOwner};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::{self, ShellLayout};
use crate::app::input::state::MatchInputState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::ui_sound::UiSounds;
use crate::render::gpu::GpuContext;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::modal::WolAccountFormLayout;
use crate::ui::shell::static_reveal::PresentedKind1Static;
use crate::ui::wol_account::{
    AccountSuccess, FieldKind, FormKind, POPUP, VIRTUAL_ID_CONFIRM, VIRTUAL_ID_EMAIL,
    VIRTUAL_ID_PASSWORD, WolAccountForm,
};
use crate::ui::wol_login::*;
use crate::util::config::GameConfig;
use winit::keyboard::{KeyCode, ModifiersState};

pub(crate) fn login_layout(wol: Option<&WolVisit>, gpu: &GpuContext) -> WolLoginLayout {
    let policy = wol
        .and_then(WolVisit::login)
        .map_or(LoginPolicy::Legacy, |login| login.policy);
    shell_layout::on_wide(
        gpu,
        super::wide_pages(wol),
        |w, h, scale| WolLoginLayout::new(w, h, scale, policy),
        WolLoginLayout::widened,
    )
}

/// The open popup's rects on the login page's shell mapping.
pub(crate) fn account_form_layout(
    wol: Option<&WolVisit>,
    gpu: &GpuContext,
) -> Option<WolAccountFormLayout> {
    let form = wol?.login()?.account.as_ref()?;
    let layout = login_layout(wol, gpu);
    Some(crate::ui::shell::modal::wol_account_form_layout_on(
        layout.popup_area(),
        form.fields.len(),
        layout.page.scale,
    ))
}

/// After `0x00787010`'s silent steps (`0x007873CC..0x0078741B`): `0x72C600`
/// art, the empty backdrop and `UI__BeginDialog(0x10F)`. The nickname is the
/// process global the flow prefilled.
pub(super) fn open(
    shell_art: &mut ShellArt,
    mut wol: Option<&mut WolVisit>,
    wol_account: &mut WolAccountOwner,
    wol_art: &mut WolArtOwner,
    login_info: &mut super::login_info::LoginInfo,
    launcher_sign_in: &super::LauncherSignIn,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    game_config: Option<&GameConfig>,
    process_assets: &ProcessAssets,
    renderer: &RendererState,
    options_profile: &RetailOptionsProfile,
) {
    let remembered = super::live_service::remembered_name(
        wol.as_deref()
            .and_then(|visit| visit.live_service.as_ref()),
        launcher_sign_in,
        game_config,
    );
    let last = options_profile.online_name();
    let Some(visit) = wol.as_deref_mut() else {
        return;
    };
    dialogs.reset_to(DIALOG);
    let ui = &mut *dialogs;
    let cx = &mut LoginCx {
        ui,
        globals: wol_account.globals_mut(),
        credentials: &visit.credentials,
    };
    let online = visit.provider == super::WolProvider::Online;
    let login = if online {
        WolLoginState::open_online(cx, remembered.as_deref(), Some(last))
    } else {
        WolLoginState::open(cx)
    };
    visit.page = WolPage::Login(Box::new(login));
    if online {
        super::login_info::refresh(login_info);
    }
    super::leaf::open_art(wol_art, shell_layout, process_assets, renderer, DIALOG);
    let _ = crate::app::shell_skirmish::ensure_skirmish_shell_chrome(
        renderer,
        shell_art,
        process_assets,
        options_profile,
    );
    sync(wol.as_deref(), dialogs, renderer);
}

/// The login page and what it works on; what the tree shows from the model
/// follows.
fn with_login<R>(
    wol: Option<&mut WolVisit>,
    wol_account: &mut WolAccountOwner,
    dialogs: &mut DialogController,
    f: impl FnOnce(&mut WolLoginState, &mut LoginCx<'_>) -> R,
) -> Option<R> {
    let visit: &mut WolVisit = wol?;
    let WolPage::Login(login) = &mut visit.page else {
        return None;
    };
    let ui = dialogs;
    let cx = &mut LoginCx {
        ui,
        globals: wol_account.globals_mut(),
        credentials: &visit.credentials,
    };
    let result = f(login, cx);
    login.refresh(cx);
    Some(result)
}

fn field_autofill_spec(
    form_kind: FormKind,
    field_kind: FieldKind,
    focused_kind: Option<FieldKind>,
    password_filled: bool,
) -> (&'static str, i32, bool) {
    use crate::util::android_editable::{
        HINT_EMAIL, HINT_NEW_PASSWORD, HINT_NEW_USERNAME, HINT_PASSWORD, HINT_USERNAME,
        INPUT_EMAIL, INPUT_NUMBER, INPUT_PASSWORD, INPUT_TEXT,
    };

    if form_kind == FormKind::Register {
        // Isolate Create Account's email field from its password fields:
        // when Google Autofill sees `emailAddress` beside `newPassword`, it
        // classifies the email row as the app's credential username and
        // suggests previously saved org.vera20k usernames instead of the
        // user's saved email addresses. Focusing Email exposes only
        // `emailAddress`; focusing Password/Confirm exposes `newUsername` +
        // `newPassword` (never touching Email); returning to Username after a
        // password is already filled keeps the `newUsername` + `newPassword`
        // session alive (with `focused = -1` so no old-credential popup opens)
        // so username edits still sync via `notifyValueChanged` before commit.
        let email_mode = focused_kind == Some(FieldKind::Email);
        let credential_mode =
            matches!(focused_kind, Some(FieldKind::Password | FieldKind::Confirm))
                || (focused_kind == Some(FieldKind::Name) && password_filled);
        return match field_kind {
            FieldKind::Name | FieldKind::NameOrEmail => {
                (HINT_NEW_USERNAME, INPUT_TEXT, credential_mode)
            }
            FieldKind::Email => (HINT_EMAIL, INPUT_EMAIL, email_mode),
            FieldKind::Password => (HINT_NEW_PASSWORD, INPUT_PASSWORD, credential_mode),
            FieldKind::Confirm => (HINT_NEW_PASSWORD, INPUT_PASSWORD, credential_mode),
            FieldKind::Code => ("", INPUT_NUMBER, false),
        };
    }

    match field_kind {
        FieldKind::Name | FieldKind::NameOrEmail => (HINT_USERNAME, INPUT_TEXT, true),
        FieldKind::Email => (HINT_EMAIL, INPUT_EMAIL, true),
        FieldKind::Password => {
            let hint = if form_kind == FormKind::Reset {
                HINT_NEW_PASSWORD
            } else {
                HINT_PASSWORD
            };
            (hint, INPUT_PASSWORD, true)
        }
        FieldKind::Confirm => (HINT_NEW_PASSWORD, INPUT_PASSWORD, true),
        FieldKind::Code => ("", INPUT_NUMBER, false),
    }
}

/// Publish the open account form's fields to Android's virtual Autofill host.
pub(crate) fn sync_autofill(
    wol: Option<&WolVisit>,
    dialogs: &DialogController,
    renderer: &RendererState,
) {
    use crate::util::android_editable::{EditableField, EditableRect, EditableSnapshot};

    if !crate::util::android_autofill::is_editing() {
        return;
    }

    let Some(visit) = wol else {
        crate::util::android_autofill::sync(&EditableSnapshot::empty());
        return;
    };
    let WolPage::Login(login) = &visit.page else {
        crate::util::android_autofill::sync(&EditableSnapshot::empty());
        return;
    };
    let ui = dialogs;
    let (form, dialog, fields) = if let Some(form) = login.account.as_ref() {
        // Keep Register's virtual fields alive across the email-code Verify
        // step so Autofill still has the new credentials when sign-in commits.
        if form.kind == FormKind::Verify {
            crate::util::android_autofill::await_authentication();
            return;
        }
        let Some(layout) = account_form_layout(wol, &renderer.gpu) else {
            return;
        };
        (
            form,
            POPUP,
            layout
                .fields
                .iter()
                .map(|(_, edit)| *edit)
                .collect::<Vec<_>>(),
        )
    } else if let Some(form) = login.form.as_ref() {
        let layout = login_layout(wol, &renderer.gpu);
        let fields = (0..form.fields.len())
            .filter_map(|index| layout.rect_of(WolAccountForm::field_id(index)))
            .collect::<Vec<_>>();
        (form, DIALOG, fields)
    } else {
        crate::util::android_autofill::sync(&EditableSnapshot::empty());
        return;
    };
    let focused_index = form.focused(ui);
    let focused_kind = form.fields.get(focused_index).map(|field| field.kind);
    let password_filled = form.fields.iter().enumerate().any(|(index, field)| {
        field.kind == FieldKind::Password && !form.autofill_text(ui, index).is_empty()
    });
    let mut out = Vec::with_capacity(fields.len());
    for (index, (account, rect)) in form.fields.iter().zip(fields).enumerate() {
        let (hint, input_type, autofill) =
            field_autofill_spec(form.kind, account.kind, focused_kind, password_filled);
        let focused = index == focused_index;
        let caret = ui
            .control(dialog, WolAccountForm::field_id(index))
            .and_then(|node| ui.gui().edit_state(node))
            .map_or(0, |edit| edit.caret);
        out.push(EditableField {
            id: form.virtual_id(index).unwrap_or(0),
            rect: EditableRect {
                left: rect.x,
                top: rect.y,
                width: rect.w,
                height: rect.h,
            },
            hint,
            input_type,
            text: form.autofill_text(ui, index),
            caret,
            composing: None,
            visible: rect.w > 0 && rect.h > 0,
            autofill,
            focused,
        });
    }
    let focused = if form.kind == FormKind::Register && focused_kind == Some(FieldKind::Name) {
        -1
    } else {
        form.virtual_id(focused_index).unwrap_or(-1)
    };
    crate::util::android_autofill::sync(&EditableSnapshot {
        fields: out,
        focused,
    });
}

/// The system filled one virtual Autofill field.
pub(crate) fn autofill_text(
    wol: Option<&mut WolVisit>,
    wol_account: &mut WolAccountOwner,
    dialogs: &mut DialogController,
    id: i32,
    text: &str,
) {
    with_login(wol, wol_account, dialogs, |login, cx| {
        let form = login.account.as_mut().or(login.form.as_mut());
        let Some(form) = form else {
            return;
        };
        if let Some(index) = form.index_of_virtual_id(id) {
            form.fill_field(cx.ui, index, text);
        }
    });
}

/// A saved credential or generated-password dataset also carries the account
/// name in the email field. Keep a genuine email suggestion that arrived by
/// itself, but never let a password-bearing batch or a non-email account name
/// rewrite the registration email row.
fn filter_autofill_batch(batch: Vec<(i32, String)>) -> Vec<(i32, String)> {
    let fills_password = batch
        .iter()
        .any(|(id, _)| *id == VIRTUAL_ID_PASSWORD || *id == VIRTUAL_ID_CONFIRM);
    batch
        .into_iter()
        .filter(|(id, text)| {
            if *id == VIRTUAL_ID_EMAIL && (fills_password || !text.contains('@')) {
                return false;
            }
            true
        })
        .collect()
}

pub(crate) fn poll_autofill(
    mut wol: Option<&mut WolVisit>,
    wol_account: &mut WolAccountOwner,
    dialogs: &mut DialogController,
    renderer: &RendererState,
    window: &crate::app::state::PlatformWindow,
) {
    let batches = crate::util::android_autofill::take_batches();
    if batches.is_empty() {
        return;
    }
    let mut changed = false;
    for batch in batches {
        for (id, text) in filter_autofill_batch(batch) {
            autofill_text(wol.as_deref_mut(), wol_account, dialogs, id, &text);
            changed = true;
        }
    }
    if changed {
        sync(wol.as_deref(), dialogs, renderer);
        window.request_redraw();
    }
}

/// Fill the open sign-in form from a system credential result.
pub(crate) fn saved_credential(
    wol: Option<&mut WolVisit>,
    wol_account: &mut WolAccountOwner,
    dialogs: &mut DialogController,
    name: &str,
    password: &str,
) -> bool {
    with_login(wol, wol_account, dialogs, |login, cx| {
        if login.account.is_some() {
            return false;
        }
        let Some(form) = login.form.as_mut() else {
            return false;
        };
        crate::util::android_credentials::note_loaded(name, password);
        form.fill_saved_credential(cx.ui, name, password);
        true
    })
    .unwrap_or(false)
}

/// Drain answers from Android's credential provider.
pub(crate) fn poll_saved_credentials(
    mut wol: Option<&mut WolVisit>,
    wol_account: &mut WolAccountOwner,
    dialogs: &mut DialogController,
    renderer: &RendererState,
    window: &crate::app::state::PlatformWindow,
) {
    let Some(result) = crate::util::android_credentials::take() else {
        return;
    };
    if let Some(error) = result.error {
        log::debug!("WOL credential provider: {error}");
        return;
    }
    if let (Some(name), Some(password)) = (result.name, result.password)
        && saved_credential(wol.as_deref_mut(), wol_account, dialogs, &name, &password)
    {
        sync(wol.as_deref(), dialogs, renderer);
        window.request_redraw();
    }
}

/// Puts the top dialog's widgets, the page's or its popup's, on the layout.
fn sync(wol: Option<&WolVisit>, dialogs: &mut DialogController, renderer: &RendererState) {
    let layout = login_layout(wol, &renderer.gpu);
    let scale = layout.page.scale;
    if let Some(rects) = account_form_layout(wol, &renderer.gpu) {
        // Its form built the popup's nodes.
        leaf::sync(
            dialogs,
            &renderer.bit_font,
            POPUP,
            scale,
            || NodeSpec::new(NodeKind::Dialog),
            |id| WolAccountForm::rect_of(&rects, id),
        );
        sync_autofill(wol, dialogs, renderer);
        return;
    }
    if leaf::sync(
        dialogs,
        &renderer.bit_font,
        DIALOG,
        scale,
        || spec(layout.policy),
        |id| layout.rect_of(id),
    )
    .is_none()
    {
        return;
    }
    let ui = dialogs;
    ui.set_prop(
        DIALOG,
        NICKNAME,
        Prop::HitRect,
        Value::Rect(layout.nickname_hit()),
    );
    ui.set_prop(
        DIALOG,
        NICKNAME_DROP,
        Prop::VisibleRows,
        Value::Int(layout.drop_rows()),
    );
    sync_autofill(wol, ui, renderer);
}

/// The widgets back on the layout (edits scrolled to their carets), then
/// what the input asked for; the page's close is recorded in `effects`.
fn finish(
    wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    renderer: &RendererState,
    game_config: Option<&GameConfig>,
    action: Option<WolLoginAction>,
    effects: &mut WolEffects,
) {
    sync(wol.as_deref(), dialogs, renderer);
    if let Some(action) = action {
        dispatch(wol, game_config, action, effects);
    }
}

fn dispatch(
    mut wol: Option<&mut WolVisit>,
    game_config: Option<&GameConfig>,
    action: WolLoginAction,
    effects: &mut WolEffects,
) {
    match action {
        WolLoginAction::Close(result) => {
            effects.slide = Some(WolSlide::LoginClose(result));
        }
        WolLoginAction::Forget { slot, nickname } => {
            // 0x0079A6F0..0x0079A7B6: a lowered match clears AutoLogin, then
            // LastValid.
            if let Some(file) = super::persona::info_file(wol.as_deref(), game_config) {
                let name = nickname.to_ascii_lowercase();
                if file.auto_login().to_ascii_lowercase() == name {
                    file.set_auto_login("");
                }
                if file.last_valid().to_ascii_lowercase() == name {
                    file.set_last_valid("");
                }
            }
            if let Some(visit) = wol.as_deref_mut() {
                visit.credentials.retain(|stored| stored.slot != slot);
            }
            service::request(wol, WolServiceRequest::ForgetCredential { slot });
        }
        // 0x00773E90 needs the registry URL `Manage` and an HTMLPath; a
        // retail install has neither and it returns.
        WolLoginAction::Manage => {}
        WolLoginAction::ForgetSignIn => service::request(wol, WolServiceRequest::ForgetSignIn),
        WolLoginAction::Send(request) => {
            if let Some(visit) = wol {
                visit.account_attempt = visit.account_attempt.wrapping_add(1);
                visit.requests.push(WolServiceRequest::Account {
                    attempt: visit.account_attempt,
                    request,
                });
            }
        }
    }
}

/// The lobby answered the account popup: a refusal shows in it, a sent code
/// moves it on, a confirmed account or new password signs in, and a deleted
/// account's popup says so.
pub(super) fn account_answered(
    mut wol: Option<&mut WolVisit>,
    wol_account: &mut WolAccountOwner,
    dialogs: &mut DialogController,
    renderer: &RendererState,
    game_config: Option<&GameConfig>,
    answer: Result<AccountSuccess, String>,
    effects: &mut WolEffects,
) {
    let action = with_login(wol.as_deref_mut(), wol_account, dialogs, |login, cx| {
        let form = login.account.as_mut().filter(|form| form.busy)?;
        let sign_in = form.answered(cx.ui, answer)?;
        Some(login.signed_up(cx, sign_in))
    });
    finish(wol, dialogs, renderer, game_config, action.flatten(), effects);
}

/// `0x10F`'s teardown has run: Back returns 0 to `WOL_Main` (the welcome
/// again); Login starts the connect over the empty backdrop. The online
/// sign-in is the visit's first page, so its Back leaves WOL.
pub(super) fn commit_close(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    result: u16,
) {
    crate::util::android_credentials::cancel();
    super::leaf::free_art(owners.wol_art, DIALOG);
    if result != LOGIN {
        crate::util::android_autofill::cancel();
        crate::util::android_credentials::clear_loaded();
        if owners
            .wol
            .as_ref()
            .is_some_and(|visit| visit.modern_ui())
        {
            effects.return_from_wol = true;
        } else {
            super::reopen_wol_welcome(owners, rt, effects);
        }
        return;
    }
    if owners.wol_account.generated_guest() {
        crate::util::android_autofill::cancel();
        crate::util::android_credentials::clear_loaded();
    }
    if let Some(visit) = owners.wol.as_mut() {
        visit.page = WolPage::Backdrop { wait: None };
    }
    service::begin_connect(owners, rt, effects);
}

/// A key on `0x10F` or its popup.
pub(super) fn key_press(
    mut wol: Option<&mut WolVisit>,
    wol_account: &mut WolAccountOwner,
    dialogs: &mut DialogController,
    renderer: &RendererState,
    game_config: Option<&GameConfig>,
    live_modifiers: ModifiersState,
    code: Option<KeyCode>,
    text: Option<&str>,
    effects: &mut WolEffects,
) {
    let shift = live_modifiers.shift_key();
    let key = code.and_then(|code| crate::ui::shell::controller::gui_key(code, shift));
    if matches!(key, Some(Key::Enter | Key::Escape)) {
        sync(wol.as_deref(), dialogs, renderer);
    }
    let action = with_login(wol.as_deref_mut(), wol_account, dialogs, |login, cx| match key {
        Some(key @ (Key::Enter | Key::Escape)) => login.dialog_key(cx, key),
        Some(key) => {
            login.edit_key(cx, key);
            None
        }
        None => {
            login.insert_text(cx, text.unwrap_or_default());
            None
        }
    });
    finish(wol, dialogs, renderer, game_config, action.flatten(), effects);
}

pub(super) fn cursor_moved(
    wol: Option<&WolVisit>,
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    cursor_px: (i32, i32),
    renderer: &RendererState,
    sounds: &mut UiSounds,
) {
    sync(wol, dialogs, renderer);
    leaf::pointer(status_line, dialogs, window, cursor_px, sounds, Pointer::Move);
}

/// A button on `0x10F` or its popup.
pub(super) fn mouse(
    mut wol: Option<&mut WolVisit>,
    wol_account: &mut WolAccountOwner,
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    game_config: Option<&GameConfig>,
    cursor_px: (i32, i32),
    renderer: &RendererState,
    effects: &mut WolEffects,
    pressed: bool,
) {
    sync(wol.as_deref(), dialogs, renderer);
    let events = leaf::pointer(
        status_line,
        dialogs,
        window,
        cursor_px,
        &mut effects.sounds,
        if pressed { Pointer::Down } else { Pointer::Up },
    );
    let action = with_login(wol.as_deref_mut(), wol_account, dialogs, |login, cx| {
        login.handle(cx, events)
    });
    finish(wol, dialogs, renderer, game_config, action.flatten(), effects);
}

/// The status help under the pointer (`0x006040B0`). Over the nickname
/// combo's open list it stays the help of the control under the list: the
/// page's hit test takes no notice of the list.
pub(crate) fn status_key<'a>(
    controller: &'a DialogController,
    input: &MatchInputState,
) -> Option<&'a str> {
    let list = controller
        .control(DIALOG, NICKNAME_DROP)
        .and_then(|node| controller.gui().combo_drop_down(node));
    let (x, y) = input.cursor_px();
    if !list.is_some_and(|list| list.popup.rect.contains(x, y)) {
        return leaf::status_key(controller, DIALOG);
    }
    // The control the page's widgets hit under the list; the nickname's
    // edit and its combo share the combo's help.
    let gui = controller.gui();
    let node = gui.hit_at(controller.root_in(DIALOG)?, x, y, false)?;
    let id = u16::try_from(gui.id_of(node)?).ok()?;
    tooltip_key(if id == NICKNAME_DROP { NICKNAME } else { id })
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn password_bearing_batch_skips_email_row() {
        let batch = vec![
            (VIRTUAL_ID_EMAIL, "wrong-account-name".into()),
            (VIRTUAL_ID_PASSWORD, "Generated!Pass1".into()),
            (VIRTUAL_ID_CONFIRM, "Generated!Pass1".into()),
        ];
        assert_eq!(
            filter_autofill_batch(batch),
            vec![
                (VIRTUAL_ID_PASSWORD, "Generated!Pass1".into()),
                (VIRTUAL_ID_CONFIRM, "Generated!Pass1".into()),
            ]
        );
    }

    #[test]
    fn standalone_email_batch_is_preserved() {
        let batch = vec![(VIRTUAL_ID_EMAIL, "player@gmail.com".into())];
        assert_eq!(
            filter_autofill_batch(batch),
            vec![(VIRTUAL_ID_EMAIL, "player@gmail.com".into())]
        );
    }

    #[test]
    fn bare_username_is_rejected_for_email_field() {
        let batch = vec![(VIRTUAL_ID_EMAIL, "SavedPlayerName".into())];
        assert_eq!(filter_autofill_batch(batch), Vec::<(i32, String)>::new());
    }

    #[test]
    fn autofill_field_specs_match_form_semantics() {
        use crate::util::android_editable::{
            HINT_EMAIL, HINT_NEW_PASSWORD, HINT_NEW_USERNAME, HINT_PASSWORD, HINT_USERNAME,
            INPUT_EMAIL, INPUT_NUMBER, INPUT_PASSWORD, INPUT_TEXT,
        };

        assert_eq!(
            field_autofill_spec(
                FormKind::SignIn,
                FieldKind::Name,
                Some(FieldKind::Name),
                false
            ),
            (HINT_USERNAME, INPUT_TEXT, true)
        );
        assert_eq!(
            field_autofill_spec(
                FormKind::SignIn,
                FieldKind::Password,
                Some(FieldKind::Password),
                false
            ),
            (HINT_PASSWORD, INPUT_PASSWORD, true)
        );
        assert_eq!(
            field_autofill_spec(
                FormKind::Delete,
                FieldKind::Password,
                Some(FieldKind::Password),
                false
            ),
            (HINT_PASSWORD, INPUT_PASSWORD, true)
        );
        // Register focused on Username before password is filled hides Autofill.
        assert_eq!(
            field_autofill_spec(
                FormKind::Register,
                FieldKind::Name,
                Some(FieldKind::Name),
                false
            ),
            (HINT_NEW_USERNAME, INPUT_TEXT, false)
        );
        assert_eq!(
            field_autofill_spec(
                FormKind::Register,
                FieldKind::Email,
                Some(FieldKind::Name),
                false
            ),
            (HINT_EMAIL, INPUT_EMAIL, false)
        );
        // Register focused on Username AFTER password is filled keeps the
        // credential session alive (`newUsername` + `newPassword`) so edits
        // update the session via `notifyValueChanged` without restarting it.
        assert_eq!(
            field_autofill_spec(
                FormKind::Register,
                FieldKind::Name,
                Some(FieldKind::Name),
                true
            ),
            (HINT_NEW_USERNAME, INPUT_TEXT, true)
        );
        assert_eq!(
            field_autofill_spec(
                FormKind::Register,
                FieldKind::Password,
                Some(FieldKind::Name),
                true
            ),
            (HINT_NEW_PASSWORD, INPUT_PASSWORD, true)
        );
        assert_eq!(
            field_autofill_spec(
                FormKind::Register,
                FieldKind::Email,
                Some(FieldKind::Name),
                true
            ),
            (HINT_EMAIL, INPUT_EMAIL, false)
        );
        // Register focused on Email exposes ONLY Email (no password nodes).
        assert_eq!(
            field_autofill_spec(
                FormKind::Register,
                FieldKind::Email,
                Some(FieldKind::Email),
                true
            ),
            (HINT_EMAIL, INPUT_EMAIL, true)
        );
        assert_eq!(
            field_autofill_spec(
                FormKind::Register,
                FieldKind::Name,
                Some(FieldKind::Email),
                true
            ),
            (HINT_NEW_USERNAME, INPUT_TEXT, false)
        );
        assert_eq!(
            field_autofill_spec(
                FormKind::Register,
                FieldKind::Password,
                Some(FieldKind::Email),
                true
            ),
            (HINT_NEW_PASSWORD, INPUT_PASSWORD, false)
        );
        // Register focused on Password exposes newUsername + newPassword, hides Email.
        assert_eq!(
            field_autofill_spec(
                FormKind::Register,
                FieldKind::Name,
                Some(FieldKind::Password),
                false
            ),
            (HINT_NEW_USERNAME, INPUT_TEXT, true)
        );
        assert_eq!(
            field_autofill_spec(
                FormKind::Register,
                FieldKind::Email,
                Some(FieldKind::Password),
                false
            ),
            (HINT_EMAIL, INPUT_EMAIL, false)
        );
        assert_eq!(
            field_autofill_spec(
                FormKind::Register,
                FieldKind::Password,
                Some(FieldKind::Password),
                false
            ),
            (HINT_NEW_PASSWORD, INPUT_PASSWORD, true)
        );
        assert_eq!(
            field_autofill_spec(
                FormKind::Reset,
                FieldKind::Password,
                Some(FieldKind::Password),
                false
            ),
            (HINT_NEW_PASSWORD, INPUT_PASSWORD, true)
        );
        assert_eq!(
            field_autofill_spec(
                FormKind::Reset,
                FieldKind::Code,
                Some(FieldKind::Code),
                false
            ),
            ("", INPUT_NUMBER, false)
        );
    }
}
