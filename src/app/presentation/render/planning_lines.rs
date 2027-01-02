//! PlanMgr63B0A0/63B150 and PlanNode63C690/63CAE0 surface stores.
//! The simulation owns node identity, membership and dynamic target projection;
//! this frame-local lowering owns packed colors, logical pixels and mouse badges.
//! Color caches are derived afresh; native cache invalidation equivalence remains
//! unproven. No presentation result feeds back into synchronized state.

use crate::app::PlatformState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::target_lines::{TacticalViewport, push_rect};
use crate::app::presentation::world::PresentationMatch;
use crate::app::renderer_state::RendererState;
use crate::ui::game_screen::GameScreen;
use crate::render::native_surface_format::{RGB565, interpolate_rgb8};
use crate::render::surface_line::{StoreGate, SurfaceStroke, clip_line};
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::intern::InternedId;
use crate::sim::world::{PlanningBadgeKind, PlanningDrawSegment, Simulation};

// Original static bytes836880;63D8B8 negates the presentation wall clock.
const PATTERN: [u8; 16] = [1, 1, 1, 1, 0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0];

/// `wall_ms` is the last tactical composite's timeGetTime.
pub(super) fn build(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    view: TacticalViewport,
    wall_ms: u32,
) -> (Vec<SurfaceStroke>, Vec<SurfaceStroke>) {
    let mut out = Vec::new();
    let mut highlights = Vec::new();
    // Tactical6D46DD calls both PlanMgr drawing passes only while active.
    if !match_state.input.planning().active() {
        return (out, highlights);
    }
    let Some(rt) = match_state.sim_runtime.presentation() else {
        return (out, highlights);
    };
    let sim = &rt.simulation;
    let Some(viewer) = sim.session().current_house() else {
        return (out, highlights);
    };
    let Some(frame) = match_state
        .match_presentation
        .frame(&match_state.sim_runtime)
    else {
        return (out, highlights);
    };
    // The captured graph has no hovered or highlighted node: those are
    // local input, applied here to the nodes it holds.
    let Some(graph) = frame
        .scene
        .planning
        .as_ref()
        .filter(|graph| graph.viewer == viewer)
        .map(|graph| &graph.graph)
    else {
        return (out, highlights);
    };
    let node = |id: Option<u64>| id.and_then(|id| graph.nodes.iter().find(|node| node.id == id));
    let hovered = node(crate::app::input::planning_mode::hover_node(
        platform,
        renderer,
        screen,
        &match_state.input,
        &match_state.sim_runtime,
        match_state.match_presentation.sidebar_layout_spec(),
        rules,
        settings,
    ));
    let highlighted = node(match_state.input.planning().highlighted_node());
    let phase = stroke_phase(wall_ms);
    let color = |owner, bright| {
        stroke_rgb(
            &match_state.match_presentation,
            sim,
            &rt.resources.rules,
            owner,
            bright,
        )
    };
    // A derived frame-local membership index avoids scanning the whole graph
    // once per badge in large selected groups. It dies with this projection.
    let highlighted_members: std::collections::HashSet<_> = highlighted
        .into_iter()
        .flat_map(|node| node.members.iter().copied())
        .collect();
    let badge_white = |actor_id| {
        if highlighted.is_some() {
            highlighted_members.contains(&actor_id)
        } else {
            frame.object(actor_id).is_some_and(|actor| actor.selected)
        }
    };
    emit_graph_strokes(
        &mut out,
        graph,
        badge_white,
        color,
        Some(&match_state.match_presentation),
        phase,
        view,
    );
    // Map6D491A calls63B2F0 after the ordinary selected action lines.
    // AC4CCC hover is16x16 (GetSurfacePoint634400, CenteredSquare634510's 8
    // grown by4 inline); retained AC4BF0 uses the node's8x8 rect
    // (GetSurfaceRect6345A0) grown twice by4 (Inflate6357D0), giving24x24.
    // Both draw three white outlines.
    for (coord, size) in [
        (hovered.map(|node| node.coord), 16),
        (highlighted.map(|node| node.coord), 24),
    ] {
        if let Some(coord) = coord {
            let at = project(coord, view);
            for inset in 0..3 {
                emit_outline(
                    &mut highlights,
                    [
                        at[0] - size / 2 + inset,
                        at[1] - size / 2 + inset,
                        size - inset * 2,
                        size - inset * 2,
                    ],
                    [255; 3],
                    view,
                );
            }
        }
    }
    (out, highlights)
}

