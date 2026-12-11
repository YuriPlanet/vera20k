//! My Information `0x114`: the driver `0x00799D30` after its server-list
//! wait, the page's init and the persona writes of its proc `0x00799080`.
//! The model is [`crate::ui::wol_my_info`]; `wolinfoMD.ini` goes through
//! [`super::persona`].

use vera20k_gui::NodeId;

use super::leaf::{self, Pointer};
use super::service::{self, WolServiceRequest};
use super::{WolEffects, WolPage, WolRuntime, WolShellOwners, WolSlide, WolVisit};
use crate::app::frontend::online_owners::{WolAccountOwner, WolArtOwner};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::{self, ShellLayout};
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::persistence::wol_profile::WolPersona;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::render::gpu::GpuContext;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::page::PageEvent;
use crate::ui::shell::static_reveal::PresentedKind1Static;
use crate::ui::skirmish_shell::{SkirmishComboItem, SkirmishCountryChoice};
use crate::ui::wol_my_info::*;
use crate::util::config::GameConfig;

fn view(persona: &WolPersona) -> MyInfoPersona {
    MyInfoPersona {
        server: persona.server.clone(),
        locale: persona.locale,
        country: persona.country,
        color: persona.color,
        match_by_res: persona.match_by_res,
    }
}

/// `0x799080`'s AutoLogin check against the current `[0xB73E40]`
/// (`0x00799AF3`, `0x00799279`).
fn auto_login_names(
    wol: Option<&WolVisit>,
    wol_account: &WolAccountOwner,
    game_config: Option<&GameConfig>,
) -> bool {
    let auto_login = super::persona::info_file(wol, game_config)
        .map(|file| file.auto_login())
        .unwrap_or_default();
    wol_account.auto_login_names(&auto_login)
}

/// `0x4E3A00`'s rows: `GUI:RandomEx` (-2), then the multiplayer countries
/// by their item data.
fn country_rows(
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
) -> Vec<MyInfoRow> {
    let items = rules
        .map(crate::ui::skirmish_shell::country_choices)
        .unwrap_or_default();
    items
        .into_iter()
        .map(|item| match item {
            SkirmishComboItem::Country(SkirmishCountryChoice::Country(country)) => MyInfoRow::text(
                crate::app::frontend::skirmish_shell_render::combo_item_label(rules, strings, item),
                crate::app::frontend::skirmish_shell_render::side_item_data_for_country(country),
            ),
            _ => MyInfoRow::text(strings.text("GUI:RandomEx"), -2),
        })
        .collect()
}

/// `0x4E43C0` releases every colour, so `0x4E45A0` lists
/// `GUI:RandomAsSymbols` (-2) and every swatch: gamemd's eight, then VERA's
/// extra lobby colours.
fn color_rows(rules: Option<&crate::rules::ruleset::RuleSet>, strings: &Strings) -> Vec<MyInfoRow> {
    crate::ui::skirmish_shell::available_color_choices(
        crate::app::shell_rules::lobby_colors(rules),
        None,
        [],
    )
    .into_iter()
    .map(|item| match item {
        SkirmishComboItem::Color(index) => MyInfoRow {
            text: String::new(),
            data: index as i32,
            swatch: Some(index),
        },
        _ => MyInfoRow::text(
            crate::app::frontend::skirmish_shell_render::combo_item_label(rules, strings, item),
            -2,
        ),
    })
    .collect()
}

