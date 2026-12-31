//! Get Mods checkpoints, from the Mods page's own button on. The list is the
//! configured lobby's (`VERA20K_LOBBY_URL`), which the capture asks for
//! itself: a captured run otherwise reads no library. The two that download
//! add a mod to the run's `Mods`, and the last one deletes what it uninstalls:
//! run them from a settings folder of their own.

use super::*;
use crate::app::diagnostics::shell_capture::host::{ShellCaptureHost, entry};
use crate::app::frontend::shell_layout::{get_mods_layout, mods_layout};
use crate::app::mod_library::Standing;
use crate::ui::shell::geom::RectPx;
use crate::ui::get_mods_shell;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GetModsTarget {
    /// The page with its list, or with why there is none.
    List,
    /// Download pressed for the first mod, and part of it here.
    Downloading,
    /// What follows it: the question whether to play the mod, or why the
    /// download failed.
    Downloaded,
    /// Uninstall pressed for the first row that is installed: the question.
    UninstallQuestion,
    /// Then the button that agrees: what is said once it is gone.
    Uninstalled,
}

pub const GET_MODS_CHECKPOINTS: &[(&str, GetModsTarget)] = &[
    ("get-mods-steady", GetModsTarget::List),
    ("get-mods-downloading", GetModsTarget::Downloading),
    ("get-mods-downloaded", GetModsTarget::Downloaded),
    (
        "get-mods-uninstall-question",
        GetModsTarget::UninstallQuestion,
    ),
    ("get-mods-uninstalled", GetModsTarget::Uninstalled),
];

/// A press and release at `rect`'s centre on the Mods page, Mix Mods or Get
/// Mods.
pub(super) fn press(host: &mut dyn ShellCaptureHost, rect: RectPx) {
    host.owners_mut()
        .match_state
        .input
        .set_cursor_position((rect.x + rect.w / 2) as f32, (rect.y + rect.h / 2) as f32);
    entry::handle_mods_mouse(host, Some(true));
    entry::handle_mods_mouse(host, Some(false));
}

/// The settled Mods page's button that opens another page: Mix Mods or Get
/// Mods.
pub(super) fn open(host: &mut dyn ShellCaptureHost, button: u16) -> Result<()> {
    let rect = {
        let owners = host.owners();
        mods_layout(&owners.renderer.gpu, owners.shell_layout.wide())
            .page
            .button_rect(button)
            .context("the Mods page lacks the button to press")?
    };
    press(host, rect);
    ensure!(
        host.owners().frontend.shell_exit.is_some(),
        "the button did not start the Mods page's teardown slide"
    );
    Ok(())
}

/// Add to Mix on the settled Mix Mods page, for mods outside the mix until it
/// has two.
pub(super) fn mix_two(host: &mut dyn ShellCaptureHost) -> Result<()> {
    use crate::app::frontend::movies_credits_render::family_list_view;
    use crate::ui::mix_mods_shell::{ADD, DIALOG};
    while host.owners().frontend.mods.draft().map_or(0, <[_]>::len) < 2 {
        let before = host.owners().frontend.mods.draft().map_or(0, <[_]>::len);
        let (row, add) = {
            let owners = host.owners();
            let mods = owners.frontend.mods;
            let (geometry, view) =
                family_list_view(owners.dialogs, DIALOG).context("Mix Mods has no list")?;
            let rows = mods.page().unwrap_or_default().iter().skip(view.top);
            let row = rows
                .take(geometry.visible_rows)
                .position(|row| {
                    let folder = row.folder.as_deref().unwrap_or_default();
                    row.needs.is_none() && mods.position_of(folder).is_none()
                })
                .context("Mix Mods shows no mod to add")?;
            let layout = crate::app::frontend::shell_layout::mix_mods_layout(
                &owners.renderer.gpu,
                owners.shell_layout.wide(),
            );
            let add = layout.page.button_rect(ADD).context("no Add to Mix")?;
            (geometry.row(row), add)
        };
        press(host, row);
        press(host, add);
        let now = host.owners().frontend.mods.draft().map_or(0, <[_]>::len);
        ensure!(now > before, "Add to Mix added nothing");
    }
    Ok(())
}

