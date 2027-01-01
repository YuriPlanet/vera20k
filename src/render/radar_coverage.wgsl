// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

struct AirBeam {
    origin: vec4f,  // xyz in cells, steering strength
    contact: vec4f, // xyz in cells, levels per vertical cell
};

// Each map has its own projection. Both use the same three coverage fields.
struct View {
    target_size: vec2f,
    origin: vec2f,
    cell: vec2f,
    level: f32,
    ui_scale: f32,
    icon_radius: f32,
    change: f32,
    focus_strength: f32,
    focus_idle: f32,
    z_origin: i32,
    pulse_phase: f32, // negative for placement or no selection
    satellite_limits: vec2f,

    windows: array<vec4i, 3>,
    panel: vec4f,     // world centre and forward vector
    aperture: vec4f,  // half angle, network visibility, sweep radius in cells, mobile network
    satellite: vec4f, // front, tail, top and bottom on the fog plane
    beams: array<AirBeam, 3>,
};
@group(0) @binding(0) var<uniform> view: View;
@group(1) @binding(0) var previous: texture_2d<u32>;
@group(1) @binding(1) var network: texture_2d<u32>;
@group(1) @binding(2) var station: texture_2d<u32>;
@group(1) @binding(3) var heights: texture_2d<i32>;
@group(2) @binding(0) var terrain: texture_depth_2d;

const GREEN = vec3f(0.045, 0.80, 0.25);
const PALE = vec3f(0.23, 1.0, 0.42);
const QUIET_GREEN = vec3f(0.16, 0.66, 0.29);
// The array uses the same phosphor colours on the ground and in the air.
const MATRIX_SKIRT = vec3f(0.002, 0.106, 0.018);
const MATRIX_CORE = vec3f(0.006, 0.665, 0.071);
// A common upper-left light for the curved fan and the tracking beams.
const BEAM_LIGHT = vec3f(-.74, -.27, .62);
// Scale only the light and shadow, leaving tint, alpha and feathering alone.
const BEAM_RELIEF_GAIN = 1.4;
const SHADOW = vec3f(0.002, 0.007, 0.022);
const AMBER = vec3f(1.0, 0.48, 0.08);
const INK = vec3f(0.002, 0.008, 0.006);
const WHITE = vec3f(0.97, 1.0, 0.97);
fn to_clip(pixel: vec2f, depth: f32) -> vec4f {
    return vec4f(
        pixel.x / view.target_size.x * 2.0 - 1.0,
        1.0 - pixel.y / view.target_size.y * 2.0,
        depth,
        1.0,
    );
}

// Where a point of the map shows, at a height in levels.
fn to_target(at: vec2f, height: f32) -> vec2f {
    return view.origin + vec2f(at.x - at.y, at.x + at.y) * view.cell - vec2f(0.0, height * view.level);
}

fn over(top: vec4f, below: vec4f) -> vec4f {
    return top + below * (1.0 - top.a);
}

fn paint(color: vec3f, alpha: f32) -> vec4f {
    return vec4f(color * alpha, alpha);
}

