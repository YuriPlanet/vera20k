//! What the client modules' nodes and the map's `[VeraUI]` parts look like
//! on screen (RFC 0001 section 10, "The engine owns the nodes, lays them
//! out and draws them").
//!
//! They are top-level nodes of the match's GUI in two layers
//! ([`tree`](super::tree)): [`Layer::Panels`] (the modules' own) and
//! [`Layer::Overlay`] (the map's under `MapUI=overlay`, and its `[VeraUI]`
//! parts). Each drawn frame of a match that has them, [`build`] places
//! them ([`UiTree::layout`](super::tree::UiTree::layout)) in the frame's
//! pixels and paints each layer as a layout's added parts over the
//! battlefield are painted (`presentation::layout_parts::PartsHud`): a
//! button a framed box with its label or its picture, a text in the side's
//! colour on black, a bar a frame filled from the left, a list its rows one
//! under another, a picture at its own size; what a module disabled in
//! grey. A node with a `Tint` draws in it instead of the side's colour. A
//! button under the pointer and one held down look as the tree
//! says ([`UiTree::button_look`](super::tree::UiTree::button_look)): a
//! shade of the side's colour inside, the colours swapped, a picture's
//! frame 1 while held. A `Label` or an item shows its string-table entry
//! when the table has one, else itself (appendix 7.10); a `Value=` shows as
//! it is.
//!
//! A picture is found by its name whenever it is named (appendix 7.10
//! `Art`): any SHP or PCX the game finds, drawn as the layout's
//! (`veraui.ini` `Art=`) are, kept with the modules in a texture of their
//! own (`render::sidebar_chrome::NamedPictures`). The names the tree took
//! since the last frame (the map's parts' at match start, a module's
//! `client_set_bytes`) are found before the frame is laid out, so a
//! picture shows on the frame that named it; a frame naming nothing new
//! finds nothing.
//!
//! The frame draws the panels over the sidebar and under the message rows,
//! the overlay over those and under the tooltips and the in-match dialogs
//! ([`draw`]), each layer's runs in their order, so a node covers what it
//! is over whatever atlas each samples. The pointer hits the overlay
//! first, then the panels, then the chrome (`tree::POINTER_LAYERS`): the
//! order they are drawn in.
//!
//! The picture judged for a redraw holds the layers' revision and the
//! buttons' looks ([`layers_key`], `match_runtime::redraw_gate::StillFrame`),
//! which every change to their nodes moves, the layout's included.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use std::ops::Range;

use vera20k_gui::{Gui, Layer, NodeId, NodeKind, Prop, Rect, Value};

use crate::app::presentation::layout_parts::{PartsHud, Placed};
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::world::PresentationMatchMut;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::ui::game_screen::GameScreen;
use crate::assets::csf_file::CsfFile;
use crate::render::batch::{InstanceBufferPool, RecordedUploads};
use crate::render::bit_font::BitFont;
use crate::render::hud_paint::{HudPaint, Material};
use crate::render::sidebar_chrome::{LayoutArt, PictureSource, SidebarChromeEntry};
use crate::render::ui_pictures::{ArtPlay, ButtonLook, UiPictures, is_picture_name};
use crate::ui::added_parts::{Holder, TextValue};

use super::UiModules;
use super::tree::{AUTO_COMMANDER_BUTTONS, Measure, UiTree};

/// The two layers the frame draws, bottom to top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModuleLayer {
    /// The modules' top-level nodes ([`Layer::Panels`]).
    Panels,
    /// The map's ([`Layer::Overlay`]).
    Overlay,
}

impl ModuleLayer {
    const ALL: [Self; 2] = [Self::Panels, Self::Overlay];

    fn gui(self) -> Layer {
        match self {
            Self::Panels => Layer::Panels,
            Self::Overlay => Layer::Overlay,
        }
    }

    /// The instance buffer the layer is uploaded to.
    fn key(self) -> &'static str {
        match self {
            Self::Panels => "module_panels",
            Self::Overlay => "module_overlay",
        }
    }
}

/// Each layer's paint, kept from frame to frame.
pub(crate) struct ModuleHuds {
    panels: PartsHud,
    overlay: PartsHud,
}

impl Default for ModuleHuds {
    fn default() -> Self {
        Self {
            panels: PartsHud::new(Holder::Field),
            overlay: PartsHud::new(Holder::Field),
        }
    }
}

impl ModuleHuds {
    fn of(&mut self, layer: ModuleLayer) -> &mut PartsHud {
        match layer {
            ModuleLayer::Panels => &mut self.panels,
            ModuleLayer::Overlay => &mut self.overlay,
        }
    }

    fn painted(&self, layer: ModuleLayer) -> &HudPaint {
        match layer {
            ModuleLayer::Panels => self.panels.painted(),
            ModuleLayer::Overlay => self.overlay.painted(),
        }
    }
}

/// A node's picture as drawn.
#[derive(Clone, Copy, Debug)]
struct NodePicture {
    /// Its part of the texture it is on.
    entry: SidebarChromeEntry,
    /// That texture: a picture sheet's number (`render::ui_pictures`), or
    /// `None` for the named pictures' (`NamedPictures`).
    sheet: Option<u16>,
    /// The picture is the button's own for its look (`ButtonLook`): drawn
    /// as it is.
    own_look: bool,
}

/// What the layout measures with this frame: the match's font, the
/// string table, the named pictures, the picture files and the values a
/// map's text parts show.
struct FrameMeasure<'a> {
    font: &'a BitFont,
    csf: Option<&'a CsfFile>,
    art: Option<&'a LayoutArt<SidebarChromeEntry>>,
    pictures: Option<&'a UiPictures>,
    /// Each [`TextValue::ALL`]'s text, in that order, when a part shows
    /// one.
    values: Option<&'a [String]>,
}

