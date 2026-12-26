//! The app side of VERA's chat translation ([`crate::ui::chat_translation`]):
//! which received lines are sent, into which language, and where their
//! translations appear. The online service's request queue carries them to
//! the lobby; WOL's test service never sees them. A reply shows only while
//! the language it was asked for is still the chosen one.

use super::{WolProvider, WolServiceRequest};
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::shell_lan::ChatTargets;
use crate::app::shell_wol::WolVisit;
use crate::ui::chat_translation::{ChatLanguage, ChatReply, MARKER, without_note};
use crate::ui::lan_shell::LanChatLine;
use crate::ui::shell::controller::DialogController;

/// In-match chat translation ready for the Entry driver to post into the HUD.
pub struct TranslatedMatchLine {
    pub name: String,
    pub text: String,
    pub color: i32,
    pub scope: crate::net::lan_messages::ingame::ChatScope,
}

/// Where a translation is shown: under a WOL transcript line, with that
/// line's prefix and colour, or as a match message row from its sender.
pub use crate::app::services_protocol::TranslatedLine;

/// A line another player wrote reached the screen; `localized` says it is
/// the lobby's own line, shown from its phrases in the interface language.
/// If the chosen language needs it translated, and it was not said in a
/// match while Translate in Matches is off, ask the online service.
pub fn received(
    mut wol: Option<&mut WolVisit>,
    options_profile: &RetailOptionsProfile,
    text: &[u16],
    localized: bool,
    line: TranslatedLine,
) {
    let shown_in = localized
        .then(|| ChatLanguage::of_interface(&crate::i18n::selected_language()))
        .flatten();
    let chat = options_profile.chat_translation();
    let in_match = matches!(line, TranslatedLine::Match { .. });
    let Some(target) = chat.target(text, in_match, shown_in) else {
        return;
    };
    if wol
        .as_deref()
        .is_some_and(|visit| visit.provider == WolProvider::Online)
    {
        super::service::request(
            wol.as_deref_mut(),
            WolServiceRequest::Translate {
                text: text.to_vec(),
                target,
                line,
            },
        );
    }
}

/// A translation into `target` arrived, shown without the translator's note
/// naming the source language. A WOL line shows outside a match, a match row
/// in one; a translation that outlived its screen is dropped, and so is one
/// that arrives after the chosen language changed or that the translator
/// says was already in it.
pub fn show(
    renderer: &RendererState,
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    window: &crate::app::state::PlatformWindow,
    session: &MatchSession,
    session_mode: SessionMode,
    settings: &RetailOptionsProfile,
    line: TranslatedLine,
    target: ChatLanguage,
    reply: &ChatReply,
) -> Option<TranslatedMatchLine> {
    let chat = settings.chat_translation();
    if !chat.shows(target, reply) {
        return None;
    }
    let translated = without_note(&reply.text);
    let in_match = super::in_match(targets.wol.as_ref());
    match line {
        TranslatedLine::Wol {
            mut prefix,
            color,
            visit,
        } if !in_match => {
            prefix.extend(MARKER.encode_utf16().chain(translated.encode_utf16()));
            let line = LanChatLine {
                text: prefix,
                color,
            };
            if !visit {
                crate::app::shell_lan::append_room_chat(
                    renderer,
                    targets,
                    dialogs,
                    shell_layout,
                    session,
                    session_mode,
                    line,
                );
            } else if super::lobby::visiting(targets.wol.as_ref()) {
                crate::app::shell_lan::append_wol_lobby_chat(renderer, targets.wol, line, None);
            }
            window.request_redraw();
            None
        }
        TranslatedLine::Match { name, color, scope } if in_match => Some(TranslatedMatchLine {
            name,
            text: format!("{MARKER}{translated}"),
            color,
            scope,
        }),
        _ => None,
    }
}
