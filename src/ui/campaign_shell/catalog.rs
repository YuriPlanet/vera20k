//! The mission list supplied by an installed client, on the campaign dialog.
use super::{
    CAMPAIGN_DIALOG, CAMPAIGN_LIST, CAMPAIGN_PAGE, DIFFICULTY_MAX, DIFFICULTY_SLIDER, LOAD_BUTTON,
};
use crate::assets::client_install::ClientCampaign;
use crate::ui::movies_credits_shell::{family_list_selected, find_family_list};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::{RectPx, ShellAlign};
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};
use crate::ui::shell::page;
use vera20k_gui::shell::list::list_box_rect;
use vera20k_gui::{Key, NodeKind, NodeSpec, Prop, Value};

pub(crate) const START: u16 = LOAD_BUTTON;
pub(crate) const LIST: u16 = CAMPAIGN_LIST;
pub(crate) const GROUP: u16 = 0x40C;
pub(crate) const DIFFICULTY_LABEL: u16 = 0x670;

const PAGE: MenuPageSpec = MenuPageSpec {
    stacked: &[MenuPageButtonSpec::new(
        START,
        122,
        "GUI:StartGame",
        "GUI:SelectMission",
    )],
    ..CAMPAIGN_PAGE
};

#[derive(Clone)]
pub(crate) struct Layout {
    pub page: MenuPageLayout,
    pub list: RectPx,
    group: RectPx,
    slider: RectPx,
    difficulty: RectPx,
}

vera20k_gui::scaled_rects!(Layout {
    page,
    list,
    group,
    slider,
    difficulty
});

pub(crate) fn layout(w: u32, h: u32) -> Layout {
    let page = menu_page::compute_layout(&PAGE, w, h);
    let width = page.right_panel.top.x;
    let bottom = page.lower_strip.y;
    let margin = width / 16;
    let list_width = width - 2 * margin;
    Layout {
        page,
        group: RectPx::new(margin, 20, list_width, 28),
        list: RectPx::new(margin, 56, list_width, (bottom - 157).max(22)),
        difficulty: RectPx::new(margin, bottom - 84, list_width, 24),
        slider: RectPx::new((width - 272) / 2, bottom - 52, 272, 22),
    }
}

/// VERA's wide page, as [`super::compute_wide_layout`] has it.
pub(crate) fn wide_layout(w: u32, h: u32) -> Option<Layout> {
    let page = menu_page::compute_wide_layout(&PAGE, w, h)?;
    let authored = layout(800, 600);
    Some(Layout {
        list: page.wide_content(authored.list),
        group: page.wide_content(authored.group),
        slider: page.wide_content(authored.slider),
        difficulty: page.wide_content(authored.difficulty),
        page,
    })
}

impl Layout {
    /// VERA: the wide page's grounds behind the heading, the list and,
    /// where the mission has them, the difficulty's label and slider.
    pub(crate) fn wide_grounds(&self, difficulty: bool) -> Vec<RectPx> {
        let mut grounds = vec![self.group, self.list];
        if difficulty {
            let pad = self.difficulty.h / 4;
            let y = self.difficulty.y - pad;
            let h = self.slider.y + self.slider.h + pad - y;
            grounds.push(RectPx {
                y,
                h,
                ..self.difficulty
            });
        }
        grounds
    }

    fn rect(&self, id: u16, allow_difficulty: bool) -> Option<RectPx> {
        match id {
            LIST => Some(list_box_rect(self.list)),
            GROUP => Some(self.group),
            DIFFICULTY_LABEL => allow_difficulty.then_some(self.difficulty),
            DIFFICULTY_SLIDER => allow_difficulty.then_some(self.slider),
            _ => self.page.button_rect(id),
        }
    }
}

/// Row indices are the campaign registry indices. The list widget owns both
/// selection and scroll position for the life of the dialog.
pub(crate) fn sync(
    controller: &mut DialogController,
    layout: &Layout,
    rows: &[ClientCampaign],
    difficulty: i32,
) {
    controller.set_scale_in(CAMPAIGN_DIALOG, layout.page.scale);
    let Some(root) = controller.root_in(CAMPAIGN_DIALOG) else {
        return;
    };
    let new = find_family_list(controller, CAMPAIGN_DIALOG).is_none();
    let selected = if new {
        rows.iter().position(|row| row.enabled)
    } else {
        family_list_selected(controller, CAMPAIGN_DIALOG)
    };
    let row = selected.and_then(|index| rows.get(index));
    let nodes = || {
        let centred_text = |id: u16| {
            NodeSpec::new(NodeKind::Text)
                .id(id.into())
                .with(Prop::Align, Value::Int(ShellAlign::H_CENTER.0.into()))
        };
        PAGE.nodes()
            .child(
                NodeSpec::new(NodeKind::List)
                    .id(LIST.into())
                    .tooltip("GUI:SelectMission")
                    .with(Prop::Align, Value::Int(0))
                    .with(
                        Prop::RowCount,
                        Value::Int(i32::try_from(rows.len()).unwrap_or(i32::MAX)),
                    )
                    .with(
                        Prop::Selected,
                        Value::Int(
                            selected
                                .and_then(|row| i32::try_from(row).ok())
                                .unwrap_or(-1),
                        ),
                    )
                    .with(Prop::WheelStep, Value::Int(1)),
            )
            .child(centred_text(GROUP))
            .child(centred_text(DIFFICULTY_LABEL))
            .child(
                NodeSpec::new(NodeKind::Trackbar)
                    .id(DIFFICULTY_SLIDER.into())
                    .tooltip("STT:CampaignSliderDifficulty")
                    .with(Prop::Max, Value::Int(DIFFICULTY_MAX))
                    .with(Prop::ShowValue, Value::Bool(false)),
            )
    };
    menu_page::sync_nodes(
        controller,
        CAMPAIGN_DIALOG,
        nodes,
        |id| layout.rect(id, row.is_some_and(|row| !row.no_difficulty)),
        &[(START, row.is_some_and(|row| row.enabled))],
    );
    let gui = controller.gui_mut();
    page::set(
        gui,
        root,
        DIFFICULTY_SLIDER,
        Prop::Pos,
        Value::Int(difficulty),
    );
    if new && let (Some(selected), Some(node)) = (selected, gui.find_id(root, LIST.into())) {
        let _ = gui.ensure_row_visible(node, selected);
    }
}

