//! VERA's Create Game choice for its own rooms, which the online and LAN
//! Create Game boxes both offer: the most people a room holds, players and
//! spectators together, on a Max players trackbar like Generate Map's. The map
//! decides the player seats, and spectators are always allowed.

use crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT;
use crate::ui::shell::geom::RectPx;
use vera20k_gui::shell::trackbar::TrackbarRange;
use vera20k_gui::{NodeKind, NodeSpec, Prop, Value};

/// What the host of VERA's room chose at Create Game: the most people it holds
/// (players and spectators together).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomLimits {
    pub players: u8,
}

impl Default for RoomLimits {
    fn default() -> Self {
        Self {
            players: NETWORK_PLAYER_SLOT_COUNT as u8,
        }
    }
}

/// The Max players trackbar: two up to every row a room has.
pub const PLAYERS: TrackbarRange = TrackbarRange::new(2, NETWORK_PLAYER_SLOT_COUNT as i32, 1);

/// Where a Create Game box puts the Max players choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomLimitsLayout {
    /// The Players caption, right aligned.
    pub players_label: RectPx,
    /// The Max players trackbar, including its value plaque.
    pub players: RectPx,
}

vera20k_gui::scaled_rects!(RoomLimitsLayout {
    players_label,
    players
});

/// The Max players trackbar as a box's widget with control id `players`.
pub fn widgets(limits: RoomLimits, players: u16) -> [NodeSpec; 1] {
    [NodeSpec::new(NodeKind::Trackbar)
        .id(players.into())
        .with(Prop::Min, Value::Int(PLAYERS.min))
        .with(Prop::Max, Value::Int(PLAYERS.max))
        .with(Prop::Pos, Value::Int(limits.players.into()))]
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::page;
    use vera20k_gui::{DialogKind, Gui, InputEvent, MouseButton, NodeId};

    const LAYOUT: RoomLimitsLayout = RoomLimitsLayout {
        players_label: RectPx::new(0, 0, 100, 20),
        players: RectPx::new(200, 100, 129, 22),
    };

    /// The choice's widget in a box at [`LAYOUT`], as Create Game shows it.
    fn picker() -> (Gui, NodeId) {
        let mut gui = Gui::new(8);
        let root = gui.create(NodeKind::Dialog, None).unwrap();
        gui.push_dialog(root, DialogKind::Modal).unwrap();
        page::ensure_built(&mut gui, root, || {
            NodeSpec::new(NodeKind::Dialog).children(widgets(RoomLimits::default(), 1))
        });
        page::sync_rects(&mut gui, root, |id| match id {
            1 => Some(LAYOUT.players),
            _ => None,
        });
        (gui, root)
    }

    fn press(gui: &mut Gui, x: i32, y: i32) {
        gui.input(InputEvent::PointerMove { x, y }, 0);
        gui.input(
            InputEvent::PointerDown {
                x,
                y,
                button: MouseButton::Left,
            },
            0,
        );
    }

    fn drag(gui: &mut Gui, x: i32) {
        gui.input(InputEvent::PointerMove { x, y: 110 }, 0);
    }

    fn release(gui: &mut Gui, x: i32, y: i32) {
        gui.input(
            InputEvent::PointerUp {
                x,
                y,
                button: MouseButton::Left,
            },
            0,
        );
    }

    fn limits(gui: &Gui, root: NodeId) -> RoomLimits {
        RoomLimits {
            players: page::int(gui, root, 1, Prop::Pos).unwrap() as u8,
        }
    }

    #[test]
    fn the_players_trackbar_jumps_drags_and_keeps_two_to_thirty() {
        let (mut gui, root) = picker();
        // A press left of the thumb jumps to the left end, without a drag.
        press(&mut gui, 201, 110);
        assert_eq!(limits(&gui, root).players, 2);
        drag(&mut gui, 320);
        assert_eq!(limits(&gui, root).players, 2);
        release(&mut gui, 320, 110);
        // The thumb drags as far as thirty.
        let thumb = LAYOUT.players.x
            + PLAYERS.thumb_left_in(2, LAYOUT.players, crate::ui::shell::geom::RETAIL_SCALE);
        press(&mut gui, thumb + 6, 110);
        drag(&mut gui, 400);
        assert_eq!(limits(&gui, root).players, 30);
        // Released, the thumb stays.
        release(&mut gui, 400, 110);
        drag(&mut gui, 210);
        assert_eq!(limits(&gui, root).players, 30);
    }
}
