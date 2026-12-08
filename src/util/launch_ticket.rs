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
#[cfg(any(
    test,
    not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))
))]
const LOBBY_ENV: &str = "VERA20K_LOBBY_URL";

/// The ticket and the lobby that minted it, as the environment named it.
/// Holds a secret, so it has no Debug.
pub struct LaunchTicket {
    pub ticket: String,
    pub lobby: String,
}

enum Stored {
    Empty,
    Ready(LaunchTicket),
    #[cfg(any(
        test,
        not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))
    ))]
    Malformed,
    #[cfg(any(
        test,
        not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))
    ))]
    MissingLobby,
}

static TICKET: Mutex<Stored> = Mutex::new(Stored::Empty);

/// Take the launch ticket out of the process environment and keep it here.
///
/// # Safety
///
/// Call it before the process starts any thread: it removes a variable from
/// the environment, which must not race with another thread reading it.
pub unsafe fn take_from_env() {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        let ticket = std::env::var_os(TICKET_ENV);
        if ticket.is_some() {
            // SAFETY: the caller promises that no other thread exists yet.
            unsafe { std::env::remove_var(TICKET_ENV) };
        }
        let Some(raw_ticket) = ticket else {
            return;
        };
        let ticket = raw_ticket.into_string().ok();
        let lobby = std::env::var(LOBBY_ENV).ok();
        let stored = match ticket {
            Some(ticket) => classify(Some(ticket), lobby),
            None => Stored::Malformed,
        };
        *TICKET.lock().unwrap_or_else(|e| e.into_inner()) = stored;
    }
}

/// Classify the environment's values without logging yet (`take_from_env` runs
/// before `entry::init_logging`); [`take`] logs any rejection once logging is up.
#[cfg(any(
    test,
    not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))
))]
fn classify(ticket: Option<String>, lobby: Option<String>) -> Stored {
    let Some(ticket) = ticket else {
        return Stored::Empty;
    };
    if !valid_ticket(&ticket) {
        return Stored::Malformed;
    }
    let Some(lobby) = lobby.map(|lobby| lobby.trim().trim_end_matches('/').to_owned()) else {
        return Stored::MissingLobby;
    };
    if lobby.is_empty() {
        return Stored::MissingLobby;
    }
    Stored::Ready(LaunchTicket { ticket, lobby })
}

/// The shape of a launch ticket: 32 random bytes as base64url.
pub fn valid_ticket(ticket: &str) -> bool {
    ticket.len() == 43
        && ticket
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// The ticket, once: whoever takes it spends it. Logs any malformed startup
/// ticket now that logging is initialized.
pub fn take() -> Option<LaunchTicket> {
    let stored = std::mem::replace(
        &mut *TICKET.lock().unwrap_or_else(|e| e.into_inner()),
        Stored::Empty,
    );
    match stored {
        Stored::Empty => None,
        Stored::Ready(found) => Some(found),
        #[cfg(any(
            test,
            not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))
        ))]
        Stored::Malformed => {
            log::warn!("The launcher's sign-in ticket is malformed; it is ignored");
            None
        }
        #[cfg(any(
            test,
            not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))
        ))]
        Stored::MissingLobby => {
            log::warn!("The launcher's sign-in ticket names no lobby; it is ignored");
            None
        }
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    const TICKET: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJ0123-_9";

    #[test]
    fn a_ticket_needs_the_servers_shape_and_a_lobby() {
        let Stored::Ready(found) =
            classify(Some(TICKET.into()), Some("https://lobby.example/".into()))
        else {
            panic!("expected valid ticket");
        };
        assert_eq!(found.ticket, TICKET);
        assert_eq!(found.lobby, "https://lobby.example");
        assert!(matches!(
            classify(Some(TICKET.into()), None),
            Stored::MissingLobby
        ));
        assert!(matches!(
            classify(Some(TICKET.into()), Some(" ".into())),
            Stored::MissingLobby
        ));
        assert!(matches!(
            classify(None, Some("https://lobby.example".into())),
            Stored::Empty
        ));
        assert!(matches!(
            classify(Some("short".into()), Some("https://lobby.example".into())),
            Stored::Malformed
        ));
        let spaced = TICKET.replace('-', " ");
        assert!(matches!(
            classify(Some(spaced), Some("https://lobby.example".into())),
            Stored::Malformed
        ));
    }
}