/// Like a list press, a key can select a disabled row to read its name.
/// Start checks the selected record's enabled flag.
pub(crate) fn navigate(controller: &mut DialogController, key: Key) {
    let Some(node) = find_family_list(controller, CAMPAIGN_DIALOG) else {
        return;
    };
    let gui = controller.gui_mut();
    let Some(view) = gui.list_view(node) else {
        return;
    };
    let Some(last) = view.rows.checked_sub(1) else {
        return;
    };
    let current = view.selected.unwrap_or(0);
    let page = gui.list_geometry(node).map_or(1, |g| g.visible_rows.max(1));
    let row = match key {
        Key::Up => current.saturating_sub(1),
        Key::Down => current.saturating_add(1).min(last),
        Key::PageUp => current.saturating_sub(page),
        Key::PageDown => current.saturating_add(page).min(last),
        Key::Home => 0,
        Key::End => last,
        _ => return,
    };
    let _ = gui.set(
        node,
        Prop::Selected,
        Value::Int(i32::try_from(row).unwrap_or(i32::MAX)),
    );
    let _ = gui.ensure_row_visible(node, row);
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn catalog_keys_reach_the_last_mission_and_follow_its_launch_settings() {
        let row = ClientCampaign {
            id: "Mission".into(),
            chapter: String::new(),
            group: String::new(),
            description: String::new(),
            scenario: "opening.map".into(),
            loose_scenario: false,
            cd: -1,
            final_movie: String::new(),
            enabled: true,
            no_difficulty: false,
            build_off_ally: false,
        };
        let mut rows = vec![row; 30];
        rows[29].enabled = false;
        rows[29].no_difficulty = true;
        let mut controller = DialogController::default();
        controller.reset_to(CAMPAIGN_DIALOG);
        let layout = layout(800, 600);
        sync(&mut controller, &layout, &rows, 1);
        navigate(&mut controller, Key::End);
        sync(&mut controller, &layout, &rows, 1);
        let node = find_family_list(&controller, CAMPAIGN_DIALOG).unwrap();
        let root = controller.root_in(CAMPAIGN_DIALOG).unwrap();
        let view = controller.gui().list_view(node).unwrap();
        assert_eq!(view.selected, Some(29));
        assert!(view.top > 0);
        assert_eq!(
            page::get(controller.gui(), root, START, Prop::Enabled),
            Some(&Value::Bool(false))
        );
        assert_eq!(
            page::get(controller.gui(), root, DIFFICULTY_SLIDER, Prop::Visible),
            Some(&Value::Bool(false))
        );
        navigate(&mut controller, Key::Up);
        sync(&mut controller, &layout, &rows, 1);
        assert_eq!(family_list_selected(&controller, CAMPAIGN_DIALOG), Some(28));
        assert_eq!(
            page::get(controller.gui(), root, START, Prop::Enabled),
            Some(&Value::Bool(true))
        );
        assert_eq!(
            page::get(controller.gui(), root, DIFFICULTY_SLIDER, Prop::Visible),
            Some(&Value::Bool(true))
        );
    }

    /// The wide list keeps its size beside the panel, and its grounds stay
    /// clear of each other and cover the slider.
    #[test]
    fn the_wide_mission_list_stays_beside_the_docked_panel() {
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (1920, 1200)]
            .into_iter()
            .chain([(2560, 1440), (3440, 1440), (3840, 2160)])
        {
            let wide = wide_layout(w, h).unwrap();
            assert!(wide.page.is_wide(), "{w}x{h}");
            let panel_x = wide.page.right_panel.top.x;
            let page = crate::ui::shell::geom::fit_window(w, h, layout);
            let step = wide.page.scale.factor().ceil() as i32 + 1;
            for (placed, centred) in [
                (wide.list, page.list),
                (wide.group, page.group),
                (wide.slider, page.slider),
                (wide.difficulty, page.difficulty),
            ] {
                assert!((placed.x - centred.x).abs() <= step, "{w}x{h}");
                assert!((placed.w - centred.w).abs() <= 1, "{w}x{h}");
                assert!(placed.x >= 0 && placed.x + placed.w < panel_x, "{w}x{h}");
            }
            assert_eq!(wide.wide_grounds(false), [wide.group, wide.list]);
            let grounds = wide.wide_grounds(true);
            for pair in grounds.windows(2) {
                assert!(pair[0].y + pair[0].h <= pair[1].y, "{w}x{h}");
            }
            let (ground, slider) = (grounds[2], wide.slider);
            assert!(ground.contains(slider.x, slider.y), "{w}x{h}");
            assert!(ground.contains(slider.x + slider.w - 1, slider.y + slider.h - 1));
            assert!(ground.y + ground.h <= wide.page.lower_strip.y, "{w}x{h}");
        }
        assert!(wide_layout(1024, 768).is_none() && wide_layout(800, 600).is_none());
    }
}