fn emit_graph_strokes(
    out: &mut Vec<SurfaceStroke>,
    graph: &crate::sim::world::PlanningDrawGraph,
    badge_white: impl Fn(u64) -> bool,
    color: impl Fn(InternedId, bool) -> [u8; 3],
    presentation: Option<&MatchPresentationState>,
    phase: i32,
    view: TacticalViewport,
) {
    let segment_color = |segment: &PlanningDrawSegment| color(segment.owner, segment.bright);
    let marker_colors: Vec<_> = graph
        .nodes
        .iter()
        .map(|node| {
            // Compare packed incoming colors against the dark base color.
            let dark = color(node.marker_owner, false);
            if node
                .incoming
                .iter()
                .any(|line| RGB565.pack_rgb8(segment_color(line)) == RGB565.pack_rgb8(dark))
            {
                dark
            } else {
                color(node.marker_owner, node.marker_bright)
            }
        })
        .collect();
    // Draw every solid outer stroke and marker before any colored inner
    // stroke so crossing paths never paint an outline over an interior.
    // Selected or highlighted members use white outlines; others use black.
    let outer_color = |white| if white { [255; 3] } else { [0; 3] };
    for node in &graph.nodes {
        let outer = outer_color(node.members.first().is_some_and(|&id| badge_white(id)));
        for line in node.incoming.iter().chain(node.loop_segment.iter()) {
            let from = project(line.source, view);
            let to = project(line.target, view);
            emit_solid_segment(out, from, to, outer, 4, view);
            emit_badge_outer(out, node.badge, [from, to], outer, view);
        }
        emit_marker_outer(out, project(node.coord, view), 8, outer, view);
    }
    for actor in &graph.actors {
        let outer = outer_color(badge_white(actor.actor_id));
        if let Some(coord) = actor.marker_only {
            emit_marker_outer(out, project(coord, view), 6, outer, view);
            continue;
        }
        for (line, badge, width) in [
            (actor.current_leg.as_ref(), actor.current_badge, 3),
            (actor.mega_leg.as_ref(), actor.mega_badge, 3),
            (
                actor.connection.as_ref(),
                actor.badge,
                if actor.current_leg.is_some() { 3 } else { 4 },
            ),
        ] {
            let Some(line) = line else { continue };
            let from = project(line.source, view);
            let to = project(line.target, view);
            emit_marker_outer(out, from, 6, outer, view);
            emit_solid_segment(out, from, to, outer, width, view);
            emit_marker_outer(out, to, 6, outer, view);
            emit_badge_outer(out, badge, [from, to], outer, view);
        }
    }
    for (node, &marker) in graph.nodes.iter().zip(&marker_colors) {
        let white = node
            .members
            .first()
            .is_some_and(|&actor| badge_white(actor));
        for line in node.incoming.iter().chain(node.loop_segment.iter()) {
            let from = project(line.source, view);
            let to = project(line.target, view);
            let rgb = segment_color(line);
            emit_segment(out, from, to, rgb, phase, 2, view);
            emit_badge(
                out,
                presentation,
                node.badge,
                [from, to],
                rgb,
                if white { [255; 3] } else { [0; 3] },
                view,
            );
        }
        emit_marker(out, project(node.coord, view), 6, marker, view);
    }
    for (node, &marker) in graph.nodes.iter().zip(&marker_colors) {
        emit_marker(out, project(node.coord, view), 6, marker, view);
    }
    for actor in &graph.actors {
        let interior = outer_color(badge_white(actor.actor_id));
        if let Some(coord) = actor.marker_only {
            emit_marker(
                out,
                project(coord, view),
                4,
                color(actor.owner, false),
                view,
            );
            continue;
        }
        if let Some(line) = &actor.current_leg {
            let from = project(line.source, view);
            let to = project(line.target, view);
            let rgb = segment_color(line);
            emit_marker(out, from, 4, rgb, view);
            emit_segment(out, from, to, rgb, phase, 1, view);
            emit_badge(
                out,
                presentation,
                actor.current_badge,
                [from, to],
                rgb,
                interior,
                view,
            );
            emit_marker(out, to, 4, rgb, view);
        }
        if let Some(line) = &actor.mega_leg {
            let from = project(line.source, view);
            let to = project(line.target, view);
            let rgb = segment_color(line);
            emit_segment(out, from, to, rgb, phase, 1, view);
            emit_badge(
                out,
                presentation,
                actor.mega_badge,
                [from, to],
                rgb,
                interior,
                view,
            );
            emit_marker(out, to, 4, rgb, view);
        }
        let Some(line) = &actor.connection else {
            continue;
        };
        let from = project(line.source, view);
        let to = project(line.target, view);
        let rgb = segment_color(line);
        emit_marker(out, from, 4, rgb, view);
        emit_segment(
            out,
            from,
            to,
            rgb,
            phase,
            if actor.current_leg.is_some() { 1 } else { 2 },
            view,
        );
        emit_badge(
            out,
            presentation,
            actor.badge,
            [from, to],
            rgb,
            interior,
            view,
        );
    }
    // Keep the queued dots visible through the route strokes. Hover and
    // selection outlines still draw last, around the shared waypoints.
    if !graph.formation_slots.is_empty() {
        let green = presentation
            .and_then(MatchPresentationState::surface_palette)
            .map(crate::app::presentation::target_lines::move_action_line_color)
            .map(|rgb| rgb.map(|c| (255.0 * c).round() as u8))
            .unwrap_or([0, 255, 0]);
        let [left, top, width, height] = view.clip;
        for &coord in &graph.formation_slots {
            let [x, y] = project(coord, view);
            if x + 3 <= left || x - 3 >= left + width || y + 3 <= top || y - 3 >= top + height {
                continue;
            }
            // The live drag's six-pixel round dot, with a dark rim so
            // queued positions stay legible on snow and bright paths.
            emit_rect(out, [x - 3, y - 2, 6, 4], [0; 3], view);
            emit_rect(out, [x - 2, y - 3, 4, 6], [0; 3], view);
            emit_marker(out, [x, y], 4, green, view);
        }
    }
}

