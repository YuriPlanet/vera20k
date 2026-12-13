//! Two mutually exclusive choices in the skirmish and room Game Options.
//! Both lamps reflect the same match rule. Clicking the lit one keeps it lit.

use vera20k_gui::{Gui, NodeId, NodeKind, NodeSpec, Prop, Value};

use crate::ui::shell::geom::{RectPx, ShellScale};
use crate::ui::shell::page;

pub const VERA: u16 = 0x7F1D;
pub const RETAIL: u16 = 0x7F1E;
pub const CAPTION: u16 = 0x7F37;
pub const IDS: [u16; 3] = [CAPTION, VERA, RETAIL];
pub const LABEL: &str = "VERA:Pathfinding";
pub const HELP: &str = "VERA:PathfindingHelp";
pub const SKIRMISH_TOP: i32 = 244;
pub const ROOM_TOP: i32 = 266;

const ROW_HEIGHT: i32 = 17;
const HIT_PAD_TOP: i32 = 4;
const HIT_PAD_BOTTOM: i32 = 6;

pub fn choice(id: u16) -> Option<bool> {
    match id {
        VERA => Some(false),
        RETAIL => Some(true),
        _ => None,
    }
}

pub fn widgets() -> [NodeSpec; 3] {
    let lamp = |id: u16| {
        NodeSpec::new(NodeKind::Checkbox)
            .id(i32::from(id))
            .tooltip(HELP)
    };
    [
        NodeSpec::new(NodeKind::Text)
            .id(i32::from(CAPTION))
            .tooltip(HELP)
            .with(Prop::Align, Value::Int(0)),
        lamp(VERA).with(Prop::Text, Value::Text("VERA20K".into())),
        lamp(RETAIL).label("VERA:PathfindingRetail"),
    ]
}

pub fn rect(id: u16, dialog: RectPx, scale: ShellScale, top: i32) -> Option<RectPx> {
    let (left, width) = match id {
        CAPTION => (24, 185),
        VERA => (215, 100),
        RETAIL => (323, 106),
        _ => return None,
    };
    Some(scale.derive_rect(dialog, |base| {
        RectPx::new(base.x + left, base.y + top, width, ROW_HEIGHT)
    }))
}

pub fn sync(gui: &mut Gui, root: NodeId, scale: ShellScale, retail: bool, online: bool) {
    let caption = if online && retail {
        "VERA:PathfindingUnranked"
    } else {
        LABEL
    };
    page::set_text(gui, root, CAPTION, Prop::Label, caption);
    for id in [VERA, RETAIL] {
        let Some(node) = gui.find_id(root, i32::from(id)) else {
            continue;
        };
        // Cover the lamp, label, and vertical touch padding without overlapping adjacent controls.
        if let Ok(Some(Value::Rect(rect))) = gui.get(node, Prop::Rect) {
            let hit = scale.derive_rect(*rect, |base| {
                RectPx::new(
                    base.x,
                    base.y - HIT_PAD_TOP,
                    base.w,
                    base.h + HIT_PAD_TOP + HIT_PAD_BOTTOM,
                )
            });
            page::set_if_changed(gui, node, Prop::HitRect, Value::Rect(hit));
        }
        page::set_if_changed(
            gui,
            node,
            Prop::Checked,
            Value::Bool((id == RETAIL) == retail),
        );
    }
}