@vertex
fn vs_surface(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    return vec4f(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

fn corners(field: texture_2d<u32>, window: vec4i, cell: vec2i) -> vec4f {
    let p = cell - window.xy;
    if any(p < vec2i(0)) || any(p >= window.zw) { return vec4f(0.0); }
    // Each component holds the signal in the low byte and the visible
    // ground in the high byte. Only the battlefield has height projection.
    let packed = textureLoad(field, p, 0);
    let value = select(packed >> vec4u(8u), packed & vec4u(255u), view.level == 0.0);
    return vec4f(value) / 255.0;
}

fn peak(c: vec4f) -> f32 {
    return max(max(c.x, c.y), max(c.z, c.w));
}

// At the very end of a shadow the field can cross the threshold by
// less than a pixel. Fade those tiny slivers unless there is solid
// coverage on the inside of this edge.
fn support(field: texture_2d<u32>, window: vec4i, cell: vec2i, c: vec4f) -> f32 {
    let high = peak(c);
    if high >= 0.68 { return 1.0; }
    let dx = select(-1, 1, max(c.y, c.w) >= max(c.x, c.z));
    let dy = select(-1, 1, max(c.z, c.w) >= max(c.x, c.y));
    let x = peak(corners(field, window, cell + vec2i(dx, 0)));
    let y = peak(corners(field, window, cell + vec2i(0, dy)));
    let both = peak(corners(field, window, cell + vec2i(dx, dy)));
    return smoothstep(0.51, 0.68, max(max(x, y), max(high, both)));
}

// Use only the inner half of the ground gradient. Distance to the
// sector sides, its outer arc and terrain shadows share this falloff.
fn footprint(field: texture_2d<u32>, window: vec4i, at: vec2f) -> f32 {
    let inner = select(0.96, 0.97, view.aperture.x > 0.0);
    return smoothstep(0.5, inner, signal(field, window, at));
}

// The array emits twice per 2.5-second cycle. Scale distance and time
// together so both kinds of station still sweep outwards at two cells/s.
fn pulse(at: vec2f) -> vec2f {
    let delta = at - view.panel.xy;
    let r = length(delta);
    let directional = view.aperture.x > 0.0;
    let waves_per_cycle = select(1.0, 2.0, directional);
    let phase = (r / 5.0 - fract(view.pulse_phase)) * waves_per_cycle * 6.2831853;
    // Soften the array's crest and trough equally around the same mean tint.
    // The trailing shimmer follows the same reduction in contrast.
    let contrast = select(1.0, 0.20384, directional);
    let cycle = contrast * vec2f(cos(phase), sin(phase));
    return vec2f(0.5 + 0.5 * cycle.x, cycle.y) * smoothstep(0.3, 1.9, r);
}

// Project the arched top of the fan along the camera ray. Each level
// of lift advances both map coordinates by half a cell. Only vary the
// brightness inside the field, leaving the coverage and its alpha alone.
fn fan_relief(at: vec2f, incline: vec2f) -> f32 {
    let delta = at - view.panel.xy;
    let r = length(delta);
    let side = vec2f(-view.panel.w, view.panel.z);
    let spread = sin(view.aperture.x);
    let across = dot(delta, side);
    // Keep the original 2.82-cell ground fade along both straight sides.
    // Start the relief inside it and blend it in over the curved shoulder.
    let inset = dot(delta, view.panel.zw) * spread - abs(across) * cos(view.aperture.x);
    let interior = smoothstep(3., max(7., .65 * r * spread), inset);
    if interior == 0. { return 0.; }
    let lateral = across / max(.5, r * spread);
    let crown = sqrt(saturate(1. - lateral * lateral));
    let lift = (1.55 + 3.2 * smoothstep(0., 22., r) * crown)
        * (1. - smoothstep(.12, .92, length(incline)));
    let top = at + vec2f(.5 * lift);
    let roof = top - view.panel.xy;
    let x = dot(roof, side) / max(.5, length(roof) * spread);
    let arch = sqrt(saturate(1. - x * x));
    let lit = arch * (.18 * (1. - 4. * x * x) + .55 * x * dot(side, BEAM_LIGHT.xy));
    // The near side gradually falls into shadow where the ray leaves the
    // fan. Its edge has no separate stroke or additive light.
    let middle = footprint(station, view.windows[2], mix(at, top, .5));
    let upper = footprint(station, view.windows[2], top);
    let path = (1. + 4. * middle + upper) / 6.;
    return interior * smoothstep(1., 6., r) * mix(-.24, lit, path);
}

// Give the ground sweep and the tracking beams the same phosphor hue.
// The narrower air return gets its own brightness profile below.
fn matrix_tint(wave: f32) -> vec3f {
    return mix(MATRIX_SKIRT, MATRIX_CORE, 0.08 * wave);
}

// Merge the two layers before blending onto the map. The selected station
// keeps its own edge even inside a neighbour, without doubling the opacity.
fn selected_field(at: vec2f, incline: vec2f) -> vec4f {
    var allied_mask = footprint(network, view.windows[1], at);
    if view.change < 1.0 {
        allied_mask = mix(footprint(previous, view.windows[0], at), allied_mask, view.change);
    }
    let own = footprint(station, view.windows[2], at) * (1.0 - view.focus_idle);
    var wave = vec2f(0.0);
    if own > 0.0 { wave = pulse(at); }
    let allied = paint(vec3f(0.039, 0.225, 0.085), 0.036 * max(0.0, allied_mask - own));
    // Keep transparency steady. Spread the array's light over the full
    // cosine so the field brightens gradually without a narrow ridge.
    var field = paint(vec3f(0.002, 0.245 + 0.048 * wave.x, 0.021), 0.115 * own);
    if view.aperture.x > 0.0 && own > 0.0 {
        let tint = matrix_tint(wave.x);
        field = paint(tint, 0.18 * own);
        // Let the finest details fade out before they can flicker at strategic zoom.
        let detail = smoothstep(6.0, 22.0, view.cell.x);
        if detail > 0.0 {
            let relief = BEAM_RELIEF_GAIN * fan_relief(at, incline) * detail * smoothstep(.68, 1., own);
            let current = ground_current(at, view.panel.xy, view.pulse_phase, wave);
            field = vec4f(field.rgb * (1. + relief) + current * (detail * own), field.a);
        }
    }
    let fill = allied + field;
    if view.focus_idle > 0.0 {
        // A disabled station previews potential reach in amber only.
        let offline = rim(station, view.windows[2], at, false, true, 1.0, incline);
        return over(offline * (0.45 * view.focus_idle), fill);
    }
    return fill;
}

// Read all four corners of one cell. Never take a screen derivative across
// a terrace boundary. Pixels there can be several height levels apart.
fn rim(
    field: texture_2d<u32>, window: vec4i, at: vec2f,
    mini: bool, focus: bool, idle: f32, incline: vec2f,
) -> vec4f {
    if mini && small_cells() { return footprint_edge(field, window, at, focus, idle); }
    let cell = vec2i(floor(at));
    let uv = fract(at);
    let c = corners(field, window, cell);
    let a = mix(c.xz, c.yw, vec2f(uv.x));
    let value = mix(a.x, a.y, uv.y);
    if value <= 0.0 || value >= 1.0 { return vec4f(0.0); }
    let partials = vec2f(mix(c.y - c.x, c.w - c.z, uv.y), a.y - a.x);
    // Project the gradient onto the same sloping surface as the contour.
    let row = vec2f(1.0) - incline;
    // A nearly edge-on corner magnifies the gradient without bound.
    // Allow that compression only where the contour crosses this tile.
    // Elsewhere use at most the compression of a straight ramp so a
    // neighbouring stroke can still antialias across the shared edge.
    let crosses = peak(c) >= 0.5 && peak(-c) >= -0.5;
    let span = max(row.x + row.y, select(1.0, 0.01, crosses));
    let g = vec2f(partials.x * row.y - partials.y * row.x, partials.x + partials.y)
        / (span * view.cell);
    let px = (value - 0.5) / max(length(g), 0.0001);

    // At rest the combined reach is one fine line with no fill. Use
    // screen pixels so zooming in never turns it into a band of colour.
    var quiet = vec4f(0.0);
    if !mini && !focus {
        let half_width = 0.52 * view.ui_scale;
        let stroke = 1.0 - smoothstep(half_width - 0.5, half_width + 0.5, abs(px));
        if stroke > 0.0 { quiet = paint(QUIET_GREEN, 0.15 * stroke); }
        if view.focus_strength == 0.0 || view.pulse_phase >= 0.0 {
            if quiet.a == 0.0 { return quiet; }
            return quiet * support(field, window, cell, c);
        }
    }
    let width = select(select(0.68, 1.05, focus), select(0.86, 1.12, focus), mini) * view.ui_scale;
    let line = 1.0 - smoothstep(width - 0.50, width + 0.65, abs(px));

    // The green falls away *inside* the edge. A fully covered pixel is
    // untouched, including the terrain, ore and ramps in the middle.
    let inside = smoothstep(-0.6, 0.6, px);
    let weight = clamp(2.0 - 2.0 * value, 0.0, 1.0);
    let falloff = inside * weight * sqrt(weight);
    let glow = select(0.13, 0.26, focus) * falloff;
    let ink = select(0.47, 0.69, focus) * line;
    var color = over(paint(mix(PALE, AMBER, idle), ink), paint(mix(GREEN, AMBER, idle), glow));
    if !mini && !focus {
        color = mix(quiet, color * 0.60, view.focus_strength);
    }
    if color.a == 0.0 { return color; }
    return color * support(field, window, cell, c);
}

// The field is continuous on each surface. Interpolate the live network
// once in map space. Drawing a contour for every threshold crossing makes
// narrow gaps at the foot of a cliff look like wire triangles.
fn signal(field: texture_2d<u32>, window: vec4i, at: vec2f) -> f32 {
    let c = corners(field, window, vec2i(floor(at)));
    let a = mix(c.xz, c.yw, vec2f(fract(at.x)));
    return mix(a.x, a.y, fract(at.y));
}

fn panel_signal(at: vec2f) -> f32 {
    return smoothstep(0.45, 0.89, signal(station, view.windows[2], at));
}

// Only let the soft shoulder brighten open ground. A change in terrace or
// the gradient of a steep ramp absorbs it. There is no stroke on rock.
fn open_ground(at: vec2f, incline: vec2f) -> f32 {
    let cell = vec2i(floor(at));
    let limits = vec2i(textureDimensions(heights)) - vec2i(1);
    let c = vec4f(textureLoad(heights, clamp(cell, vec2i(0), limits), 0));
    let left = vec4f(textureLoad(heights, clamp(cell - vec2i(1,0), vec2i(0), limits), 0));
    let right = vec4f(textureLoad(heights, clamp(cell + vec2i(1,0), vec2i(0), limits), 0));
    let up = vec4f(textureLoad(heights, clamp(cell - vec2i(0,1), vec2i(0), limits), 0));
    let down = vec4f(textureLoad(heights, clamp(cell + vec2i(0,1), vec2i(0), limits), 0));
    let step_x = max(abs(c.xz - left.yw), abs(c.yw - right.xz));
    let step_y = max(abs(c.xy - up.zw), abs(c.zw - down.xy));
    let rise = max(max(step_x.x, step_x.y), max(step_y.x, step_y.y));
    return (1.0 - smoothstep(22.0, 100.0, rise)) * (1.0 - smoothstep(0.15, 0.88, length(incline)));
}

// A single return runs across the selected aperture. Both projections
// sample the same front in cells. Widen only its footprint on small maps
// so that it cannot fall between pixels at strategic zoom.
fn minimap_sweep(at: vec2f) -> f32 {
    if view.aperture.x <= 0.0 || view.focus_strength <= 0.0 || view.focus_idle >= 1.0 {
        return 0.0;
    }
    let delta = at - view.panel.xy;
    let r = length(delta);
    let lag = view.aperture.z - r;
    let px = max(0.30, 0.55 * view.ui_scale / view.cell.y);
    let light = 1.0 - smoothstep(0.12 * px, 1.42 * px, abs(lag - 0.14 * px));
    if light <= 0.0 || r < 1.0 { return 0.0; }
    let bearing = dot(delta, view.panel.zw) / r;
    let span = cos(view.aperture.x);
    if bearing <= span { return 0.0; }
    let edge = clamp((bearing - span) / max(0.00001, 1.0 - span), 0.0, 1.0);
    let intensity = mix(0.55, 1.0, edge) * smoothstep(1.0, 2.2, r);
    return light * intensity * (1.0 - view.focus_idle) * view.focus_strength * panel_signal(at);
}

fn mobile_field(at: vec2f, incline: vec2f) -> vec4f {
    let strength = view.aperture.y;
    let amount = mix(0.16, 1.0, strength);
    var value = signal(network, view.windows[1], at);
    if view.change < 1.0 {
        value = mix(signal(previous, view.windows[0], at), value, view.change);
    }
    // Crossfade shadow and tint without a band of extra green at the
    // boundary. Keep the wider transition over changes in height.
    var clear = 0.0;
    if value > 0.14 && value < 0.90 {
        clear = open_ground(at, incline);
    }
    let terrain_lit = smoothstep(0.14, 0.90, value);
    let lit = mix(terrain_lit, smoothstep(0.27, 0.73, value), clear);
    let available = select(0.0, 1.0, view.windows[1].z > 0);
    let shade = paint(SHADOW, available * (1.0 - lit) * amount * 0.135);
    return over(paint(MATRIX_CORE, 0.025 * lit * amount), shade);
}

fn coverage(at: vec2f, mini: bool, incline: vec2f) -> vec4f {
    if !mini && view.pulse_phase >= 0.0 {
        let sheet = selected_field(at, incline);
        if view.focus_strength >= 1.0 { return sheet; }
        // Fade back to the existing pinned or resting layer on deselection.
        var base = vec4f(0.0);
        if view.aperture.w > 0.0 {
            base = mobile_field(at, incline);
        } else {
            base = rim(network, view.windows[1], at, false, false, 0.0, incline);
        }
        return mix(base, sheet, view.focus_strength);
    }
    if !mini && view.aperture.w > 0.0 && (view.aperture.y > 0.0 || view.focus_strength == 0.0) {
        return mobile_field(at, incline);
    }
    let strength = view.focus_strength;
    var combined = rim(network, view.windows[1], at, mini, false, 0.0, incline);
    if view.change < 1.0 {
        let old = rim(previous, view.windows[0], at, mini, false, 0.0, incline);
        combined = mix(old, combined, view.change);
    }
    if view.aperture.y > 0.0 {
        return over(paint(PALE, 0.45 * minimap_sweep(at)), combined);
    }
    if strength == 0.0 { return combined; }
    let highlight = rim(station, view.windows[2], at, mini, true, view.focus_idle, incline);
    let underneath = 1.0 - strength * smoothstep(0.0, 0.18, highlight.a);
    return over(highlight * strength, combined * underneath);
}

fn inverse_iso(delta: vec2f) -> vec2f {
    return vec2f(delta.y + delta.x, delta.y - delta.x) * 0.5;
}

// On large maps several cells fit inside one minimap pixel. Sample the
// fraction of ground inside the contour. A pixel straddling the edge
// should stay visible, even where all four usual samples miss the line.
fn footprint_edge(field: texture_2d<u32>, window: vec4i, center: vec2f, focus: bool, idle: f32) -> vec4f {
    if window.z == 0 { return vec4f(0.0); }
    let at = center - vec2f(window.xy);
    let radius = max(0.62, select(0.52, 0.71, focus) * view.ui_scale);
    let half_step = vec2f(radius) / view.cell;
    let reach = (half_step.x + half_step.y) * 0.5 + 1.0;
    if any(at < vec2f(-reach)) || any(at > vec2f(window.zw) + reach) { return vec4f(0.0); }
    var total = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let point = center + inverse_iso(vec2f(f32(x), f32(y)) * half_step);
            let c = corners(field, window, vec2i(floor(point)));
            let uv = fract(point);
            let a = mix(c.xz, c.yw, vec2f(uv.x));
            total += smoothstep(0.20, 0.80, mix(a.x, a.y, uv.y));
        }
    }
    let area = total / 9.0;
    let edge = 4.0 * area * (1.0 - area);
    return paint(mix(PALE, AMBER, idle), select(0.42, 0.64, focus) * edge * edge);
}