/// The driver past `0x797640` (`0x00799E47..0x00799E70`): the art, then
/// `0x114`. Its locale combo asks the service for the count (API+0xD0).
/// The ladder requests (`0x00799DAD..0x00799E47`) need the ladder service
/// `[0xAC1170]`; none is modelled, so none is sent.
pub(super) fn open(
    shell_art: &mut ShellArt,
    wol: Option<&mut WolVisit>,
    wol_account: &WolAccountOwner,
    wol_art: &mut WolArtOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    game_config: Option<&GameConfig>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    options_profile: &RetailOptionsProfile,
) {
    let nickname = wol_account.nickname().to_owned();
    let persona = super::persona::load(wol.as_deref(), game_config, strings, &nickname);
    let texts = super::persona::profile_texts(strings, &nickname, &persona);
    let auto_login = auto_login_names(wol.as_deref(), wol_account, game_config);
    let default_text = strings.text(DEFAULT_KEY);
    let unknown = strings.text(UNKNOWN_STATS_KEY);
    let countries = country_rows(rules, strings);
    let colors = color_rows(rules, strings);
    let Some(visit) = wol.as_deref() else {
        return;
    };
    let nicknames = visit
        .credentials
        .iter()
        .filter(|stored| NICKNAME_SLOTS.contains(&stored.slot) && !stored.nickname.is_empty())
        .map(|stored| MyInfoRow::text(stored.nickname.clone(), stored.slot as i32))
        .collect();
    // 0x7896A0: one record is a placeholder; otherwise records 1.. by the
    // name after the first ':'.
    let servers = (visit.servers.len() != 1).then(|| {
        visit
            .servers
            .iter()
            .skip(1)
            .map(|server| server.persona_server().to_owned())
            .collect()
    });
    let rows = MyInfoRows {
        nicknames,
        default_text,
        servers,
        locales: Vec::new(),
        countries,
        colors,
    };
    super::leaf::open_art(wol_art, shell_layout, process_assets, renderer, DIALOG);
    let _ = crate::app::shell_skirmish::ensure_skirmish_shell_chrome(
        renderer,
        shell_art,
        process_assets,
        options_profile,
    );
    dialogs.reset_to(DIALOG);
    let Some(root) = sync(dialogs, renderer) else {
        return;
    };
    let gui = dialogs.gui_mut();
    let persona = view(&persona);
    let page = WolMyInfoPage::open(
        gui, root, rows, &nickname, &persona, texts, auto_login, &unknown,
    );
    if let Some(visit) = wol {
        visit.page = WolPage::MyInformation(Box::new(page));
        visit.requests.push(WolServiceRequest::LocaleCount);
    }
}

/// API+0xD0's count fills `0x62A` (`0x00798F50`) and selects the persona's
/// locale.
pub(super) fn locale_count(
    mut wol: Option<&mut WolVisit>,
    wol_account: &WolAccountOwner,
    dialogs: &mut DialogController,
    game_config: Option<&GameConfig>,
    strings: &Strings,
    renderer: &RendererState,
    count: i32,
) {
    let nickname = wol_account.nickname().to_owned();
    let persona = super::persona::load(wol.as_deref(), game_config, strings, &nickname);
    let rows = crate::ui::wol_persona::locale_rows(
        (0..count.max(0)).map(|locale| (locale, strings.text(&format!("WOL:Locale{locale:02}")))),
    );
    let rows = (rows.into_iter())
        .map(|row| MyInfoRow::text(row.text, row.locale))
        .collect();
    with_page(wol.as_deref_mut(), dialogs, renderer, |page, gui, root| {
        page.fill_locales(gui, root, rows, persona.locale)
    });
}

pub(crate) fn page(wol: Option<&WolVisit>) -> Option<&WolMyInfoPage> {
    match &wol?.page {
        WolPage::MyInformation(page) => Some(page),
        _ => None,
    }
}

/// Runs `f` on the page and its widgets.
fn with_page<R>(
    wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    renderer: &RendererState,
    f: impl FnOnce(&mut WolMyInfoPage, &mut vera20k_gui::Gui, NodeId) -> R,
) -> Option<R> {
    let root = sync(dialogs, renderer)?;
    match &mut wol?.page {
        WolPage::MyInformation(page) => Some(f(page, dialogs.gui_mut(), root)),
        _ => None,
    }
}

/// The page's widgets, for a reader of their state.
pub(crate) fn root(controller: &DialogController) -> Option<NodeId> {
    leaf::root(controller, DIALOG)
}

pub(super) fn page_open(wol: Option<&WolVisit>) -> bool {
    page(wol).is_some()
}