impl Measure for FrameMeasure<'_> {
    fn text(&self, label: &str) -> (i32, i32) {
        (
            self.font.text_width(&label_text(self.csf, label)) as i32,
            self.font.cell_height() as i32,
        )
    }

    fn art(&self, art: &str) -> Option<(i32, i32)> {
        if is_picture_name(art) {
            let [width, height] = self.pictures?.size(art)?;
            return Some((width as i32, height as i32));
        }
        let [up, _] = self.art?.frames(art)?;
        Some((up.pixel_size[0] as i32, up.pixel_size[1] as i32))
    }

    fn value(&self, value: TextValue) -> String {
        let at = TextValue::ALL.iter().position(|of| *of == value);
        self.values
            .zip(at)
            .and_then(|(values, at)| values.get(at).cloned())
            .unwrap_or_default()
    }
}

/// A `Label` or a list item as shown: its string-table entry when the
/// table has one, else the text itself (appendix 7.10 `Label`).
fn label_text(csf: Option<&CsfFile>, label: &str) -> String {
    if let Some(text) = csf.and_then(|csf| csf.get(label)) {
        return text.to_owned();
    }
    if label.starts_with("VERA:AutoCommander") {
        if crate::i18n::show_string_keys() {
            return label.to_ascii_uppercase();
        }
        return auto_commander_text(label, crate::i18n::find(label));
    }
    label.to_owned()
}

fn auto_commander_text(label: &str, translation: Option<String>) -> String {
    translation.unwrap_or_else(|| {
        AUTO_COMMANDER_BUTTONS
            .iter()
            .find_map(|&(caption, key)| (key == label).then_some(caption))
            .unwrap_or(label)
            .to_owned()
    })
}

/// Lays out and paints the match's client nodes for the frame about to be
/// drawn: nothing in a match without client modules or map parts. Text is
/// measured and drawn at the font's raster of now.
pub(crate) fn build(
    renderer: &mut RendererState,
    screen_kind: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
) {
    let Some(ui) = match_state.ui_modules.as_ref() else {
        return;
    };
    let values = ui.tree.shows_values().then(|| {
        TextValue::ALL.map(|value| {
            crate::app::presentation::layout_parts::value_text(
                match_state.session,
                match_state.sim_runtime,
                match_state.match_presentation,
                value,
            )
        })
    });
    let rules = crate::app::shell_rules::active_rules(
        rules_source,
        shell_rules,
        match_state.sim_runtime.rules(),
    );
    let side = crate::app::presentation::sidebar_render::current_sidebar_side(
        match_state.sim_runtime,
        rules,
    );
    let screen = Rect::new(
        0,
        0,
        renderer.render_width(screen_kind) as i32,
        renderer.render_height(screen_kind) as i32,
    );
    let tint = crate::render::sidebar_text::native_outline_from(
        match_state.match_presentation.sidebar_layout_spec().side_text,
    );
    // The frame's instances follow the world camera's scroll, which the UI
    // camera takes back off (as the layout's parts over the battlefield).
    let camera = [match_state.input.camera_x(), match_state.input.camera_y()];
    let Some(ui) = match_state.ui_modules.as_mut() else {
        return;
    };
    let match_presentation = &mut *match_state.match_presentation;
    // The pictures named since the last frame: a picture file as the file
    // shows it, any other as the side's sidebar draws its own.
    let source = match_presentation.atlases().sidebar_chrome().and_then(|set| {
        let resolved = set.resolve_side(side)?;
        Some(PictureSource {
            theme: resolved.actual_theme,
            ares: set.ares(),
        })
    });
    if let Some(assets) = process_assets.manager() {
        let (files, named): (Vec<String>, Vec<String>) = ui
            .tree
            .take_named_art()
            .into_iter()
            .chain(ui.status.take_new_art())
            .partition(|name| is_picture_name(name));
        // A lost device's pictures are found again with nothing new named.
        if !files.is_empty() || ui.pictures.has_pending() {
            ui.pictures
                .ask(&renderer.gpu, &renderer.batch_renderer, assets, files);
        }
        match source {
            Some(source) => ui.art.ask(
                &renderer.gpu,
                &renderer.batch_renderer,
                assets,
                source,
                named,
            ),
            // The side's archives are not known yet: looked for once they
            // are.
            None => ui.tree.requeue_art(named),
        }
    }
    let art = Some(ui.art.art());
    let pictures = Some(&ui.pictures);
    // The frame each animation shows now.
    let now = ui.clock_ms();
    ui.tree.set_clock(now);
    let font = &renderer.bit_font;
    let csf = strings.table();
    let measure = FrameMeasure {
        font,
        csf,
        art,
        pictures,
        values: values.as_ref().map(|values| values.as_slice()),
    };
    ui.tree
        .layout(match_presentation.dialog_ui_mut().gui_mut(), screen, &measure);
    let gui = match_presentation.dialog_ui().gui();
    let picture = |name: &str, look, play: Option<ArtPlay>| {
        node_picture(art, pictures, name, look, play.map(|play| (play, now)))
    };
    for layer in ModuleLayer::ALL {
        let parts = placed_nodes(
            gui,
            &ui.tree,
            layer.gui(),
            |label| label_text(csf, label),
            &picture,
        );
        ui.huds.of(layer).paint(&parts, tint, camera, font);
    }
}