fn small_cells() -> bool {
    return min(view.cell.x, view.cell.y) < 0.70 * view.ui_scale;
}

// On the minimap, softly tint the area currently in sight. On the
// battlefield the fog itself already shows what the uplink can see.
fn satellite_on_minimap(d: vec2f) -> vec4f {
    let scan = view.satellite;
    let bounds = view.satellite_limits;
    if scan.z >= scan.w || d.x < bounds.x || d.x > bounds.y { return vec4f(0.0); }
    let size = abs(scan.xz - scan.yw);
    let distance = abs(2.0 * d - (scan.xz + scan.yw)) / max(size, vec2f(0.001));
    let weight = vec2f(1.0) - smoothstep(vec2f(0.15), vec2f(1.0), distance);
    return paint(vec3f(0.34, 0.83, 1.0), 0.14 * weight.x * weight.y);
}

@fragment
fn fs_minimap(@builtin(position) p: vec4f) -> @location(0) vec4f {
    // At strategic scale several small cliff cells can share one pixel.
    let d = (p.xy - view.origin) / view.cell;
    let scan = satellite_on_minimap(d);
    if small_cells() { return over(scan, coverage(inverse_iso(d), true, vec2f(0.0))); }
    let q = 0.25 / view.cell;
    let field = 0.25 * (
        coverage(inverse_iso(d + q), true, vec2f(0.0)) + coverage(inverse_iso(d - q), true, vec2f(0.0)) +
        coverage(inverse_iso(d + vec2f(q.x, -q.y)), true, vec2f(0.0)) +
        coverage(inverse_iso(d + vec2f(-q.x, q.y)), true, vec2f(0.0))
    );
    return over(scan, field);
}

