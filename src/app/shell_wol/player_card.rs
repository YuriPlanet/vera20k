//! VERA's player card over the online lobby ([`WolPlayerCard`]): its box,
//! what it shows of the player from the lobby's tables, and its buttons.
//! Message opens the page dialog `0xCF` on the player, Add or Remove Buddy
//! goes through the buddy mirror, Full Profile opens the player's page on
//! vera20k.org, and Close, Escape or a press outside the box closes it.
//! Your own card's Change Country drops `0xFE`'s country list below the
//! Country row; a pick is kept in VERA.INI and sent to the lobby.

use winit::keyboard::KeyCode;

use super::lobby::WolLobbyGlobals;
use super::service::WolServiceRequest;
use crate::app::frontend::online_owners::{WolAccountOwner, WolArtOwner};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::shell_wol::WolVisit;
use crate::app::shell_wol::buddies::WolBuddies;
use crate::app::strings::Strings;
use crate::app::web_link;
use crate::render::gpu::GpuContext;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::modal::{WolPlayerCardLayout, wol_player_card_layout_on};
use crate::ui::shell::static_reveal::PresentedKind1Static;
use crate::ui::wol_lobby::{
    CARD_BUDDY, CARD_CAPTIONS, CARD_CLOSE, CARD_COUNTRY, CARD_MESSAGE, CARD_PROFILE, CARD_ROWS,
    CARD_STATUS, PLAYER_BADGE_X, PLAYER_NAME_X, WolCardAction, WolLobbyState, WolPlayerCard,
    badge_name_key,
};
use crate::ui::wol_persona::{LOCALE_COUNT, locale_rows};
use crate::util::config::GameConfig;

/// What the card shows, for the painter.
pub(crate) struct PlayerCardView {
    pub(crate) layout: WolPlayerCardLayout,
    /// The player list's badge for the player, beside the name.
    pub(crate) badge: Option<&'static str>,
    /// Each shown row's caption and value; the first holds the name.
    pub(crate) rows: Vec<(String, String)>,
    /// Each shown button's id and caption; the lobby's tree holds the
    /// rest ([`sync`]).
    pub(crate) buttons: Vec<(u16, String)>,
    /// The open country list.
    pub(crate) countries: Option<vera20k_gui::ComboDropDown>,
}

/// The lobby's widgets while its card is open; a lobby popup over it takes
/// the input first.
fn card_ui(wol: Option<&WolVisit>) -> Option<&WolLobbyState> {
    let ui = &wol?.lobby()?.ui;
    ui.card.as_ref().filter(|_| ui.popup.is_none())?;
    Some(ui)
}

fn card(wol: Option<&WolVisit>) -> Option<&WolPlayerCard> {
    card_ui(wol)?.card.as_ref()
}

fn card_ui_mut(wol: Option<&mut WolVisit>) -> Option<&mut WolLobbyState> {
    let ui = &mut wol?.lobby_mut()?.ui;
    ui.card.as_ref().filter(|_| ui.popup.is_none())?;
    Some(ui)
}

fn close(
    wol: Option<&mut WolVisit>,
    status_line: &mut PresentedKind1Static,
    window: &crate::app::state::PlatformWindow,
) {
    if let Some(lobby) = wol.and_then(|visit| visit.lobby_mut()) {
        lobby.ui.close_card();
    }
    status_line.repaint();
    window.request_redraw();
}

pub(crate) fn layout(wol: Option<&WolVisit>, gpu: &GpuContext) -> WolPlayerCardLayout {
    wol_player_card_layout_on(
        gpu.config().width as i32,
        gpu.config().height as i32,
        super::lobby::popup_scale(wol, gpu),
    )
}

fn own(account: &crate::app::frontend::online_owners::WolAccountOwner, name: &str) -> bool {
    name.eq_ignore_ascii_case(account.nickname())
}