/// Art `name` as a node in button look `look` (`None`: up, or no button)
/// playing as `play` says at its time (none: from the first frame) shows
/// it: a picture file from its sheet, its animation's frame, or its look's
/// own picture where one is beside it; any other from the named pictures,
/// an SHP's frame 1 while held down.
fn node_picture(
    art: Option<&LayoutArt<SidebarChromeEntry>>,
    pictures: Option<&UiPictures>,
    name: &str,
    look: Option<ButtonLook>,
    play: Option<(ArtPlay, u64)>,
) -> Option<NodePicture> {
    if is_picture_name(name) {
        let pictures = pictures?;
        let own = look.and_then(|look| pictures.look(name, look));
        let (play, now) = play.unwrap_or((ArtPlay::from(0), 0));
        let part = own.or_else(|| pictures.shown(name, Some(&play), now))?;
        return Some(NodePicture {
            entry: part.entry,
            sheet: Some(part.sheet),
            own_look: own.is_some(),
        });
    }
    let pressed = look == Some(ButtonLook::Pressed);
    art?.frames(name).map(|frames| NodePicture {
        entry: *frames[usize::from(pressed)],
        sheet: None,
        own_look: false,
    })
}

/// Every shown node of `layer`'s roots as a part to draw, in paint order:
/// each root above the earlier ones, a node above its parent. `tree` says
/// how its buttons look; `label` resolves a `Label` or an item; `picture`
/// finds an `Art=` picture for a button's look (`None`: as it is up), an
/// SHP's frame 1 while held down.
fn placed_nodes(
    gui: &Gui,
    tree: &UiTree,
    layer: Layer,
    label: impl Fn(&str) -> String,
    picture: impl Fn(&str, Option<ButtonLook>, Option<ArtPlay>) -> Option<NodePicture>,
) -> Vec<Placed> {
    let mut parts = Vec::new();
    for &root in gui.roots(layer) {
        gui.tree().walk_visible(root, |node| {
            if let Some(part) = node_part(gui, tree, node, &label, &picture) {
                parts.push(part);
            }
        });
    }
    parts
}

/// One node as a part to draw, at its place from the last layout.
fn node_part(
    gui: &Gui,
    tree: &UiTree,
    node: NodeId,
    label: &impl Fn(&str) -> String,
    picture: &impl Fn(&str, Option<ButtonLook>, Option<ArtPlay>) -> Option<NodePicture>,
) -> Option<Placed> {
    let kind = gui.tree().kind(node).ok()?;
    let rect = gui.tree().screen_rect(node).ok()?;
    let text = |prop: Prop| match gui.get(node, prop) {
        Ok(Some(Value::Text(text))) => Some(text.as_str()),
        _ => None,
    };
    let play = tree.art_play(node);
    let art = |look: Option<ButtonLook>| {
        text(Prop::Art)
            .filter(|name| !name.is_empty())
            .and_then(|name| picture(name, look, play))
    };
    let show = |part: &mut Placed, found: Option<NodePicture>| {
        part.picture = found.map(|found| found.entry);
        part.sheet = found.and_then(|found| found.sheet);
        part.own_look = found.is_some_and(|found| found.own_look);
    };
    let mut part = Placed {
        holder: Holder::Field,
        rect: [rect.x, rect.y, rect.w, rect.h],
        text: String::new(),
        button: false,
        picture: None,
        sheet: None,
        own_look: false,
        pressed: false,
        hovered: false,
        group: false,
        hidden: false,
        fill: None,
        lines: Vec::new(),
        disabled: !gui.enabled(node),
        node: true,
        backdrop: true,
        fit: tree.art_fit(node),
        color: tree
            .tint(node)
            .map(|rgb| [16, 8, 0].map(|shift| ((rgb >> shift) & 0xFF) as f32 / 255.0)),
    };
    match kind {
        // A map text's `Value=` is the value itself.
        NodeKind::Text => {
            part.text = match text(Prop::Text) {
                Some(value) => value.to_owned(),
                None => label(text(Prop::Label).unwrap_or_default()),
            };
            part.backdrop = tree.backdrop(node);
        }
        NodeKind::Button => {
            // A disabled button neither hovers nor holds down.
            let look = tree.button_look(node);
            part.button = true;
            part.pressed = look.pressed && !part.disabled;
            part.hovered = look.hovered && !part.disabled;
            part.text = label(text(Prop::Label).unwrap_or_default());
            let look = if part.disabled {
                Some(ButtonLook::Disabled)
            } else if part.pressed {
                Some(ButtonLook::Pressed)
            } else if part.hovered {
                Some(ButtonLook::Hovered)
            } else {
                None
            };
            show(&mut part, art(look));
        }
        NodeKind::Image => show(&mut part, art(None)),
        NodeKind::Bar => {
            part.fill = Some(match gui.get(node, Prop::Fill) {
                Ok(Some(Value::Int(fill))) => (*fill).clamp(0, 100),
                _ => 0,
            });
        }
        NodeKind::List => {
            if let Ok(Some(Value::Items(items))) = gui.get(node, Prop::Items) {
                part.lines = items.iter().map(|item| label(item.as_str())).collect();
            }
        }
        // A row or a column places its nodes and draws nothing itself.
        _ => part.group = true,
    }
    Some(part)
}

/// What a picture of the layers is judged by
/// (`match_runtime::redraw_gate`): their [`layers_revision`], the tree's
/// buttons' looks ([`UiTree::looks`]), which live beside the GUI, the
/// status templates' revision (`status::ModuleStatus::revision`), and the
/// frames the shown animations show on the interface's clock as the pass
/// set it (`UiModules::art_phase`), so a picture that stands still draws
/// again when one of them steps.
pub fn layers_key(gui: &Gui, ui: &UiModules) -> ((usize, u64), u64, u64, u64) {
    let phase = ui.art_phase(gui);
    (layers_revision(gui), ui.tree.looks(), ui.status.revision(), phase)
}

/// How many top-level nodes the layers hold and the latest GUI revision any
/// of them changed at. A change anywhere in a
/// root's subtree moves its revision, a new root comes with the latest, and
/// a root removed changes the count; the chrome's changes move neither.
pub(crate) fn layers_revision(gui: &Gui) -> (usize, u64) {
    let mut key = (0, 0);
    for layer in ModuleLayer::ALL {
        let roots = gui.roots(layer.gui());
        key.0 += roots.len();
        for &root in roots {
            if let Ok(revision) = gui.root_revision(root) {
                key.1 = key.1.max(revision);
            }
        }
    }
    key
}