struct Surface {
    level: f32,
    incline: vec2f,
    bend: f32,
    span: f32,
};

// A triangular ramp can be exactly edge-on to the camera. A bilinear
// patch keeps the boundary heights and gives the corner a continuous
// projection. Neighbouring ramps already share their edge in the texture.
fn surface(at: vec2f) -> Surface {
    let cell = vec2i(floor(at));
    if any(cell < vec2i(0)) || any(cell >= vec2i(textureDimensions(heights))) {
        return Surface(-1000.0, vec2f(0.0), 0.0, 0.0);
    }
    // The last lepton of a cell can fall just short of its true level.
    let h = round(vec4f(textureLoad(heights, cell, 0)) / 52.0) * 0.5;
    if all(h == h.xxxx) { return Surface(h.x, vec2f(0.0), 0.0, 0.0); }
    let uv = fract(at);
    let sides = mix(h.xz, h.yw, vec2f(uv.x));
    let level = mix(sides.x, sides.y, uv.y);
    let incline = vec2f(mix(h.y - h.x, h.w - h.z, uv.y), sides.y - sides.x);
    let bend = h.x + h.w - h.y - h.z;
    // Native slope art can store the base level over the entire tile.
    return Surface(level, incline, bend, peak(h) + peak(-h));
}

@fragment
fn fs_ground(@builtin(position) p: vec4f) -> @location(0) vec4f {
    let z = textureLoad(terrain, vec2i(p.xy), 0);
    if z == 1.0 { return vec4f(0.0); }
    let delta = (p.xy - view.origin) / view.cell;
    // Stored Z identifies the visible terrace even when the projected
    // diamonds overlap. The row byte denotes the end of a world pixel.
    let row = world_row_from_native_depth(z, view.z_origin) - 1.0;
    let lift = (row - floor(delta.y * 15.0 + 15.0)) / 15.0;
    let initial = inverse_iso(vec2f(delta.x, delta.y + lift));

    // Intersect the camera ray with the terrace picked by terrain depth.
    // Along a ray x-y is fixed and x+y-height equals the projected row.
    // Crossing an edge can take the ray onto a different patch.
    // One native depth sample spans two neighbouring columns on a
    // diagonal. Bias the first lookup half a row toward the front so
    // both columns start on the same side of a cliff. The intersection
    // below still lands on the exact surface.
    let bias = 0.5 / 30.0;
    let edge = any(fract(initial) > vec2f(1.0 - bias));
    var at = initial + vec2f(select(0.0, bias, edge));
    var tile = surface(at);
    let span = tile.span;
    for (var i = 0; i < 3; i++) {
        let error = tile.level - (at.x + at.y - delta.y);
        if abs(error) > 1.125 { return vec4f(0.0); }
        let rate = 2.0 - tile.incline.x - tile.incline.y;
        if rate > 0.0 {
            if abs(error) < 0.0001 { break; }
            // Along the ray a curved patch satisfies
            // bend*t*t - rate*t + error = 0. Take the root continuous
            // with the plane solution, avoiding cancellation near t=0.
            var step = error / rate;
            if tile.bend != 0.0 {
                let root = sqrt(max(0.0, rate * rate - 4.0 * tile.bend * error));
                step = 2.0 * error / (rate + root);
            }
            at += vec2f(step);
        } else {
            // A face parallel to the ray collapses to a single screen row.
            // Follow the ray to adjacent ground even on an exact hit.
            at += vec2f(select(-0.5, 0.5, error >= -0.0001));
        }
        tile = surface(at);
    }
    // A ray that is still tangent has no ground area to shade. In particular
    // the projected gradient must not turn this entire row into a stroke.
    if tile.incline.x + tile.incline.y >= 2.0 { return vec4f(0.0); }
    // Preserve the feather on a ramp, but clip the field at a vertical step.
    let residual = abs(at.x + at.y - delta.y - tile.level);
    let fit = 1.0 - smoothstep(0.05, 0.28, residual);
    let gap = abs(tile.level - lift) - max(span, tile.span);
    let on_terrace = 1.0 - smoothstep(0.24, 0.62, gap);
    if fit * on_terrace == 0.0 { return vec4f(0.0); }
    return coverage(at, false, tile.incline) * (fit * on_terrace);
}

