//! Native comparisons for the timer lines, from `tools/superweapon_oracle.py`'s
//! sections `tactical_timers` and `timer_lines`.

use super::*;
use crate::render::bit_font::BitFont;
use crate::render::bit_font::tests::make_test_font;
use crate::rules::color_scheme::ColorSchemeEntry;
use crate::sim::timer::CdTimer;
use serde_json::{Value, json};

fn oracle() -> &'static Value {
    crate::test_fixture::json("tools/superweapon_oracle.json")
}

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn timer(value: &Value) -> CdTimer {
    CdTimer::from_raw(int(&value[0]), int(&value[1]))
}

/// The row's house `index`.
fn house(index: usize) -> InternedId {
    InternedId::from_index(100 + index as u32)
}

/// `0x006D4941..0x006D4B25` against the native rows: each line's index, the
/// house whose scheme prints it, its seconds, its label and its blink
/// pointers, with the GameMode 0 hold skip.
#[test]
fn the_lines_match_native() {
    let oracle = oracle();
    let rows = oracle["tactical_timers"].as_array().unwrap();
    assert_eq!(rows.len(), 11);
    for row in rows {
        let frame = int(&row["frame"]);
        let houses = row["houses"].as_array().unwrap();
        let supers = row["supers"].as_array().unwrap();
        let views: Vec<SuperTimerView> = supers
            .iter()
            .enumerate()
            .map(|(slot, sw)| {
                // GetRechargeTime `0x006CC260`: the Super's own time, else
                // the type's.
                let custom = int(&sw["custom"]);
                SuperTimerView::for_test(
                    house(sw["owner"].as_u64().unwrap() as usize),
                    InternedId::from_index(slot as u32),
                    CdTimer::from_raw(int(&sw["start"]), int(&sw["left"])).remaining(frame),
                    sw["hold"].as_bool().unwrap(),
                    if custom != -1 {
                        custom
                    } else {
                        int(&sw["recharge"])
                    },
                    slot as u32,
                )
            })
            .collect();
        let scenario = &row["scenario"];
        let scenario_left = (int(&scenario[0]) != -1).then(|| timer(scenario).remaining(frame));
        let blackouts = houses
            .iter()
            .enumerate()
            .map(|(index, entry)| (house(index), timer(&entry[1]).remaining(frame)));
        let lines = timer_lines(
            scenario_left,
            &views,
            blackouts,
            int(&row["game_mode"]) == 0,
        );

        // The fixture's labels: the Scenario's "Mission", each Super's name
        // and the string table's "Blackout".
        let player = house(row["player"].as_u64().unwrap() as usize);
        let scheme = |id: InternedId| houses[(id.index() - 100) as usize][0].clone();
        let ours: Vec<Value> = lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                let (owner, label, blink) = match line.source {
                    TimerSource::Scenario => (player, json!("Mission"), Value::Null),
                    TimerSource::Super(view) => (
                        view.owner(),
                        supers[view.place() as usize]["name"].clone(),
                        json!(view.place()),
                    ),
                    TimerSource::Blackout(blackout) => (blackout, json!("Blackout"), Value::Null),
                    TimerSource::Team(_) => unreachable!("the native list has no team lines"),
                };
                json!(["line", index, scheme(owner), line.seconds, label, blink])
            })
            .collect();
        let events = row["events"].as_array().unwrap();
        let native: Vec<Value> = events.iter().filter(|e| e[0] == "line").cloned().collect();
        assert_eq!(ours, native, "{row}");
        let strings: Vec<&Value> = events.iter().filter(|e| e[0] == "load_string").collect();
        let blackout_lines = lines
            .iter()
            .filter(|line| matches!(line.source, TimerSource::Blackout(_)))
            .count();
        assert_eq!(strings.len(), blackout_lines, "{row}");
        assert!(strings.iter().all(|e| e[1] == BLACKOUT_LABEL), "{row}");
    }
}

/// The oracle's measure, `timer_glyph_width`: 4 pixels a space, 6 a digit or
/// colon, 8 any other character, and a pixel of spacing after each.
fn oracle_font() -> BitFont {
    let mut widths: Vec<(u16, u32)> = ('0'..=':').map(|c| (c as u16, 6)).collect();
    widths.extend(('A'..='Z').chain('a'..='z').map(|c| (c as u16, 8)));
    make_test_font(&widths, 4)
}