/// The layers' instances for this frame's draw ([`draw`]).
pub(crate) fn upload(ui: &UiModules, pool: &mut RecordedUploads<'_>) {
    for layer in ModuleLayer::ALL {
        pool.upload(layer.key(), ui.huds.painted(layer).instances());
    }
}

/// `layer`'s runs as the frame draws them, in their order: with `exact`
/// (the device has the composition's encoded view,
/// `BatchRenderer::draws_ui_encoded`) each stretch of picture-file runs
/// (`true`) goes in a pass of its own on that view, where the files'
/// partly covered pixels blend as their editor showed them, and each
/// stretch of the rest (`false`) in the frame's pass, which blends them as
/// before; without, one stretch of all. A layer without a picture file is
/// one stretch in the frame's pass.
pub(crate) fn stretches(
    ui_modules: Option<&UiModules>,
    layer: ModuleLayer,
    exact: bool,
) -> Vec<(bool, Range<usize>)> {
    let Some(ui) = ui_modules else {
        return Vec::new();
    };
    let mut stretches: Vec<(bool, Range<usize>)> = Vec::new();
    for (at, (material, _)) in ui.huds.painted(layer).runs().iter().enumerate() {
        let encoded = exact && matches!(material, Material::Sheet(_));
        match stretches.last_mut() {
            Some((last, runs)) if *last == encoded => runs.end = at + 1,
            _ => stretches.push((encoded, at..at + 1)),
        }
    }
    stretches
}

/// Draws `layer`'s runs `runs` into `pass` at the frame's pixels, in their
/// order: the boxes in one white texel, the text from the font's atlas,
/// the pictures from the named pictures' texture or their picture sheet.
/// `encoded`: `pass` is on the composition's encoded view ([`stretches`]).
pub(crate) fn draw<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    renderer: &'a RendererState,
    ui_modules: Option<&'a UiModules>,
    presentation: &'a MatchPresentationState,
    pool: &'a InstanceBufferPool,
    layer: ModuleLayer,
    runs: Range<usize>,
    encoded: bool,
) {
    let Some(ui) = ui_modules else {
        return;
    };
    let Some((buffer, _)) = pool.get(layer.key()) else {
        return;
    };
    let batch = &renderer.batch_renderer;
    let solid = presentation
        .atlases().selection_overlay()
        .map(|overlay| overlay.white_texture());
    let pictures = ui.art.texture();
    let painted = ui.huds.painted(layer).runs();
    for (material, run) in painted.get(runs).unwrap_or_default() {
        let texture = match material {
            Material::Solid => solid,
            Material::Glyphs => Some(renderer.bit_font.atlas()),
            Material::Pictures => pictures,
            Material::Sheet(sheet) => ui.pictures.sheet(*sheet),
            // A layout part's paint has no shell skin.
            Material::Controls
            | Material::Side
            | Material::Column
            | Material::Icons
            | Material::PageArt
            | Material::Popup => None,
        };
        let Some(texture) = texture else {
            continue;
        };
        if encoded {
            let picture = matches!(material, Material::Sheet(_));
            batch.draw_ui_encoded(pass, texture, buffer, run.clone(), picture);
            continue;
        }
        batch.draw_passthrough_range_bound(
            pass,
            texture,
            buffer,
            batch.ui_camera_bind_group(),
            run.start,
            run.len() as u32,
        );
    }
}

#[cfg(all(test, any(tests_app_presentation_chrome, tests_app_presentation)))]
mod tests {
    use super::*;
    use crate::app::ui_modules::Source;
    use crate::app::ui_modules::tree::UiTree;
    use crate::assets::csf_file::test_csf;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::ext_modules::MapUi;
    use vera20k_wasm_ext::client::node_kind;
    use vera20k_wasm_ext::{NodeInit, Status, property_id};

    fn prop(name: &str) -> i32 {
        property_id(name).unwrap_or_else(|| panic!("{name} is a property"))
    }

    fn init(name: &str, value: i64) -> NodeInit {
        NodeInit {
            prop: prop(name),
            value,
        }
    }

    fn font() -> BitFont {
        crate::render::bit_font::tests::make_test_font(&[(u16::from(b'a'), 6)], 4)
    }

    #[test]
    fn a_label_shows_its_string_table_entry_or_itself() {
        let csf = test_csf(&[("GUI:Buy", "aaa")]);
        assert_eq!(label_text(Some(&csf), "GUI:Buy"), "aaa");
        assert_eq!(label_text(Some(&csf), "Wave 3"), "Wave 3");
        assert_eq!(label_text(None, "GUI:Buy"), "GUI:Buy");
        let key = "VERA:AutoCommanderSettings";
        assert_eq!(label_text(None, key), crate::i18n::tr(key));
        assert_eq!(
            label_text(None, "VERA:AutoCommanderFuture"),
            "VERA:AutoCommanderFuture"
        );
    }

    #[test]
    fn auto_commander_keeps_readable_buttons_with_older_language_files() {
        for (caption, key) in AUTO_COMMANDER_BUTTONS {
            assert_eq!(auto_commander_text(key, None), caption);
        }
        let key = "VERA:AutoCommanderSettings";
        assert_eq!(auto_commander_text(key, Some("设置".into())), "设置");
        assert_eq!(auto_commander_text("Future task", None), "Future task");
    }