// Air track. Only rasterize a strip enclosing the projected cone. The
// contact and emitter can have different altitudes even in a vertical pass.
fn beam_pixel(p: vec3f, levels: f32) -> vec2f {
    return to_target(p.xy, p.z * levels);
}

// Radius in cells, shared by the raster bounds and the soft falloff.
fn beam_radius(distance_along: f32) -> f32 {
    // Open the beam at the antenna and taper the extra width away
    // without a seam or a change to the outer cone.
    let near = 1. - smoothstep(5., 15., distance_along);
    return 0.105 + 0.046 * distance_along + 0.135 * near;
}

struct BeamVertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) slot: u32,
};

@vertex
fn vs_air_beam(@builtin(vertex_index) index: u32, @builtin(instance_index) slot: u32) -> BeamVertex {
    let beam = view.beams[slot];
    if beam.origin.w <= 0. {
        return BeamVertex(vec4f(0., 0., 0., 1.), slot);
    }
    var corners = array<vec2f, 6>(
        vec2f(0., -1.), vec2f(1., -1.), vec2f(0., 1.),
        vec2f(0., 1.), vec2f(1., -1.), vec2f(1., 1.),
    );
    let a = beam_pixel(beam.origin.xyz, beam.contact.w);
    let b = beam_pixel(beam.contact.xyz, beam.contact.w);
    let delta = b - a;
    let size = length(delta);
    let forward = select(vec2f(1., 0.), delta / max(size, 0.001), size > 0.001);
    let lateral = vec2f(-forward.y, forward.x);
    let reach = distance(beam.origin.xyz, beam.contact.xyz);
    let margin = beam_radius(reach * 1.18) * 1.5 * view.cell.x + 1.;
    let uv = corners[index];
    let x = mix(-margin, size * 1.18 + margin, uv.x);
    return BeamVertex(to_clip(a + forward * x + lateral * uv.y * margin, 0.), slot);
}