pub(crate) fn layout(gpu: &GpuContext) -> WolMyInfoLayout {
    shell_layout::on(gpu, WolMyInfoLayout::new)
}

/// Builds and places `0x114`'s widgets; the root.
pub(crate) fn sync(controller: &mut DialogController, renderer: &RendererState) -> Option<NodeId> {
    let layout = layout(&renderer.gpu);
    leaf::sync(
        controller,
        &renderer.bit_font,
        DIALOG,
        layout.page.scale,
        spec,
        |id| layout.rect_of(id),
    )
}

/// Combo `control`'s open drop list.
pub(crate) fn drop_down(
    controller: &DialogController,
    control: u16,
) -> Option<vera20k_gui::ComboDropDown> {
    let gui = controller.gui();
    gui.combo_drop_down(gui.find_id(leaf::root(controller, DIALOG)?, control.into())?)
}

/// Run one control's persona write or account change at once; Close's
/// slide is recorded in `effects`.
fn apply(
    mut wol: Option<&mut WolVisit>,
    wol_account: &mut WolAccountOwner,
    dialogs: &mut DialogController,
    game_config: Option<&GameConfig>,
    strings: &Strings,
    renderer: &RendererState,
    action: MyInfoAction,
    effects: &mut WolEffects,
) {
    let nickname = wol_account.nickname().to_owned();
    // LoadRecord, the setter, then SaveProfileToINI (dirty only).
    let write = |wol: Option<&WolVisit>, set: &dyn Fn(&mut WolPersona)| {
        let mut record = super::persona::load(wol, game_config, strings, &nickname);
        set(&mut record);
        super::persona::save(wol, game_config, strings, &mut record, &nickname);
    };
    match action {
        MyInfoAction::Nickname { slot } => {
            // 0x007991C7: the slot's nickname replaces [0xB73E40]; the
            // password is untouched.
            let name = wol
                .as_deref()
                .and_then(|visit| {
                    visit
                        .credentials
                        .iter()
                        .find(|stored| slot != -1 && stored.slot as i32 == slot)
                })
                .map(|stored| stored.nickname.clone())
                .unwrap_or_default();
            // 0x00799222: the clear frees the buffer; a stored slot's
            // nickname allocates it again (0x007B48D0).
            wol_account.set_nickname(name.clone());
            wol_account.set_nickname_allocated(slot != -1 && !name.is_empty());
            let persona = super::persona::load(wol.as_deref(), game_config, strings, &name);
            let texts = super::persona::profile_texts(strings, &name, &persona);
            let auto_login = auto_login_names(wol.as_deref(), wol_account, game_config);
            let persona = view(&persona);
            with_page(wol.as_deref_mut(), dialogs, renderer, |page, gui, root| {
                page.nickname_changed(gui, root, &persona, texts, !name.is_empty(), auto_login)
            });
        }
        MyInfoAction::Server(text) => {
            write(wol.as_deref(), &|record| record.set_server(&text));
        }
        MyInfoAction::Locale(locale) => {
            write(wol.as_deref(), &|record| record.set_locale(locale, 3));
        }
        MyInfoAction::Country(value) => {
            write(wol.as_deref(), &|record| record.set_country(value));
        }
        MyInfoAction::Color(value) => {
            write(wol.as_deref(), &|record| record.set_color(value));
        }
        MyInfoAction::MatchSameRes(value) => {
            write(wol.as_deref(), &|record| record.set_match_by_res(value));
        }
        MyInfoAction::AutoLogin(checked) => {
            if let Some(file) = super::persona::info_file(wol.as_deref(), game_config) {
                if checked {
                    file.set_auto_login(&nickname);
                } else if file.auto_login().to_ascii_lowercase() == nickname.to_ascii_lowercase() {
                    file.set_auto_login("");
                }
            }
        }
        MyInfoAction::Forget { name, slot } => {
            // 0x007996A5..0x0079978E: a lowered match clears AutoLogin, then
            // LastValid; a stored slot is cleared (API+0x94).
            if let Some(file) = super::persona::info_file(wol.as_deref(), game_config) {
                let name = name.to_ascii_lowercase();
                if file.auto_login().to_ascii_lowercase() == name {
                    file.set_auto_login("");
                }
                if file.last_valid().to_ascii_lowercase() == name {
                    file.set_last_valid("");
                }
            }
            if slot != -1 {
                if let Some(visit) = wol.as_deref_mut() {
                    visit
                        .credentials
                        .retain(|stored| stored.slot as i32 != slot);
                }
                service::request(
                    wol.as_deref_mut(),
                    WolServiceRequest::ForgetCredential { slot: slot as u32 },
                );
            }
            // 0x77A8D0's clear is repainted at once by the default record
            // (0x00778710) through 0x77A9F0 with no name.
            let default = super::persona::load(wol.as_deref(), game_config, strings, "");
            let texts = super::persona::profile_texts(strings, "", &default);
            let default = view(&default);
            with_page(wol.as_deref_mut(), dialogs, renderer, |page, gui, root| {
                page.refresh(gui, root, &default, texts)
            });
        }
        MyInfoAction::Close(control) => {
            effects.slide = Some(WolSlide::MyInfoClose(control));
        }
        // 0x00773E90 needs the registry URL and an HTMLPath; a retail
        // install has neither and it returns.
        MyInfoAction::Browser(_) => {}
    }
}