    #[test]
    fn auto_commander_buttons_fit_their_original_widths_in_each_language() {
        use crate::render::bit_font::tests::{make_original_test_font, make_vector_test_font};
        let mut fonts = vec![("Modern", make_vector_test_font())];
        if let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() {
            let fnt = crate::assets::fnt_file::FntFile::from_bytes(
                assets.get_ref("GAME.FNT").expect("retail GAME.FNT"),
            )
            .expect("parse retail GAME.FNT");
            fonts.push(("Original", make_original_test_font(&fnt)));
        }
        let texts = crate::i18n::shipped_texts(|key| {
            key.starts_with("VERA:AUTOCOMMANDER") && key != "VERA:AUTOCOMMANDERABOUT"
        });
        let mut overflow = Vec::new();
        for (tag, key, text) in texts {
            if tag == crate::i18n::PSEUDO_LANGUAGE {
                continue;
            }
            // The download fixes the button widths. Allow five pixels of
            // padding on each side, as in the actual match layout.
            let room = match key.as_str() {
                "VERA:AUTOCOMMANDERSETTINGS" | "VERA:AUTOCOMMANDERCLOSE" => 68,
                "VERA:AUTOCOMMANDERON" | "VERA:AUTOCOMMANDEROFF" => 148,
                _ => 156,
            } - 10;
            for (face, font) in &fonts {
                let width = font.text_width(&text);
                if width > room {
                    overflow.push(format!("{face} {tag} {key} {width}/{room} {text}"));
                }
            }
        }
        assert!(overflow.is_empty(), "{}", overflow.join("\n"));
    }

    /// A module's nodes are measured with the string table's text, placed,
    /// and drawn in the panels; the map's text part shows its value in the
    /// overlay. A hidden node draws nothing, a disabled button greys out,
    /// and the runs keep the nodes' order across the atlases.
    #[test]
    fn module_and_map_nodes_paint_in_their_layers() {
        let (mut gui, mut tree, font) = (Gui::new(256), UiTree::new(), font());
        let csf = test_csf(&[("GUI:Buy", "aaa")]);
        let values: Vec<String> = TextValue::ALL
            .iter()
            .map(|value| value.name().to_owned())
            .collect();
        let measure = FrameMeasure {
            font: &font,
            csf: Some(&csf),
            art: None,
            pictures: None,
            values: Some(&values),
        };
        let map = IniFile::from_str(
            "[VeraUI]\nParts=Score\n[VeraUI.Score]\nType=Text\nValue=Kills\nX=10\nY=20\n",
        );
        tree.add_map_parts(&mut gui, &map, MapUi::Overlay, |_| true);
        let create = |tree: &mut UiTree, gui: &mut Gui, kind: i32, init: &[NodeInit]| {
            let (handle, _) = tree
                .create(gui, Source::Mod, MapUi::Overlay, kind, 0, init)
                .unwrap();
            handle
        };
        let buy = create(
            &mut tree,
            &mut gui,
            node_kind::BUTTON,
            &[init("X", 5), init("Y", 6), init("Enabled", 0)],
        );
        tree.set_bytes(
            &mut gui,
            Source::Mod,
            MapUi::Overlay,
            buy,
            prop("Label"),
            b"GUI:Buy",
        )
        .unwrap();
        create(
            &mut tree,
            &mut gui,
            node_kind::BAR,
            &[init("Hold", 8), init("Fill", 50)],
        );
        create(&mut tree, &mut gui, node_kind::BAR, &[init("Visible", 0)]);
        tree.layout(&mut gui, Rect::new(0, 0, 800, 600), &measure);

        let label = |label: &str| label_text(Some(&csf), label);
        let none = |_: &str, _: Option<ButtonLook>, _: Option<ArtPlay>| None;
        let panels = placed_nodes(&gui, &tree, Layer::Panels, label, none);
        let [button, bar] = &panels[..] else {
            panic!("two shown panels: {panels:?}");
        };
        assert!(button.button && button.disabled);
        assert_eq!(button.text, "aaa");
        // Measured as its entry's text, padded 5 by 2.
        assert_eq!(
            button.rect,
            [
                5,
                6,
                font.text_width("aaa") as i32 + 10,
                font.cell_height() as i32 + 4
            ]
        );
        assert_eq!(bar.fill, Some(50));
        assert!(!bar.disabled);
        assert_eq!(bar.rect, [700, 592, 100, 8]);

        let overlay = placed_nodes(&gui, &tree, Layer::Overlay, label, none);
        let [score] = &overlay[..] else {
            panic!("one overlay part: {overlay:?}");
        };
        assert_eq!(score.text, "Kills");
        assert_eq!(score.rect[..2], [10, 20]);

        let mut hud = PartsHud::new(Holder::Field);
        let paint = hud.paint(&panels, [1.0; 3], [0.0; 2], &font);
        // The button's frame and inside, its label, then the bar's frame,
        // inside and fill.
        let runs: Vec<_> = paint.runs().to_vec();
        assert_eq!(
            runs,
            [
                (Material::Solid, 0..2),
                (Material::Glyphs, 2..5),
                (Material::Solid, 5..8),
            ]
        );
        let grey = [128.0 / 255.0; 3];
        let tints: Vec<_> = paint.instances().iter().map(|quad| quad.tint).collect();
        assert_eq!(tints[0], grey);
        assert!(tints[2..5].iter().all(|tint| *tint == grey));
        assert_eq!(tints[5], [1.0; 3]);
    }

