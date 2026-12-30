//! VERA's Mix Mods page (`ui::mix_mods_shell`), opened by Mix Mods on the Mods
//! page: puts two or more installed mods together, in the order they are
//! added, and names them as a mix, which the Mods page then lists.

use crate::app::PlatformState;
use crate::app::frontend::frontend_owners::MainMenuOwner;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::{ShellLayout, mix_mods_layout};
use crate::app::input::state::MatchInputState;
use crate::app::mods::{Listed, Mods, NameDialog, mix_rows};
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_mods::{
    answer_name_dialog, open_name_dialog, open_name_dialog_parts, page_rect, replace_rows,
    sync_list, update_list, wheel_list,
};
use crate::app::shell_route::ShellRoute;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::audio::sfx::SfxPlayer;
use crate::render::gpu::GpuContext;
use crate::ui::mix_mods_shell::{ADD, BACK, CREATE, DIALOG, MOVE_DOWN, MOVE_UP, nodes};
use crate::ui::mods_shell::{ModsLayout, NAME_CLOSE, NAME_OK};
use crate::ui::movies_credits_shell::family_list_selected;
use crate::ui::shell::controller::DialogController;
use crate::util::config::GameConfig;

/// The installed mods, with what the page's warning reads.
fn installed(game_config: Option<&GameConfig>) -> Vec<Listed> {
    game_config
        .map(|config| crate::app::mods::installed_with_kinds(&config.paths))
        .unwrap_or_default()
}

/// Open the page with nothing in the mix, or on the one the player left when
/// they went back to the Mods page.
pub fn open_mix_mods_page(
    game_config: Option<&GameConfig>,
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
) {
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    let installed = installed(game_config);
    mods.open_draft(&installed);
    let rows = mix_rows(&installed, mods.draft().unwrap_or_default());
    mods.set_page(Some(rows));
    super::shell_movies_credits::show_shell_page(chrome, dialogs, ShellRoute::MixMods, DIALOG);
    sync(gpu, mods, dialogs, shell_layout);
}

/// The first mod that can still be added is what a new list has picked.
fn sync(
    gpu: &GpuContext,
    mods: &Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
) -> ModsLayout {
    let layout = mix_mods_layout(gpu, shell_layout.wide());
    let rows = mods.page().map(|rows| {
        let outside = |row: &Listed| !in_mix(mods, row) && row.needs.is_none();
        let first = rows.iter().position(outside);
        (rows.len(), first.or((!rows.is_empty()).then_some(0)))
    });
    sync_list(dialogs, DIALOG, nodes, &layout, rows);
    layout
}

fn in_mix(mods: &Mods, row: &Listed) -> bool {
    row.folder
        .as_deref()
        .is_some_and(|folder| mods.position_of(folder).is_some())
}

/// The buttons that have something to do for `picked`: Add to Mix for a mod
/// this version can play while the mix has room, or to take it out; Move Up
/// and Move Down for a mod in the mix that has a neighbour that way; and Create
/// Mix for two or more mods. While the mix is being named only the name
/// dialog's have.
pub fn enabled(mods: &Mods, picked: Option<&Listed>) -> [(u16, bool); 7] {
    let naming = mods.name_dialog().is_some();
    let add = picked.is_some_and(|row| {
        in_mix(mods, row) || (row.needs.is_none() && !mods.mix_is_full())
    });
    let position = picked
        .and_then(|row| row.folder.as_deref())
        .and_then(|folder| mods.position_of(folder));
    let count = mods.draft().map_or(0, <[String]>::len);
    let up = !naming && position.is_some_and(|position| position > 0);
    let down = !naming && position.is_some_and(|position| position + 1 < count);
    [
        (ADD, add && !naming),
        (MOVE_UP, up),
        (MOVE_DOWN, down),
        (CREATE, mods.mix_is_enough() && !naming),
        (BACK, !naming),
        (NAME_OK, naming),
        (NAME_CLOSE, naming),
    ]
}

/// The mods folder may have changed while the window was away.
pub fn refresh_mix_mods_page(
    game_config: Option<&GameConfig>,
    on_page: bool,
    mods: &mut Mods,
    dialogs: &mut DialogController,
) {
    if on_page {
        let installed = installed(game_config);
        mods.open_draft(&installed);
        let rows = mix_rows(&installed, mods.draft().unwrap_or_default());
        replace_rows(mods, dialogs, DIALOG, rows);
    }
}

