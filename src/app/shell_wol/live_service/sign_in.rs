//! Which lobby this computer talks to and the sign-in it remembers there:
//! the remembered name, the credential a sign-in uses, and remembering or
//! forgetting it in `Account.json`.

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
use super::DEFAULT_LOBBY_URL;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use super::lobby_base_url;
use super::{LiveService, http};
use crate::app::persistence::account;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::util::config::GameConfig;

/// The configured lobby's origin, as [`LiveService::open`] takes it without an
/// external launch.
fn configured_lobby() -> Option<String> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let lobby = lobby_base_url().ok()?;
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let lobby = DEFAULT_LOBBY_URL.to_owned();
    Some(lobby.trim_end_matches('/').to_owned())
}

/// The name this computer signs in to without its password on this visit's
/// lobby (docs/en/lobby-protocol.md "Accounts").
pub(crate) fn remembered_name(
    service: Option<&LiveService>,
    launcher: &super::LauncherSignIn,
    game_config: Option<&GameConfig>,
) -> Option<String> {
    let lobby = visit_lobby(service)?;
    // The launcher's sign-in comes first; it signs in without a password too.
    launcher.name(&lobby).or_else(|| {
        let dir = game_config?.paths.settings_dir();
        account::load(dir, &lobby).map(|remembered| remembered.name)
    })
}

/// The lobby this visit signs in to.
fn visit_lobby(service: Option<&LiveService>) -> Option<String> {
    match service {
        Some(service) => Some(service.lobby.clone()),
        None => configured_lobby(),
    }
}

/// What the launcher's sign-in offers this online visit
/// ([`super::launcher_sign_in`]).
pub(crate) fn launcher_offer(
    service: Option<&LiveService>,
    launcher: &super::LauncherSignIn,
) -> super::LauncherOffer {
    match visit_lobby(service) {
        Some(lobby) => launcher.offer(&lobby),
        None => super::LauncherOffer::None,
    }
}

/// Whether the startup ticket exchange for this visit's lobby is still running.
pub(crate) fn launcher_pending(
    service: Option<&LiveService>,
    launcher: &super::LauncherSignIn,
) -> bool {
    visit_lobby(service).is_some_and(|lobby| launcher.pending(&lobby))
}

/// Mark a still-running exchange for this visit's lobby as failed.
pub(crate) fn expire_launcher_exchange(
    service: Option<&LiveService>,
    launcher: &super::LauncherSignIn,
) {
    if let Some(lobby) = visit_lobby(service) {
        launcher.expire(&lobby);
    }
}

/// The folder of VERA.INI, which holds `Account.json`.
pub(crate) fn settings_dir(game_config: Option<&GameConfig>) -> Option<&std::path::Path> {
    game_config.map(|config| config.paths.settings_dir())
}

/// Guest entry sends no credential. Account entry sends the typed password
/// or the remembered token for this name. If that token disappeared since
/// the dialog opened, the account must enter its password.
pub(crate) fn sign_in_credential(
    settings: Option<&std::path::Path>,
    service: &LiveService,
    nickname: &str,
    password: String,
    remember: bool,
) -> Option<http::Credential> {
    if password.is_empty() && !remember {
        return Some(http::Credential::Guest);
    }
    let remembered = settings
        .and_then(|dir| account::load(dir, &service.lobby))
        .filter(|remembered| remembered.name.eq_ignore_ascii_case(nickname));
    if password.is_empty() {
        return remembered.map(|entry| http::Credential::Remembered(entry.sign_in_token));
    }
    if remembered.is_some() {
        forget_sign_in(settings, service);
    }
    Some(http::Credential::Password { password, remember })
}

/// Drop this computer's remembered sign-in, here and at the lobby.
pub(crate) fn forget_sign_in(settings: Option<&std::path::Path>, service: &LiveService) {
    let Some(dir) = settings else {
        return;
    };
    match account::forget(dir, &service.lobby, None) {
        Ok(Some(remembered)) => {
            let _ = service.requests.send(http::Request::ForgetSignIn {
                name: remembered.name,
                sign_in_token: remembered.sign_in_token,
            });
        }
        Ok(None) => {}
        Err(error) => log::warn!("Could not forget the remembered sign-in: {error}"),
    }
}

/// The lobby has deleted this account. Forget the persisted launcher sign-in,
/// account file entry, and saved `[VERA] OnlineName=`.
pub(crate) fn forget_deleted_account_storage(
    launcher: &mut super::LauncherSignIn,
    game_config: Option<&GameConfig>,
    settings: &mut RetailOptionsProfile,
    lobby: &str,
    name: &str,
) {
    launcher.forget_name(lobby, name);
    if let Some(dir) = settings_dir(game_config)
        && let Err(error) = account::forget(dir, lobby, Some(name))
    {
        log::warn!("Could not forget the deleted account's sign-in: {error}");
    }
    if settings.online_name().eq_ignore_ascii_case(name) {
        remember_online_name(game_config, settings, "");
    }
}

/// VERA: keep the name the lobby accepted as `[VERA] OnlineName=`, so the
/// next visit's login starts with it
/// ([`crate::ui::wol_login::WolLoginState::open_online`]).
pub(crate) fn remember_online_name(
    game_config: Option<&GameConfig>,
    settings: &mut RetailOptionsProfile,
    nickname: &str,
) {
    if !settings.remember_online_name(nickname) {
        return;
    }
    if let Some(config) = game_config
        && let Err(error) = settings.commit_online_name(config.paths.settings_dir())
    {
        log::warn!("Could not save the online name: {error}");
    }
}

/// Keep the sign-in the lobby gave a password sign-in with Remember password,
/// in place of another account's, which the lobby then forgets.
pub(crate) fn remember_sign_in(
    settings: Option<&std::path::Path>,
    service: &LiveService,
    name: &str,
    token: String,
) {
    let Some(dir) = settings else {
        return;
    };
    let remembered = account::Remembered {
        name: name.to_owned(),
        sign_in_token: token,
    };
    if !account::valid_token(&remembered.sign_in_token) {
        log::warn!("The lobby's remembered sign-in for {name} is malformed");
        return;
    }
    forget_sign_in(settings, service);
    if let Err(error) = account::save(dir, &service.lobby, remembered) {
        log::warn!("Could not remember the sign-in of {name}: {error}");
    }
}