/// Create Mix with two mods in the mix, and OK in the box that asks for its name
/// where `ok`.
pub(super) fn name_mix(host: &mut dyn ShellCaptureHost, ok: bool) -> Result<()> {
    let (create, scale) = {
        let owners = host.owners();
        let page = crate::app::frontend::shell_layout::mix_mods_layout(
            &owners.renderer.gpu,
            owners.shell_layout.wide(),
        )
        .page;
        let create = page.button_rect(crate::ui::mix_mods_shell::CREATE);
        (create.context("no Create Mix")?, page.scale)
    };
    press(host, create);
    ensure!(
        host.owners().frontend.mods.name_dialog().is_some(),
        "Create Mix asked for no name"
    );
    if ok {
        let ok = {
            let owners = host.owners();
            crate::app::shell_mods::name_dialog_parts(owners.renderer, owners.shell_art, scale).ok
        };
        press(host, ok);
        ensure!(
            host.owners().frontend.shell_exit.is_some(),
            "the mix was not made"
        );
    }
    Ok(())
}

impl GetModsTarget {
    /// The settled page: wait for its list, then press Download for the
    /// targets that do.
    pub(super) fn list(self, host: &mut dyn ShellCaptureHost) -> Result<()> {
        let started = std::time::Instant::now();
        while host.owners().frontend.mods.library().is_loading() {
            ensure!(
                started.elapsed() < std::time::Duration::from_secs(60),
                "the lobby does not answer"
            );
            let owners = host.owners_mut();
            crate::app::shell_get_mods::poll_get_mods(
                &owners.platform.window,
                owners.config.game_config(),
                owners.frontend.mods,
                owners.dialogs,
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if self == Self::List {
            return Ok(());
        }
        let rect = {
            let owners = host.owners();
            get_mods_layout(&owners.renderer.gpu, owners.shell_layout.wide())
                .page
                .button_rect(get_mods_shell::DOWNLOAD)
                .context("the Get Mods page lacks Download")?
        };
        let uninstalls = matches!(self, Self::UninstallQuestion | Self::Uninstalled);
        if uninstalls {
            let row = {
                let owners = host.owners();
                let mods = owners.frontend.mods;
                let installed = mods.page().unwrap_or_default();
                let (geometry, view) =
                    crate::app::frontend::movies_credits_render::family_list_view(
                        owners.dialogs,
                        get_mods_shell::DIALOG,
                    )
                    .context("the Get Mods page has no list")?;
                (mods.library().mods().iter())
                    .skip(view.top)
                    .take(geometry.visible_rows)
                    .position(|offered| {
                        mods.library().standing(offered, installed) == Standing::Installed
                    })
                    .map(|visible| geometry.row(visible))
                    .context("nothing in the list is installed")?
            };
            press(host, row);
        }
        press(host, rect);
        ensure!(
            host.owners()
                .frontend
                .main_menu
                .shell_message_box()
                .is_some(),
            "the page's button opened no box"
        );
        if self == Self::Uninstalled {
            super::MoviesCapture::press_box_button(host, crate::ui::shell::modal::control::OK)?;
        }
        Ok(())
    }

    /// Whether the page shows what the capture is of.
    pub(super) fn reached(self, frontend: &ShellFrontendView<'_>) -> bool {
        let open = frontend.main_menu.shell_message_box();
        let download = open.and_then(|open| open.mod_download());
        match self {
            Self::List => open.is_none() && !frontend.mods.library().is_loading(),
            Self::Downloading => download
                .is_some_and(|(received, length)| received > length / 3 && received < length),
            Self::Downloaded | Self::UninstallQuestion | Self::Uninstalled => {
                open.is_some() && download.is_none()
            }
        }
    }
}