    /// A module's button shows the tree's looks: hovered under the
    /// pointer, pressed and its picture's frame 1 while held; disabled,
    /// neither.
    #[test]
    fn a_module_button_shows_hover_and_press() {
        let (mut gui, mut tree, font) = (Gui::new(256), UiTree::new(), font());
        let measure = FrameMeasure {
            font: &font,
            csf: None,
            art: None,
            pictures: None,
            values: None,
        };
        let (buy, _) = tree
            .create(
                &mut gui,
                Source::Mod,
                MapUi::Overlay,
                node_kind::BUTTON,
                0,
                &[init("Width", 40), init("Height", 20)],
            )
            .unwrap();
        tree.set_bytes(
            &mut gui,
            Source::Mod,
            MapUi::Overlay,
            buy,
            prop("Art"),
            b"buy.shp",
        )
        .unwrap();
        tree.layout(&mut gui, Rect::new(0, 0, 800, 600), &measure);
        let frame = |name: &str, look: Option<ButtonLook>, _: Option<ArtPlay>| {
            let pressed = look == Some(ButtonLook::Pressed);
            (name == "buy.shp").then_some(NodePicture {
                entry: SidebarChromeEntry {
                    uv_origin: [0.0, if pressed { 0.5 } else { 0.0 }],
                    uv_size: [1.0, 0.5],
                    pixel_size: [40.0, 20.0],
                },
                sheet: None,
                own_look: false,
            })
        };
        let looks = |tree: &UiTree, gui: &Gui| {
            let parts = placed_nodes(gui, tree, Layer::Panels, |label| label.to_owned(), frame);
            let [button] = &parts[..] else {
                panic!("one button: {parts:?}");
            };
            (
                button.hovered,
                button.pressed,
                button.picture.map(|picture| picture.uv_origin[1]),
            )
        };
        assert_eq!(looks(&tree, &gui), (false, false, Some(0.0)));
        tree.pointer_move(&gui, 5, 5, None);
        assert_eq!(looks(&tree, &gui), (true, false, Some(0.0)));
        tree.pointer_down(&mut gui, 5, 5, 0, None);
        assert_eq!(looks(&tree, &gui), (false, true, Some(0.5)));
        tree.pointer_up(&gui, 5, 5, 0);
        assert_eq!(looks(&tree, &gui), (true, false, Some(0.0)));
        // Disabled while the pointer stays: no look, before a layout too.
        tree.set(
            &mut gui,
            Source::Mod,
            MapUi::Overlay,
            buy,
            prop("Enabled"),
            0,
        )
        .unwrap();
        assert_eq!(looks(&tree, &gui), (false, false, Some(0.0)));
    }

    /// A module's picture button draws its label over the picture, the
    /// picture dimmed while disabled and brightened under the pointer; a
    /// text with `Backdrop` 0 stands on no black, and the write moves the
    /// redraw key.
    #[test]
    fn a_module_picture_button_shows_its_label_and_a_text_may_drop_its_backdrop() {
        let (mut gui, mut tree, font) = (Gui::new(256), UiTree::new(), font());
        let measure = FrameMeasure {
            font: &font,
            csf: None,
            art: None,
            pictures: None,
            values: None,
        };
        let create = |tree: &mut UiTree, gui: &mut Gui, kind: i32, init: &[NodeInit]| {
            tree.create(gui, Source::Mod, MapUi::Overlay, kind, 0, init)
                .unwrap()
                .0
        };
        let buy = create(
            &mut tree,
            &mut gui,
            node_kind::BUTTON,
            &[init("Width", 40), init("Height", 20)],
        );
        for (name, bytes) in [("Art", &b"plate.pcx"[..]), ("Label", &b"aa"[..])] {
            tree.set_bytes(&mut gui, Source::Mod, MapUi::Overlay, buy, prop(name), bytes)
                .unwrap();
        }
        let words = create(&mut tree, &mut gui, node_kind::TEXT, &[init("Y", 40)]);
        tree.set_bytes(&mut gui, Source::Mod, MapUi::Overlay, words, prop("Label"), b"a")
            .unwrap();
        tree.layout(&mut gui, Rect::new(0, 0, 800, 600), &measure);
        let plate = |name: &str, _: Option<ButtonLook>, _: Option<ArtPlay>| {
            (name == "plate.pcx").then_some(NodePicture {
                entry: SidebarChromeEntry {
                    uv_origin: [0.0; 2],
                    uv_size: [1.0; 2],
                    pixel_size: [40.0, 20.0],
                },
                sheet: None,
                own_look: false,
            })
        };
        let paint = |tree: &UiTree, gui: &Gui| {
            let parts = placed_nodes(gui, tree, Layer::Panels, |label| label.to_owned(), plate);
            let mut hud = PartsHud::new(Holder::Field);
            let paint = hud.paint(&parts, [1.0; 3], [0.0; 2], &font);
            let runs = paint.runs().to_vec();
            let tints: Vec<_> = paint.instances().iter().map(|quad| quad.tint).collect();
            (runs, tints)
        };
        // The picture, its two-letter label, then the text's black and letter.
        let (runs, tints) = paint(&tree, &gui);
        assert_eq!(
            runs,
            [
                (Material::Pictures, 0..1),
                (Material::Glyphs, 1..3),
                (Material::Solid, 3..4),
                (Material::Glyphs, 4..5),
            ]
        );
        assert_eq!(tints[0], [1.0; 3]);
        tree.pointer_move(&gui, 5, 5, None);
        assert_eq!(paint(&tree, &gui).1[0], [1.3; 3], "brighter under the pointer");
        tree.set(&mut gui, Source::Mod, MapUi::Overlay, buy, prop("Enabled"), 0)
            .unwrap();
        let (_, tints) = paint(&tree, &gui);
        assert_eq!(tints[0], [0.45; 3], "dimmed while disabled");
        assert_eq!(tints[1], [128.0 / 255.0; 3], "its label greyed");

        let key = tree.looks();
        tree.set(&mut gui, Source::Mod, MapUi::Overlay, words, prop("Backdrop"), 0)
            .unwrap();
        assert_ne!(tree.looks(), key, "a backdrop write asks for a redraw");
        assert_eq!(
            tree.get(&gui, Source::Mod, words, prop("Backdrop")).unwrap(),
            (0, Status::Ok)
        );
        let (runs, _) = paint(&tree, &gui);
        assert!(
            runs.iter().all(|(material, _)| *material != Material::Solid),
            "no black under it: {runs:?}"
        );
        // Only a text has one.
        assert_eq!(
            tree.set(&mut gui, Source::Mod, MapUi::Overlay, buy, prop("Backdrop"), 0)
                .unwrap(),
            Status::Unsupported
        );
    }