/// The patterned strokes' phase: 63D8B8 negates the presentation wall clock.
pub(super) fn stroke_phase(wall_ms: u32) -> i32 {
    ((wall_ms as i32).wrapping_neg() >> 5) & 15
}

/// A house's stroke and marker colour: toward white for a stroke not yet
/// committed, toward black otherwise.
pub(super) fn stroke_rgb(
    presentation: &MatchPresentationState,
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    bright: bool,
) -> [u8; 3] {
    let name = sim.interner().resolve(owner);
    let index = presentation
        .house_color_map()
        .get(name)
        .copied()
        .unwrap_or(crate::rules::house_colors::NO_REMAP);
    let rgb = crate::render::palette_light::house_color_rgb(&rules.house_color_ramps, index);
    if bright {
        interpolate_rgb8(rgb, [255; 3], 100)
    } else {
        interpolate_rgb8(rgb, [0; 3], 80)
    }
}

/// `Planning__CoordsToSurfacePoint @ 0x006339E0`: `CoordsToClient2`, then
/// the tactical view's surface offset.
pub(super) fn project(coord: DriveCoord, view: TacticalViewport) -> [i32; 2] {
    let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    [
        x as i32 - view.camera[0] + view.clip[0],
        y as i32 - view.camera[1] + view.clip[1],
    ]
}

pub(super) fn emit_rect(
    out: &mut Vec<SurfaceStroke>,
    rect: [i32; 4],
    rgb: [u8; 3],
    view: TacticalViewport,
) {
    let rect = crate::util::rect::clip_rect(rect, view.clip);
    push_rect(out, rect, RGB565.pack_rgb8(rgb), view);
}

pub(super) fn emit_marker(
    out: &mut Vec<SurfaceStroke>,
    at: [i32; 2],
    size: i32,
    rgb: [u8; 3],
    view: TacticalViewport,
) {
    //635490 fills6x6;63D480 fills4x4. Squares are Rect_CenteredSquare
    //634510; 63BE60's4x4 is its6 shrunk by1 (Rect_Inflate_Uniform6357D0).
    emit_rect(
        out,
        [at[0] - size / 2, at[1] - size / 2, size, size],
        rgb,
        view,
    );
}