pub fn handle_mix_mods_wheel(
    gpu: &GpuContext,
    mods: &Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    lines: f32,
) {
    if mods.name_dialog().is_some() {
        return;
    }
    sync(gpu, mods, dialogs, shell_layout);
    wheel_list(dialogs, DIALOG, lines);
}

/// Handle one pointer message on the page; whether the page closes, with Back or
/// with a mix made.
#[must_use]
pub fn handle_mix_mods_mouse(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    mods: &mut Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    sfx_player: &mut Option<SfxPlayer>,
    settings: &RetailOptionsProfile,
    down: Option<bool>,
) -> bool {
    let layout = sync(&renderer.gpu, mods, dialogs, shell_layout);
    let picked = family_list_selected(dialogs, DIALOG)
        .and_then(|row| mods.page()?.get(row))
        .cloned();
    let enabled = enabled(mods, picked.as_ref());
    let naming = open_name_dialog_parts(renderer, shell_art, mods, layout.page.scale);
    // The name dialog keeps the page under it, and its own focus, from a press
    // beside its field and buttons.
    let (x, y) = input.cursor_px();
    let beside = naming.is_some_and(|naming| {
        let own = [naming.field, naming.ok, naming.close];
        !own.iter().any(|rect| rect.contains(x, y))
    });
    if beside && down == Some(true) {
        return false;
    }
    let mut sounds = UiSounds::default();
    let pressed = super::shell_main_menu::screen_page_pointer(
        chrome,
        dialogs,
        input,
        &mut sounds,
        DIALOG,
        nodes,
        |id| page_rect(&layout, naming.as_ref(), id),
        &enabled,
        down,
    );
    play_ui_sounds(rules, process_assets.audio_catalog(), sfx_player, sounds);
    match pressed {
        Some(ADD) => {
            if let Some(folder) = picked.and_then(|row| row.folder) {
                mods.toggle(&folder);
                resort(mods, dialogs, &folder);
            }
        }
        Some(id @ (MOVE_UP | MOVE_DOWN)) => {
            if let Some(folder) = picked.and_then(|row| row.folder) {
                let delta = if id == MOVE_UP { -1 } else { 1 };
                if mods.move_in_mix(&folder, delta) {
                    resort(mods, dialogs, &folder);
                }
            }
        }
        Some(CREATE) => {
            let mix = mods.draft().unwrap_or_default().to_vec();
            open_name_dialog(mods, dialogs, NameDialog::Mix(mix));
            platform.window.request_redraw();
        }
        Some(answer @ (NAME_OK | NAME_CLOSE)) => {
            return answer_name_dialog(
                platform,
                config,
                renderer,
                shell_art,
                main_menu,
                mods,
                dialogs,
                process_assets,
                strings,
                settings,
                false,
                answer == NAME_OK,
            );
        }
        _ => {}
    }
    pressed == Some(BACK)
}

/// The mix changed: its mods stand first again, with `folder` still picked.
fn resort(mods: &mut Mods, dialogs: &mut DialogController, folder: &str) {
    let rows = mix_rows(
        mods.page().unwrap_or_default(),
        mods.draft().unwrap_or_default(),
    );
    let picked = rows.iter().position(|row| row.folder.as_deref() == Some(folder));
    let count = rows.len();
    mods.set_page(Some(rows));
    update_list(dialogs, DIALOG, count, picked, true);
}

#[cfg(all(test, tests_app_frontend_pages))]
mod tests {
    use super::*;
    use crate::app::mods::NameDialog;

