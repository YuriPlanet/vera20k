//! The launch ticket a launcher can start the game with.
//!
//! The launcher mints a short-lived, single-use ticket for the player it has
//! signed in (an account, or a guest name) and hands it over in
//! `VERA20K_LAUNCH_TICKET`, beside `VERA20K_LOBBY_URL`, the server that minted
//! it. [`take_from_env`] takes it out of the environment before anything else
//! runs, so no process the game starts inherits it. It is kept in memory only:
//! never logged, never written to disk, and never shown in Debug output. The
//! online service exchanges it for a sign-in
//! (`app::shell_wol::live_service::launcher_sign_in`).

use std::sync::Mutex;

/// The variable the launcher hands the ticket over in.
pub const TICKET_ENV: &str = "VERA20K_LAUNCH_TICKET";
/// The lobby the ticket belongs to; the same variable that points the game
/// at that lobby.
const LOBBY_ENV: &str = "VERA20K_LOBBY_URL";

/// The ticket and the lobby that minted it, as the environment named it.
/// Holds a secret, so it has no Debug.
pub struct LaunchTicket {
    pub ticket: String,
    pub lobby: String,
}

static TICKET: Mutex<Option<LaunchTicket>> = Mutex::new(None);

/// Take the launch ticket out of the process environment and keep it here.
///
/// # Safety
///
/// Call it before the process starts any thread: it removes a variable from
/// the environment, which must not race with another thread reading it.
pub unsafe fn take_from_env() {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        let ticket = std::env::var_os(TICKET_ENV);
        if ticket.is_some() {
            // SAFETY: the caller promises that no other thread exists yet.
            unsafe { std::env::remove_var(TICKET_ENV) };
        }
        let ticket = ticket.and_then(|value| value.into_string().ok());
        let lobby = std::env::var(LOBBY_ENV).ok();
        if let Some(found) = accepted(ticket, lobby) {
            *TICKET.lock().unwrap_or_else(|e| e.into_inner()) = Some(found);
        }
    }
}

/// The ticket from the environment's values, when it has the server's shape
/// (43 base64url characters) and a lobby to go to.
fn accepted(ticket: Option<String>, lobby: Option<String>) -> Option<LaunchTicket> {
    let ticket = ticket?;
    let lobby = lobby?.trim().trim_end_matches('/').to_owned();
    if !valid_ticket(&ticket) {
        log::warn!("The launcher's sign-in ticket is malformed; it is ignored");
        return None;
    }
    if lobby.is_empty() {
        log::warn!("The launcher's sign-in ticket names no lobby; it is ignored");
        return None;
    }
    Some(LaunchTicket { ticket, lobby })
}

/// The shape of a launch ticket: 32 random bytes as base64url.
pub fn valid_ticket(ticket: &str) -> bool {
    ticket.len() == 43
        && ticket
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// The ticket, once: whoever takes it spends it.
pub fn take() -> Option<LaunchTicket> {
    TICKET.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    const TICKET: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJ0123-_9";

    #[test]
    fn a_ticket_needs_the_servers_shape_and_a_lobby() {
        let found = accepted(Some(TICKET.into()), Some("https://lobby.example/".into())).unwrap();
        assert_eq!(found.ticket, TICKET);
        assert_eq!(found.lobby, "https://lobby.example");
        assert!(accepted(Some(TICKET.into()), None).is_none());
        assert!(accepted(Some(TICKET.into()), Some(" ".into())).is_none());
        assert!(accepted(None, Some("https://lobby.example".into())).is_none());
        assert!(accepted(Some("short".into()), Some("https://lobby.example".into())).is_none());
        let spaced = TICKET.replace('-', " ");
        assert!(accepted(Some(spaced), Some("https://lobby.example".into())).is_none());
    }
}