/// Message, or Change Country on your own card, and Add or Remove Buddy,
/// then Full Profile and Close.
fn buttons(layout: &WolPlayerCardLayout, own: bool) -> [(u16, RectPx); 4] {
    [
        (
            if own { CARD_COUNTRY } else { CARD_MESSAGE },
            layout.message,
        ),
        (CARD_BUDDY, layout.buddy),
        (CARD_PROFILE, layout.profile),
        (CARD_CLOSE, layout.close),
    ]
}

/// Puts the open card's buttons on its box, the first one by whose card it
/// is, each taking a press while it can act.
pub(super) fn sync(
    shell_art: &ShellArt,
    mut wol: Option<&mut WolVisit>,
    account: &WolAccountOwner,
    buddies: &WolBuddies,
    lobby_globals: &WolLobbyGlobals,
    wol_art: &WolArtOwner,
    strings: &Strings,
    gpu: &GpuContext,
) {
    let Some(name) = card(wol.as_deref()).map(|card| card.name.clone()) else {
        return;
    };
    let placed: Vec<_> = buttons(&layout(wol.as_deref(), gpu), own(account, &name))
        .into_iter()
        .map(|(id, rect)| (id, rect, enabled(wol.as_deref(), account, buddies, &name, id)))
        .collect();
    let value = country_value(wol.as_deref(), gpu);
    let layout = layout(wol.as_deref(), gpu);
    let shown = rows(wol.as_deref(), account, lobby_globals, strings, &name);
    // Each shown row hovers from its caption to its value's end.
    let rows: Vec<RectPx> = (layout.rows.iter().take(shown.len()))
        .map(|(caption, value)| {
            RectPx::new(caption.x, value.y, value.x + value.w - caption.x, value.h)
        })
        .collect();
    // The name sits after its badge as in the modern player list, where the
    // lobby's art shows the badge.
    let badged = super::lobby::player_badge(lobby_globals, &name).is_some()
        && super::leaf::art(wol_art, crate::ui::wol_lobby::DIALOG).is_some();
    let scale = super::lobby::popup_scale(wol.as_deref(), gpu);
    // The badge at its own size, 2 pixels into the name's value and centred
    // on it, as the player list draws it.
    let badge = super::lobby::player_badge(lobby_globals, &name)
        .filter(|_| badged)
        .and_then(|file| shell_art.skirmish_chrome()?.wol_badge(file))
        .zip(layout.rows.first())
        .map(|(entry, &(_, value))| {
            let base = scale.base_rect(value);
            let h = entry.pixel_size[1] as i32;
            let [x, y] = scale.scale_point([base.x + 2, base.y + (base.h - h) / 2]);
            let [w, h] = scale.art_size(entry.pixel_size[0], entry.pixel_size[1]);
            RectPx::new(x, y, w.round() as i32, h.round() as i32)
        });
    let status = status_help(wol.as_deref(), lobby_globals, buddies, account, strings)
        .unwrap_or_default();
    // Each row's caption and value, then the status line.
    let statics = |id: u16| {
        if id == CARD_STATUS {
            return Some((status.as_str(), layout.status));
        }
        let index = usize::from(id.checked_sub(CARD_CAPTIONS)?);
        let row = shown.get(index / 2)?;
        let (caption, value) = *layout.rows.get(index / 2)?;
        Some(match index % 2 {
            0 => (row.caption.as_str(), caption),
            _ if index == 1 && badged => {
                let value = scale.derive_rect(value, |rect| {
                    let x = 2 + PLAYER_NAME_X - PLAYER_BADGE_X;
                    RectPx::new(rect.x + x, rect.y, rect.w - x, rect.h)
                });
                (row.value.as_str(), value)
            }
            _ => (row.value.as_str(), value),
        })
    };
    if let Some(ui) = card_ui_mut(wol.as_deref_mut()) {
        ui.sync_card(layout.dialog, &rows, badge, statics, |id| {
            placed
                .iter()
                .find(|(known, ..)| *known == id)
                .map(|&(_, rect, on)| (rect, on))
        });
        if let Some(value) = value.filter(|_| ui.countries_open()) {
            ui.place_countries(value);
        }
    }
}