/// The RGB565 word the native surface stores.
fn rgb565([r, g, b]: [u8; 3]) -> u16 {
    u16::from(r >> 3) << 11 | u16::from(g >> 2) << 5 | u16::from(b >> 3)
}

/// `0x006D4B50` against the native rows: the texts, the black boxes and
/// where each prints, the colours, and the blink's step at zero seconds.
#[test]
fn each_line_prints_as_native() {
    let font = oracle_font();
    let oracle = oracle();
    let rows = oracle["timer_lines"].as_array().unwrap();
    assert_eq!(rows.len(), 26);
    for row in rows {
        let hsv = |key: &str| -> [u8; 3] { serde_json::from_value(row[key].clone()).unwrap() };
        // The line's scheme is runtime scheme 0, so `[Colors]` entry 0, and
        // ColorScheme::Array[5] is entry 2.
        let entry = |hsv| ColorSchemeEntry {
            name: String::new(),
            hsv,
        };
        let schemes = [
            entry(hsv("scheme_hsv")),
            entry([0; 3]),
            entry(hsv("blink_hsv")),
        ];
        let owner = house_text_rgb(&schemes, HouseColorIndex(0));
        let seconds = int(&row["seconds"]);
        let label = label_text(row["label"].as_str().unwrap());
        let time = time_text(seconds);
        let view = [int(&row["view"][0]), int(&row["view"][1])];
        let (label_at, time_at) = place_line(
            row["index"].as_u64().unwrap() as usize,
            view,
            int(&row["height"]),
            font.text_width(&label) as i32,
            font.text_width(&time) as i32,
        );
        let time_rgb = match row["blink"].as_array() {
            None => owner,
            Some(blink) => {
                let mut state = TimerBlink {
                    on: blink[0] == 1,
                    deadline_ms: blink[1].as_u64().unwrap(),
                    place: 0,
                };
                let blinking = state.step(seconds, row["now"].as_u64().unwrap());
                assert_eq!(
                    json!([u8::from(state.on), state.deadline_ms]),
                    row["blink_after"],
                    "{row}"
                );
                if blinking {
                    house_text_rgb(&schemes, BLINK_SCHEME)
                } else {
                    owner
                }
            }
        };
        // The print clips to the whole view, as the tactical scissor does.
        let clip = json!([0, 0, view[0], view[1]]);
        let ours = vec![
            json!(["fill", label_at.fill, 0]),
            json!(["print", label, label_at.x, label_at.y, rgb565(owner), clip]),
            json!(["fill", time_at.fill, 0]),
            json!(["print", time, time_at.x, time_at.y, rgb565(time_rgb), clip]),
        ];
        let native: Vec<Value> = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e[0] != "measure")
            .cloned()
            .collect();
        assert_eq!(ours, native, "{row}");
    }
}

/// Phobos `[AudioVisual] TimerBlinkColorScheme=`: the named `[Colors]` entry
/// prints the blinking time; the key absent, or `none` (scheme -1), prints the
/// native third entry. The switch, not the build, decides.
#[test]
fn timer_blink_color_scheme_selects_the_named_colors_entry() {
    let colors = "[Colors]\nGold=43,239,255\nGrey=0,0,131\nLightGrey=0,0,240\n";
    let blink_rgb_of = |audio_visual: &str| {
        let ini = crate::rules::ini_parser::IniFile::from_str(&format!("{colors}{audio_visual}"));
        let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).expect("rules read");
        blink_rgb(&rules)
    };
    let white = crate::rules::color_scheme::hsv_to_rgb([0, 0, 240]);
    // `[Colors]` entry 2 is the native ColorScheme::Array[5].
    assert_eq!(blink_rgb_of(""), white);
    assert_eq!(
        blink_rgb_of("[AudioVisual]\nTimerBlinkColorScheme=none\n"),
        white
    );
    assert_eq!(
        blink_rgb_of("[AudioVisual]\nTimerBlinkColorScheme=Gold\n"),
        crate::rules::color_scheme::hsv_to_rgb([43, 239, 255])
    );
    // The second entry's kind-1 runtime scheme is 2 (3 is its 53-shade
    // twin); catching `R` without the `/ 2` mapping needs a nonzero
    // `[Colors]` index.
    assert_eq!(
        blink_rgb_of("[AudioVisual]\nTimerBlinkColorScheme=Grey\n"),
        crate::rules::color_scheme::hsv_to_rgb([0, 0, 131])
    );
    let ini = crate::rules::ini_parser::IniFile::from_str(&format!(
        "{colors}[AudioVisual]\nTimerBlinkColorScheme=Gold\n"
    ));
    let mut off = crate::rules::ruleset::RuleSet::from_ini(&ini).expect("rules read");
    off.set_phobos_for_test(false);
    assert_eq!(blink_rgb(&off), white);
}