    #[test]
    fn two_mods_make_a_mix_and_naming_it_takes_the_page() {
        let row = |name: &str| Listed::for_test(name, "1.0");
        let too_new = Listed::too_new_for_test("Future");
        let mut mods = Mods::default();
        mods.set_page(Some(vec![row("Alpha"), row("Beta"), too_new.clone()]));
        mods.set_draft(Vec::new());
        let lit = |mods: &Mods, picked: Option<&Listed>| -> Vec<u16> {
            let all = enabled(mods, picked).into_iter();
            all.filter_map(|(id, on)| on.then_some(id)).collect()
        };
        assert_eq!(lit(&mods, None), [BACK]);
        assert_eq!(lit(&mods, Some(&too_new)), [BACK]);
        assert_eq!(lit(&mods, Some(&row("Alpha"))), [ADD, BACK]);
        assert!(mods.toggle("Alpha"));
        assert_eq!(lit(&mods, Some(&row("Beta"))), [ADD, BACK]);
        assert!(mods.toggle("Beta"));
        assert_eq!(lit(&mods, None), [CREATE, BACK]);

        let folders = mods.draft().unwrap().to_vec();
        mods.set_name_dialog(Some(NameDialog::Mix(folders)));
        assert_eq!(lit(&mods, Some(&row("Alpha"))), [NAME_OK, NAME_CLOSE]);
        // Another page has nothing to name.
        mods.set_page(None);
        assert!(mods.name_dialog().is_none());
    }

    #[test]
    fn move_buttons_light_only_for_a_mod_with_a_neighbour_in_the_mix() {
        let row = |name: &str| Listed::for_test(name, "1.0");
        let (alpha, beta, gamma, other) = (row("Alpha"), row("Beta"), row("Gamma"), row("Other"));
        let mut mods = Mods::default();
        mods.set_page(Some(vec![
            alpha.clone(),
            beta.clone(),
            gamma.clone(),
            other.clone(),
        ]));
        mods.set_draft(vec!["Alpha".into(), "Beta".into(), "Gamma".into()]);
        let lit = |mods: &Mods, picked: Option<&Listed>| -> Vec<u16> {
            enabled(mods, picked)
                .into_iter()
                .filter_map(|(id, on)| on.then_some(id))
                .collect()
        };
        assert_eq!(lit(&mods, None), [CREATE, BACK]);
        assert_eq!(lit(&mods, Some(&alpha)), [ADD, MOVE_DOWN, CREATE, BACK]);
        assert_eq!(
            lit(&mods, Some(&beta)),
            [ADD, MOVE_UP, MOVE_DOWN, CREATE, BACK]
        );
        assert_eq!(lit(&mods, Some(&gamma)), [ADD, MOVE_UP, CREATE, BACK]);
        assert_eq!(lit(&mods, Some(&other)), [ADD, CREATE, BACK]);
        mods.set_name_dialog(Some(NameDialog::Mix(vec!["Alpha".into(), "Beta".into()])));
        assert_eq!(lit(&mods, Some(&beta)), [NAME_OK, NAME_CLOSE]);
    }

    #[test]
    fn the_name_dialog_takes_no_click_from_the_list_unless_it_is_open() {
        use crate::ui::mods_shell::{NAME_EDIT, NameDialogRects};
        use crate::ui::shell::{geom::RectPx, page};
        use vera20k_gui::{Gui, NodeKind};
        let layout = crate::ui::mix_mods_shell::compute_layout(800, 600);
        let list = layout.list;
        let button = |y| RectPx::new(list.x + 300, list.y + y, 100, 20);
        let naming = NameDialogRects::new(
            RectPx::new(list.x + 20, list.y, 451, 326),
            RectPx::new(list.x + 40, list.y + 60, 300, 80),
            button(110),
            button(140),
            None,
            (17, 2),
        );
        let mut gui = Gui::new(64);
        let root = gui.create(NodeKind::Dialog, None).unwrap();
        page::ensure_built(&mut gui, root, nodes);
        let mut hits = |open: bool| -> Vec<i32> {
            page::sync_rects(&mut gui, root, |id| page_rect(&layout, open.then_some(&naming), id));
            let mut ids: Vec<i32> = (list.y..list.y + list.h)
                .flat_map(|y| (list.x..list.x + list.w).step_by(10).map(move |x| (x, y)))
                .filter_map(|(x, y)| gui.id_of(gui.hit_at(root, x, y, true)?))
                .collect();
            ids.sort_unstable();
            ids.dedup();
            ids
        };
        let own = [NAME_EDIT, NAME_OK, NAME_CLOSE].map(i32::from);
        for open in [false, true, false] {
            assert_eq!(hits(open), if open { &own[..] } else { &[] });
        }
    }
}
