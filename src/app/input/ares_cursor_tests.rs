//! Ares 3.0 action cursors through the production What_Action port, on
//! retail rules read the Ares way, with authored `[MouseCursors]` entries and
//! cursor keys.

use super::*;

/// 10057F10's table: an override wins over the action's cursor, and over
/// shroud the remapped action's override shows (Attack moves; NoMove moves
/// for a MoveToShroud lead). Ares' own rows answer Tote, Detonate and Damage.
#[test]
fn the_override_table_follows_the_shroud_switch() {
    let mut table = CursorOverrides::default();
    table.set_cursor(0x60, action::MOVE);
    table.set_cursor(0x61, action::ATTACK);
    assert_eq!(table.cursor_from_action(action::ATTACK, false, false), 0x61);
    assert_eq!(table.cursor_from_action(action::ATTACK, true, false), 0x60);
    assert_eq!(table.cursor_from_action(action::NO_MOVE, true, true), 0x60);
    assert_eq!(
        table.cursor_from_action(action::NO_MOVE, true, false),
        index::NO_MOVE
    );
    assert_eq!(table.cursor_from_action(0x11, false, false), index::TOTE);
    assert_eq!(
        table.cursor_from_action(0x37, false, false),
        index::DETONATE
    );
    assert_eq!(
        table.cursor_from_action(action::DAMAGE, false, false),
        index::DEFAULT
    );
    let empty = CursorOverrides::default();
    assert_eq!(
        empty.cursor_from_action(action::ATTACK, true, false),
        index::MOVE
    );
}