    /// A picture file a module names is measured at its own size and drawn
    /// from its sheet as it is: no tint on an image, whose run samples the
    /// sheet's texture. A button shows its look's own picture as it is where
    /// one is beside its picture, else its picture shaded for the look.
    #[test]
    fn a_module_picture_file_draws_from_its_sheet() {
        use crate::render::ui_pictures::{SheetPart, UiPictures};
        let (mut gui, mut tree, font) = (Gui::new(256), UiTree::new(), font());
        let at = |x: f32| SheetPart {
            sheet: 3,
            entry: SidebarChromeEntry {
                uv_origin: [x, 0.0],
                uv_size: [0.5, 0.25],
                pixel_size: [40.0, 20.0],
            },
        };
        let pictures =
            UiPictures::with_known(&[("window.png", at(0.25), [Some(at(0.5)), None, None])]);
        let measure = FrameMeasure {
            font: &font,
            csf: None,
            art: None,
            pictures: Some(&pictures),
            values: None,
        };
        let create = |tree: &mut UiTree, gui: &mut Gui, kind: i32| {
            let (node, _) = tree
                .create(gui, Source::Mod, MapUi::Overlay, kind, 0, &[])
                .unwrap();
            tree.set_bytes(gui, Source::Mod, MapUi::Overlay, node, prop("Art"), b"Window.PNG")
                .unwrap();
            node
        };
        create(&mut tree, &mut gui, node_kind::IMAGE);
        assert_eq!(tree.take_named_art(), ["Window.PNG"]);
        tree.layout(&mut gui, Rect::new(0, 0, 800, 600), &measure);
        let picture = |name: &str, look, _| node_picture(None, Some(&pictures), name, look, None);
        let parts = placed_nodes(&gui, &tree, Layer::Panels, |label| label.to_owned(), picture);
        let [image] = &parts[..] else {
            panic!("one image: {parts:?}");
        };
        assert_eq!((image.rect[2], image.rect[3]), (40, 20), "its own size");
        assert_eq!(image.sheet, Some(3));
        let mut hud = PartsHud::new(Holder::Field);
        let paint = hud.paint(&parts, [0.5; 3], [0.0; 2], &font);
        assert_eq!(paint.runs(), [(Material::Sheet(3), 0..1)]);
        let quad = paint.instances()[0];
        assert_eq!(quad.tint, [1.0; 3], "drawn as the file is");
        assert_eq!((quad.uv_origin, quad.uv_size), ([0.25, 0.0], [0.5, 0.25]));
        assert_eq!(quad.size, [40.0, 20.0]);

        // A button over it: hovered it shows its hover picture as it is;
        // held, with no pressed picture, its picture darkened.
        let button = create(&mut tree, &mut gui, node_kind::BUTTON);
        tree.set(&mut gui, Source::Mod, MapUi::Overlay, button, prop("Y"), 100)
            .unwrap();
        tree.layout(&mut gui, Rect::new(0, 0, 800, 600), &measure);
        let shown = |tree: &UiTree, gui: &Gui| {
            let parts = placed_nodes(gui, tree, Layer::Panels, |label| label.to_owned(), picture);
            let mut hud = PartsHud::new(Holder::Field);
            let paint = hud.paint(&parts, [0.5; 3], [0.0; 2], &font);
            let quad = paint.instances()[1];
            (quad.uv_origin[0], quad.tint)
        };
        tree.pointer_move(&gui, 5, 105, None);
        assert_eq!(shown(&tree, &gui), (0.5, [1.0; 3]), "its hover picture");
        tree.pointer_down(&mut gui, 5, 105, 0, None);
        assert_eq!(shown(&tree, &gui), (0.25, [0.75; 3]), "its picture, darkened");
    }