fn emit_outline(
    out: &mut Vec<SurfaceStroke>,
    [x, y, w, h]: [i32; 4],
    rgb: [u8; 3],
    view: TacticalViewport,
) {
    emit_rect(out, [x, y, w, 1], rgb, view);
    emit_rect(out, [x, y + h - 1, w, 1], rgb, view);
    emit_rect(out, [x, y, 1, h], rgb, view);
    emit_rect(out, [x + w - 1, y, 1, h], rgb, view);
}

pub(super) fn emit_marker_outer(
    out: &mut Vec<SurfaceStroke>,
    at: [i32; 2],
    size: i32,
    rgb: [u8; 3],
    view: TacticalViewport,
) {
    //635350/63D400 use the surface rectangle-outline slot54.
    emit_outline(
        out,
        [at[0] - size / 2, at[1] - size / 2, size, size],
        rgb,
        view,
    );
}

fn emit_badge_outer(
    out: &mut Vec<SurfaceStroke>,
    kind: Option<PlanningBadgeKind>,
    [from, to]: [[i32; 2]; 2],
    rgb: [u8; 3],
    view: TacticalViewport,
) {
    //63D560 and63C8D7:21px outer square around the19px inner badge.
    if kind.is_some()
        && crate::util::native_x87::sqrt_approx_length([to[0] - from[0], to[1] - from[1]]) >= 37
    {
        let mid = [(from[0] + to[0]) / 2, (from[1] + to[1]) / 2];
        emit_outline(out, [mid[0] - 10, mid[1] - 10, 21, 21], rgb, view);
    }
}

fn emit_badge(
    out: &mut Vec<SurfaceStroke>,
    presentation: Option<&MatchPresentationState>,
    kind: Option<PlanningBadgeKind>,
    [from, to]: [[i32; 2]; 2],
    rgb: [u8; 3],
    interior: [u8; 3],
    view: TacticalViewport,
) {
    let Some(kind) = kind else {
        return;
    };
    //63D630: native approximate screen length truncates before the37px gate.
    if crate::util::native_x87::sqrt_approx_length([
        to[0].wrapping_sub(from[0]),
        to[1].wrapping_sub(from[1]),
    ]) < 37
    {
        return;
    }
    let mid = [
        from[0].wrapping_add(to[0]) / 2,
        from[1].wrapping_add(to[1]) / 2,
    ];
    emit_outline(out, [mid[0] - 9, mid[1] - 9, 19, 19], rgb, view);
    emit_rect(out, [mid[0] - 8, mid[1] - 8, 17, 17], interior, view);
    //731CE0/731CD0 cursor rows76/77 are mouse frames433/434, not text:
    // MouseClass::GetCursorBaseFrame (0x005BDB90) with small flag 0.
    let frame = match kind {
        PlanningBadgeKind::AreaGuard => 433,
        PlanningBadgeKind::AttackMove => 434,
    };
    let Some(badge) = presentation
        .and_then(|presentation| presentation.atlases().software_cursor())
        .and_then(|cursor| cursor.planning_badge(frame))
    else {
        return;
    };
    let origin = [mid[0] - badge.width / 2 - 1, mid[1] - badge.height / 2];
    for y in 0..badge.height {
        for x in 0..badge.width {
            let offset = ((y * badge.width + x) * 4) as usize;
            let pixel = &badge.rgba[offset..offset + 4];
            if pixel[3] != 0 {
                emit_rect(
                    out,
                    [origin[0] + x, origin[1] + y, 1, 1],
                    [pixel[0], pixel[1], pixel[2]],
                    view,
                );
            }
        }
    }
}

pub(super) fn emit_segment(
    out: &mut Vec<SurfaceStroke>,
    from: [i32; 2],
    to: [i32; 2],
    rgb: [u8; 3],
    phase: i32,
    strokes: i32,
    view: TacticalViewport,
) {
    //63D810 and63D960 draw only the patterned inner strokes;63B0A0
    //has already drawn their selected-white/unselected-black outer pass.
    //The strict minor-axis comparison gives45-degree ties the X offset.
    let minor = usize::from((to[1] - from[1]).abs() < (to[0] - from[0]).abs());
    let word = RGB565.pack_rgb8(rgb);
    for offset in 0..strokes {
        let mut start = from;
        let mut end = to;
        start[minor] += offset;
        end[minor] += offset;
        if clip_line(&mut start, &mut end, view.clip) {
            out.push(SurfaceStroke::patterned(
                start,
                end,
                &PATTERN,
                phase,
                word,
                StoreGate::All,
                view.camera,
            ));
        }
    }
}