/// The buddy mirror's spelling of the player, when they are a buddy.
fn buddy(buddies: &WolBuddies, name: &str) -> Option<String> {
    buddies
        .names()
        .iter()
        .find(|known| known.eq_ignore_ascii_case(name))
        .cloned()
}

fn enabled(
    wol: Option<&WolVisit>,
    account: &WolAccountOwner,
    buddies: &WolBuddies,
    name: &str,
    control: u16,
) -> bool {
    let local = account.nickname();
    match control {
        CARD_COUNTRY => wol.is_some_and(|visit| visit.api),
        CARD_BUDDY => buddy(buddies, name).is_some() || buddies.valid_new(name, local),
        CARD_PROFILE => web_link::profile_url(name).is_some(),
        _ => true,
    }
}

/// The player's clan, as the card's Clan row shows it.
fn clan(wol: Option<&WolVisit>, name: &str) -> Option<String> {
    let member = super::lobby::members(wol)
        .iter()
        .find(|member| member.name == name)?;
    match (member.clan_name.is_empty(), member.clan_tag.is_empty()) {
        (true, true) => None,
        (false, true) => Some(member.clan_name.clone()),
        (true, false) => Some(format!("[{}]", member.clan_tag)),
        (false, false) => Some(format!("{} [{}]", member.clan_name, member.clan_tag)),
    }
}

/// Your Country row's value, which the country list hangs below.
fn country_value(wol: Option<&WolVisit>, gpu: &GpuContext) -> Option<RectPx> {
    let card = card(wol)?;
    let row = 1 + usize::from(clan(wol, &card.name).is_some());
    let (_, value) = layout(wol, gpu).rows.get(row).copied()?;
    Some(value)
}

/// The country the lobby holds for you, 0 when it has none.
fn own_locale(wol: Option<&WolVisit>, account: &WolAccountOwner) -> i32 {
    let nickname = account.nickname().to_ascii_lowercase();
    wol.and_then(|visit| visit.locales.get(&nickname))
        .copied()
        .unwrap_or(0)
}

/// Change Country: `0xFE`'s rows, every `WOL:Locale%02d`, with yours lit.
fn open_countries(
    mut wol: Option<&mut WolVisit>,
    account: &WolAccountOwner,
    status_line: &mut PresentedKind1Static,
    strings: &Strings,
    gpu: &GpuContext,
) {
    let rows = locale_rows(
        (0..LOCALE_COUNT).map(|locale| (locale, strings.text(&format!("WOL:Locale{locale:02}")))),
    );
    let locale = own_locale(wol.as_deref(), account);
    if let Some(value) = country_value(wol.as_deref(), gpu)
        && let Some(ui) = card_ui_mut(wol.as_deref_mut())
    {
        ui.open_countries(rows, locale, value);
    }
    status_line.repaint();
}

/// Your pick: VERA.INI keeps it for later sign-ins, and the lobby has it at
/// once.
fn choose_country(
    wol: Option<&mut WolVisit>,
    account: &WolAccountOwner,
    game_config: Option<&GameConfig>,
    settings: &mut RetailOptionsProfile,
    locale: i32,
) {
    if settings.choose_online_locale(locale)
        && let Some(config) = game_config
        && let Err(error) = settings.commit_online_locale(config.paths.settings_dir())
    {
        log::warn!("Could not save the online country: {error}");
    }
    super::service::send_locale(wol, account.nickname(), locale);
}

/// Row `row` of your country list picked.
pub(super) fn country_picked(
    wol: Option<&mut WolVisit>,
    account: &WolAccountOwner,
    game_config: Option<&GameConfig>,
    settings: &mut RetailOptionsProfile,
    row: usize,
) {
    if let Some(locale) = card_ui(wol.as_deref()).and_then(|ui| ui.country_locale(row)) {
        choose_country(wol, account, game_config, settings, locale);
    }
}