    /// A module's image plays its picture file's animation on the
    /// interface's clock from when its `Art` was written: `ArtFrames` and
    /// `ArtFrame` read it, `ArtSpeed` and `ArtFrame` move it, `ArtLoop` 0
    /// plays it once to an `ArtEnded`, and the redraw key moves with each
    /// step.
    #[test]
    fn a_module_image_plays_its_animation() {
        use crate::render::ui_pictures::{SheetPart, UiPictures};
        use vera20k_wasm_ext::client::client_event;
        let (mut gui, mut tree, font) = (Gui::new(256), UiTree::new(), font());
        let at = |x: f32| SheetPart {
            sheet: 0,
            entry: SidebarChromeEntry {
                uv_origin: [x, 0.0],
                uv_size: [0.1, 0.1],
                pixel_size: [8.0, 8.0],
            },
        };
        let pictures =
            UiPictures::with_animation("spin.png", &[at(0.0), at(0.2), at(0.4)], &[100; 3]);
        let (image, _) = tree
            .create(&mut gui, Source::Mod, MapUi::Overlay, node_kind::IMAGE, 0, &[])
            .unwrap();
        tree.set_clock(1_000);
        tree.set_bytes(&mut gui, Source::Mod, MapUi::Overlay, image, prop("Art"), b"spin.png")
            .unwrap();
        let get = |tree: &UiTree, gui: &Gui, name: &str| {
            tree.get_with(gui, Source::Mod, image, prop(name), Some(&pictures))
                .unwrap()
        };
        let set = |tree: &mut UiTree, gui: &mut Gui, name: &str, value: i64| {
            let pictures = Some(&pictures);
            tree.set_with(gui, Source::Mod, MapUi::Overlay, image, prop(name), value, pictures)
                .unwrap()
        };
        assert_eq!(get(&tree, &gui, "ArtFrames"), (3, Status::Ok));
        assert_eq!(get(&tree, &gui, "ArtLoop"), (1, Status::Ok));
        tree.set_clock(1_150);
        assert_eq!(get(&tree, &gui, "ArtFrame"), (1, Status::Ok));
        let measure = FrameMeasure {
            font: &font,
            csf: None,
            art: None,
            pictures: Some(&pictures),
            values: None,
        };
        tree.layout(&mut gui, Rect::new(0, 0, 800, 600), &measure);
        let picture = |name: &str, look, play: Option<ArtPlay>| {
            node_picture(None, Some(&pictures), name, look, play.map(|play| (play, 1_150)))
        };
        let parts = placed_nodes(&gui, &tree, Layer::Panels, |label| label.to_owned(), picture);
        assert_eq!(parts[0].picture.map(|shown| shown.uv_origin[0]), Some(0.2));

        // Twice as fast from 150 ms in: frame 2 by 1200.
        assert_eq!(set(&mut tree, &mut gui, "ArtSpeed", 200), Status::Ok);
        tree.set_clock(1_200);
        assert_eq!(get(&tree, &gui, "ArtFrame"), (2, Status::Ok));
        assert_eq!(get(&tree, &gui, "ArtSpeed"), (200, Status::Ok));
        // From the first frame, once.
        assert_eq!(set(&mut tree, &mut gui, "ArtFrame", 3), Status::Refused);
        assert_eq!(set(&mut tree, &mut gui, "ArtFrames", 1), Status::Refused);
        assert_eq!(set(&mut tree, &mut gui, "ArtFrame", 0), Status::Ok);
        assert_eq!(set(&mut tree, &mut gui, "ArtLoop", 0), Status::Ok);
        let phase = |tree: &mut UiTree, now| {
            tree.set_clock(now);
            tree.art_phase(&gui, &pictures)
        };
        let key = phase(&mut tree, 1_200);
        assert_eq!(phase(&mut tree, 1_240), key, "still frame 0");
        assert_ne!(phase(&mut tree, 1_260), key, "frame 1");
        tree.set_clock(1_340);
        tree.end_art(&gui, &pictures);
        let events = tree.take_events();
        assert!(events[Source::Mod as usize].is_empty(), "frame 2 still shows");
        tree.set_clock(1_360);
        tree.end_art(&gui, &pictures);
        tree.end_art(&gui, &pictures);
        let events = tree.take_events();
        let ended: Vec<_> = events[Source::Mod as usize]
            .iter()
            .map(|event| (event.kind, event.reference))
            .collect();
        assert_eq!(ended, [(client_event::ART_ENDED, image)], "once");
        assert!(
            events[Source::Player as usize].is_empty(),
            "player co-pilot must not receive mod ArtEnded events"
        );
        tree.set_clock(5_000);
        assert_eq!(get(&tree, &gui, "ArtFrame"), (2, Status::Ok), "the last held");
        // `ArtLoop` written after the end plays it once more from the start.
        assert_eq!(set(&mut tree, &mut gui, "ArtLoop", 0), Status::Ok);
        assert_eq!(get(&tree, &gui, "ArtFrame"), (0, Status::Ok));
        tree.set_clock(5_200);
        tree.end_art(&gui, &pictures);
        let events = tree.take_events();
        assert_eq!(events[Source::Mod as usize].len(), 1, "ended again");
        // A text has no animation.
        let (text, _) = tree
            .create(&mut gui, Source::Mod, MapUi::Overlay, node_kind::TEXT, 0, &[])
            .unwrap();
        assert_eq!(
            tree.get_with(&gui, Source::Mod, text, prop("ArtFrame"), Some(&pictures))
                .unwrap(),
            (0, Status::Unsupported)
        );
    }

    /// The layers' revision moves with a module's write, a new node, a
    /// removed one and a layout that moved a node, and holds still
    /// otherwise, the chrome's changes included.
    #[test]
    fn the_layers_revision_follows_their_nodes_alone() {
        let (mut gui, mut tree, font) = (Gui::new(256), UiTree::new(), font());
        let measure = FrameMeasure {
            font: &font,
            csf: None,
            art: None,
            pictures: None,
            values: None,
        };
        let screen = Rect::new(0, 0, 800, 600);
        let (bar, _) = tree
            .create(
                &mut gui,
                Source::Mod,
                MapUi::Overlay,
                node_kind::BAR,
                0,
                &[],
            )
            .unwrap();
        tree.layout(&mut gui, screen, &measure);
        let laid_out = layers_revision(&gui);
        assert_eq!(laid_out.0, 1);
        tree.layout(&mut gui, screen, &measure);
        let chrome = gui
            .create_root(Layer::Modal, vera20k_gui::Origin::Host, NodeKind::Panel)
            .unwrap();
        gui.set(chrome, Prop::Visible, Value::Bool(false)).unwrap();
        assert_eq!(layers_revision(&gui), laid_out);

        let set = |tree: &mut UiTree, gui: &mut Gui, name: &str, value: i64| {
            tree.set(gui, Source::Mod, MapUi::Overlay, bar, prop(name), value)
                .unwrap();
        };
        set(&mut tree, &mut gui, "Fill", 40);
        let filled = layers_revision(&gui);
        assert_ne!(filled, laid_out);
        // A move shows once the layout places the node there.
        set(&mut tree, &mut gui, "X", 9);
        assert_eq!(layers_revision(&gui), filled);
        tree.layout(&mut gui, screen, &measure);
        let moved = layers_revision(&gui);
        assert_ne!(moved, filled);

        tree.remove(&mut gui, Source::Mod, MapUi::Overlay, bar)
            .unwrap();
        assert_eq!(layers_revision(&gui).0, 0);
    }
}