/// The Scenario and blackout extension only runs when Phobos is on and the
/// configured colour is not the native third `[Colors]` entry. Stock data,
/// `none`, the native entry and a game with Phobos off all keep those lines
/// static, as gamemd draws them.
#[test]
fn countdown_timer_blink_requires_a_custom_phobos_colour() {
    let colors = "[Colors]\nGold=43,239,255\nGrey=0,0,131\nLightGrey=0,0,240\n";
    let rules_of = |audio_visual: &str| {
        let ini = crate::rules::ini_parser::IniFile::from_str(&format!("{colors}{audio_visual}"));
        crate::rules::ruleset::RuleSet::from_ini(&ini).expect("rules read")
    };
    let enabled =
        |rules: &crate::rules::ruleset::RuleSet| countdown_timer_blink(rules, blink_rgb(rules));
    assert!(!enabled(&rules_of("")));
    assert!(!enabled(&rules_of(
        "[AudioVisual]\nTimerBlinkColorScheme=LightGrey\n"
    )));
    assert!(!enabled(&rules_of(
        "[AudioVisual]\nTimerBlinkColorScheme=none\n"
    )));
    assert!(enabled(&rules_of(
        "[AudioVisual]\nTimerBlinkColorScheme=Gold\n"
    )));
    let mut off = rules_of("[AudioVisual]\nTimerBlinkColorScheme=Gold\n");
    off.set_phobos_for_test(false);
    assert!(!enabled(&off));
}

/// A countdown line resets while it has time left, then flips on at its first
/// `00:00` draw and every second on after that. Scenario and blackout lines
/// only get this owner when the extension is enabled.
#[test]
fn scenario_and_blackout_blink_on_the_final_second() {
    let mut blinks = TimerBlinks::default();
    let scenario_running = TimerLine {
        source: TimerSource::Scenario,
        seconds: 1,
    };
    let scenario_zero = TimerLine {
        source: TimerSource::Scenario,
        seconds: 0,
    };
    let blink = blink_for_line(&scenario_running, &mut blinks, true).expect("scenario blink");
    assert!(!blink.step_countdown(1, 5_000));
    assert_eq!((blink.on, blink.deadline_ms), (false, 0));
    assert!(blink.step_countdown(0, 5_000));
    assert_eq!((blink.on, blink.deadline_ms), (true, 6_000));
    assert!(blink.step_countdown(0, 5_999));
    assert!(!blink.step_countdown(0, 6_000));
    assert!(!blink.step_countdown(1, 6_001));
    assert_eq!((blink.on, blink.deadline_ms), (false, 0));
    assert!(blink_for_line(&scenario_zero, &mut blinks, false).is_none());

    let blackout = TimerLine {
        source: TimerSource::Blackout(house(0)),
        seconds: 1,
    };
    let blink = blink_for_line(&blackout, &mut blinks, true).expect("blackout blink");
    assert!(!blink.step_countdown(1, 5_000));
    assert!(blink.step_countdown(0, 5_000));
    let zero = TimerLine {
        source: TimerSource::Blackout(house(0)),
        seconds: 0,
    };
    assert!(blink_for_line(&zero, &mut blinks, false).is_none());
}

/// A new grant clears the blink (`+0x40`, Grant `0x006CB580`) but leaves its
/// deadline (`+0x48`).
#[test]
fn a_new_grant_clears_the_blink_but_not_its_deadline() {
    let mut blinks = TimerBlinks::default();
    let grant =
        |place| SuperTimerView::for_test(house(0), InternedId::from_index(1), 0, false, 900, place);
    let view = grant(4);
    assert!(TimerBlink::of(&mut blinks, &view).step(0, 5000));
    assert!(TimerBlink::of(&mut blinks, &view).step(0, 5999));
    let regranted = grant(7);
    let blink = TimerBlink::of(&mut blinks, &regranted);
    assert_eq!((blink.on, blink.deadline_ms), (false, 6000));
    assert!(!blink.step(0, 5999));
    assert!(blink.step(0, 6000));
}