/// A press on a modern player row opened `name`'s card. The lobby asks for
/// a locale it has not heard; gamemd's locale queue `0xB765F8` is not ported.
pub(super) fn opened(
    mut wol: Option<&mut WolVisit>,
    window: &crate::app::state::PlatformWindow,
    name: &str,
) {
    let unheard = wol
        .as_deref()
        .is_some_and(|visit| visit.api && !visit.locales.contains_key(&name.to_ascii_lowercase()));
    if unheard {
        super::service::request(
            wol.as_deref_mut(),
            WolServiceRequest::RequestLocales {
                names: vec![name.to_owned()],
            },
        );
    }
    window.request_redraw();
}

/// A press outside the box closes the card (the card's widgets report it;
/// the open country list takes every press first, ComboDropWin's capture).
pub(super) fn dismissed(
    wol: Option<&mut WolVisit>,
    status_line: &mut PresentedKind1Static,
    window: &crate::app::state::PlatformWindow,
) {
    close(wol, status_line, window);
}

/// Card button `id` released.
pub(super) fn button(
    wol: Option<&mut WolVisit>,
    account: &WolAccountOwner,
    buddies: &mut WolBuddies,
    lobby_globals: &mut WolLobbyGlobals,
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    session: &MatchSession,
    sim_runtime: &SimHost,
    strings: &Strings,
    renderer: &RendererState,
    id: u16,
) {
    if let (Some(name), Some(action)) = (
        card(wol.as_deref()).map(|card| card.name.clone()),
        WolCardAction::of(id),
    ) {
        act(
            wol,
            account,
            buddies,
            lobby_globals,
            status_line,
            dialogs,
            window,
            session,
            sim_runtime,
            strings,
            renderer,
            name,
            action,
        );
    }
}

fn act(
    mut wol: Option<&mut WolVisit>,
    account: &WolAccountOwner,
    buddies: &mut WolBuddies,
    lobby_globals: &mut WolLobbyGlobals,
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    session: &MatchSession,
    sim_runtime: &SimHost,
    strings: &Strings,
    renderer: &RendererState,
    name: String,
    action: WolCardAction,
) {
    match action {
        WolCardAction::Message => {
            close(wol.as_deref_mut(), status_line, window);
            super::page::open_page_dialog(
                wol,
                account,
                lobby_globals,
                dialogs,
                window,
                session,
                sim_runtime,
                strings,
                renderer,
                Some(&name),
            );
        }
        WolCardAction::Country => open_countries(wol, account, status_line, strings, &renderer.gpu),
        WolCardAction::Buddy => match buddy(buddies, &name) {
            Some(known) => super::buddies::remove(wol, buddies, &known),
            None => super::buddies::add(wol, buddies, name),
        },
        WolCardAction::Profile => {
            if let Some(url) = web_link::profile_url(&name) {
                web_link::open_in_browser(&url);
            }
        }
        WolCardAction::Close => close(wol, status_line, window),
    }
}

/// The card keeps every key from the chat edit but Escape, which its
/// widgets take: it closes the open country list, else Close (its Cancel).
pub(super) fn key_press(wol: Option<&WolVisit>, code: Option<KeyCode>) -> bool {
    card_ui(wol).is_some() && code != Some(KeyCode::Escape)
}

/// The hovered button's help while the card is open, else the help of the
/// row under the pointer.
pub(super) fn status_help(
    wol: Option<&WolVisit>,
    lobby_globals: &WolLobbyGlobals,
    buddies: &WolBuddies,
    account: &WolAccountOwner,
    strings: &Strings,
) -> Option<String> {
    let ui = card_ui(wol)?;
    let card = ui.card.as_ref()?;
    let open = ui.countries_open();
    let key = match ui.hovered().filter(|_| !open) {
        Some(CARD_MESSAGE) => "VERA:MessageHelp",
        Some(CARD_COUNTRY) => "VERA:ChangeCountryHelp",
        Some(CARD_BUDDY) if buddy(buddies, &card.name).is_some() => "VERA:RemoveBuddyHelp",
        Some(CARD_BUDDY) => "VERA:AddBuddyHelp",
        Some(CARD_PROFILE) => "VERA:FullProfileHelp",
        _ if open => return Some(String::new()),
        // The row under the pointer gives its own help.
        hovered => {
            let row = hovered.and_then(|id| id.checked_sub(CARD_ROWS));
            let help = row
                .and_then(|row| {
                    rows(wol, account, lobby_globals, strings, &card.name)
                        .into_iter()
                        .nth(usize::from(row))
                })
                .and_then(|row| row.help);
            return Some(help.unwrap_or_default());
        }
    };
    Some(crate::i18n::fill(
        &strings.text(key),
        &[("name", &card.name)],
    ))
}