struct BeamSample {
    @location(0) tint: vec4f,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_air_beam(input: BeamVertex) -> BeamSample {
    let pixel = input.position;
    let beam = view.beams[input.slot];
    // Find the closest point on the beam axis to this orthographic camera
    // ray. Work in 3D cell units so a bank or climb preserves the beam width.
    let start = beam.origin.xyz;
    let travel = beam.contact.xyz - start;
    let reach = length(travel);
    let ray = normalize(vec3f(1., 1., 2. / beam.contact.w));
    let local = vec3f(inverse_iso((pixel.xy - beam_pixel(start, beam.contact.w)) / view.cell), 0.);
    let span = travel - ray * dot(ray, travel);
    let d2 = dot(span, span);
    // Blend towards mid-beam when the aircraft crosses the camera ray.
    let u = (dot(local, span) + 0.005) / (d2 + 0.01);
    let radial = local - span * u;
    let offset = radial - ray * dot(radial, ray);
    let dist = length(offset);
    // Broaden only the dish end. Limiting the opening on short tracks
    // keeps the cone widening smoothly inside the original raster bounds.
    let opening = min(.24, .008 * reach) * (1. - smoothstep(0., .5, u));
    let radius = beam_radius(reach * clamp(u, 0., 1.18)) + opening;
    let across = dist / radius;
    let envelope = smoothstep(-0.005, 0.025, u) * (1. - smoothstep(0.90, 1.08, u));
    // Stagger one soft pulse per beam over the full 2.5-second cycle.
    let phase = fract(view.pulse_phase + f32(input.slot) / 3.);
    let strength = view.focus_strength * beam.origin.w * envelope;
    // Keep the steady beam readable over bright terrain. The moving highlight
    // adds only a small lift to both the tint and opacity.
    let shoulder = 1. - smoothstep(0.08, 0.94, across);
    let core = 1. - smoothstep(0.04, 0.40, across);
    let front = phase * 1.36 - 0.15 - u;
    let flash = 0.4 * (1. - smoothstep(0., select(0.065, 0.17, front > 0.), abs(front)));
    let color = matrix_tint(.5 + flash) * mix(.83, 3.75, core);
    let opacity = strength * (0.092 * shoulder + 0.124 * core + 0.12 * flash * shoulder);
    // Shade the round core with equal light and shadow on opposite
    // sides. Keep the central return, soft skirt and pulse envelope.
    let normal = offset / (.40 * radius);
    let chord = saturate(1. - dot(normal, normal));
    let alignment = sqrt(d2) / max(.001, reach);
    let detail = smoothstep(.04, .22, alignment) * smoothstep(3., 12., radius * view.cell.x);
    let relief = BEAM_RELIEF_GAIN * .72 * dot(normal, BEAM_LIGHT) * chord * detail;
    let point = start + travel * clamp(u, 0., 1.18);
    let row = (point.x + point.y + 1.) * 15.;
    let depth = (32768. + f32(view.z_origin) - row) / 65535.;
    return BeamSample(paint(color * (1. + relief), opacity), clamp(depth, 0., 1.));
}

// --- Contacts --------------------------------------------------------------

struct Contact {
    // Where on the map, in cells and levels of height.
    @location(0) at: vec3f,
    @location(1) icon: u32,
    // Linear house colour and how much of the contact shows.
    @location(2) color: vec4f,
    @location(3) times: vec3f,
};

struct ContactVertex {
    @builtin(position) position: vec4f,
    // From the contact's middle, in icon radii.
    @location(0) local: vec2f,
    @location(1) @interpolate(flat) color: vec4f,
    @location(2) @interpolate(flat) times: vec3f,
    @location(3) @interpolate(flat) icon: u32,
    @location(4) @interpolate(flat) origin: vec2f,
};

// Leave space for the hover outline.
const GLYPH_RADIUS: f32 = 2.65;

@vertex
fn vs_contact(@builtin(vertex_index) index: u32, contact: Contact) -> ContactVertex {
    var corners = array<vec2f, 6>(
        vec2f(-1.0, -1.0), vec2f(1.0, -1.0), vec2f(-1.0, 1.0),
        vec2f(-1.0, 1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0),
    );
    let local = corners[index] * (GLYPH_RADIUS);
    var output: ContactVertex;
    output.position = to_clip(to_target(contact.at.xy, contact.at.z) + local * view.icon_radius, 0.0);
    output.local = local;
    output.origin = contact.at.xy;
    output.color = contact.color;
    output.times = contact.times;
    // On the minimap a contact is a dot, whatever it is.
    output.icon = select(contact.icon, 6u, view.level == 0.0);
    return output;
}

fn rounded_box(p: vec2f, extent: vec2f, corner: f32) -> f32 {
    let q = abs(p) - extent + corner;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - corner;
}

fn diamond(p: vec2f, radius: f32) -> f32 {
    return (abs(p.x) + abs(p.y) - radius) * 0.70710678;
}

fn quad_shape(p: vec2f, a: vec2f, b: vec2f, c: vec2f, d: vec2f) -> f32 {
    var points = array<vec2f, 4>(a, b, c, d);
    var nearest = dot(p - points[0], p - points[0]);
    var side = 1.0;
    var previous = points[3];
    for (var i = 0; i < 4; i++) {
        let current = points[i];
        let edge = previous - current;
        let w = p - current;
        let along = w - edge * clamp(dot(w, edge) / dot(edge, edge), 0.0, 1.0);
        nearest = min(nearest, dot(along, along));
        let up = p.y >= current.y;
        let down = p.y < previous.y;
        let left = edge.x * w.y > edge.y * w.x;
        if (up && down && left) || (!up && !down && !left) {
            side = -side;
        }
        previous = current;
    }
    return side * sqrt(nearest);
}

// Signed distance to a contact's shape in icon radii, below 0 inside.
fn icon_shape(p: vec2f, icon: u32) -> f32 {
    switch icon {
        // Infantry: a head over shoulders.
        case 1u: {
            return min(
                length(p - vec2f(0.0, -0.48)) - 0.36,
                max(length((p - vec2f(0.0, 0.78)) * vec2f(1.0, 0.86)) - 0.72, p.y - 0.78),
            );
        }
        // Vehicle: a hull, a turret and its gun.
        case 2u: {
            return min(
                rounded_box(p - vec2f(0.0, 0.30), vec2f(0.92, 0.42), 0.18),
                min(
                    rounded_box(p - vec2f(-0.14, -0.34), vec2f(0.44, 0.28), 0.12),
                    rounded_box(p - vec2f(0.62, -0.40), vec2f(0.46, 0.10), 0.03),
                ),
            );
        }
        // Aircraft: a swept wing.
        case 3u: {
            return quad_shape(
                p,
                vec2f(0.0, -1.0), vec2f(0.95, 0.78), vec2f(0.0, 0.36), vec2f(-0.95, 0.78),
            );
        }
        // Ship: a hull with a bridge on it.
        case 4u: {
            return min(
                quad_shape(
                    p,
                    vec2f(-1.0, 0.08), vec2f(1.05, 0.08), vec2f(0.62, 0.70), vec2f(-0.74, 0.70),
                ),
                min(
                    rounded_box(p - vec2f(-0.16, -0.18), vec2f(0.40, 0.28), 0.06),
                    rounded_box(p - vec2f(-0.16, -0.62), vec2f(0.12, 0.26), 0.03),
                ),
            );
        }
        // Building: a square inside a square.
        case 5u: {
            let outer = rounded_box(p, vec2f(0.86), 0.10);
            return min(max(outer, -rounded_box(p, vec2f(0.52), 0.05)), rounded_box(p, vec2f(0.28), 0.04));
        }
        // On the minimap: only a dot.
        case 6u: {
            return length(p) - 1.0;
        }
        // Not identified: a diamond with only a dot in it.
        default: {
            return min(max(diamond(p, 1.18), -diamond(p, 0.81)), length(p) - 0.215);
        }
    }
}

@fragment
fn fs_contact(input: ContactVertex) -> @location(0) vec4f {
    let mini = input.icon == 6u;
    let age = input.times.x;
    let hover = input.times.y;
    let echo = input.times.z;
    let fresh = 1.0 - smoothstep(0.0, 0.24, age);
    // Smaller contact marks at rest. Picking still uses the full radius,
    // and hovering brings the symbol back to full size.
    let resting = select(0.86, 0.74, input.icon == 0u);
    let size = select(mix(resting, 1.0, hover), 1.0, mini);
    let radius = view.icon_radius;
    let shape = icon_shape(input.local / size, input.icon) * size * radius;
    let fill = 1.0 - smoothstep(-0.5, 0.5, shape);
    let rim_width = select(1.0, 1.05, mini) * view.ui_scale;
    let border = 1.0 - smoothstep(rim_width - 0.5, rim_width + 0.5, shape);
    let tint = input.color.rgb;
    if mini {
        // The tiny minimap dot retains its contrast and return flash.
        let edge = paint(mix(INK, PALE, 0.64 * echo), 0.88 * border);
        let dot_color = mix(tint * 0.88, WHITE, max(0.32 * fresh, 0.25 * echo));
        return over(paint(dot_color, fill), edge) * input.color.a;
    }

    // Only a new contact or the cursor draws attention outside the icon.
    // A later sweep refreshes the house colour without a white flash.
    var color = vec4f(0.0);
    if view.aperture.x > 0.0 && fresh > 0.0 && view.focus_idle == 0.0 {
        let p = abs(input.local);
        let bracket = abs(p.x - (1.14 + 0.35 * fresh) + max(0.0, p.y - 0.25) * 0.72);
        let shine = (1.0 - smoothstep(0.36, 1.3, bracket * radius))
            * (1.0 - smoothstep(0.34, 0.46, p.y));
        color = paint(PALE, 0.18 * shine * fresh * panel_signal(input.origin) * view.focus_strength);
    }
    if hover > 0.0 {
        let circle = abs(length(input.local) - 1.55) * radius;
        let marker = 1.0 - smoothstep(0.5 * view.ui_scale, 0.5 * view.ui_scale + 1.0, circle);
        color = over(paint(WHITE, hover * 0.74 * marker), color);
    }
    let attention = max(hover, 0.65 * max(fresh, echo));
    let body = paint(tint * mix(0.69, 0.95, attention), fill);
    let symbol = over(body, paint(INK, 0.83 * border));
    return over(symbol * mix(0.78, 1.0, attention), color) * input.color.a;
}