fn dock_lines(count: usize) -> Vec<TimerLine> {
    (0..count)
        .map(|i| TimerLine {
            source: TimerSource::Super(SuperTimerView::for_test(
                house(i / 2),
                InternedId::from_index(i as u32),
                (i as i32 + 1) * 15,
                false,
                900,
                i as u32,
            )),
            seconds: i as i32 + 1,
        })
        .collect()
}

#[test]
fn floating_panels_only_move_overlapping_countdowns_and_their_hit_boxes() {
    let mut dock = TimerDock::default();
    let (_, time) = place_line(0, [800, 600], 12, 90, 40);
    let mut texts = vec![(String::from("00:15"), time, [255; 3])];
    let toggle = RectPx::new(781, 571, 16, 14);
    let row = RectPx::new(756, 585, 42, 14);
    dock.toggle_rect = Some(toggle);
    dock.scroll_rows.push(row);
    for panel in [RectPx::new(10, 0, 352, 156), RectPx::new(447, 0, 352, 156)] {
        dock.avoid_panel(&mut texts, panel, 12);
        assert_eq!(texts[0].1, time);
        assert_eq!(dock.toggle_rect, Some(toggle));
    }
    dock.avoid_panel(&mut texts, RectPx::new(466, 522, 334, 110), 12);
    let up = 522 - 3 - (row.y + row.h);
    assert_eq!(texts[0].1.y, time.y + up);
    assert_eq!(texts[0].1.fill[1], time.fill[1] + up);
    assert_eq!(dock.scroll_rows, [row.translate(0, up)]);
    assert_eq!(dock.toggle_rect, Some(toggle.translate(0, up)));

    // A narrow custom timer box can leave room only to the left.
    let mut small = TimerDock::default();
    let (_, time) = place_line(0, [500, 140], 12, 90, 40);
    texts[0].1 = time;
    small.avoid_panel(&mut texts, RectPx::new(150, 10, 350, 150), 12);
    let [x, y, w, _] = texts[0].1.fill;
    assert!(x >= 0 && x + w <= 147 && y >= 12);
    assert_eq!(texts[0].1.y, time.y);
}

#[test]
fn small_timer_lists_keep_native_rows_and_no_control() {
    let mut lines = dock_lines(6);
    lines.insert(
        0,
        TimerLine {
            source: TimerSource::Scenario,
            seconds: 60,
        },
    );
    lines.push(TimerLine {
        source: TimerSource::Blackout(house(2)),
        seconds: 20,
    });
    let mut dock = TimerDock::default();
    let rows = dock.rows(&lines, Some(house(0)), [800, 600], 0, 12, true);
    assert_eq!(rows, (0..8).map(DockRow::Line).collect::<Vec<_>>());
    assert!(dock.toggle_rect().is_none());
    assert!(!dock.wheel(790, 590, -1.0));
}

/// With the option off, as by default, every line stacks as gamemd draws
/// it (`0x006D4941..0x006D4B25`), with no arrow.
#[test]
fn sixty_supers_with_the_option_off_stack_every_line() {
    let lines = dock_lines(60);
    let mut dock = TimerDock::default();
    let rows = dock.rows(&lines, Some(house(29)), [800, 600], 0, 12, false);
    assert_eq!(rows, (0..60).map(DockRow::Line).collect::<Vec<_>>());
    assert!(dock.toggle_rect().is_none());
}