pub(super) fn emit_solid_segment(
    out: &mut Vec<SurfaceStroke>,
    from: [i32; 2],
    to: [i32; 2],
    rgb: [u8; 3],
    width: i32,
    view: TacticalViewport,
) {
    //63D910 centers width rows with offsets1-ceil(width/2)..floor(width/2).
    //63D810 uses strict abs(dx)>abs(dy), including X-offset diagonal ties.
    let minor = usize::from((to[1] - from[1]).abs() < (to[0] - from[0]).abs());
    let word = RGB565.pack_rgb8(rgb);
    for offset in width / 2 - width + 1..=width / 2 {
        let mut start = from;
        let mut end = to;
        start[minor] += offset;
        end[minor] += offset;
        if clip_line(&mut start, &mut end, view.clip) {
            out.push(SurfaceStroke::solid(start, end, word, view.camera));
        }
    }
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;

    #[test]
    fn queued_formations_link_each_units_own_slots_through_clicks_loops_and_deletions() {
        use crate::app::presentation::frame::PresentationFrame;
        use crate::sim::command::{Command, CommandEnvelope, planning_batch};
        use crate::sim::world::{FrameEffects, TickLane};

        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nSpeed=8\nSpeedType=Track\n\
             MovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [Clear]\nTrack=100%\n",
        ))
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 7, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Americans").unwrap();
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .short_game = false;
        sim.set_input_delay_ticks(0);
        let start = [(14, 10), (16, 10), (18, 10)];
        let ids = start.map(|(x, y)| {
            sim.spawn_object("TANK", "Americans", x, y, 0, &rules)
                .unwrap()
        });
        let step = |sim: &mut Simulation| {
            let out = sim
                .advance_app_frame(
                    &[],
                    &rules,
                    33,
                    TickLane::Ordinary,
                    &mut FrameEffects::empty(),
                )
                .unwrap();
            assert!(out.tick.frame_committed);
        };
        let first = [(14, 14), (16, 14), (18, 14)];
        let click = [(16, 16); 3];
        // The two outside units trade sides. Pair by unit, not spatial order.
        let last = [(18, 18), (16, 19), (14, 18)];
        for (cells, formation) in [(first, true), (click, false), (last, true)] {
            let orders = ids
                .into_iter()
                .zip(cells)
                .map(|(entity_id, (target_rx, target_ry))| {
                    let order = Command::Move {
                        entity_id,
                        target_rx,
                        target_ry,
                    };
                    let record = sim
                        .encode_planning_order_record(owner, &order, Some(cells[1]))
                        .unwrap();
                    CommandEnvelope::synchronized(record, sim.session().tick())
                })
                .collect();
            assert!(sim.issue_local_commands(if formation {
                planning_batch::pack_formation(orders)
            } else {
                planning_batch::pack(orders)
            }));
            step(&mut sim);
        }
        let view = TacticalViewport {
            camera: [-180, 320],
            clip: [0, 0, 480, 320],
        };
        let draw = |sim: &Simulation, route: &[[(u16, u16); 3]], patrol: bool| {
            let frame = PresentationFrame::of_test(sim, &rules);
            let graph = &frame.scene.planning.as_ref().unwrap().graph;
            let expected: Vec<_> = route
                .iter()
                .filter(|&&row| row != click)
                .flatten()
                .copied()
                .collect();
            assert_eq!(graph.formation_slots.len(), expected.len());
            assert_eq!(graph.nodes.len(), route.len());
            let mut strokes = Vec::new();
            let blue = [48, 96, 192];
            emit_graph_strokes(&mut strokes, graph, |_| false, |_, _| blue, None, 0, view);
            let cell = |(x, y)| DriveCoord::cell(x, y, 0);
            let check_leg = |leg: &PlanningDrawSegment, from, to| {
                assert_eq!((leg.source, leg.target), (cell(from), cell(to)));
                let mut dashes = Vec::new();
                emit_segment(
                    &mut dashes,
                    project(cell(from), view),
                    project(cell(to), view),
                    blue,
                    0,
                    1,
                    view,
                );
                assert_eq!(dashes.len(), 1);
                assert!(
                    strokes.contains(&dashes[0]),
                    "missing dashed stroke {from:?} to {to:?}"
                );
            };
            for (i, id) in ids.iter().enumerate() {
                let actor = graph
                    .actors
                    .iter()
                    .find(|actor| actor.actor_id == *id)
                    .unwrap();
                check_leg(actor.connection.as_ref().unwrap(), start[i], route[0][i]);
            }
            for (index, node) in graph.nodes.iter().enumerate() {
                assert_eq!(node.coord, cell(route[index][1]), "shared edit marker");
                if index == 0 && !patrol {
                    assert!(node.incoming.is_empty());
                    continue;
                }
                let previous = route[(index + route.len() - 1) % route.len()];
                assert_eq!(node.incoming.len(), ids.len());
                for (i, leg) in node.incoming.iter().enumerate() {
                    check_leg(leg, previous[i], route[index][i]);
                }
            }
            let mut centers = Vec::new();
            for stroke in strokes
                .iter()
                .filter(|s| s.word() == RGB565.pack_rgb8([0, 255, 0]))
            {
                stroke.for_each_rect(|[x, y, w, h]| centers.push([x + w / 2, y + h / 2]));
            }
            let points: Vec<_> = expected
                .iter()
                .map(|&(x, y)| {
                    let at = project(DriveCoord::cell(x, y, 0), view);
                    [at[0] + view.camera[0], at[1] + view.camera[1]]
                })
                .collect();
            assert_eq!(centers, points);
            graph.nodes.iter().map(|node| node.id).collect::<Vec<_>>()
        };
        let nodes = draw(&sim, &[first, click, last], false);
        let connects = ids
            .into_iter()
            .map(|actor| {
                let record = sim
                    .encode_plan_connect_record(owner, actor, first[1])
                    .unwrap();
                CommandEnvelope::synchronized(record, sim.session().tick())
            })
            .collect();
        assert!(sim.issue_local_commands(planning_batch::pack(connects)));
        step(&mut sim);
        draw(&sim, &[first, click, last], true);
        let delete =
            |sim: &mut Simulation, id| {
                let record = sim
                    .encode_plan_node_delete_record_for_node(owner, id)
                    .unwrap();
                assert!(sim.issue_local_command(CommandEnvelope::synchronized(
                    record,
                    sim.session().tick()
                )));
                step(sim);
            };
        delete(&mut sim, nodes[1]);
        draw(&sim, &[first, last], false);
        delete(&mut sim, nodes[0]);
        draw(&sim, &[last], false);
    }

    #[test]
    fn composed_planning_strokes_match_original_surface() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/planning_mode.json",
        ))
        .unwrap();
        let point =
            |v: &serde_json::Value| [v[0].as_i64().unwrap() as i32, v[1].as_i64().unwrap() as i32];
        let view = TacticalViewport {
            camera: [0; 2],
            clip: [0, 0, 160, 120],
        };
        for row in corpus["render"]["stroke_controls"].as_array().unwrap() {
            let from = point(&row["start"]);
            let to = point(&row["end"]);
            let width = row["width"].as_i64().unwrap() as i32;
            let outer = if row["selected"].as_bool().unwrap() {
                [255; 3]
            } else {
                [0; 3]
            };
            let word = row["inner_rgb565"].as_u64().unwrap() as u16;
            let inner = [
                ((word >> 11) as u8) << 3,
                (((word >> 5) & 63) as u8) << 2,
                ((word & 31) as u8) << 3,
            ];
            let ms = row["ms"].as_i64().unwrap() as i32;
            let mut strokes = Vec::new();
            emit_solid_segment(&mut strokes, from, to, outer, width, view);
            emit_segment(
                &mut strokes,
                from,
                to,
                inner,
                (ms.wrapping_neg() >> 5) & 15,
                width - 2,
                view,
            );
            emit_outline(&mut strokes, [to[0] - 3, to[1] - 3, 6, 6], outer, view);
            emit_marker(&mut strokes, to, 4, inner, view);
            let mut actual = vec![0x39E7u16; 160 * 120];
            for stroke in strokes {
                stroke.for_each_rect(|[x, y, width, height]| {
                    for y in y..y + height {
                        for x in x..x + width {
                            actual[(y * 160 + x) as usize] = stroke.word();
                        }
                    }
                });
            }
            let mut expected = vec![0x39E7u16; actual.len()];
            for pixel in row["pixels"].as_array().unwrap() {
                expected[pixel[1].as_u64().unwrap() as usize * 160
                    + pixel[0].as_u64().unwrap() as usize] = pixel[2].as_u64().unwrap() as u16;
            }
            let differences: Vec<_> = actual
                .iter()
                .zip(&expected)
                .enumerate()
                .filter(|(_, (a, b))| a != b)
                .take(12)
                .map(|(i, (a, b))| (i % 160, i / 160, a, b))
                .collect();
            assert!(
                differences.is_empty(),
                "{from:?}->{to:?} width={width} ms={ms}: {differences:?}"
            );
        }
    }

    #[test]
    fn selected_moving_unit_without_planned_nodes_emits_white_outlined_destination_line() {
        use crate::app::presentation::frame::PresentationFrame;
        use crate::sim::{
            components::NavTargetRef,
            game_entity::GameEntity,
            house_state::HouseState,
            mission::{MissionId, MissionType},
        };

        let mut sim = Simulation::new();
        let owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 0, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let start = DriveCoord::cell(10, 10, 0);
        let dest = DriveCoord::cell(14, 10, 0);
        let mut actor = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
        actor.set_owner_for_test(owner);
        actor.set_type_ref_for_test(sim.intern("MTNK"));
        actor.position.put_location(start);
        actor
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(14, 10)));
        let id = sim.entities_mut_for_test().insert(actor);
        sim.entities_mut_for_test().set_selected_for_test(id, true);
        sim.entities_mut_for_test()
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        sim.entities_mut_for_test()
            .mission_mut_for_test(id)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Move), 0);

        let frame = PresentationFrame::of_test(&sim, RuleSet::empty_for_test());
        let graph = &frame
            .scene
            .planning
            .as_ref()
            .expect("planning graph captured for local house")
            .graph;
        assert!(graph.nodes.is_empty());
        assert_eq!(graph.actors.len(), 1);

        let (sx, sy) = crate::util::lepton::absolute_leptons_to_screen(start.x, start.y, start.z);
        let view = TacticalViewport {
            camera: [sx as i32 - 40, sy as i32 - 40],
            clip: [0, 0, 240, 180],
        };
        let house_dark = [32, 96, 192];
        let white_word = RGB565.pack_rgb8([255; 3]);
        let dark_word = RGB565.pack_rgb8(house_dark);
        let mut strokes = Vec::new();
        emit_graph_strokes(
            &mut strokes,
            graph,
            |id| frame.object(id).is_some_and(|obj| obj.selected),
            |_, _| house_dark,
            None,
            0,
            view,
        );
        assert!(
            strokes.iter().any(|stroke| stroke.word() == white_word),
            "selected unit's current destination leg must have a white outline"
        );
        assert!(
            strokes.iter().any(|stroke| stroke.word() == dark_word),
            "selected unit's current destination leg must have a colored dashed interior"
        );
        let from_px = project(start, view);
        let to_px = project(dest, view);
        let from_world = [from_px[0] + view.camera[0], from_px[1] + view.camera[1]];
        let to_world = [to_px[0] + view.camera[0], to_px[1] + view.camera[1]];
        let mut hits_start = false;
        let mut hits_dest = false;
        for stroke in &strokes {
            if stroke.word() != dark_word {
                continue;
            }
            stroke.for_each_rect(|[x, y, w, h]| {
                if from_world[0] >= x
                    && from_world[0] < x + w
                    && from_world[1] >= y
                    && from_world[1] < y + h
                {
                    hits_start = true;
                }
                if to_world[0] >= x
                    && to_world[0] < x + w
                    && to_world[1] >= y
                    && to_world[1] < y + h
                {
                    hits_dest = true;
                }
            });
        }
        assert!(hits_start, "destination leg must cover the unit marker");
        assert!(hits_dest, "destination leg must cover the destination marker");
    }
}