/// One row of the card: its caption, its value and the help it shows under
/// the pointer.
struct CardRow {
    caption: String,
    value: String,
    help: Option<String>,
}

/// The card's rows: the name with its badge, the clan, the country (on your
/// own card always, Unknown without one), the season's rank and OS or
/// Unranked, and the season's wins and losses. The badge and the season
/// explain themselves under the pointer.
fn rows(
    wol: Option<&WolVisit>,
    account: &WolAccountOwner,
    lobby_globals: &WolLobbyGlobals,
    strings: &Strings,
    name: &str,
) -> Vec<CardRow> {
    let label = |key: &str| strings.text(key);
    let row = |caption: &str, value: String| CardRow {
        caption: label(caption),
        value,
        help: None,
    };
    let badge_help = super::lobby::player_badge(lobby_globals, name)
        .and_then(badge_name_key)
        .map(|key| crate::i18n::fill(&label("VERA:BadgeHelp"), &[("badge", &label(key))]));
    let mut rows = vec![CardRow {
        help: badge_help,
        ..row("VERA:Username", name.to_owned())
    }];
    rows.extend(clan(wol, name).map(|clan| row("GUI:Clan", clan)));
    let country = super::lobby::locale_name(wol, strings, name)
        .or_else(|| own(account, name).then(|| label("WOL:Locale00")));
    rows.extend(country.map(|country| row("VERA:Country", country)));
    let ladder = lobby_globals.ladder().get(&name.to_ascii_lowercase());
    let season = match ladder {
        Some(record) => crate::i18n::fill(
            &label("VERA:SeasonRank"),
            &[("rank", &record.rank), ("os", &record.os_text())],
        ),
        None => label("TXT_UNRANKED"),
    };
    rows.push(CardRow {
        help: Some(label("VERA:SeasonHelp")),
        ..row("VERA:Season", season)
    });
    if let Some(record) = ladder {
        rows.push(row(
            "VERA:Record",
            crate::i18n::fill(
                &label("VERA:WonLost"),
                &[("wins", &record.wins), ("losses", &record.losses)],
            ),
        ));
    }
    rows
}

/// The open card's rows and buttons.
pub(crate) fn view(
    wol: Option<&WolVisit>,
    account: &WolAccountOwner,
    buddies: &WolBuddies,
    lobby_globals: &WolLobbyGlobals,
    strings: &Strings,
    gpu: &GpuContext,
) -> Option<PlayerCardView> {
    let card = card(wol)?;
    let name = card.name.as_str();
    let own = own(account, name);
    let label = |key: &str| strings.text(key);
    let badge = super::lobby::player_badge(lobby_globals, name);
    let rows = rows(wol, account, lobby_globals, strings, name)
        .into_iter()
        .map(|row| (row.caption, row.value))
        .collect();
    let layout = layout(wol, gpu);
    let buddy = buddy(buddies, name).is_some();
    let buttons = buttons(&layout, own)
        .into_iter()
        .map(|(id, _)| {
            let key = match id {
                CARD_MESSAGE => "VERA:Message",
                CARD_COUNTRY => "VERA:ChangeCountry",
                CARD_BUDDY if buddy => "GUI:RemoveBuddy",
                CARD_BUDDY => "GUI:AddBuddy",
                CARD_PROFILE => "VERA:FullProfile",
                _ => "GUI:Close",
            };
            (id, label(key))
        })
        .collect();
    let countries = card_ui(wol)?.countries_drop_down();
    Some(PlayerCardView {
        layout,
        badge,
        rows,
        buttons,
        countries,
    })
}