#[test]
fn sixty_supers_fold_page_and_shrink_without_losing_local_or_mission_rows() {
    let mut lines = dock_lines(60);
    lines.insert(
        0,
        TimerLine {
            source: TimerSource::Scenario,
            seconds: 60,
        },
    );
    let mut dock = TimerDock::default();
    let rows = dock.rows(&lines, Some(house(29)), [800, 600], 0, 12, true);
    assert_eq!(
        rows,
        vec![
            DockRow::Line(0),
            DockRow::Line(4),
            DockRow::Line(3),
            DockRow::Line(2),
            DockRow::Line(1),
            DockRow::Line(60),
            DockRow::Line(59),
            DockRow::Toggle
        ]
    );
    let rect = dock.toggle_rect().unwrap();
    assert!(rect.y >= 0 && rect.y + rect.h <= 600);
    dock.toggle();
    let expanded = dock.rows(&lines, Some(house(29)), [800, 600], 0, 12, true);
    assert_eq!(expanded.len(), 12); // mission + arrow + two local + eight others
    assert_eq!(expanded[1], DockRow::Toggle);
    dock.scroll_rows
        .push(crate::ui::shell::geom::RectPx::new(700, 500, 97, 14));
    assert!(!dock.wheel(699, 505, -1.0));
    assert!(dock.wheel(750, 505, -1.0));
    let scrolled = dock.rows(&lines, Some(house(29)), [800, 600], 0, 12, true);
    assert!(!scrolled.contains(&DockRow::Line(1)));
    assert!(scrolled.contains(&DockRow::Line(9)));
    assert!(scrolled.contains(&DockRow::Line(59)) && scrolled.contains(&DockRow::Line(60)));
    dock.offset = usize::MAX;
    let end = dock.rows(&lines, Some(house(29)), [800, 600], 0, 12, true);
    assert!(end.contains(&DockRow::Line(58)));
    dock.rows(&lines[..7], Some(house(0)), [800, 600], 0, 12, true);
    assert!(!dock.expanded && dock.offset == 0 && dock.toggle_rect().is_none());
}

#[test]
fn compact_timers_stop_below_top_inset() {
    let lines = dock_lines(12);
    let mut dock = TimerDock::default();
    dock.toggle();
    // 600 px tall with a 502 px top inset leaves 98 px = 7 rows (14 px each),
    // minus 1 row for the toggle -> at most 6 timer rows + 1 toggle = 7 rows
    // instead of the usual 10 expanded rows.
    let rows = dock.rows(&lines, Some(house(0)), [800, 600], 502, 12, true);
    assert_eq!(rows.len(), 7);
    assert!(rows.contains(&DockRow::Toggle));
}

#[test]
fn touch_hud_rects_ignore_malformed_inputs_and_guide_timer_box() {
    use crate::app::presentation::state::TouchHudRects;

    let mut rects = TouchHudRects::default();
    // Missing/zero/non-finite external JSON values must not collapse the timer box.
    rects.set_safe(0.0, 0.0, 0.0, 0.0);
    rects.set_safe(f32::INFINITY, 0.0, 0.5, 0.5);
    rects.set_dock(true, -5.0, 0.0, 0.2, 0.1);
    rects.set_drawer(true, 0.5, 0.2, f32::NAN, 0.5);
    assert!(rects.is_empty());

    // Fallback bottom inset applies when no touch HUD rects are reported.
    assert_eq!(
        timer_view_box([0, 0, 1000, 600], [1000.0, 600.0], Some(rects), 52),
        ([1000, 548], 0)
    );

    // Safe area + bottom dock: align right edge to dock + RIGHT_MARGIN, bottom above dock.
    rects.set_safe(0.02, 0.03, 0.96, 0.94);
    rects.set_dock(true, 0.5, 0.9, 0.45, 0.07);
    assert_eq!(
        timer_view_box([0, 0, 1000, 600], [1000.0, 600.0], Some(rects), 0),
        ([950 + RIGHT_MARGIN, 534], 18)
    );

    // Top-docked row: timers sit in safe area's bottom right and stop below dock's bottom.
    rects.set_dock(true, 0.5, 0.1, 0.45, 0.07);
    assert_eq!(
        timer_view_box([0, 0, 1000, 600], [1000.0, 600.0], Some(rects), 0),
        ([980, 582], 108)
    );

    // Open drawer overrides dock/safe right and bottom, and drops top_inset.
    rects.set_drawer(true, 0.65, 0.2, 0.33, 0.7);
    assert_eq!(
        timer_view_box([0, 0, 1000, 600], [1000.0, 600.0], Some(rects), 0),
        ([644, 540], 0)
    );
    rects.set_drawer(false, 0.0, 0.0, 0.0, 0.0);
    assert!(rects.drawer().is_none());
    rects.clear();
    assert!(rects.is_empty());
}