/// `0x114`'s teardown has run (`0x0072CA10` frees the art). Back sets mode
/// 0 and the welcome runs again. Play Buddy (`0x0079916B`) wrote mode 5
/// with return mode 6: mode 5's login category is 1, so `WOL_Main` runs the
/// login flow first (`0x0077B3AA`), then the Buddy List runner.
pub(crate) fn commit_close(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    control: u16,
) {
    super::leaf::free_art(owners.wol_art, DIALOG);
    if control != PLAY_BUDDY {
        super::reopen_wol_welcome(owners, rt, effects);
        return;
    }
    let Some(visit) = owners.wol.as_mut() else {
        return;
    };
    visit.mode = Some(crate::ui::wol_shell::WolMode::PlayBuddy);
    visit.return_mode = Some(crate::ui::wol_shell::WolMode::MyInformation);
    visit.page = WolPage::Backdrop { wait: None };
    super::apply_wol_preferences(owners.wol.as_mut(), owners.wol_preferences, rt.audio);
    service::begin_flow(owners, rt, effects);
}

pub(super) fn cursor_moved(
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    cursor_px: (i32, i32),
    renderer: &RendererState,
    sounds: &mut UiSounds,
) {
    sync(dialogs, renderer);
    leaf::pointer(status_line, dialogs, window, cursor_px, sounds, Pointer::Move);
}

pub(super) fn mouse(
    mut wol: Option<&mut WolVisit>,
    wol_account: &mut WolAccountOwner,
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    game_config: Option<&GameConfig>,
    cursor_px: (i32, i32),
    strings: &Strings,
    renderer: &RendererState,
    effects: &mut WolEffects,
    pressed: bool,
) {
    if sync(dialogs, renderer).is_none() {
        return;
    }
    let events = leaf::pointer(
        status_line,
        dialogs,
        window,
        cursor_px,
        &mut effects.sounds,
        if pressed { Pointer::Down } else { Pointer::Up },
    );
    for event in events {
        // CBN_SELCHANGE, a box's BS_AUTOCHECKBOX flip, a released button.
        let action = with_page(wol.as_deref_mut(), dialogs, renderer, |page, gui, root| {
            match event {
                PageEvent::Picked(id, row) => usize::try_from(row)
                    .ok()
                    .and_then(|row| page.select(id, row)),
                PageEvent::Toggled(id, checked) => WolMyInfoPage::toggle(id, checked),
                PageEvent::Activated(id) => page.activate(gui, root, id),
                _ => None,
            }
        });
        match action {
            Some(Some(action)) => apply(
                wol.as_deref_mut(),
                wol_account,
                dialogs,
                game_config,
                strings,
                renderer,
                action,
                effects,
            ),
            Some(None) => {}
            None => return,
        }
    }
}
