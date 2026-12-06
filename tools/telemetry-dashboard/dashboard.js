/**
 * VERA20k telemetry dashboard — browser client.
 *
 * Connects to the engine's telemetry server (same origin, /ws), receives
 * `TelemetrySnapshot` JSON at ~10 Hz and renders:
 *  - a 3D battlefield overview (three.js InstancedMesh),
 *  - a streaming tick-cost chart (canvas),
 *  - read-only terrain, selected paths and miner state,
 *  - per-house population and roster panels.
 *
 * Schema mirror of `src/sim/telemetry.rs`; keep both in step.
 */
import { applyStaticTranslations, onLocaleChange, setLocale, syncSwitcher, t, } from "./i18n.js";
import { createMap3D } from "./map3d.js";
import { setupDebugTools, updateDebugTools } from "./debug-tools.js";
import { SCHEMA_VERSION, } from "./types.js";
/** Chart window: the ring keeps the last N samples. */
const CHART_WINDOW = 240;
/** Live whole-map picture frames: "VMAP" + full size + tile rect + RGBA.
 *  The engine sends one tile per binary WebSocket frame; the canvas keeps the
 *  full picture's intrinsic size and CSS scales it into the stage. */
const SCREEN_MAGIC = 0x50414d56;
const SCREEN_HEADER_BYTES = 28;
/** Transport-only subscription requests. They never reach the match state. */
const SCREEN_ON = "vera-screen.on";
const SCREEN_OFF = "vera-screen.off";
/** Live game audio blocks: "AMAG" + sample rate + channels + frames +
 *  sequence + PCM16LE. Small (40 ms ≈ 7.7 KB), so the listener hears the
 *  match without waiting behind a multi-megabyte picture frame. */
const AUDIO_MAGIC = 0x47414d41;
const AUDIO_HEADER_BYTES = 16;
const AUDIO_ON = "vera-audio.on";
const AUDIO_OFF = "vera-audio.off";
/** Release a match a dashboard launch holds at its first frame. A match that
 *  is not held ignores it, so the button that sends it is also the plain
 *  "record" button. */
const MATCH_START = "vera-match.start";
/** The same pause the game's own menu takes; the stream keeps flowing. */
const MATCH_PAUSE = "vera-match.pause";
const MATCH_RESUME = "vera-match.resume";
/** Leave the match through the outcome the game's own Abort box confirms to. */
const MATCH_END = "vera-match.end";
/** Playback lead over the audio clock. Absorbs a block that arrives late
 *  without letting sound drift away from the picture. */
const AUDIO_LEAD_SECONDS = 0.12;
/** Default and ceiling of the live-audio gain. */
const AUDIO_DEFAULT_VOLUME = 0.8;
let screenCtx = null;
/** Tiles land in an offscreen buffer; the visible canvas is composited from
 *  it at most once per animation frame (60 Hz), so a map scan never shows a
 *  half-updated, row-by-row picture. */
let screenBack = null;
let screenBackCtx = null;
let screenDirty = false;
let screenFullW = 0;
let screenFullH = 0;
let screenTiles = 0;
let screenTilesHz = 0;
let screenSubscribed = false;
/** Repeats the idempotent subscription while the view is open. */
let screenSubscribeTimer = null;
/** Live audio. The context is created on the click that opens the view, which
 *  is the user gesture browsers require before sound may start. */
let audioCtx = null;
/** Splits the mix before the volume control, so a recording keeps the level
 *  the engine produced even when the viewer has turned the speakers down. */
let audioMaster = null;
let audioGain = null;
/** Recording taps the same mix the speakers get, so a capture carries exactly
 *  what the viewer heard. */
let audioCapture = null;
/** Where the next block starts on the audio clock. */
let audioCursor = 0;
let audioSubscribed = false;
/** Repeats the idempotent audio subscription while the view is open. */
let audioSubscribeTimer = null;
let audioLevel = AUDIO_DEFAULT_VOLUME;
/** One whole match, recorded from the visible canvas plus the live mix. */
let recorder = null;
/** Where the recorder's chunks go. A match is minutes long and 12 Mbit/s
 *  video is about 90 MB a minute, so the file goes to disk as it plays and
 *  only a browser without the File System Access API keeps it in memory. */
let recordSink = null;
/** The sink an arm click opened, waiting for the match's first frame. */
let armedSink = null;
let recordStartedAt = 0;
let recordTimer = null;
/** When this page last asked for the start, so a snapshot published before
 *  the request cannot re-arm the button and undo the click. */
let startRequestedAt = 0;
/** The same window for the pause button: the label flips on the click and
 *  only then on the snapshot, which is what the engine actually accepted. */
let pauseRequestedAt = 0;
let pauseShown = false;
/** When the end button's first press armed it; `0` when it is not armed.
 *  Ending a match is the one irreversible thing on this bar, so it takes two
 *  presses inside the same short window. */
let endArmedAt = 0;
/** The engine reports a loaded-but-waiting match; the bar says so instead of
 *  leaving a still picture with no explanation. */
let matchHeld = false;
/** Whether a match is on screen at all. The engine's retained runtime keeps
 *  the session readable after the score page, so `live` is what tells the bar
 *  the match is over; `null` until a session is seen. */
let matchLive = null;
let map3d = null;
/** Latest snapshot, kept so a language switch can re-render every panel. */
let lastSnapshot = null;
/** The authenticated telemetry socket; commands require a separate capability. */
let socket = null;
// ---------------------------------------------------------------- map
/** Latched once WebGL proves unavailable, so a retry on every snapshot does not
 *  rebuild a renderer that cannot work or append the notice repeatedly. */
let map3dUnavailable = false;
function ensureMap3D() {
    if (map3d || map3dUnavailable)
        return map3d;
    const canvas = document.getElementById("map3d");
    if (!canvas)
        return null;
    const callouts = document.getElementById("map-callouts");
    map3d = createMap3D(canvas, callouts);
    if (!map3d) {
        map3dUnavailable = true;
        const note = document.createElement("div");
        note.className = "map-fallback";
        note.textContent = t("map.noWebGL");
        canvas.parentElement?.append(note);
    }
    return map3d;
}
function drawMapLegend(snapshot) {
    const legend = document.getElementById("map-legend");
    if (!legend)
        return;
    const palette = ["#8a94a3", "#b04aff", "#e8c34a", "#37e0b8", "#ff5555", "#4a9eff"];
    legend.textContent = "";
    snapshot.houses.forEach((house, index) => {
        const swatch = document.createElement("span");
        const dot = document.createElement("i");
        const color = house.color;
        dot.style.background = color
            ? `rgb(${color[0]},${color[1]},${color[2]})`
            : palette[index % palette.length];
        swatch.append(dot, document.createTextNode(house.name));
        legend.append(swatch);
    });
}
// ---------------------------------------------------------------- chart
const chartSamples = [];
function drawChart(timing) {
    const canvas = document.getElementById("chart");
    const dpr = Math.min(window.devicePixelRatio, 2);
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    if (canvas.width !== width * dpr || canvas.height !== height * dpr) {
        canvas.width = width * dpr;
        canvas.height = height * dpr;
    }
    const ctx = canvas.getContext("2d");
    if (!ctx)
        return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);
    const budget = timing?.budget_ms ?? null;
    const peak = Math.max((budget ?? 0) * 1.4, ...chartSamples.map((s) => s.p99), 1);
    const y = (ms) => height - 4 - (ms / peak) * (height - 10);
    // Palette matches the tech-wall chrome: cyan traces, amber budget.
    ctx.strokeStyle = "rgba(0, 190, 255, 0.10)";
    ctx.lineWidth = 1;
    for (let fraction = 0; fraction <= 1; fraction += 0.25) {
        const gy = 4 + fraction * (height - 10);
        ctx.beginPath();
        ctx.moveTo(0, gy);
        ctx.lineTo(width, gy);
        ctx.stroke();
    }
    if (budget !== null) {
        ctx.save();
        ctx.strokeStyle = "#ffb648";
        ctx.shadowColor = "rgba(255, 182, 72, 0.8)";
        ctx.shadowBlur = 6;
        ctx.setLineDash([4, 4]);
        ctx.beginPath();
        ctx.moveTo(0, y(budget));
        ctx.lineTo(width, y(budget));
        ctx.stroke();
        ctx.restore();
        ctx.setLineDash([]);
        ctx.fillStyle = "#ffb648";
        ctx.font = "10px monospace";
        ctx.fillText(t("chart.budget", { ms: budget.toFixed(1) }), 6, y(budget) - 3);
    }
    if (chartSamples.length > 1) {
        const step = width / (CHART_WINDOW - 1);
        const base = width - (chartSamples.length - 1) * step;
        ctx.save();
        ctx.strokeStyle = "#28f0ff";
        ctx.lineWidth = 1.6;
        ctx.shadowColor = "rgba(40, 240, 255, 0.75)";
        ctx.shadowBlur = 8;
        ctx.beginPath();
        chartSamples.forEach((sample, index) => {
            const px = base + index * step;
            const py = y(sample.tick);
            if (index === 0)
                ctx.moveTo(px, py);
            else
                ctx.lineTo(px, py);
        });
        ctx.stroke();
        ctx.restore();
        ctx.strokeStyle = "rgba(255, 90, 110, 0.55)";
        ctx.lineWidth = 1;
        ctx.beginPath();
        chartSamples.forEach((sample, index) => {
            const px = base + index * step;
            const py = y(sample.p99);
            if (index === 0)
                ctx.moveTo(px, py);
            else
                ctx.lineTo(px, py);
        });
        ctx.stroke();
    }
}
// ---------------------------------------------------------------- panels
function fmt(value, digits = 2) {
    return value.toFixed(digits);
}
/** Group thousands so a long match's tick count stays readable. Both callers
 *  pass counts (ticks, seconds), so rounding first is honest. */
function thousands(value) {
    return Math.round(value).toLocaleString("en-US");
}
/** House names come from the rules INI, so they are text, not markup — escape
 *  before any of them reaches an `innerHTML` template. */
function escapeHtml(value) {
    return value
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/"/g, "&quot;");
}
function budgetClass(utilization) {
    if (utilization >= 1)
        return "bad";
    if (utilization >= 0.7)
        return "warn";
    return "good";
}
/** One `label: value` row of a key/value panel. */
function kv(label, value, cls) {
    const row = document.createElement("div");
    row.className = "kv";
    const key = document.createElement("span");
    key.className = "k";
    key.textContent = label;
    const val = document.createElement("span");
    val.className = cls ? `v ${cls}` : "v";
    val.textContent = value;
    row.append(key, val);
    return row;
}
function updateHeader(snapshot) {
    document.getElementById("version").textContent = String(snapshot.version);
    document.getElementById("tick").textContent = String(snapshot.tick);
    document.getElementById("entities").textContent = String(snapshot.entities_total);
    document.getElementById("mapsize").textContent =
        `${snapshot.map_width}x${snapshot.map_height}`;
    const session = snapshot.session;
    const wasHeld = matchHeld;
    matchHeld = session?.held === true;
    matchLive = session ? session.live === true : null;
    // A match that is gone takes its file with it: the recording is one match,
    // and the score page or the shell is not part of it. `live` is the engine's
    // own answer — the map name outlives the match in its retained runtime.
    if (session?.live !== true && recorder) {
        stopRecording();
    }
    if (session?.live !== true)
        endArmedAt = 0;
    if (wasHeld && !matchHeld && recordArmed) {
        // The held match just started, so this frame is the match's first: open
        // the file here rather than minutes earlier on a frozen picture. The file
        // itself was picked on the arm click, which is the only place a browser
        // lets the page open a picker.
        recordArmed = false;
        const sink = armedSink ?? memorySink();
        armedSink = null;
        startRecording(sink);
    }
    updateStartButton(session ? session.held : null);
    updatePauseButton(session ? session.held : null, session ? session.paused : null);
    updateEndButton(session?.live === true);
    updateRecordUi();
    // The file follows the match: a paused world — this console's pause, the
    // game's own menu, a network hold — is one still frame, and the recording
    // has nothing to show until it runs again.
    followMatchPause(session?.world_paused === true);
    updateScreenMeta();
    const meta = document.getElementById("session-meta");
    if (meta)
        meta.hidden = session === null;
    const reading = document.getElementById("session");
    if (reading && session) {
        const text = sessionReading(session);
        reading.textContent = text;
        // The reading is the first thing to clip on a narrow header; the title
        // keeps the full map name and mode reachable.
        reading.title = text;
    }
    const build = document.getElementById("build");
    if (build)
        build.textContent = session ? session.build_stamp : "";
}
/** Which match a stream belongs to: `skirmish · speed 6 · DeepFrze.map`. The
 *  map name goes last because it is the one field long enough to clip. */
function sessionReading(session) {
    return [
        session.game_mode,
        `${t("hdr.speed")} ${session.game_speed}`,
        session.map_name,
    ].join(" · ");
}
const ALERT_IDS = [
    "alert-paused",
    "alert-outcome",
    "alert-p99",
    "alert-path",
    "alert-errors",
];
/** A chip's dash means the engine published no reading for it — a demo stream
 *  carries no debug block, an uncapped speed no budget, serial pathfinding no
 *  batch pass. It is deliberately not a zero. */
const NO_READING = "—";
function outcomeChip(session) {
    const key = session.local_outcome === "Victory" ? "hdr.victory" : "hdr.defeat";
    return session.local_owner ? `${session.local_owner} · ${t(key)}` : t(key);
}
/** Whether the chips currently stand in for a stream that stopped. */
let alertsStale = true;
/** A stopped stream carries no current reading, so each chip shows the same dash
 *  the panels use for "no reading" — never the last match's state. The pause chip
 *  reading "running" beside a stopped link pill is the case this rules out. */
function markAlertsStale() {
    if (alertsStale)
        return;
    alertsStale = true;
    const tip = t("alert.stale");
    for (const id of ALERT_IDS) {
        const badge = document.getElementById(id);
        if (!badge)
            continue;
        badge.textContent = NO_READING;
        badge.className = "badge";
        badge.title = tip;
    }
}
/** The header's standing status chips, so a stalled or erroring match is
 *  visible from any view and the row never changes width to say so. Every
 *  criterion is a reading the engine already publishes — its tick budget line,
 *  the batch pass's own left-out count, an error-level record — so a chip
 *  states a fact rather than a threshold this panel invented. */
function updateAlerts(snapshot) {
    const paused = snapshot.debug?.overlays.paused ?? null;
    const session = snapshot.session;
    const timing = snapshot.timing;
    const batch = snapshot.path_batch;
    const chips = {
        "alert-paused": paused
            ? { text: t("hdr.paused"), cls: "badge pause warn" }
            : { text: paused === null ? NO_READING : t("alert.running"), cls: "badge" },
        "alert-outcome": session?.local_outcome
            ? {
                text: outcomeChip(session),
                cls: `badge ${session.local_outcome === "Victory" ? "good" : "bad"}`,
            }
            : { text: session ? t("alert.undecided") : NO_READING, cls: "badge" },
        "alert-p99": {
            text: timing
                ? t("alert.p99", {
                    p99: fmt(timing.p99_ms),
                    budget: timing.budget_ms === null ? NO_READING : fmt(timing.budget_ms),
                })
                : `p99 ${NO_READING}`,
            cls: timing && timing.budget_ms !== null && timing.p99_ms > timing.budget_ms
                ? "badge bad"
                : "badge",
            tip: t("alert.p99Tip"),
        },
        "alert-path": {
            text: t("alert.path", { n: batch ? thousands(batch.left_out) : NO_READING }),
            // A pass that dropped more registrations than it searched is the case
            // where the queue is growing, not merely capped.
            cls: !batch || batch.left_out === 0
                ? "badge"
                : batch.left_out > batch.searched
                    ? "badge bad"
                    : "badge warn",
            tip: t("alert.pathTip"),
        },
        "alert-errors": {
            text: t("alert.errors", { n: thousands(logErrors) }),
            cls: logErrors > 0 ? "badge bad" : "badge",
            tip: t("alert.errorsGo"),
        },
    };
    for (const id of ALERT_IDS) {
        const badge = document.getElementById(id);
        const chip = chips[id];
        if (!badge || !chip)
            continue;
        badge.textContent = chip.text;
        badge.className = chip.cls;
        badge.title = chip.tip ?? chip.text;
    }
    alertsStale = false;
}
function updateCost(snapshot) {
    const timing = snapshot.timing;
    document.getElementById("last").textContent = timing ? fmt(timing.tick_ms) : "-";
    document.getElementById("p50").textContent = timing ? fmt(timing.p50_ms) : "-";
    const p99Cell = document.getElementById("p99");
    p99Cell.textContent = timing ? fmt(timing.p99_ms) : "-";
    // The same budget line the chart draws: the tail of the window is over the
    // pacer's interval, so a hundredth of the ticks are already missing it.
    p99Cell.className =
        timing && timing.budget_ms !== null && timing.p99_ms > timing.budget_ms
            ? "value bad"
            : "value";
    const budgetCell = document.getElementById("budget");
    if (timing && timing.budget_utilization !== null) {
        budgetCell.textContent = `${Math.round(timing.budget_utilization * 100)}`;
        budgetCell.className = `value ${budgetClass(timing.budget_utilization)}`;
        budgetCell.title = "";
    }
    else {
        budgetCell.textContent = "—";
        budgetCell.className = "value";
        budgetCell.title = timing ? t("cost.unbounded") : "";
    }
    // Two different clocks: presentation frames vs committed sim ticks. While
    // paused the tick rate is a true 0, not missing data — the hyphen is
    // reserved for "no sample at all".
    document.getElementById("fps").textContent = timing
        ? `${Math.round(timing.fps)}`
        : "-";
    document.getElementById("tickhz").textContent = timing
        ? fmt(timing.tick_hz, 1)
        : "-";
    const network = snapshot.network;
    const backlogCell = document.getElementById("backlog");
    backlogCell.textContent = network ? String(network.backlog_frames) : "-";
    backlogCell.className =
        network && (network.catching_up || network.relay_slowed) ? "value bad" : "value";
    backlogCell.title = !network
        ? ""
        : [
            network.catching_up ? t("cost.catchingUp") : "",
            network.relay_slowed ? t("cost.relaySlowed") : "",
        ]
            .filter(Boolean)
            .join("\n");
    document.getElementById("skipped").textContent = network
        ? String(network.skipped_draws)
        : "-";
}
/** Terrain inspection data from the snapshot's debug block. */
function updateTerrain(debug) {
    const panel = document.getElementById("terrain");
    panel.textContent = "";
    if (!debug) {
        // The synthetic demo streams population but no cursor/selection capture;
        // the real game fills the whole panel.
        panel.append(kv(t("terr.status"), t("terr.noData"), "dim"));
        return;
    }
    panel.append(kv(t("terr.grid"), debug.grid ? `${debug.grid[0]}x${debug.grid[1]}` : t("terr.none")), kv(t("terr.overlay"), debug.active_speed_type), kv(t("terr.vxl"), debug.vxl_sprites === null ? "-" : `${debug.vxl_sprites}`));
    const cursor = debug.cursor_cell;
    panel.append(kv(t("terr.cursor"), cursor ? `(${cursor[0]}, ${cursor[1]})  z=${debug.cursor_elevation}` : t("terr.offMap")), kv(t("terr.pathgrid"), debug.cursor_walkable === null
        ? "-"
        : debug.cursor_walkable
            ? t("terr.walkable")
            : t("terr.blocked"), debug.cursor_walkable === false ? "bad" : debug.cursor_walkable ? "good" : undefined));
    if (debug.land_rows.length > 0) {
        const rows = debug.land_rows
            .map((row) => `${row.speed_type} ${row.cost === 0 ? t("terr.blocked") : `row=${row.cost}%`}`)
            .join("   ");
        panel.append(kv(t("terr.landRows"), rows));
    }
    if (debug.footprint) {
        panel.append(kv(t("terr.footprint"), debug.footprint, "warn"));
    }
    const at = document.createElement("div");
    at.className = "sub";
    at.textContent = t("terr.atCursor", { n: debug.entities_at_cursor.length });
    panel.append(at);
    if (debug.entities_at_cursor.length === 0) {
        panel.append(kv("", t("terr.none"), "dim"));
    }
    for (const entity of debug.entities_at_cursor) {
        panel.append(kv("", describeEntity(entity), "mono"));
    }
    const sel = document.createElement("div");
    sel.className = "sub";
    sel.textContent = t("terr.selected", { n: debug.selected.length });
    panel.append(sel);
    if (debug.selected.length === 0) {
        panel.append(kv("", t("terr.none"), "dim"));
    }
    for (const selected of debug.selected) {
        panel.append(...selectedRows(selected));
    }
}
function describeEntity(entity) {
    return `${entity.type_name}(${entity.category}) [${entity.owner}] hp=${entity.hp}/${entity.max_hp}`;
}
/** One selected entity's rows: identity, path and miner state. */
function selectedRows(selected) {
    const rows = [
        kv("", `${selected.type_name} @ (${selected.cell[0]},${selected.cell[1]}) sub=(${selected.sub[0]},${selected.sub[1]})`, "mono"),
    ];
    if (selected.moving) {
        rows.push(kv(t("sel.path"), t("sel.stepsLeft", { n: selected.path_steps_left, b: String(selected.path_blocked) }), selected.path_blocked ? "warn" : undefined));
        if (selected.goal) {
            rows.push(kv(t("sel.goal"), `(${selected.goal[0]},${selected.goal[1]})`, "mono"));
        }
        for (const step of selected.path_preview) {
            rows.push(kv("", `${step.first ? ">" : " "}[${step.cell[0]},${step.cell[1]}]${step.walkable ? "" : ` ${t("terr.blocked")}`}`, step.walkable ? "mono" : "mono bad"));
        }
    }
    else {
        rows.push(kv(t("sel.path"), t("sel.idle"), "dim"));
    }
    if (selected.miner) {
        const miner = selected.miner;
        rows.push(kv(t("sel.miner"), `${miner.kind} — ${miner.state}`), kv(t("sel.cargo"), `${miner.cargo}/${miner.capacity}`), kv(t("sel.stage"), `${miner.stage} (rate ${miner.rate}) ${t("sel.harvesting")}: ${miner.harvesting}`));
        if (miner.archived_ore) {
            rows.push(kv(t("sel.ore"), `(${miner.archived_ore[0]},${miner.archived_ore[1]})`, "mono"));
        }
        rows.push(kv(t("sel.movement"), `${selected.moving ? t("sel.active") : t("sel.idleWord")} · ${t("sel.teleport")} ${miner.teleport_active ? t("sel.active") : t("sel.idleWord")}`));
    }
    return rows;
}
/** Rule and telemetry strings are text even when they contain markup. */
function renderStatGrid(container, cells) {
    const rows = cells.map(([key, value]) => {
        const row = document.createElement("div");
        const label = document.createElement("span");
        label.className = "k";
        label.textContent = key;
        const text = document.createElement("b");
        text.textContent = value;
        row.append(label, text);
        return row;
    });
    container.replaceChildren(...rows);
}
function renderHouseTags(container, house) {
    const tags = [];
    const tag = (className, label) => {
        const node = document.createElement("span");
        node.className = `tag ${className}`;
        node.textContent = label;
        tags.push(node);
    };
    if (house.is_human)
        tag("human", t("tag.human"));
    else {
        const difficulty = ["easy", "normal", "hard"].includes(house.difficulty)
            ? house.difficulty
            : "normal";
        tag(`ai ${difficulty}`, t(`diff.${difficulty}`));
    }
    if (isPassiveHouse(house))
        tag("passive", t("dp.passive"));
    if (house.defeated)
        tag("dead", t("dp.defeated"));
    container.replaceChildren(...tags);
}
/** A house's side, from the loaded rules' own `[Sides]` key.
 *
 * The numeric index is only a position in that section (retail order is not
 * the test-fixture order), so the engine spelling is authoritative; known
 * names are localised, unknown ones are shown as-is. */
function sideName(house) {
    const known = {
        allied: "side.allied",
        allies: "side.allied",
        gdi: "side.allied",
        soviet: "side.soviet",
        soviets: "side.soviet",
        nod: "side.soviet",
        thirdside: "side.yuri",
        yuri: "side.yuri",
        yuricountry: "side.yuri",
        civilian: "side.civilian",
        civilians: "side.civilian",
        mutant: "side.mutant",
    };
    const raw = house.side_name ?? "";
    const key = known[raw.toLowerCase()];
    if (key)
        return t(key);
    return raw || t("side.unknown", { n: house.side_index });
}
function updatePopulation(snapshot) {
    const population = document.getElementById("population");
    population.textContent = "";
    for (const house of snapshot.houses) {
        const counts = house.counts;
        const total = counts.unit + counts.infantry + counts.aircraft + counts.structure;
        const row = document.createElement("div");
        row.className = "pop-row";
        const segments = [
            [counts.infantry, "#3f8f6f"],
            [counts.unit, "#2f6fb0"],
            [counts.aircraft, "#8a5fc0"],
            [counts.structure, "#b0763a"],
        ];
        const bar = document.createElement("div");
        bar.className = "bar";
        for (const [value, css] of segments) {
            if (value <= 0)
                continue;
            const segment = document.createElement("div");
            segment.className = "seg";
            segment.style.width = `${(value / Math.max(total, 1)) * 100}%`;
            segment.style.background = css;
            bar.append(segment);
        }
        // The dot repeats the battlefield's team colour, so a row and its units
        // read as the same house at a glance. Segments stay category-coloured:
        // they encode composition, which is this panel's whole point.
        const dot = document.createElement("i");
        dot.className = "house-dot";
        const css = house.color
            ? `rgb(${house.color[0]},${house.color[1]},${house.color[2]})`
            : "#6b7a8c";
        dot.style.background = css;
        dot.style.boxShadow = `0 0 8px ${css}`;
        const name = document.createElement("span");
        name.className = "name";
        name.textContent = house.name;
        name.title = house.name;
        const totalCell = document.createElement("span");
        totalCell.className = "total";
        totalCell.textContent = String(total);
        row.append(dot, name, bar, totalCell);
        population.append(row);
    }
}
const PHASE_COLORS = {
    objects: "#2f6fb0",
    tail: "#d94f5c",
    vision: "#4fb8a8",
    logic: "#3f9f5f",
    unmarked: "#9a9a9a",
};
/** Render one pie: inline SVG wedges with in-slice percentages, plus a
 *  legend carrying the millisecond values. */
function drawPie(canvasId, legendId, slices, total) {
    const canvas = document.getElementById(canvasId);
    const legend = document.getElementById(legendId);
    if (!canvas || !legend)
        return;
    canvas.textContent = "";
    legend.textContent = "";
    const size = 132;
    const center = size / 2;
    const radius = size / 2 - 2;
    /** A ring rather than a full disc: the hollow centre carries the headline
     *  number, and a band shows a 6% wedge beside an 80% one far better than two
     *  wedges sharing a point at the middle. */
    const inner = radius * 0.58;
    /** Angular gap between wedges, applied only where the wedge is wide enough to
     *  spare it, so a sliver is never eaten by its own separator. */
    const gap = 1.8;
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", `0 0 ${size} ${size}`);
    /** `scale` shrinks the radius: 1 is the outer arc, `inner / radius` the hole. */
    const polar = (degrees, scale = 1) => {
        const radians = (degrees * Math.PI) / 180;
        const reach = radius * scale;
        return [center + reach * Math.cos(radians), center + reach * Math.sin(radians)];
    };
    let angle = -90;
    let drew = false;
    let dominant = 0;
    for (const slice of slices) {
        if (slice.ms <= 0 || total <= 0)
            continue;
        drew = true;
        const fraction = Math.min(1, slice.ms / total);
        dominant = Math.max(dominant, fraction);
        const sweep = fraction * 360;
        const pad = sweep > gap * 3 ? gap / 2 : 0;
        const a0 = angle + pad;
        const a1 = angle + sweep - pad;
        const arc = a1 - a0 > 180 ? 1 : 0;
        const [ox0, oy0] = polar(a0);
        const [ox1, oy1] = polar(a1);
        const [ix1, iy1] = polar(a1, inner / radius);
        const [ix0, iy0] = polar(a0, inner / radius);
        const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
        path.setAttribute("d", `M ${ox0} ${oy0} A ${radius} ${radius} 0 ${arc} 1 ${ox1} ${oy1}` +
            ` L ${ix1} ${iy1} A ${inner} ${inner} 0 ${arc} 0 ${ix0} ${iy0} Z`);
        path.setAttribute("fill", slice.color);
        path.setAttribute("stroke", "rgba(4, 8, 20, 0.5)");
        path.setAttribute("stroke-width", "0.6");
        const title = document.createElementNS("http://www.w3.org/2000/svg", "title");
        title.textContent = `${t(slice.key)} ${fmt(slice.ms, 2)} ms`;
        path.append(title);
        svg.append(path);
        // Only label wedges wide enough to hold the text: a sliver's label would
        // spill across its neighbours, and the legend already carries the number.
        if (fraction >= 0.05) {
            // The band's own midline, so the text sits inside the wedge it names.
            const [lx, ly] = polar((a0 + a1) / 2, (inner / radius + 1) / 2);
            const label = document.createElementNS("http://www.w3.org/2000/svg", "text");
            label.setAttribute("x", String(lx.toFixed(2)));
            label.setAttribute("y", String(ly.toFixed(2)));
            label.setAttribute("text-anchor", "middle");
            label.setAttribute("dominant-baseline", "central");
            label.setAttribute("font-size", "10.5");
            label.setAttribute("font-weight", "600");
            label.setAttribute("fill", "#ffffff");
            // A dark halo rather than a colour gamble: the wedge palette comes from
            // the engine, so both a pale and a saturated fill must stay readable.
            label.setAttribute("stroke", "rgba(4, 8, 20, 0.6)");
            label.setAttribute("stroke-width", "2.6");
            label.setAttribute("paint-order", "stroke");
            label.setAttribute("pointer-events", "none");
            label.textContent = `${fmt(fraction * 100, 0)}%`;
            svg.append(label);
        }
        angle += sweep;
    }
    if (drew) {
        // The dominant share stays within this pie's sample population. Simulation
        // tick costs and measured render costs are never added or divided together.
        const head = document.createElementNS("http://www.w3.org/2000/svg", "text");
        head.setAttribute("x", String(center));
        head.setAttribute("y", String(center));
        head.setAttribute("text-anchor", "middle");
        head.setAttribute("dominant-baseline", "central");
        head.setAttribute("class", "pie-dominant");
        head.textContent = `${fmt(dominant * 100, 0)}%`;
        svg.append(head);
    }
    // An empty pie would still be a 200px box on the report wall; leave the
    // container empty instead so the panel collapses to its text.
    if (drew)
        canvas.append(svg);
    for (const slice of slices) {
        const row = document.createElement("li");
        const swatch = document.createElement("span");
        swatch.className = "sw";
        swatch.style.background = slice.color;
        swatch.style.color = slice.color;
        const label = document.createElement("span");
        label.className = "lb";
        label.textContent = t(slice.key);
        const value = document.createElement("span");
        value.className = "ms";
        const percent = total > 0 ? (slice.ms / total) * 100 : 0;
        value.textContent = `${fmt(slice.ms, 2)} ms · ${fmt(percent, 1)}%`;
        row.append(swatch, label, value);
        legend.append(row);
    }
}
/** Build each distribution from its own measured population. Render spans do
 *  not include a guessed remainder from FPS, and never share a denominator with
 *  simulation ticks. These distributions also feed both export formats. */
function buildTimingSlices(profile, render) {
    const sim = profile && profile.frames > 0 ? [
        { key: "rep.objects", ms: profile.objects_ms, color: PHASE_COLORS.objects },
        { key: "rep.tail", ms: profile.tail_ms, color: PHASE_COLORS.tail },
        { key: "rep.vision", ms: profile.vision_ms, color: PHASE_COLORS.vision },
        { key: "rep.logic", ms: profile.logic_ms, color: PHASE_COLORS.logic },
    ] : [];
    if (profile && profile.frames > 0 && profile.unmarked_ms > 0) {
        sim.push({ key: "rep.unmarked", ms: profile.unmarked_ms, color: PHASE_COLORS.unmarked });
    }
    const rendered = render && render.frames > 0 ? [
        { key: "rnd.world", ms: render.world_ms, color: "#e08b2a" },
        { key: "rnd.debug", ms: render.debug_ms, color: "#a884ff" },
        { key: "rnd.shroud", ms: render.shroud_ms, color: "#4fb8a8" },
        { key: "rnd.ui", ms: render.ui_ms, color: "#2f6fb0" },
        { key: "rnd.sidebar", ms: render.sidebar_ms, color: "#3f9f5f" },
        { key: "rnd.upload", ms: render.upload_ms, color: "#d94f5c" },
        { key: "rnd.lights", ms: render.lights_ms, color: "#f2d34f" },
        { key: "rnd.effects", ms: render.effects_ms, color: "#e05fb0" },
        { key: "rnd.drawCalls", ms: render.draw_calls_ms, color: "#7fa7d9" },
        { key: "rnd.handoff", ms: render.handoff_ms, color: "#c46a3a" },
        { key: "rnd.other", ms: render.other_ms, color: "#9a9a9a" },
    ] : [];
    return {
        sim,
        render: rendered,
        simTotal: sim.reduce((sum, slice) => sum + slice.ms, 0),
        renderTotal: rendered.reduce((sum, slice) => sum + slice.ms, 0),
    };
}
/** A zero-duration measurement is valid; no samples is unknown. */
function measuredCost(total, samples) {
    return samples > 0 ? `${fmt(total, 2)} ms` : "—";
}
/** Per-subsystem ledger keys, in the engine's `PHASE_KEYS` order (schema v13).
 *  The report table lists them in full; the pies only sum four slices of them. */
const PHASE_KEYS = [
    "commands_ingress",
    "commands_admit",
    "triggers",
    "shroud",
    "lighting",
    "ore_growth",
    "bombs",
    "superweapons",
    "radiation",
    "team_ai",
    "unit_ai",
    "pathfinding",
    "targeting",
    "movement",
    "firing",
    "buildings",
    "bullets",
    "effects",
    "wakes",
    "vision",
    "combat",
    "ion_blasts",
    "crates",
    "production",
    "late_ai",
    "overlays",
    "debug_asserts",
    "anims",
    "score",
    "hash",
];
/** A phase's milliseconds: three decimals while it is under a tenth, so the
 *  small ones do not all collapse into `0.00`. */
function fmtPhase(ms) {
    if (ms <= 0)
        return "—";
    if (ms < 0.01)
        return "<0.01";
    if (ms < 0.1)
        return fmt(ms, 3);
    return fmt(ms, 2);
}
/** Independent simulation and measured-render ledgers. Percentages are only
 *  within their own group; no whole-frame total or inferred idle cost exists. */
function renderPhaseTable(table, profile, render, batch) {
    if (!table)
        return;
    const scroller = table.closest(".table-wrap");
    const scrollTop = scroller?.scrollTop ?? 0;
    const { render: rendered, simTotal, renderTotal } = buildTimingSlices(profile, render);
    const share = (ms, total) => total > 0 ? Math.min(100, (ms / total) * 100) : 0;
    const rowsFor = (rows, total, kind) => rows.map(({ label, ms }) => {
        const percent = share(ms, total);
        const text = ms > 0 && total > 0 ? `${fmt(percent, 1)}%` : "—";
        return `<tr><td class="ph-name">${escapeHtml(label)}</td>` +
            `<td class="ph-bar" style="--share:${percent.toFixed(2)}%"><span class="ph-fill"></span></td>` +
            `<td class="ph-ms"><b>${escapeHtml(fmtPhase(ms))}</b></td>` +
            `<td class="ph-pct">${kind === "sim" ? text : "—"}</td>` +
            `<td class="ph-pct">${kind === "render" ? text : "—"}</td></tr>`;
    }).join("");
    const totalRow = (label, total, kind) => `<tr class="ph-total"><td class="ph-name">${escapeHtml(label)}</td><td class="ph-bar"></td>` +
        `<td class="ph-ms"><b>${escapeHtml(fmtPhase(total))}</b></td>` +
        `<td class="ph-pct">${kind === "sim" && total > 0 ? "100%" : "—"}</td>` +
        `<td class="ph-pct">${kind === "render" && total > 0 ? "100%" : "—"}</td></tr>`;
    const countRow = (label, value) => `<tr><td class="ph-name">${escapeHtml(label)}</td><td class="ph-bar"></td>` +
        `<td class="ph-ms"><b>${escapeHtml(value)}</b></td>` +
        `<td class="ph-pct">—</td><td class="ph-pct">—</td></tr>`;
    let body = "";
    if (profile && profile.frames > 0) {
        body += `<tbody><tr class="ph-group"><td colspan="5">${escapeHtml(t("rep.simTick"))}` +
            ` · ${thousands(profile.frames)} ${escapeHtml(t("rep.frames"))}</td></tr>`;
        const values = profile.phases_ms;
        if (values.length === PHASE_KEYS.length) {
            const rows = PHASE_KEYS.map((key, index) => ({
                label: t(`phase.${key}`), ms: values[index] ?? 0, order: index,
            }));
            rows.push({ label: t("rep.unmarked"), ms: profile.unmarked_ms, order: PHASE_KEYS.length });
            rows.sort((a, b) => a.ms < 0.01 && b.ms < 0.01 ? a.order - b.order : b.ms - a.ms);
            body += rowsFor(rows, simTotal, "sim");
            body += totalRow(t("rep.phaseTotal"), simTotal, "sim");
        }
        else {
            body += `<tr><td colspan="5">phase ledger mismatch: ${values.length} phases on the wire, ` +
                `${PHASE_KEYS.length} expected</td></tr>`;
        }
        body += "</tbody>";
    }
    if (batch && batch.samples > 0) {
        body += `<tbody><tr class="ph-group"><td colspan="5">${escapeHtml(t("rep.pathBatch"))}` +
            ` · ${thousands(batch.samples)} ${escapeHtml(t("rep.pathPasses"))}</td></tr>`;
        body += rowsFor([
            { label: t("rep.pathMean"), ms: batch.mean_ms },
            { label: t("rep.pathPeak"), ms: batch.peak_ms },
        ], simTotal, "sim");
        body += countRow(t("rep.pathSearched"), `${fmt(batch.searched, 0)} / ${fmt(batch.waiting, 0)}`);
        body += countRow(t("rep.pathLeftOut"), fmt(batch.left_out, 0));
        body += countRow(t("rep.pathSteps"), fmt(batch.steps, 0));
        body += "</tbody>";
    }
    if (render && render.frames > 0) {
        body += `<tbody><tr class="ph-group"><td colspan="5">${escapeHtml(t("rep.renderSample"))}` +
            ` · ${thousands(render.frames)} ${escapeHtml(t("rep.renders"))}</td></tr>`;
        body += rowsFor(rendered.map((slice) => ({ label: t(slice.key), ms: slice.ms }))
            .sort((a, b) => b.ms - a.ms), renderTotal, "render");
        body += totalRow(t("rep.renderSample"), renderTotal, "render") + "</tbody>";
    }
    table.innerHTML = body ?
        `<thead><tr><th>${t("th.phase")}</th><th class="ph-bar-col"></th><th>${t("th.ms")}</th>` +
            `<th>${t("th.shareSim")}</th><th>${t("th.shareRender")}</th></tr></thead>${body}` : "";
    if (scroller)
        scroller.scrollTop = scrollTop;
}
const EXPORT_FONT = "'Microsoft YaHei', 'PingFang SC', 'Segoe UI', sans-serif";
/** One design token off `:root`, or the fallback it was introduced with. */
function token(name, fallback) {
    const value = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
    return value || fallback;
}
/** `#rrggbb` at reduced strength — canvas has no `color-mix()` to soften a token. */
function soften(color, alpha) {
    const hex = /^#([\da-f]{2})([\da-f]{2})([\da-f]{2})$/i.exec(color);
    if (!hex)
        return color;
    const [r, g, b] = [1, 2, 3].map((group) => parseInt(hex[group], 16));
    return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}
function exportPalette() {
    return {
        top: token("--bg-hi", "#101d3e"),
        bottom: token("--bg", "#070b18"),
        title: token("--title", "#9fd8ff"),
        strong: token("--strong", "#f0f6ff"),
        ink: token("--text", "#dce7f8"),
        dim: token("--dim", "#8ea6c6"),
        accent: token("--cyan", "#6fb7ff"),
        violet: token("--blue", "#a884ff"),
    };
}
function reportViewOf(point) {
    return {
        tick: point.tick,
        entities_total: point.entities_total,
        map_width: point.map_width,
        map_height: point.map_height,
        timing: point.timing,
        profile: point.profile,
        render: point.render,
        path_batch: point.path_batch,
        houses: point.houses.map((house) => ({
            name: house.name,
            is_human: house.is_human,
            passive: house.passive,
            counts: { structure: house.structures },
            credits: house.credits,
            score: house.score,
        })),
    };
}
/** Read a rendered ledger table's rows. One formatter fills the table, so the
 *  live report and a stored point cannot list different rows. */
function readRows(table) {
    const rows = [];
    table.querySelectorAll("tr").forEach((tr) => {
        if (tr.closest("thead"))
            return;
        const cells = tr.querySelectorAll("td");
        if (cells.length === 0)
            return;
        const barCell = tr.querySelector("td.ph-bar");
        const bar = barCell ? Number.parseFloat(barCell.style.getPropertyValue("--share")) : 0;
        const offset = cells.length === 1 ? 0 : 1;
        rows.push({
            name: (cells[0]?.textContent ?? "").trim(),
            ms: (cells[1 + offset]?.textContent ?? "").trim(),
            sim: (cells[2 + offset]?.textContent ?? "").trim(),
            render: (cells[3 + offset]?.textContent ?? "").trim(),
            bar: Number.isFinite(bar) ? bar : 0,
            group: tr.classList.contains("ph-group"),
            foot: tr.classList.contains("ph-total"),
        });
    });
    return rows;
}
/** The ledger for a view, rendered into a detached table. */
function ledgerRowsFor(view) {
    const table = document.createElement("table");
    renderPhaseTable(table, view.profile, view.render, view.path_batch);
    return readRows(table);
}
function buildPhaseLedgerCanvas() {
    if (!lastSnapshot)
        return null;
    const rows = ledgerRowsFor(lastSnapshot);
    if (rows.length === 0)
        return null;
    const dpr = Math.min(3, Math.max(2, window.devicePixelRatio || 1));
    const width = 900;
    const pad = 22;
    const barX = 300;
    const barW = 240;
    const msRight = 650;
    const simRight = 780;
    const renderRight = width - pad;
    const titleH = 54;
    const headH = 24;
    const rowH = 23;
    const groupH = 30;
    const noteH = 28;
    const height = titleH + headH + rows.reduce((sum, row) => sum + (row.group ? groupH : rowH), 0) + noteH;
    const canvas = document.createElement("canvas");
    canvas.width = Math.round(width * dpr);
    canvas.height = Math.round(height * dpr);
    const ctx = canvas.getContext("2d");
    if (!ctx)
        return null;
    ctx.scale(dpr, dpr);
    ctx.textBaseline = "middle";
    const pal = exportPalette();
    const background = ctx.createLinearGradient(0, 0, 0, height);
    background.addColorStop(0, pal.top);
    background.addColorStop(1, pal.bottom);
    ctx.fillStyle = background;
    ctx.fillRect(0, 0, width, height);
    const rule = (y, color, weight = 1) => {
        ctx.strokeStyle = color;
        ctx.lineWidth = weight;
        ctx.beginPath();
        ctx.moveTo(pad, y);
        ctx.lineTo(width - pad, y);
        ctx.stroke();
    };
    // Title block: what this is, and which tick it was measured on.
    ctx.textAlign = "left";
    ctx.fillStyle = pal.title;
    ctx.font = `600 15px ${EXPORT_FONT}`;
    ctx.fillText(t("rep.phases"), pad, 24);
    ctx.fillStyle = pal.dim;
    ctx.font = `11.5px ${EXPORT_FONT}`;
    ctx.fillText(`${t("rep.tickNow")} ${thousands(lastSnapshot?.tick ?? 0)} · ${t("rep.phaseHint")}`, pad, 43);
    let y = titleH;
    ctx.fillStyle = pal.dim;
    ctx.font = `600 10px ${EXPORT_FONT}`;
    ctx.textAlign = "left";
    ctx.fillText(t("th.phase"), pad, y + headH / 2);
    ctx.textAlign = "right";
    ctx.fillText(t("th.ms").toUpperCase(), msRight, y + headH / 2);
    ctx.fillText(t("th.shareSim").toUpperCase(), simRight, y + headH / 2);
    ctx.fillText(t("th.shareRender").toUpperCase(), renderRight, y + headH / 2);
    y += headH;
    rule(y, soften(pal.accent, 0.34));
    for (const row of rows) {
        const h = row.group ? groupH : rowH;
        const mid = y + h / 2;
        if (row.group) {
            // Group header: a rule above and the label sitting on the lower edge.
            rule(y, soften(pal.accent, 0.24));
            ctx.textAlign = "left";
            ctx.fillStyle = pal.dim;
            ctx.font = `600 11px ${EXPORT_FONT}`;
            ctx.fillText(row.name, pad, y + groupH - 8);
            y += h;
            continue;
        }
        // No minimum width: a phase at 0.01 % should leave no bar rather than a
        // row of identical 2 px stubs. The fill matches `.ph-fill` in the wall.
        const barWidth = (row.bar / 100) * barW;
        if (barWidth >= 1) {
            const barPaint = ctx.createLinearGradient(barX, 0, barX + barW, 0);
            barPaint.addColorStop(0, soften(pal.accent, 0.5));
            barPaint.addColorStop(1, soften(pal.violet, 0.22));
            ctx.fillStyle = barPaint;
            if (typeof ctx.roundRect === "function") {
                ctx.beginPath();
                ctx.roundRect(barX, y + 4, barWidth, h - 8, 3);
                ctx.fill();
            }
            else {
                ctx.fillRect(barX, y + 4, barWidth, h - 8);
            }
        }
        ctx.textAlign = "left";
        ctx.font = `${row.foot ? "600 " : ""}12px ${EXPORT_FONT}`;
        ctx.fillStyle = row.foot ? pal.strong : pal.ink;
        ctx.fillText(row.name, pad, mid);
        ctx.textAlign = "right";
        ctx.fillStyle = row.foot ? pal.strong : pal.ink;
        ctx.fillText(row.ms, msRight, mid);
        ctx.fillStyle = pal.dim;
        ctx.fillText(row.sim, simRight, mid);
        ctx.fillText(row.render, renderRight, mid);
        rule(y + h, soften(pal.accent, row.foot ? 0.28 : 0.09));
        y += h;
    }
    ctx.textAlign = "left";
    ctx.font = `11px ${EXPORT_FONT}`;
    ctx.fillStyle = soften(pal.dim, 0.8);
    ctx.fillText(`VERA20k · schema v${SCHEMA_VERSION} · ${new Date().toLocaleString()}`, pad, y + noteH / 2 + 2);
    return canvas;
}
/** The PNG behind the preview, kept so copy and save act on exactly the bytes
 *  the user is looking at. */
let shotBlob = null;
let shotUrl = null;
let shotTick = 0;
function fitCanvasText(ctx, text, width) {
    if (ctx.measureText(text).width <= width)
        return text;
    const characters = Array.from(text);
    while (characters.length && ctx.measureText(characters.join("") + "…").width > width) {
        characters.pop();
    }
    return characters.join("") + "…";
}
/** Build the ledger and show it in the preview dialog. Nothing is downloaded
 *  until the user asks — the table is taller than its panel, so seeing the
 *  whole thing is the point. */
/** One pie wedge as an SVG path — the same geometry the canvas pie uses. */
function pieWedge(cx, cy, r, start, sweep) {
    const at = (deg) => {
        const rad = (deg * Math.PI) / 180;
        return [cx + r * Math.cos(rad), cy + r * Math.sin(rad)];
    };
    const [x0, y0] = at(start);
    const [x1, y1] = at(start + sweep);
    if (sweep >= 360) {
        const [oppositeX, oppositeY] = at(start + 180);
        return `M ${cx} ${cy} L ${x0} ${y0} A ${r} ${r} 0 0 1 ${oppositeX} ${oppositeY}` +
            ` A ${r} ${r} 0 0 1 ${x0} ${y0} Z`;
    }
    return (`M ${cx} ${cy} L ${x0.toFixed(2)} ${y0.toFixed(2)} ` +
        `A ${r} ${r} 0 ${sweep > 180 ? 1 : 0} 1 ${x1.toFixed(2)} ${y1.toFixed(2)} Z`);
}
/** The report's own palette: light, for pasting into a document or an issue. */
const REPORT_INK = "#1d2733";
const REPORT_DIM = "#5b6b7d";
const REPORT_RULE = "#e2e8f0";
/**
 * The whole report as one image: header facts, both pies, the phase ledger and
 * the participants.
 *
 * Light theme on purpose — this is a document to paste into an issue, not a
 * screenshot of the dashboard. The live panel keeps its dark styling.
 */
function buildReportCanvas(view) {
    const snapshot = view;
    const profile = snapshot?.profile ?? null;
    const render = snapshot?.render ?? null;
    if (!snapshot || !(profile?.frames || render?.frames))
        return null;
    const { sim: simSlices, render: renderSlices, simTotal, renderTotal } = buildTimingSlices(profile, render);
    const ledger = ledgerRowsFor(snapshot);
    const parties = snapshot.houses.filter((house) => !house.passive);
    const width = 1000;
    const pad = 34;
    const headerH = 142;
    const pieH = 280;
    const tableHeadH = 28;
    const rowH = 23;
    const groupH = 30;
    const ledgerH = ledger.reduce((sum, row) => sum + (row.group ? groupH : rowH), 0);
    const partiesH = parties.length === 0 ? 0 : 48 + parties.length * 26;
    // Leaves room between the last participant row and the colophon.
    const footerH = 52;
    const height = headerH + pieH + tableHeadH + ledgerH + 26 + partiesH + footerH;
    const dpr = Math.min(3, Math.max(2, window.devicePixelRatio || 1));
    const canvas = document.createElement("canvas");
    canvas.width = Math.round(width * dpr);
    canvas.height = Math.round(height * dpr);
    const ctx = canvas.getContext("2d");
    if (!ctx)
        return null;
    ctx.scale(dpr, dpr);
    ctx.textBaseline = "middle";
    ctx.textAlign = "left";
    ctx.fillStyle = "#f7f9fc";
    ctx.fillRect(0, 0, width, height);
    const rule = (y, color = REPORT_RULE, weight = 1) => {
        ctx.strokeStyle = color;
        ctx.lineWidth = weight;
        ctx.beginPath();
        ctx.moveTo(pad, y);
        ctx.lineTo(width - pad, y);
        ctx.stroke();
    };
    // ---------------------------------------------------------------- header
    ctx.fillStyle = REPORT_INK;
    ctx.font = `700 22px ${EXPORT_FONT}`;
    ctx.fillText(t("rep.title"), pad, 40);
    ctx.fillStyle = REPORT_DIM;
    ctx.font = `12.5px ${EXPORT_FONT}`;
    const tickHz = snapshot.timing?.tick_hz ?? 0;
    ctx.fillText(`tick ${thousands(snapshot.tick)} · ` +
        `${t("rep.fps")} ${fmt(snapshot.timing?.fps ?? 0, 0)} fps · ${fmt(tickHz, 1)} tick/s · ` +
        `${t("hdr.map")} ${snapshot.map_width}x${snapshot.map_height}`, pad, 68);
    ctx.fillText(`${t("rep.sim")} ${measuredCost(profile?.mean_frame_ms ?? 0, profile?.frames ?? 0)} · ` +
        `${t("rep.peak")} ${measuredCost(profile?.peak_frame_ms ?? 0, profile?.frames ?? 0)}`, pad, 88);
    ctx.font = `10px ${EXPORT_FONT}`;
    ctx.fillText(t("rep.note"), pad, 110, width - pad * 2);
    rule(headerH - 14);
    // ------------------------------------------------------------------ pies
    const radius = 88;
    const paintPie = (cx, cy, slices, total, caption, samples, countLabel) => {
        ctx.textAlign = "left";
        ctx.fillStyle = REPORT_DIM;
        ctx.font = `600 12px ${EXPORT_FONT}`;
        ctx.fillText(`${caption}  ${measuredCost(total, samples)}`, cx - radius, cy - radius - 24);
        ctx.font = `10.5px ${EXPORT_FONT}`;
        ctx.fillText(`${thousands(samples)} ${countLabel}`, cx - radius, cy - radius - 8);
        let angle = -90;
        for (const slice of slices) {
            if (slice.ms <= 0 || total <= 0)
                continue;
            const sweep = Math.min(360, (slice.ms / total) * 360);
            ctx.beginPath();
            ctx.moveTo(cx, cy);
            ctx.arc(cx, cy, radius, (angle * Math.PI) / 180, ((angle + sweep) * Math.PI) / 180);
            ctx.closePath();
            ctx.fillStyle = slice.color;
            ctx.fill();
            ctx.strokeStyle = "#ffffff";
            ctx.lineWidth = 1.5;
            ctx.stroke();
            if (sweep >= 20) {
                const mid = ((angle + sweep / 2) * Math.PI) / 180;
                ctx.fillStyle = "#ffffff";
                ctx.font = `600 10.5px ${EXPORT_FONT}`;
                ctx.textAlign = "center";
                ctx.fillText(`${fmt((slice.ms / total) * 100, 0)}%`, cx + radius * 0.62 * Math.cos(mid), cy + radius * 0.62 * Math.sin(mid));
            }
            angle += sweep;
        }
        // Legend beside the pie, in the same order the wedges were drawn.
        let ly = cy - radius + 6;
        ctx.textAlign = "left";
        for (const slice of slices) {
            ctx.fillStyle = slice.color;
            ctx.fillRect(cx + radius + 22, ly - 4, 9, 9);
            ctx.fillStyle = "#3d4f63";
            ctx.font = `11px ${EXPORT_FONT}`;
            ctx.fillText(`${t(slice.key)}  ${fmt(slice.ms, 2)} ms · ${fmt(total > 0 ? (slice.ms / total) * 100 : 0, 1)}%`, cx + radius + 37, ly);
            ly += 17;
        }
    };
    const pieTop = headerH + 46;
    paintPie(pad + radius + 4, pieTop + radius, renderSlices, renderTotal, t("rep.renderSample"), render?.frames ?? 0, t("rep.renders"));
    paintPie(width / 2 + radius + 40, pieTop + radius, simSlices, simTotal, t("rep.simTick"), profile?.frames ?? 0, t("rep.frames"));
    // ---------------------------------------------------------------- ledger
    let y = headerH + pieH;
    ctx.fillStyle = REPORT_INK;
    ctx.font = `600 14px ${EXPORT_FONT}`;
    ctx.fillText(t("rep.phases"), pad, y + 8);
    y += 22;
    const nameX = pad;
    const barX = 330;
    const barW = 250;
    const msRight = 690;
    const simRight = 820;
    const renderRight = width - pad;
    ctx.fillStyle = "#6b7b8d";
    ctx.font = `600 10.5px ${EXPORT_FONT}`;
    ctx.textAlign = "left";
    ctx.fillText(t("th.phase"), nameX, y + 10);
    ctx.textAlign = "right";
    ctx.fillText(t("th.ms").toUpperCase(), msRight, y + 10);
    ctx.fillText(t("th.shareSim"), simRight, y + 10);
    ctx.fillText(t("th.shareRender"), renderRight, y + 10);
    y += tableHeadH;
    rule(y, "#cbd5e1");
    for (const row of ledger) {
        const h = row.group ? groupH : rowH;
        const mid = y + h / 2;
        if (row.group) {
            rule(y, "#d8e0ea");
            ctx.textAlign = "left";
            ctx.fillStyle = "#4a5b6e";
            ctx.font = `600 11.5px ${EXPORT_FONT}`;
            ctx.fillText(row.name, nameX, y + groupH - 8);
            y += h;
            continue;
        }
        const barWidth = (row.bar / 100) * barW;
        if (barWidth >= 1) {
            ctx.fillStyle = "rgba(47, 111, 176, 0.18)";
            ctx.fillRect(barX, y + 4, barWidth, h - 8);
        }
        ctx.textAlign = "left";
        ctx.font = `${row.foot ? "600 " : ""}11.5px ${EXPORT_FONT}`;
        ctx.fillStyle = row.foot ? REPORT_INK : "#2f3f52";
        ctx.fillText(row.name, nameX, mid);
        ctx.textAlign = "right";
        ctx.fillText(row.ms, msRight, mid);
        ctx.fillStyle = REPORT_DIM;
        ctx.fillText(row.sim, simRight, mid);
        ctx.fillText(row.render, renderRight, mid);
        rule(y + h, row.foot ? "#cbd5e1" : "#edf1f6");
        y += h;
    }
    // ------------------------------------------------------------ participants
    y += 26;
    if (parties.length > 0) {
        ctx.textAlign = "left";
        ctx.fillStyle = REPORT_INK;
        ctx.font = `600 14px ${EXPORT_FONT}`;
        ctx.fillText(t("rep.houses"), pad, y);
        y += 24;
        ctx.fillStyle = "#6b7b8d";
        ctx.font = `600 10.5px ${EXPORT_FONT}`;
        ctx.fillText(t("th.house"), nameX, y);
        ctx.fillText(t("rep.kind"), 330, y);
        ctx.textAlign = "right";
        ctx.fillText(t("rep.buildings"), 640, y);
        ctx.fillText(t("rep.credits"), 800, y);
        ctx.fillText(t("rep.score"), renderRight, y);
        y += 16;
        rule(y, "#cbd5e1");
        y += 8;
        for (const house of parties) {
            ctx.textAlign = "left";
            ctx.fillStyle = "#2f3f52";
            ctx.font = `11.5px ${EXPORT_FONT}`;
            ctx.fillText(fitCanvasText(ctx, house.name, 306 - nameX), nameX, y + 8);
            ctx.fillText(house.is_human ? t("tag.human") : t("tag.ai"), 330, y + 8);
            ctx.textAlign = "right";
            ctx.fillText(fmt(house.counts.structure, 0), 640, y + 8);
            ctx.fillStyle = REPORT_DIM;
            ctx.fillText(fmt(house.credits, 0), 800, y + 8);
            ctx.fillText(fmt(house.score, 0), renderRight, y + 8);
            y += 26;
        }
    }
    // ---------------------------------------------------------------- footer
    ctx.textAlign = "left";
    ctx.font = `10.5px ${EXPORT_FONT}`;
    ctx.fillStyle = "#8b9aab";
    ctx.fillText(`VERA20k · schema v${SCHEMA_VERSION} · ${new Date().toLocaleString()}`, pad, height - 18);
    return canvas;
}
/**
 * The same report as a self-contained HTML file: inline SVG pies, no scripts,
 * no network — it opens years later and can be attached to a bug report.
 */
function buildReportHtml(view) {
    const profile = view?.profile ?? null;
    const render = view?.render ?? null;
    if (!view || !(profile?.frames || render?.frames))
        return null;
    const { sim: simSlices, render: renderSlices, simTotal, renderTotal } = buildTimingSlices(profile, render);
    const ledger = ledgerRowsFor(view);
    const parties = view.houses.filter((house) => !house.passive);
    const tickHz = view.timing?.tick_hz ?? 0;
    const pie = (slices, total, caption, samples, countLabel) => {
        const radius = 88;
        const size = 180;
        let angle = -90;
        const wedges = slices
            .filter((slice) => slice.ms > 0 && total > 0)
            .map((slice) => {
            const sweep = Math.min(360, (slice.ms / total) * 360);
            const path = pieWedge(size / 2, size / 2, radius, angle, sweep);
            angle += sweep;
            return `<path d="${path}" fill="${slice.color}" stroke="#fff" stroke-width="1.5"/>`;
        })
            .join("");
        const legend = slices
            .map((slice) => `<li><span class="sw" style="background:${slice.color}"></span>` +
            `<span class="lb">${escapeHtml(t(slice.key))}</span>` +
            `<span class="ms">${fmt(slice.ms, 2)} ms · ` +
            `${fmt(total > 0 ? (slice.ms / total) * 100 : 0, 1)}%</span></li>`)
            .join("");
        return (`<figure class="pie"><figcaption>${escapeHtml(caption)} <b>${measuredCost(total, samples)}</b>` +
            ` · ${thousands(samples)} ${escapeHtml(countLabel)}</figcaption>` +
            `<div class="body"><svg viewBox="0 0 ${size} ${size}" width="${size}" height="${size}">${wedges}</svg>` +
            `<ul>${legend}</ul></div></figure>`);
    };
    const rows = ledger
        .map((row) => row.group
        ? `<tr class="group"><td colspan="4">${escapeHtml(row.name)}</td></tr>`
        : `<tr class="${row.foot ? "foot" : ""}"><td>${escapeHtml(row.name)}</td>` +
            `<td class="n">${escapeHtml(row.ms)}</td><td class="n">${escapeHtml(row.sim)}</td>` +
            `<td class="n">${escapeHtml(row.render)}</td></tr>`)
        .join("");
    const partyRows = parties
        .map((house) => `<tr><td>${escapeHtml(house.name)}</td>` +
        `<td>${house.is_human ? t("tag.human") : t("tag.ai")}</td>` +
        `<td class="n">${fmt(house.counts.structure, 0)}</td>` +
        `<td class="n">${fmt(house.credits, 0)}</td>` +
        `<td class="n">${fmt(house.score, 0)}</td></tr>`)
        .join("");
    return `<!doctype html>
<html lang="${escapeHtml(document.documentElement.lang || "en")}">
<head><meta charset="utf-8"><title>${escapeHtml(t("rep.title"))} · tick ${thousands(view.tick)}</title>
<style>
*{box-sizing:border-box;margin:0}
body{font:14px/1.5 -apple-system,'Segoe UI','PingFang SC','Microsoft YaHei',sans-serif;color:#1d2733;background:#f7f9fc;padding:28px 32px}
h1{font-size:24px;font-weight:700}
h2{font-size:14px;font-weight:600;color:#4a5b6e;margin:26px 0 10px}
.sub{color:#5b6b7d;font-size:13px;margin-top:6px}
.pies{display:flex;gap:34px;flex-wrap:wrap;align-items:flex-start}
figure.pie{flex:1 1 430px;min-width:0;background:#fff;border:1px solid #e2e8f0;border-radius:8px;padding:18px 20px;box-shadow:0 1px 3px rgba(16,24,40,.06)}
figcaption{font-size:13px;color:#4a5b6e;margin-bottom:10px}
.body{display:flex;align-items:center;gap:22px}
ul{list-style:none}
li{display:flex;align-items:center;gap:8px;margin:5px 0;font-size:12.5px}
.sw{width:10px;height:10px;border-radius:2px;flex:none}
.lb{min-width:118px}
.ms{color:#5b6b7d;font-variant-numeric:tabular-nums}
table{border-collapse:collapse;font-variant-numeric:tabular-nums;width:100%}
th,td{text-align:left;padding:4px 22px 4px 0;border-bottom:1px solid #e8edf3;font-size:13px}
th{color:#6b7b8d;font-weight:600;font-size:12px}
th.n,td.n{text-align:right;padding-right:0}
.houses{table-layout:fixed}
.houses th:first-child{width:40%}
.houses td:first-child{overflow-wrap:anywhere}
tr.group td{color:#4a5b6e;font-weight:600;padding-top:14px}
tr.foot td{font-weight:600;color:#1d2733;border-bottom:none}
.note{margin-top:22px;color:#7b8b9d;font-size:12px}
</style></head>
<body>
<h1>${escapeHtml(t("rep.title"))}</h1>
<div class="sub">tick ${thousands(view.tick)} · ${t("rep.fps")} ${fmt(view.timing?.fps ?? 0, 0)} fps · ${fmt(tickHz, 1)} tick/s · ${t("hdr.map")} ${fmt(view.map_width, 0)}x${fmt(view.map_height, 0)}<br>
${t("rep.sim")} ${measuredCost(profile?.mean_frame_ms ?? 0, profile?.frames ?? 0)} · ${t("rep.peak")} ${measuredCost(profile?.peak_frame_ms ?? 0, profile?.frames ?? 0)}</div>
<p class="note">${escapeHtml(t("rep.note"))}</p>
<div class="pies">${pie(renderSlices, renderTotal, t("rep.renderSample"), render?.frames ?? 0, t("rep.renders"))}${pie(simSlices, simTotal, t("rep.simTick"), profile?.frames ?? 0, t("rep.frames"))}</div>
<h2>${escapeHtml(t("rep.phases"))}</h2>
<table><thead><tr><th>${escapeHtml(t("th.phase"))}</th><th class="n">${escapeHtml(t("th.ms").toUpperCase())}</th><th class="n">${escapeHtml(t("th.shareSim"))}</th><th class="n">${escapeHtml(t("th.shareRender"))}</th></tr></thead><tbody>${rows}</tbody></table>
${parties.length > 0 ? `<h2>${escapeHtml(t("rep.houses"))}</h2><table class="houses"><thead><tr><th>${escapeHtml(t("th.house"))}</th><th>${escapeHtml(t("rep.kind"))}</th><th class="n">${escapeHtml(t("rep.buildings"))}</th><th class="n">${escapeHtml(t("rep.credits"))}</th><th class="n">${escapeHtml(t("rep.score"))}</th></tr></thead><tbody>${partyRows}</tbody></table>` : ""}
<p class="note">VERA20k · schema v${SCHEMA_VERSION} · ${new Date().toLocaleString()}</p>
</body></html>`;
}
function openShotPreview(kind = "ledger", view = lastSnapshot) {
    const tick = view?.tick ?? 0;
    const canvas = kind === "report" ? buildReportCanvas(view) : buildPhaseLedgerCanvas();
    if (!canvas)
        return;
    // The report can also be saved as HTML; the ledger snapshot cannot.
    shotHtml = kind === "report" ? buildReportHtml(view) : null;
    canvas.toBlob((blob) => {
        if (!blob)
            return;
        if (shotUrl)
            URL.revokeObjectURL(shotUrl);
        shotBlob = blob;
        shotTick = tick;
        shotUrl = URL.createObjectURL(blob);
        const image = document.getElementById("shot-img");
        if (image)
            image.src = shotUrl;
        const title = document.getElementById("shot-title");
        if (title)
            title.textContent = t(kind === "report" ? "rep.reportShot" : "rep.shotTitle");
        const htmlButton = document.getElementById("shot-html");
        if (htmlButton)
            htmlButton.hidden = shotHtml === null;
        const modal = document.getElementById("shot-modal");
        if (modal)
            modal.hidden = false;
        shotNote("", "ok");
    }, "image/png");
}
function closeShot() {
    const modal = document.getElementById("shot-modal");
    if (modal)
        modal.hidden = true;
    const image = document.getElementById("shot-img");
    if (image)
        image.removeAttribute("src");
    if (shotUrl) {
        URL.revokeObjectURL(shotUrl);
        shotUrl = null;
    }
    shotBlob = null;
    shotHtml = null;
}
function shotNote(text, tone) {
    const note = document.getElementById("shot-note");
    if (!note)
        return;
    note.textContent = text;
    note.style.color = tone === "bad" ? "var(--amber)" : "var(--green)";
}
/** Put the image on the clipboard. Needs a secure context; 127.0.0.1 has one. */
async function copyShot() {
    if (!shotBlob)
        return;
    try {
        await navigator.clipboard.write([new ClipboardItem({ "image/png": shotBlob })]);
        shotNote(t("rep.copied"), "ok");
    }
    catch {
        // A denied clipboard is not fatal: the download path still works.
        shotNote(t("rep.copyFailed"), "bad");
    }
}
function saveShot() {
    if (!shotUrl)
        return;
    const link = document.createElement("a");
    link.href = shotUrl;
    link.download = `phase-ledger-tick${shotTick}.png`;
    link.click();
}
/** Save the report as a self-contained HTML file, built in this tab. */
function saveReportHtml() {
    if (!shotHtml)
        return;
    const blob = new Blob([shotHtml], { type: "text/html;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = `vera20k-report-tick${shotTick}.html`;
    link.click();
    URL.revokeObjectURL(url);
}
/** The HTML behind a report preview, when the preview is a report. */
let shotHtml = null;
function updateFrameProfile(profile, render) {
    const summary = document.getElementById("frame-summary");
    if (!summary)
        return;
    const { sim, render: rendered, simTotal, renderTotal } = buildTimingSlices(profile, render);
    drawPie("pie-frame", "pie-frame-legend", rendered, renderTotal);
    drawPie("pie-sim", "pie-sim-legend", sim, simTotal);
    document.getElementById("pie-frame-total").textContent = measuredCost(renderTotal, render?.frames ?? 0);
    document.getElementById("pie-sim-total").textContent = measuredCost(simTotal, profile?.frames ?? 0);
    const rows = [
        [t("rep.sim"), measuredCost(profile?.mean_frame_ms ?? 0, profile?.frames ?? 0)],
        [t("rep.peak"), measuredCost(profile?.peak_frame_ms ?? 0, profile?.frames ?? 0)],
        [t("rep.frames"), thousands(profile?.frames ?? 0)],
        [t("rep.renderSample"), measuredCost(renderTotal, render?.frames ?? 0)],
        [t("rep.renders"), thousands(render?.frames ?? 0)],
    ];
    summary.innerHTML = rows
        .map(([key, value]) => `<div class='row'><span>${key}</span><b>${value}</b></div>`)
        .join("");
}
// ---------------------------------------------------- process page (帧耗时 panel, page 2)
/**
 * Host resources: CPU share of the whole machine, resident and peak working
 * set, live thread count, and the adapter plus this process's own resident
 * atlas textures. Hardware GPU utilization is deliberately not claimed here —
 * it needs vendor driver counters this build does not read.
 */
function updateProcess(process) {
    const value = (id, text, cls = "proc-value") => {
        const cell = document.getElementById(id);
        if (!cell)
            return;
        cell.textContent = text;
        cell.className = cls;
    };
    const meter = (id, fraction, hot) => {
        const bar = document.getElementById(id);
        if (!bar)
            return;
        bar.style.width = `${Math.min(100, Math.max(0, fraction * 100))}%`;
        bar.classList.toggle("hot", hot);
    };
    if (!process) {
        for (const id of [
            "proc-cpu",
            "proc-mem",
            "proc-threads",
            "proc-gpu",
            "proc-cores",
            "proc-peak",
            "proc-texture",
        ]) {
            value(id, "-");
        }
        meter("proc-cpu-bar", 0, false);
        meter("proc-mem-bar", 0, false);
        return;
    }
    // 80% of the machine is the interesting line: below it the host has slack,
    // above it the pacer is competing with everything else on the box.
    const cpuHot = process.cpu_percent >= 80;
    value("proc-cpu", `${fmt(process.cpu_percent, 1)}%`, `proc-value${cpuHot ? " hot" : ""}`);
    meter("proc-cpu-bar", process.cpu_percent / 100, cpuHot);
    value("proc-cores", `${process.cpu_cores} ${t("proc.cores")}`, "proc-sub");
    const memHot = process.peak_working_set_mb > 0 && process.working_set_mb >= process.peak_working_set_mb * 0.9;
    value("proc-mem", `${fmt(process.working_set_mb, 0)} MB`, `proc-value${memHot ? " hot" : ""}`);
    meter("proc-mem-bar", process.peak_working_set_mb > 0
        ? process.working_set_mb / process.peak_working_set_mb
        : 0, memHot);
    value("proc-peak", `${t("proc.peak")} ${fmt(process.peak_working_set_mb, 0)} MB`, "proc-sub");
    value("proc-threads", `${process.threads}`);
    value("proc-gpu", process.gpu_adapter ?? "-", "proc-value small");
    value("proc-texture", `${t("proc.texture")} ${fmt(process.gpu_texture_mb, 0)} MB`, "proc-sub");
}
/** Two panels paginate: the cost column switches between tick cost and host
 *  resources, the measured-cost panel between renders and simulation ticks. Each
 *  panel carries its own `data-page`, so switching one never hides the other's
 *  content. A hidden page's canvas has zero size, so returning to the cost
 *  chart redraws it; the pies are inline SVG and need no redraw. */
function setupPager() {
    for (const panel of document.querySelectorAll(".panel[data-page]")) {
        for (const tab of panel.querySelectorAll(".pager-tab")) {
            tab.addEventListener("click", () => {
                const page = tab.dataset.page;
                if (!page)
                    return;
                panel.dataset.page = page;
                for (const sibling of panel.querySelectorAll(".pager-tab")) {
                    sibling.classList.toggle("on", sibling === tab);
                }
                if (panel.id === "cost" && page === "cost" && lastSnapshot) {
                    drawChart(lastSnapshot.timing);
                }
            });
        }
    }
}
// ------------------------------------------------------- detail wall (副屏)
/**
 * The player-detail view: economy over time, live cash, spend, score, base,
 * force composition and the unit-type roster — one card per house. It reads
 * the same snapshots as the wall; its per-house history accumulates even while
 * the wall view is showing, so switching over shows a continuous chart.
 */
/** Samples retained per house for the sparkline and the economy chart. */
const DETAIL_HISTORY = 240;
/** Per-house sampled series, keyed by house name (stable across a match). */
const houseHistories = new Map();
/** Cached card element handles, rebuilt only when the house set changes. */
let detailCardKeys = [];
/** Which wall is showing; the header tabs drive it. */
let currentView = "wall";
/** Category colours, shared with the main wall's composition bars. */
const DETAIL_CATEGORY_COLOR = {
    Infantry: "#3f8f6f",
    Unit: "#2f6fb0",
    Aircraft: "#8a5fc0",
    Structure: "#b0763a",
};
const DETAIL_ORPHAN_COLOR = "#6b7a8c";
function houseCss(house) {
    return house.color
        ? `rgb(${house.color[0]},${house.color[1]},${house.color[2]})`
        : DETAIL_ORPHAN_COLOR;
}
/** A house that never fights: Neutral / Special (MultiplayPassive in rules). */
function isPassiveHouse(house) {
    return house.passive;
}
function detailTotal(counts) {
    return counts.unit + counts.infantry + counts.aircraft + counts.structure;
}
function detailCategoryKey(category) {
    switch (category) {
        case "Infantry":
            return "cat.infantry";
        case "Unit":
            return "cat.vehicles";
        case "Aircraft":
            return "cat.aircraft";
        default:
            return "cat.structures";
    }
}
/** Push one sample per house; drop series whose house left the match. */
function sampleHouseEconomy(snapshot) {
    const live = new Set();
    for (const house of snapshot.houses) {
        live.add(house.name);
        let history = houseHistories.get(house.name);
        if (!history) {
            history = { credits: [] };
            houseHistories.set(house.name, history);
        }
        history.credits.push(house.credits);
        if (history.credits.length > DETAIL_HISTORY)
            history.credits.shift();
    }
    for (const name of [...houseHistories.keys()]) {
        if (!live.has(name))
            houseHistories.delete(name);
    }
}
function fitDetailCanvas(canvas) {
    const ratio = window.devicePixelRatio || 1;
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    if (width === 0 || height === 0)
        return null;
    if (canvas.width !== Math.round(width * ratio) || canvas.height !== Math.round(height * ratio)) {
        canvas.width = Math.round(width * ratio);
        canvas.height = Math.round(height * ratio);
    }
    const ctx = canvas.getContext("2d");
    if (!ctx)
        return null;
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    ctx.clearRect(0, 0, width, height);
    return ctx;
}
/** Multi-line credits chart: one coloured trace per fighting house. */
function drawEconomyChart(snapshot) {
    const canvas = document.getElementById("economy");
    if (!canvas)
        return;
    const ctx = fitDetailCanvas(canvas);
    if (!ctx)
        return; // hidden view: zero-sized, redrawn on activation
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    const series = snapshot.houses
        .filter((house) => !isPassiveHouse(house))
        .map((house) => ({ house, values: houseHistories.get(house.name)?.credits ?? [] }))
        .filter((entry) => entry.values.length > 0);
    const peak = Math.max(1, ...series.flatMap((entry) => entry.values));
    ctx.strokeStyle = "rgba(0, 190, 255, 0.10)";
    ctx.lineWidth = 1;
    for (let band = 0; band <= 4; band++) {
        const y = 6 + (band / 4) * (height - 18);
        ctx.beginPath();
        ctx.moveTo(0, y);
        ctx.lineTo(width, y);
        ctx.stroke();
    }
    const span = DETAIL_HISTORY - 1;
    for (const { house, values } of series) {
        const color = houseCss(house);
        ctx.save();
        ctx.strokeStyle = color;
        ctx.lineWidth = 1.8;
        ctx.shadowColor = color;
        ctx.shadowBlur = 8;
        ctx.beginPath();
        values.forEach((value, index) => {
            // Newest sample sits at the right edge; a short series grows leftward.
            const x = width - ((values.length - 1 - index) / span) * width;
            const y = 6 + (1 - value / peak) * (height - 18);
            if (index === 0)
                ctx.moveTo(x, y);
            else
                ctx.lineTo(x, y);
        });
        ctx.stroke();
        ctx.restore();
    }
    ctx.fillStyle = "rgba(160, 210, 235, 0.75)";
    ctx.font = "10px monospace";
    ctx.fillText(fmt(peak), 4, 12);
    ctx.fillText("0", 4, height - 6);
    const legend = document.getElementById("economy-legend");
    if (legend) {
        legend.textContent = "";
        for (const { house } of series) {
            const item = document.createElement("span");
            const dot = document.createElement("i");
            dot.style.background = houseCss(house);
            item.append(dot, document.createTextNode(house.name));
            legend.append(item);
        }
    }
}
function drawSparkline(canvas, values, color) {
    const ctx = fitDetailCanvas(canvas);
    if (!ctx || values.length === 0)
        return;
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    const peak = Math.max(1, ...values);
    ctx.save();
    ctx.strokeStyle = color;
    ctx.lineWidth = 1.4;
    ctx.shadowColor = color;
    ctx.shadowBlur = 6;
    ctx.beginPath();
    values.forEach((value, index) => {
        const x = (index / Math.max(1, values.length - 1)) * width;
        const y = 4 + (1 - value / peak) * (height - 8);
        if (index === 0)
            ctx.moveTo(x, y);
        else
            ctx.lineTo(x, y);
    });
    ctx.stroke();
    ctx.restore();
}
function buildDetailCard(house) {
    const root = document.createElement("section");
    root.className = "panel house-card";
    const head = document.createElement("div");
    head.className = "card-head";
    const dot = document.createElement("i");
    dot.className = "house-dot";
    const name = document.createElement("span");
    name.className = "card-name";
    name.textContent = house.name;
    name.title = house.name;
    const spacer = document.createElement("span");
    spacer.className = "spacer";
    const tags = document.createElement("span");
    head.append(dot, name, spacer, tags);
    const econ = document.createElement("div");
    econ.className = "card-econ";
    const big = document.createElement("div");
    big.className = "big";
    const credits = document.createElement("div");
    credits.className = "value";
    const creditsLabel = document.createElement("div");
    creditsLabel.className = "label";
    creditsLabel.textContent = t("dp.credits");
    const delta = document.createElement("div");
    delta.className = "delta";
    big.append(credits, creditsLabel, delta);
    const spark = document.createElement("canvas");
    spark.className = "spark";
    econ.append(big, spark);
    const stats = document.createElement("div");
    stats.className = "stat-grid";
    const forceTitle = document.createElement("div");
    forceTitle.className = "sub";
    forceTitle.textContent = t("sec.pop");
    const bar = document.createElement("div");
    bar.className = "comp-bar";
    const compLegend = document.createElement("div");
    compLegend.className = "comp-legend";
    const rosterTitle = document.createElement("div");
    rosterTitle.className = "sub";
    rosterTitle.textContent = t("dp.roster");
    // The full list lives in the click-through modal. What stays on the card is
    // one line of evidence that there is something to open: the top types as
    // chips, and the roster length, so a house that fields many types reads as
    // "worth opening" without anyone having to discover the scroll box first.
    const rosterPeek = document.createElement("button");
    rosterPeek.type = "button";
    rosterPeek.className = "roster-peek";
    root.append(head, econ, stats, forceTitle, bar, compLegend, rosterTitle, rosterPeek);
    root.tabIndex = 0;
    root.setAttribute("role", "button");
    root.title = t("dp.openDetail");
    return { root, dot, tags, credits, delta, spark, stats, bar, compLegend, rosterPeek };
}
function renderDetailCards(snapshot) {
    const container = document.getElementById("cards");
    if (!container)
        return;
    // Human players first, then AI, then the passive houses; name breaks ties.
    const houses = [...snapshot.houses].sort((a, b) => {
        const rank = (house) => house.is_human ? 0 : isPassiveHouse(house) ? 2 : 1;
        return rank(a) - rank(b) || a.name.localeCompare(b.name);
    });
    const keys = houses.map((house) => house.name);
    const views = new Map();
    if (keys.join("\u0000") !== detailCardKeys.join("\u0000")) {
        container.textContent = "";
        for (const house of houses) {
            const view = buildDetailCard(house);
            // The whole card is the target, and the roster line inside it is a real
            // button — so it also works by keyboard, and the peek line keeps the
            // same affordance for anyone who looks for it first.
            view.root.addEventListener("click", () => openHouseModal(house.name));
            view.root.addEventListener("keydown", (event) => {
                if (event.key === "Enter" || event.key === " ") {
                    event.preventDefault();
                    openHouseModal(house.name);
                }
            });
            view.rosterPeek.addEventListener("click", (event) => {
                event.stopPropagation();
                openHouseModal(house.name);
            });
            container.append(view.root);
            views.set(house.name, view);
        }
        detailCardKeys = keys;
    }
    else {
        const existing = container.querySelectorAll(".house-card");
        houses.forEach((house, index) => {
            const root = existing[index];
            if (!root)
                return;
            views.set(house.name, {
                root,
                dot: root.querySelector(".house-dot"),
                tags: root.querySelector(".card-head span:last-child"),
                credits: root.querySelector(".card-econ .value"),
                delta: root.querySelector(".card-econ .delta"),
                spark: root.querySelector(".spark"),
                stats: root.querySelector(".stat-grid"),
                bar: root.querySelector(".comp-bar"),
                compLegend: root.querySelector(".comp-legend"),
                rosterPeek: root.querySelector(".roster-peek"),
            });
        });
    }
    for (const house of houses) {
        const view = views.get(house.name);
        if (!view)
            continue;
        const color = houseCss(house);
        const history = houseHistories.get(house.name)?.credits ?? [];
        const previous = history.length > 1 ? history[history.length - 2] : house.credits;
        const delta = house.credits - previous;
        view.root.classList.toggle("passive", isPassiveHouse(house));
        view.root.classList.toggle("defeated", house.defeated);
        view.dot.style.background = color;
        view.dot.style.boxShadow = `0 0 8px ${color}`;
        renderHouseTags(view.tags, house);
        view.credits.textContent = fmt(house.credits, 0);
        view.delta.className = `delta ${delta > 0 ? "up" : delta < 0 ? "down" : ""}`;
        view.delta.textContent =
            delta === 0 ? "" : `${delta > 0 ? "▲" : "▼"} ${fmt(Math.abs(delta), 0)}`;
        const cells = [
            [t("dp.spent"), fmt(house.spent, 0)],
            [t("dp.score"), fmt(house.score, 0)],
            [t("dp.buildings"), fmt(house.counts.structure, 0)],
            [t("dp.base"), house.base_center ? `${house.base_center[0]}, ${house.base_center[1]}` : "-"],
            [t("dp.side"), sideName(house)],
            [t("dp.units"), fmt(detailTotal(house.counts), 0)],
        ];
        renderStatGrid(view.stats, cells);
        const total = Math.max(1, detailTotal(house.counts));
        view.bar.textContent = "";
        const segments = [
            ["infantry", DETAIL_CATEGORY_COLOR.Infantry],
            ["unit", DETAIL_CATEGORY_COLOR.Unit],
            ["aircraft", DETAIL_CATEGORY_COLOR.Aircraft],
            ["structure", DETAIL_CATEGORY_COLOR.Structure],
        ];
        for (const [key, css] of segments) {
            const count = house.counts[key];
            if (count === 0)
                continue;
            const seg = document.createElement("span");
            seg.className = "seg";
            seg.style.width = `${(count / total) * 100}%`;
            seg.style.background = css;
            view.bar.append(seg);
        }
        view.compLegend.replaceChildren(...segments
            .filter(([key]) => house.counts[key] > 0)
            .map(([key, css]) => {
            const legend = document.createElement("span");
            const dot = document.createElement("i");
            dot.style.background = css;
            const category = key === "infantry" ? "Infantry" : key === "unit" ? "Unit"
                : key === "aircraft" ? "Aircraft" : "Structure";
            legend.append(dot, document.createTextNode(`${t(detailCategoryKey(category))} ${house.counts[key]}`));
            return legend;
        }));
        // One line of evidence, not the list itself: the full roster is a click
        // away in the house modal, where the whole list can scroll.
        view.rosterPeek.textContent = "";
        if (house.roster.length === 0) {
            const empty = document.createElement("span");
            empty.className = "peek-empty";
            empty.textContent = t("dp.none");
            view.rosterPeek.append(empty);
        }
        else {
            // The wire caps the roster at TELEMETRY_MAX_ROSTER types, so "N types"
            // is the reported length; the engine truncates the tail, it does not
            // page it, and the modal is where that cap becomes visible.
            for (const entry of house.roster.slice(0, HOUSE_PEEK_TYPES)) {
                const chip = document.createElement("span");
                chip.className = "peek-chip";
                const dot = document.createElement("i");
                dot.style.background = DETAIL_CATEGORY_COLOR[entry.category] ?? DETAIL_ORPHAN_COLOR;
                const name = document.createElement("b");
                name.textContent = entry.type_name;
                const count = document.createElement("em");
                count.textContent = fmt(entry.count, 0);
                chip.append(dot, name, count);
                chip.title = `${entry.type_name} · ${t(detailCategoryKey(entry.category))}`;
                view.rosterPeek.append(chip);
            }
            const more = document.createElement("span");
            more.className = "peek-more";
            const hidden = house.roster.length - HOUSE_PEEK_TYPES;
            more.textContent =
                hidden > 0
                    ? `${t("dp.peekMore", { n: hidden })}`
                    : t("dp.peekOpen");
            view.rosterPeek.append(more);
        }
        drawSparkline(view.spark, history, color);
    }
    // A change of house set rebuilds the cards; the open modal follows the same
    // key, so it closes rather than showing a house that is no longer listed.
    if (houseModalName && !keys.includes(houseModalName))
        closeHouseModal();
}
/** How many roster types the card line shows before it counts the rest. */
const HOUSE_PEEK_TYPES = 3;
/** The house the detail modal is showing, or null when it is closed. */
let houseModalName = null;
/**
 * Open the house detail modal. The card is the only entry point, and the
 * content is rebuilt from the snapshot rather than cloned from the card, so
 * the modal can hold what the card has no room for: the whole roster, the
 * power reading and the per-category totals.
 */
function openHouseModal(name) {
    const snapshot = lastSnapshot;
    const house = snapshot?.houses.find((row) => row.name === name);
    const modal = document.getElementById("house-modal");
    if (!snapshot || !house || !modal)
        return;
    houseModalName = name;
    renderHouseModal();
    modal.hidden = false;
}
function closeHouseModal() {
    const modal = document.getElementById("house-modal");
    if (modal)
        modal.hidden = true;
    houseModalName = null;
}
/** Repaint the open modal from the live snapshot. Cheap; runs on every frame
 *  the snapshot arrives, which is what makes the modal a live view rather
 *  than a snapshot of the click. */
function renderHouseModal() {
    if (!houseModalName)
        return;
    const snapshot = lastSnapshot;
    const house = snapshot?.houses.find((row) => row.name === houseModalName);
    if (!snapshot || !house)
        return;
    const color = houseCss(house);
    const dot = document.getElementById("house-modal-dot");
    if (dot) {
        dot.style.background = color;
        dot.style.boxShadow = `0 0 10px ${color}`;
    }
    const title = document.getElementById("house-modal-title");
    if (title)
        title.textContent = house.name;
    const tags = document.getElementById("house-modal-tags");
    if (tags)
        renderHouseTags(tags, house);
    // The economy strip and the composition bar are the same drawings the card
    // makes, so the modal cannot quote a different number than the card does.
    const stats = document.getElementById("house-modal-stats");
    if (stats) {
        const powerState = house.low_power
            ? t("dp.powerLow")
            : t("dp.powerOk");
        const cells = [
            [t("dp.credits"), fmt(house.credits, 0)],
            [t("dp.spent"), fmt(house.spent, 0)],
            [t("dp.score"), fmt(house.score, 0)],
            [t("dp.power"), `${thousands(house.power_output)} / ${thousands(house.power_drain)}`],
            [t("dp.units"), fmt(detailTotal(house.counts), 0)],
            [t("dp.base"), house.base_center ? `${house.base_center[0]}, ${house.base_center[1]}` : "-"],
            [t("dp.side"), sideName(house)],
            [t("hdr.tick"), thousands(snapshot.tick)],
        ];
        renderStatGrid(stats, cells);
        const power = document.getElementById("house-modal-power");
        if (power)
            power.textContent = powerState;
    }
    const total = Math.max(1, detailTotal(house.counts));
    const bar = document.getElementById("house-modal-bar");
    if (bar) {
        bar.textContent = "";
        const segments = [
            ["infantry", DETAIL_CATEGORY_COLOR.Infantry],
            ["unit", DETAIL_CATEGORY_COLOR.Unit],
            ["aircraft", DETAIL_CATEGORY_COLOR.Aircraft],
            ["structure", DETAIL_CATEGORY_COLOR.Structure],
        ];
        for (const [key, css] of segments) {
            if (house.counts[key] === 0)
                continue;
            const seg = document.createElement("span");
            seg.className = "seg";
            seg.style.width = `${(house.counts[key] / total) * 100}%`;
            seg.style.background = css;
            bar.append(seg);
        }
    }
    // What the house is building. A factory that has finished and is waiting for
    // a placement click is the interesting state, so it reads as its own line
    // rather than as a full progress bar that stopped at the end.
    const production = document.getElementById("house-modal-production");
    if (production) {
        production.textContent = "";
        if (house.production.length === 0) {
            production.appendChild(emptyRow(t("dp.noProduction")));
        }
        else {
            for (const line of house.production) {
                const row = document.createElement("div");
                row.className = "prod-row";
                const cat = document.createElement("span");
                cat.className = "prod-cat";
                cat.textContent = t(`prod.${line.category.toLowerCase()}`);
                const name = document.createElement("span");
                name.className = "prod-name";
                name.textContent = line.active_type ?? "—";
                name.title = line.active_type ?? "";
                // One bar per factory, scaled by the engine's own 54-step progress so
                // the reading matches what the sidebar cameo shows.
                const gauge = document.createElement("span");
                gauge.className = "prod-gauge";
                const fill = document.createElement("i");
                fill.style.width = `${Math.min(100, (line.progress / TELEMETRY_PRODUCTION_STEPS) * 100)}%`;
                fill.style.background = color;
                gauge.append(fill);
                const state = document.createElement("span");
                state.className = "prod-state";
                if (line.suspended)
                    state.textContent = t("prod.suspended");
                else if (line.on_hold)
                    state.textContent = t("prod.onHold");
                else if (line.ready_to_place.length > 0)
                    state.textContent = t("prod.ready");
                else if (line.queue.length > 0)
                    state.textContent = t("prod.queued", { n: line.queue.length });
                else
                    state.textContent = "";
                row.append(cat, name, gauge, state);
                if (line.ready_to_place.length > 0) {
                    row.classList.add("ready");
                    const pending = document.createElement("em");
                    pending.className = "prod-pending";
                    pending.textContent = line.ready_to_place.join(" · ");
                    pending.title = line.ready_to_place.join(", ");
                    row.append(pending);
                }
                production.append(row);
            }
        }
    }
    const squads = document.getElementById("house-modal-squads");
    if (squads) {
        squads.textContent = "";
        if (house.squads.length === 0) {
            const empty = document.createElement("li");
            empty.className = "empty";
            empty.textContent = t("dp.noSquads");
            squads.append(empty);
        }
        else {
            for (const squad of house.squads) {
                const head = document.createElement("li");
                head.className = "roster-group";
                const label = squad.team_type ??
                    (squad.task_force ? squad.task_force : t("dp.squadUnnamed", { n: squad.id }));
                // The forming/suspended flag rides at the right of the team's own line
                // and the member count stays with its name: as a row beneath the header
                // the flag read as a separate entry, and after the count it read as
                // part of the number.
                const flag = squad.suspended
                    ? t("prod.suspended")
                    : !squad.formed
                        ? t("dp.squadForming")
                        : "";
                const name = document.createElement("span");
                name.textContent = label;
                const members = document.createElement("em");
                members.textContent = String(squad.members);
                head.append(name, members);
                if (flag) {
                    const status = document.createElement("i");
                    status.className = "squad-flag";
                    status.textContent = flag;
                    head.append(status);
                }
                squads.append(head);
                for (const entry of squad.composition) {
                    const row = document.createElement("li");
                    const count = document.createElement("span");
                    count.className = "cnt";
                    count.textContent = fmt(entry.count, 0);
                    const type = document.createElement("span");
                    type.className = "tname";
                    type.textContent = entry.type_name;
                    type.title = entry.type_name;
                    const category = document.createElement("span");
                    category.className = "cat";
                    category.style.color = DETAIL_CATEGORY_COLOR[entry.category] ?? "var(--dim)";
                    category.textContent = t(detailCategoryKey(entry.category));
                    row.append(count, type, category);
                    squads.append(row);
                }
            }
        }
    }
    const basePlan = document.getElementById("house-modal-baseplan");
    if (basePlan) {
        basePlan.textContent = "";
        const outstanding = house.base_plan.filter((node) => node.is_base);
        if (house.base_plan.length === 0) {
            basePlan.appendChild(emptyRow(t("dp.noBasePlan")));
        }
        else {
            const note = document.createElement("p");
            note.className = "note baseplan-note";
            // The engine's node carries a BuildingTypes registry index, not a name,
            // so the panel reports how much of the plan is outstanding and where —
            // and says so rather than inventing building names.
            note.textContent = t("dp.basePlanCount", {
                n: outstanding.length,
                m: house.base_plan.length,
            });
            basePlan.append(note);
            const wrap = document.createElement("div");
            wrap.className = "baseplan-cells";
            for (const node of house.base_plan) {
                const cell = document.createElement("span");
                cell.className = node.is_base ? "cell pending" : "cell";
                cell.textContent = `${node.x},${node.y}`;
                cell.title = node.is_base ? t("dp.basePlanPending") : t("dp.basePlanDone");
                wrap.append(cell);
            }
            basePlan.append(wrap);
        }
    }
    // The whole roster, grouped by category so a long list reads as four short
    // blocks instead of one sorted column. The engine caps the list at 16 types;
    // saying so here is better than letting a reader assume 16 is the whole
    // army.
    const list = document.getElementById("house-modal-roster");
    if (list) {
        list.textContent = "";
        if (house.roster.length === 0) {
            const empty = document.createElement("li");
            empty.className = "empty";
            empty.textContent = t("dp.none");
            list.append(empty);
        }
        else {
            const groups = new Map();
            for (const entry of house.roster) {
                const bucket = groups.get(entry.category);
                if (bucket)
                    bucket.push(entry);
                else
                    groups.set(entry.category, [entry]);
            }
            for (const [category, entries] of groups) {
                const head = document.createElement("li");
                head.className = "roster-group";
                const dot = document.createElement("i");
                dot.className = "cat-dot";
                dot.style.background = DETAIL_CATEGORY_COLOR[category] ?? DETAIL_ORPHAN_COLOR;
                const label = document.createElement("span");
                label.textContent = t(detailCategoryKey(category));
                const total = document.createElement("em");
                total.textContent = String(entries.reduce((sum, entry) => sum + entry.count, 0));
                head.append(dot, label, total);
                list.append(head);
                for (const entry of entries) {
                    const row = document.createElement("li");
                    const count = document.createElement("span");
                    count.className = "cnt";
                    count.textContent = fmt(entry.count, 0);
                    const type = document.createElement("span");
                    type.className = "tname";
                    type.textContent = entry.type_name;
                    type.title = entry.type_name;
                    row.append(count, type);
                    list.append(row);
                }
            }
        }
        const note = document.getElementById("house-modal-note");
        if (note) {
            const types = house.roster.length;
            note.textContent =
                types >= TELEMETRY_ROSTER_CAP
                    ? t("dp.rosterCapped", { n: types })
                    : t("dp.rosterFull", { n: types });
        }
    }
    const spark = document.getElementById("house-modal-spark");
    if (spark) {
        const history = houseHistories.get(house.name)?.credits ?? [];
        drawSparkline(spark, history, color);
    }
}
/** The engine's per-house roster ceiling (`TELEMETRY_MAX_ROSTER`). Mirrored
 *  here because the modal has to say when a house is sitting at the cap. */
const TELEMETRY_ROSTER_CAP = 16;
/** The engine's production steps (`PRODUCTION_STEPS`): a factory's progress
 *  runs 0..=54. Mirrored so the gauge scales the way the sidebar cameo does. */
const TELEMETRY_PRODUCTION_STEPS = 54;
/** A "nothing here" line for the modal's block-level sections. */
function emptyRow(text) {
    const row = document.createElement("p");
    row.className = "empty-row";
    row.textContent = text;
    return row;
}
/** Full detail-wall refresh. Drawing only — `onmessage` owns the sampling,
 *  so a switch-time redraw never injects a phantom history point. */
function renderDetail(snapshot) {
    drawEconomyChart(snapshot);
    renderDetailCards(snapshot);
    // An open house modal is a live view, not a picture of the click: it repaints
    // from the same snapshot the cards just drew.
    renderHouseModal();
}
// ------------------------------------------------- live whole-map picture
/** The picture stream is opt-in per socket. Entering the view subscribes;
 *  leaving, disconnecting or closing the page unsubscribes, so the engine
 *  stops its extra render pass as soon as nobody is watching. */
function setScreenSubscription(on) {
    if (screenSubscribed === on)
        return;
    screenSubscribed = on;
    if (screenSubscribeTimer !== null) {
        window.clearInterval(screenSubscribeTimer);
        screenSubscribeTimer = null;
    }
    if (on) {
        // Inside the click that opened the view, so the browser may start audio.
        ensureAudio();
        setAudioSubscription(true);
        if (socket?.readyState === WebSocket.OPEN)
            socket.send(SCREEN_ON);
        // The first control frame can be lost in the upgrade/handshake read race:
        // the server keeps no subscription state beyond the live socket and never
        // acknowledges it. Repeating the idempotent "on" once a second makes the
        // view self-healing, and also re-arms the subscription after a reconnect.
        // One frame a second is far below the server's control-frame limit.
        screenSubscribeTimer = window.setInterval(() => {
            if (socket?.readyState === WebSocket.OPEN)
                socket.send(SCREEN_ON);
        }, 1000);
        // A fresh view may be attached to a match that is still held at tick zero.
        updateStartButton(matchHeld);
        updatePauseButton(matchHeld, lastSnapshot?.session?.paused ?? null);
        updateEndButton(lastSnapshot?.session?.live === true);
    }
    else {
        // A capture needs both live streams; leaving the view would record a frozen
        // canvas and a silent track, so finish and save the file here.
        if (recordArmed) {
            recordArmed = false;
            armedSink?.discard();
            armedSink = null;
            updateRecordUi();
        }
        if (recorder)
            stopRecording();
        setAudioSubscription(false);
        if (socket?.readyState === WebSocket.OPEN)
            socket.send(SCREEN_OFF);
        resetScreenPicture();
    }
}
function resetScreenPicture() {
    screenCtx = null;
    screenFullW = 0;
    screenFullH = 0;
    screenTiles = 0;
    screenTilesHz = 0;
    screenDirty = false;
    if (screenBack && screenBackCtx) {
        screenBackCtx.fillStyle = "#000";
        screenBackCtx.fillRect(0, 0, screenBack.width, screenBack.height);
    }
    const empty = document.getElementById("screen-empty");
    if (empty)
        empty.hidden = false;
    const meta = document.getElementById("screen-meta");
    if (meta)
        meta.textContent = t("screen.waiting");
}
// ------------------------------------------------------- live game audio
/** Open (or resume) the audio context. Reached from the click that opens the
 *  view, which is the gesture browsers require before sound may start. */
function ensureAudio() {
    if (!audioCtx) {
        audioCtx = new AudioContext();
        audioMaster = audioCtx.createGain();
        audioMaster.gain.value = 1;
        audioGain = audioCtx.createGain();
        audioGain.gain.value = audioLevel;
        audioMaster.connect(audioGain);
        audioGain.connect(audioCtx.destination);
    }
    if (audioCtx.state === "suspended")
        void audioCtx.resume();
    return audioCtx;
}
/** Audio follows the picture view: the engine only mixes for a listener that
 *  asked. The idempotent request repeats once a second for the same reason the
 *  picture subscription does — the first control frame can be lost in the
 *  upgrade read race. */
function setAudioSubscription(on) {
    if (audioSubscribed === on)
        return;
    audioSubscribed = on;
    if (audioSubscribeTimer !== null) {
        window.clearInterval(audioSubscribeTimer);
        audioSubscribeTimer = null;
    }
    if (!socket || socket.readyState !== WebSocket.OPEN)
        return;
    if (on) {
        socket.send(AUDIO_ON);
        audioSubscribeTimer = window.setInterval(() => {
            if (socket?.readyState === WebSocket.OPEN)
                socket.send(AUDIO_ON);
        }, 1000);
    }
    else {
        socket.send(AUDIO_OFF);
        audioCursor = 0;
    }
}
function setAudioLevel(level) {
    audioLevel = Math.min(1, Math.max(0, level));
    if (audioGain)
        audioGain.gain.value = audioLevel;
}
/** One `AMAG` block. Blocks are scheduled back to back on the audio clock; a
 *  late block restarts the cursor just ahead of now, which leaves a gap rather
 *  than drifting the sound away from the picture. */
function queueAudioBlock(bytes) {
    if (bytes.byteLength <= AUDIO_HEADER_BYTES)
        return;
    const view = new DataView(bytes);
    if (view.getUint32(0, true) !== AUDIO_MAGIC)
        return;
    const rate = view.getUint32(4, true);
    const channels = view.getUint16(8, true);
    const frames = view.getUint16(10, true);
    if (rate < 8000 || rate > 192000 || channels < 1 || channels > 2 || frames === 0)
        return;
    if (AUDIO_HEADER_BYTES + frames * channels * 2 > bytes.byteLength)
        return;
    const ctx = ensureAudio();
    const pcm = new Int16Array(bytes, AUDIO_HEADER_BYTES, frames * channels);
    const buffer = ctx.createBuffer(channels, frames, rate);
    for (let channel = 0; channel < channels; channel += 1) {
        const data = buffer.getChannelData(channel);
        for (let frame = 0; frame < frames; frame += 1) {
            data[frame] = pcm[frame * channels + channel] / 32768;
        }
    }
    if (!audioMaster)
        return;
    const node = ctx.createBufferSource();
    node.buffer = buffer;
    node.connect(audioMaster);
    const now = ctx.currentTime;
    if (audioCursor < now + 0.01)
        audioCursor = now + AUDIO_LEAD_SECONDS;
    node.start(audioCursor);
    audioCursor += frames / rate;
}
// ------------------------------------------------------ whole-match capture
function recordButton() {
    return document.getElementById("screen-record");
}
/** The container the browser will actually write. VP9 first, then VP8, then
 *  whatever the implementation prefers. */
function recordMimeType() {
    const candidates = [
        "video/webm;codecs=vp9,opus",
        "video/webm;codecs=vp8,opus",
        "video/webm",
    ];
    for (const candidate of candidates) {
        if (MediaRecorder.isTypeSupported(candidate))
            return candidate;
    }
    return "";
}
/** A browser without the File System Access API can only keep the file in
 *  memory, and a long match would end in an out-of-memory tab. Cap the
 *  fallback: at 12 Mbit/s this is about five and a half minutes of match. */
const RECORD_MEMORY_LIMIT = 512 * 1024 * 1024;
function recordFileName(startedAt) {
    const stamp = new Date(startedAt || Date.now())
        .toISOString()
        .replace(/[:.]/g, "-")
        .slice(0, 19);
    return `vera-spectate-${stamp}.webm`;
}
/** The whole file, in the tab's memory. Used when the browser has no file
 *  picker; stops the recording at the cap instead of letting the tab die. */
function memorySink() {
    const chunks = [];
    let bytes = 0;
    let over = false;
    return {
        toDisk: false,
        get bytes() {
            return bytes;
        },
        write(chunk) {
            if (over)
                return;
            chunks.push(chunk);
            bytes += chunk.size;
            if (bytes >= RECORD_MEMORY_LIMIT) {
                over = true;
                recordNotice = t("screen.capped");
                console.warn("vera dashboard: recording hit the in-memory cap");
                stopRecording();
            }
        },
        async finish(mimeType) {
            if (chunks.length > 0)
                saveRecording(new Blob(chunks, { type: mimeType }));
        },
        discard() {
            chunks.length = 0;
        },
    };
}
/** Ask for a file and stream into it; falls back to memory when the browser
 *  has no picker, and reports a cancelled picker so the click does nothing
 *  instead of silently starting a recording somewhere else. Must be called
 *  from a click: browsers refuse a picker without a user gesture. */
async function chooseRecordSink() {
    const picker = window
        .showSaveFilePicker;
    if (typeof picker !== "function") {
        recordNotice = t("screen.memory");
        return { kind: "memory", sink: memorySink() };
    }
    let writable;
    try {
        const handle = await picker.call(window, {
            suggestedName: recordFileName(Date.now()),
            types: [{ description: "WebM video", accept: { "video/webm": [".webm"] } }],
        });
        writable = await handle.createWritable();
    }
    catch (error) {
        // A cancelled picker is the operator's decision; anything else (a denied
        // permission, a full disk) still leaves the match recordable in memory.
        if (error?.name === "AbortError") {
            return { kind: "cancelled" };
        }
        recordNotice = t("screen.memory");
        return { kind: "memory", sink: memorySink() };
    }
    let bytes = 0;
    // One write at a time, in recorder order: the file is a stream, not a set.
    let chain = Promise.resolve();
    return {
        kind: "disk",
        sink: {
            toDisk: true,
            get bytes() {
                return bytes;
            },
            write(chunk) {
                bytes += chunk.size;
                chain = chain.then(() => writable.write(chunk)).catch((error) => {
                    console.warn("vera dashboard: writing the recording failed", error);
                });
            },
            finish(mimeType) {
                void mimeType;
                return chain.then(() => writable.close()).catch((error) => {
                    console.warn("vera dashboard: closing the recording failed", error);
                });
            },
            discard() {
                chain = chain.then(() => writable.abort?.()).catch(() => { });
            },
        },
    };
}
/** Record the match the way it is being watched: the composited canvas plus
 *  the same mix the speakers get, so the file needs no post-processing. */
function startRecording(sink) {
    if (recorder)
        return;
    const canvas = document.getElementById("screen-canvas");
    if (!canvas || typeof canvas.captureStream !== "function") {
        sink.discard();
        return;
    }
    const ctx = ensureAudio();
    if (!audioCapture) {
        audioCapture = ctx.createMediaStreamDestination();
        // Before the volume control: muting the speakers must not mute the file.
        if (audioMaster)
            audioMaster.connect(audioCapture);
    }
    const stream = canvas.captureStream(30);
    for (const track of audioCapture.stream.getAudioTracks())
        stream.addTrack(track);
    const mimeType = recordMimeType();
    try {
        recorder = new MediaRecorder(stream, {
            ...(mimeType ? { mimeType } : {}),
            videoBitsPerSecond: 12_000_000,
            audioBitsPerSecond: 128_000,
        });
    }
    catch {
        recorder = null;
        sink.discard();
        return;
    }
    recordSink = sink;
    recordNotice = "";
    recordPausedMs = 0;
    recordPausedAt = 0;
    recorder.ondataavailable = (event) => {
        if (event.data.size > 0)
            recordSink?.write(event.data);
    };
    recorder.onstop = () => {
        const finished = recordSink;
        const type = recorder?.mimeType || "video/webm";
        recordSink = null;
        recorder = null;
        updateRecordUi();
        void finished?.finish(type);
    };
    // A timeslice keeps each chunk small, so the file grows as the match plays
    // instead of the whole recording arriving at the end.
    recorder.start(2000);
    recordStartedAt = Date.now();
    if (recordTimer !== null)
        window.clearInterval(recordTimer);
    recordTimer = window.setInterval(updateRecordUi, 1000);
    updateRecordUi();
}
/** A record request made while the match is still held. The file has to open
 *  on the match's first frame, so the recorder waits for the start instead of
 *  filming a frozen picture. */
let recordArmed = false;
/** Why the current file is smaller than asked for, shown on the button. */
let recordNotice = "";
/** Time the file has spent paused with the match, so its clock counts the
 *  match's own time rather than the wall clock. */
let recordPausedMs = 0;
/** When the file was paused, `0` while it is not. */
let recordPausedAt = 0;
/** Couple the file to the match's own pause: a paused match is a frozen
 *  picture, and filming it would spend minutes of bitrate on one still frame.
 *  The container simply skips the span, so the file's timeline is the match's
 *  timeline. */
function followMatchPause(paused) {
    if (!recorder)
        return;
    if (paused && recorder.state === "recording") {
        recorder.pause();
        recordPausedAt = Date.now();
        updateRecordUi();
        return;
    }
    if (!paused && recorder.state === "paused") {
        if (recordPausedAt !== 0)
            recordPausedMs += Date.now() - recordPausedAt;
        recordPausedAt = 0;
        recorder.resume();
        updateRecordUi();
    }
}
function stopRecording() {
    if (recorder && recorder.state !== "inactive")
        recorder.stop();
}
/** One button, three states: idle, armed (waiting for a held match), and
 *  recording. Pressing it while armed cancels; pressing it while held picks
 *  the file now and arms it, so the match's start opens that file. */
async function toggleRecording() {
    if (recordArmed) {
        recordArmed = false;
        armedSink?.discard();
        armedSink = null;
        updateRecordUi();
        return;
    }
    if (recorder) {
        stopRecording();
        return;
    }
    const choice = await chooseRecordSink();
    if (choice.kind === "cancelled")
        return;
    if (matchHeld) {
        recordArmed = true;
        armedSink = choice.sink;
        updateRecordUi();
        return;
    }
    startRecording(choice.sink);
}
/** Ask the engine to release its pre-match hold. Recording is a separate
 *  button on purpose: a file that starts with the match is one click, and so
 *  is a file that starts mid-match, without a combined action deciding for
 *  the operator. A match that is already running ignores the request and
 *  this is simply a no-op. */
function startMatch() {
    startRequestedAt = Date.now();
    // An armed request opens the file on this click, before the engine is even
    // asked: no snapshot round trip stands between frame zero and the file.
    if (recordArmed && !recorder) {
        recordArmed = false;
        const sink = armedSink ?? memorySink();
        armedSink = null;
        startRecording(sink);
    }
    if (socket?.readyState === WebSocket.OPEN)
        socket.send(MATCH_START);
    updateStartButton(matchHeld);
}
/** The start button follows the engine's own hold flag, so it appears
 *  exactly while a match is loaded and waiting and disappears the moment the
 *  world runs — including matches started from the game's own menu. */
function updateStartButton(held) {
    const button = document.getElementById("screen-start");
    if (!button)
        return;
    const pending = Date.now() - startRequestedAt < 2000;
    // `null` is no session at all: nothing is loaded, so there is nothing to
    // start — the score page and the shell must not offer it either.
    button.hidden = held !== true || pending;
}
/** Ask the engine to pause the running match and repaint once so the frozen
 *  frame is the one the stream carries. The engine reports the result in the
 *  next snapshot, and the button follows that rather than the click: a request
 *  can land while the match is still held and be dropped. */
function togglePause(paused) {
    if (socket?.readyState !== WebSocket.OPEN)
        return;
    socket.send(paused ? MATCH_RESUME : MATCH_PAUSE);
    pauseRequestedAt = Date.now();
    pauseShown = !paused;
    updatePauseButton(matchHeld, !paused);
}
/** The pause button follows the snapshot's own `paused`, with a short window
 *  after a click in which the click wins, so the label flips on the press
 *  instead of up to a second later. */
function updatePauseButton(held, paused) {
    const button = document.getElementById("screen-pause");
    if (!button)
        return;
    const pending = Date.now() - pauseRequestedAt < 1500;
    const shown = pending ? pauseShown : paused === true;
    // Pausing needs a match that is running: a held match has no world to stop
    // and a score page has none left.
    button.hidden = held !== false || matchLive !== true;
    button.classList.toggle("paused", shown);
    button.textContent = shown ? t("screen.resume") : t("screen.pause");
}
/** The end button exists only while a match does, and arms itself rather than
 *  ending the match on one press: four seconds to press again, otherwise the
 *  next press starts over. */
function updateEndButton(hasSession) {
    const button = document.getElementById("screen-end");
    if (!button)
        return;
    const armed = Date.now() - endArmedAt < 4000;
    button.hidden = !hasSession;
    button.classList.toggle("armed", armed);
    button.textContent = armed ? t("screen.endConfirm") : t("screen.end");
}
/** Leave the match the way its own Abort box does when confirmed. The file
 *  ends here too: the score page is not part of the match. */
function endMatch() {
    const live = lastSnapshot?.session?.live === true;
    if (Date.now() - endArmedAt >= 4000) {
        endArmedAt = Date.now();
        updateEndButton(live);
        // The armed label has to fall back on its own if the second press never
        // comes.
        window.setTimeout(() => updateEndButton(lastSnapshot?.session?.live === true), 4100);
        return;
    }
    endArmedAt = 0;
    if (socket?.readyState === WebSocket.OPEN)
        socket.send(MATCH_END);
    // The score page is not part of the match, so the file closes now rather
    // than a snapshot later.
    if (recorder)
        stopRecording();
    updateEndButton(live);
}
function saveRecording(blob) {
    // The download owns the blob once the click returns.
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = recordFileName(recordStartedAt);
    link.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 60_000);
}
function updateRecordUi() {
    const button = recordButton();
    if (!button)
        return;
    // Nothing left to film once the score page is up; a file armed before the
    // match loaded still shows, since that is a match yet to start.
    button.hidden = matchLive === false && recorder === null && !recordArmed;
    button.classList.toggle("recording", recorder !== null);
    button.classList.toggle("armed", recordArmed && recorder === null);
    if (recordArmed && recorder === null) {
        if (recordTimer !== null) {
            window.clearInterval(recordTimer);
            recordTimer = null;
        }
        button.textContent = t("screen.armed");
        return;
    }
    if (recorder === null) {
        if (recordTimer !== null) {
            window.clearInterval(recordTimer);
            recordTimer = null;
        }
        button.textContent = t("screen.record");
        button.title = recordNotice || t("screen.recordHint");
        return;
    }
    const pausedNow = recordPausedAt !== 0 ? Date.now() - recordPausedAt : 0;
    const seconds = Math.floor((Date.now() - recordStartedAt - recordPausedMs - pausedNow) / 1000);
    const mm = String(Math.floor(seconds / 60)).padStart(2, "0");
    const ss = String(seconds % 60).padStart(2, "0");
    button.textContent = t(recordPausedAt !== 0 ? "screen.recordingPaused" : "screen.recording", {
        time: `${mm}:${ss}`,
    });
    // Where the bytes are going, and how many so far: the difference between a
    // file that grows on disk and a tab that is filling with video.
    const size = formatBytes(recordSink?.bytes ?? 0);
    const place = recordSink?.toDisk ? "screen.toDisk" : "screen.toMemory";
    button.title = t(place, { size });
}
/** Bytes as `840 MB`, the way a file manager writes them. */
function formatBytes(bytes) {
    if (bytes < 1024 * 1024)
        return `${Math.round(bytes / 1024)} kB`;
    if (bytes < 1024 * 1024 * 1024)
        return `${Math.round(bytes / (1024 * 1024))} MB`;
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(1)} GB`;
}
function updateScreenMeta() {
    const meta = document.getElementById("screen-meta");
    if (!meta)
        return;
    // A held match has a picture but no passing time; the size reading would
    // look like a frozen stream instead of a waiting one.
    if (matchHeld) {
        meta.textContent = t("screen.held");
        return;
    }
    // Score page and shell keep the session readable, and neither is the match.
    if (matchLive === false) {
        meta.textContent = t("screen.ended");
        return;
    }
    if (screenFullW === 0)
        return;
    meta.textContent = t("screen.live", {
        w: String(screenFullW),
        h: String(screenFullH),
        n: String(screenTilesHz),
    });
}
/** The offscreen buffer that holds the whole picture at its intrinsic size. */
function ensureScreenBack(w, h) {
    if (!screenBack) {
        screenBack = document.createElement("canvas");
        screenBackCtx = screenBack.getContext("2d", { alpha: false });
    }
    if (screenBack.width !== w || screenBack.height !== h) {
        screenBack.width = w;
        screenBack.height = h;
        screenBackCtx = screenBack.getContext("2d", { alpha: false });
    }
    return screenBackCtx;
}
/** Composite the whole picture once per animation frame. rAF is already
 *  capped at the display refresh rate, so a stream faster than the display
 *  still produces at most one paint per refresh. */
function screenPresentLoop() {
    if (screenDirty && screenCtx && screenBack) {
        screenCtx.drawImage(screenBack, 0, 0);
        screenDirty = false;
    }
    window.requestAnimationFrame(screenPresentLoop);
}
/** One binary frame is one complete, coherent picture of the whole map. Its
 *  header carries the full picture size and a rectangle (the engine sends the
 *  whole canvas as one rectangle); the rest is tight RGBA pixels. */
function drawScreenTile(buffer) {
    if (buffer.byteLength < SCREEN_HEADER_BYTES)
        return;
    const head = new DataView(buffer);
    if (head.getUint32(0, true) !== SCREEN_MAGIC)
        return;
    const fullW = head.getUint32(4, true);
    const fullH = head.getUint32(8, true);
    const x = head.getUint32(12, true);
    const y = head.getUint32(16, true);
    const w = head.getUint32(20, true);
    const h = head.getUint32(24, true);
    // Bounds are checked before any allocation: a malformed or truncated frame
    // must not resize the canvas or throw from ImageData.
    if (!fullW || !fullH || !w || !h || fullW > 16384 || fullH > 16384)
        return;
    const pixels = w * h * 4;
    if (x + w > fullW || y + h > fullH)
        return;
    if (buffer.byteLength !== SCREEN_HEADER_BYTES + pixels)
        return;
    const canvas = document.getElementById("screen-canvas");
    if (!canvas)
        return;
    if (canvas.width !== fullW || canvas.height !== fullH) {
        canvas.width = fullW;
        canvas.height = fullH;
        screenCtx = canvas.getContext("2d", { alpha: false });
        screenFullW = fullW;
        screenFullH = fullH;
    }
    if (!screenCtx)
        screenCtx = canvas.getContext("2d", { alpha: false });
    const backCtx = ensureScreenBack(fullW, fullH);
    if (!backCtx || !screenCtx)
        return;
    const image = new ImageData(new Uint8ClampedArray(buffer, SCREEN_HEADER_BYTES, pixels), w, h);
    backCtx.putImageData(image, x, y);
    screenDirty = true;
    const empty = document.getElementById("screen-empty");
    if (empty)
        empty.hidden = true;
    screenTiles += 1;
}
/** Header tabs: show one view, hide the others. A switch into the detail view
 *  redraws immediately because its canvases were zero-sized while hidden. */
function setupViews() {
    const show = (view) => {
        currentView = view;
        document.body.dataset.view = view;
        document.getElementById("view-wall")?.classList.toggle("on", view === "wall");
        document.getElementById("view-detail")?.classList.toggle("on", view === "detail");
        document.getElementById("view-report")?.classList.toggle("on", view === "report");
        document.getElementById("view-logs")?.classList.toggle("on", view === "logs");
        document.getElementById("view-screen")?.classList.toggle("on", view === "screen");
        // The engine only renders the extra whole-map pass while a viewer is here.
        setScreenSubscription(view === "screen");
        if (view === "detail" && lastSnapshot)
            renderDetail(lastSnapshot);
        if (view === "report")
            renderReport();
        if (view === "logs")
            rebuildLogView();
    };
    document.getElementById("view-wall")?.addEventListener("click", () => show("wall"));
    document.getElementById("view-detail")?.addEventListener("click", () => show("detail"));
    document.getElementById("view-report")?.addEventListener("click", () => show("report"));
    document.getElementById("view-logs")?.addEventListener("click", () => show("logs"));
    document.getElementById("view-screen")?.addEventListener("click", () => show("screen"));
    document.getElementById("screen-back")?.addEventListener("click", () => show("wall"));
    document.getElementById("screen-record")?.addEventListener("click", toggleRecording);
    document.getElementById("screen-start")?.addEventListener("click", startMatch);
    document.getElementById("screen-pause")?.addEventListener("click", () => {
        const paused = lastSnapshot?.session?.paused === true;
        togglePause(paused);
    });
    document.getElementById("screen-end")?.addEventListener("click", endMatch);
    document.getElementById("screen-audio-on")?.addEventListener("change", (event) => {
        const enabled = event.target.checked;
        setAudioLevel(enabled ? AUDIO_DEFAULT_VOLUME : 0);
        const slider = document.getElementById("screen-volume");
        if (slider)
            slider.value = String(Math.round((enabled ? AUDIO_DEFAULT_VOLUME : 0) * 100));
        if (enabled)
            ensureAudio();
        // Unsubscribing is what hands the game's own speakers back: the engine
        // mutes them only while a dashboard plays the mix.
        setAudioSubscription(enabled);
    });
    document.getElementById("screen-volume")?.addEventListener("input", (event) => {
        const value = Number(event.target.value);
        setAudioLevel(value / 100);
        const toggle = document.getElementById("screen-audio-on");
        if (toggle)
            toggle.checked = value > 0;
    });
    document.getElementById("screen-full")?.addEventListener("click", () => {
        const stage = document.getElementById("screen-stage");
        if (!stage)
            return;
        if (document.fullscreenElement) {
            void document.exitFullscreen().catch(() => { });
        }
        else {
            void stage.requestFullscreen().catch(() => { });
        }
    });
    document.getElementById("log-pause")?.addEventListener("click", toggleLogPause);
    document.getElementById("log-clear")?.addEventListener("click", clearLogs);
    document.getElementById("log-follow")?.addEventListener("change", (event) => {
        logFollow = event.target.checked;
        if (logFollow)
            rebuildLogView();
    });
    document.getElementById("log-level")?.addEventListener("change", (event) => {
        logLevel = Number(event.target.value) || 3;
        rebuildLogView();
    });
    // The header's error badge hands over to the log view's own switcher and
    // filter rather than restating either.
    document.getElementById("alert-errors")?.addEventListener("click", () => {
        document.getElementById("view-logs")?.click();
        const level = document.getElementById("log-level");
        if (!level)
            return;
        level.value = "1";
        level.dispatchEvent(new Event("change"));
    });
    const logSearch = document.getElementById("log-search");
    if (logSearch) {
        logSearch.placeholder = t("log.search");
        logSearch.addEventListener("input", () => {
            if (logSearchTimer !== null)
                window.clearTimeout(logSearchTimer);
            logSearchTimer = window.setTimeout(() => {
                logSearchTimer = null;
                logQuery = logSearch.value.trim().toLowerCase();
                rebuildLogView();
            }, 160);
        });
    }
    document.getElementById("make-report")?.addEventListener("click", () => openShotPreview("report"));
    document.getElementById("export-phases")?.addEventListener("click", () => openShotPreview("ledger"));
    // The map already answers the wheel and a drag; these exist because a trackpad
    // user has no way to discover how to get back to the framing it started in.
    document
        .getElementById("map-zoom-in")
        ?.addEventListener("click", () => ensureMap3D()?.zoomBy(1.25));
    document
        .getElementById("map-zoom-out")
        ?.addEventListener("click", () => ensureMap3D()?.zoomBy(1 / 1.25));
    document.getElementById("map-zoom-reset")?.addEventListener("click", () => ensureMap3D()?.resetView());
    document.getElementById("shot-close")?.addEventListener("click", closeShot);
    document.getElementById("shot-copy")?.addEventListener("click", () => void copyShot());
    document.getElementById("shot-save")?.addEventListener("click", saveShot);
    document.getElementById("shot-html")?.addEventListener("click", saveReportHtml);
    // Clicking the dimmed backdrop closes the preview; clicking its card does not.
    document.getElementById("shot-modal")?.addEventListener("click", (event) => {
        if (event.target === event.currentTarget)
            closeShot();
    });
    document.getElementById("house-modal-close")?.addEventListener("click", closeHouseModal);
    document.getElementById("house-modal")?.addEventListener("click", (event) => {
        if (event.target === event.currentTarget)
            closeHouseModal();
    });
    window.addEventListener("keydown", (event) => {
        if (event.key !== "Escape")
            return;
        // Both dialogs are modal, so the topmost one is the only one Escape
        // should close — otherwise Escape behind the house detail would also drop
        // the screenshot preview underneath it.
        if (houseModalName)
            closeHouseModal();
        else
            closeShot();
    });
}
// ------------------------------------------------------ match report wall
/**
 * The report wall: the match being played right now, not a file the engine
 * freezes at the end. It draws the same independent measured populations as
 * the main wall, built by `buildTimingSlices`, and pairs them with the house table so the numbers
 * can be read against who is on the map while they are being measured.
 */
// ------------------------------------------------------------ log console
/** Rows kept in memory and in the DOM. The engine's ring holds more, but this
 *  is what the browser renders without stuttering. */
const LOG_LIMIT = 3000;
const LOG_LEVEL_NAMES = ["", "ERR", "WRN", "INF", "DBG", "TRC"];
let logLines = [];
let logPaused = false;
let logFollow = true;
let logLevel = 3;
let logQuery = "";
let logDropped = 0;
/** Error-level records received since the log view was cleared: the header
 *  badge counts what the engine reported, not what is still on screen. */
let logErrors = 0;
let logSearchTimer = null;
function logVisible(line) {
    if (line.level > logLevel)
        return false;
    if (logQuery.length === 0)
        return true;
    return (line.message.toLowerCase().includes(logQuery) ||
        line.target.toLowerCase().includes(logQuery));
}
function logRow(line) {
    const row = document.createElement("div");
    row.className = `log-row lv${line.level}`;
    const time = document.createElement("span");
    time.className = "t";
    time.textContent = `${(line.t_ms / 1000).toFixed(3)}s`;
    const level = document.createElement("span");
    level.className = "lv";
    level.textContent = LOG_LEVEL_NAMES[line.level] ?? "?";
    const target = document.createElement("span");
    target.className = "tg";
    target.textContent = line.target;
    target.title = line.target;
    const message = document.createElement("span");
    message.className = "msg";
    message.textContent = line.message;
    message.title = line.message;
    row.append(time, level, target, message);
    return row;
}
function updateLogCount() {
    const count = document.getElementById("log-count");
    if (!count)
        return;
    const list = document.getElementById("log-list");
    count.textContent = t("log.count", {
        shown: thousands(list ? list.childElementCount : 0),
        total: thousands(logLines.length),
    });
}
function appendLogRows(lines) {
    const list = document.getElementById("log-list");
    if (!list)
        return;
    const fragment = document.createDocumentFragment();
    for (const line of lines) {
        if (logVisible(line))
            fragment.append(logRow(line));
    }
    if (fragment.childElementCount === 0)
        return;
    list.append(fragment);
    // Trim from the top: the tail is what a reader is watching.
    while (list.childElementCount > LOG_LIMIT)
        list.firstElementChild?.remove();
    if (logFollow)
        list.scrollTop = list.scrollHeight;
    updateLogCount();
}
/** Redraw every visible row from the buffer: filter changes, view entry, resume. */
function rebuildLogView() {
    const list = document.getElementById("log-list");
    if (!list)
        return;
    const fragment = document.createDocumentFragment();
    for (const line of logLines) {
        if (logVisible(line))
            fragment.append(logRow(line));
    }
    list.replaceChildren(fragment);
    if (logFollow)
        list.scrollTop = list.scrollHeight;
    updateLogCount();
}
/** Take one snapshot's worth of records. Paused only stops the drawing; the
 *  buffer keeps filling so resuming shows what arrived meanwhile. */
function acceptLogs(batch) {
    if (!batch)
        return;
    if (batch.dropped > 0) {
        logDropped += batch.dropped;
        const marker = document.getElementById("log-dropped");
        if (marker)
            marker.textContent = t("log.dropped", { n: thousands(logDropped) });
    }
    if (batch.lines.length === 0)
        return;
    logErrors += batch.lines.filter((line) => line.level === 1).length;
    logLines.push(...batch.lines);
    if (logLines.length > LOG_LIMIT) {
        logLines.splice(0, logLines.length - LOG_LIMIT);
    }
    if (!logPaused && currentView === "logs")
        appendLogRows(batch.lines);
    else
        updateLogCount();
}
function toggleLogPause() {
    logPaused = !logPaused;
    const button = document.getElementById("log-pause");
    if (button)
        button.textContent = t(logPaused ? "log.resume" : "log.pause");
    if (!logPaused)
        rebuildLogView();
}
function clearLogs() {
    logLines = [];
    logDropped = 0;
    logErrors = 0;
    const marker = document.getElementById("log-dropped");
    if (marker)
        marker.textContent = "";
    rebuildLogView();
}
/** The stream arrives ~11×/s. Rebuilding a forty-row table that often reads as
 *  flicker rather than as live data, so the wall redraws at most four times a
 *  second and coalesces whatever arrived in between. */
const REPORT_RENDER_INTERVAL_MS = 250;
let reportRenderedAt = 0;
let reportRenderTimer = null;
// ---------------------------------------------------- whole-match timeline
/** Ticks the engine packs into one history sample (15 = one second at 15 Hz). */
const HISTORY_TICKS = 15;
/** Client-side ceiling; the engine ring keeps the same window. */
const HISTORY_LIMIT = 7200;
const HISTORY_W = 1000;
const HISTORY_H = 220;
const HISTORY_PAD = { l: 44, r: 12, t: 12, b: 18 };
let historyPoints = [];
let historyLive = null;
let historyLo = 0;
let historyHi = -1;
let historySelection = null;
let historyDrag = null;
/** Report-grade samples: seeded by the backfill, extended by the newest one. */
let reportPoints = [];
const REPORT_POINT_LIMIT = 1440;
function ingestReportPoints(snapshot) {
    if (snapshot.report_points && snapshot.report_points.length > 0) {
        reportPoints = snapshot.report_points.slice(-REPORT_POINT_LIMIT);
    }
    const latest = snapshot.report_point;
    if (latest && (!reportPoints.length || latest.tick > reportPoints[reportPoints.length - 1].tick)) {
        reportPoints.push(latest);
        if (reportPoints.length > REPORT_POINT_LIMIT)
            reportPoints.shift();
    }
}
/** The stored report-grade sample closest to `tick`, or null when none exist. */
function nearestReportPoint(tick) {
    let best = null;
    for (const point of reportPoints) {
        if (!best || Math.abs(point.tick - tick) < Math.abs(best.tick - tick))
            best = point;
    }
    return best;
}
/** Full match report for the sample nearest `tick`; null when none exists. */
function pointReportHtml(tick) {
    const point = nearestReportPoint(tick);
    return point ? buildReportHtml(reportViewOf(point)) : null;
}
function pushHistoryPoint(point) {
    historyPoints.push(point);
    if (historyPoints.length > HISTORY_LIMIT)
        historyPoints.shift();
    if (historyHi < 0) {
        historyLo = 0;
        historyHi = historyPoints.length - 1;
    }
    else if (historyHi >= historyPoints.length - 2) {
        historyHi = historyPoints.length - 1;
    }
}
/** Seed from the engine's ring on the first publish, then keep appending. */
function ingestHistory(snapshot) {
    if (snapshot.history && snapshot.history.length > 0) {
        historyPoints = snapshot.history.map((sample) => ({
            tick: sample.tick,
            tick_ms: sample.tick_ms,
            peak_ms: sample.peak_ms,
            entities: sample.entities,
            houses: sample.houses,
            batch: sample.path_batch,
        }));
        historyLive = null;
        historyLo = 0;
        historyHi = historyPoints.length - 1;
        historySelection = null;
    }
    const ms = snapshot.timing?.tick_ms;
    if (ms === undefined)
        return;
    if (!historyLive) {
        historyLive = {
            firstTick: snapshot.tick,
            sum: 0,
            n: 0,
            peak: 0,
            entities: snapshot.entities_total,
            houses: snapshot.houses.length,
            batch: snapshot.path_batch,
        };
    }
    historyLive.sum += ms;
    historyLive.n += 1;
    historyLive.peak = Math.max(historyLive.peak, ms);
    historyLive.entities = snapshot.entities_total;
    historyLive.houses = snapshot.houses.length;
    historyLive.batch = snapshot.path_batch;
    if (snapshot.tick - historyLive.firstTick + 1 >= HISTORY_TICKS) {
        pushHistoryPoint({
            tick: snapshot.tick,
            tick_ms: historyLive.sum / historyLive.n,
            peak_ms: historyLive.peak,
            entities: historyLive.entities,
            houses: historyLive.houses,
            batch: historyLive.batch,
        });
        historyLive = null;
    }
}
function drawHistoryChart() {
    const host = document.getElementById("history-chart");
    const detail = document.getElementById("history-detail");
    if (!host)
        return;
    const points = historyPoints.slice(historyLo, historyHi + 1);
    if (points.length === 0) {
        host.innerHTML = `<p class="hint">${escapeHtml(t("rep.historyEmpty"))}</p>`;
        if (detail)
            detail.textContent = "";
        return;
    }
    const max = Math.max(1, ...points.map((p) => Math.max(p.peak_ms, p.batch?.mean_ms ?? 0))) * 1.1;
    const x = (index) => HISTORY_PAD.l + (HISTORY_W - HISTORY_PAD.l - HISTORY_PAD.r) * (points.length < 2 ? 0.5 : index / (points.length - 1));
    const y = (ms) => HISTORY_H - HISTORY_PAD.b - (HISTORY_H - HISTORY_PAD.t - HISTORY_PAD.b) * (ms / max);
    let body = "";
    for (let step = 0; step <= 4; step += 1) {
        const yy = HISTORY_PAD.t + (HISTORY_H - HISTORY_PAD.t - HISTORY_PAD.b) * step / 4;
        body += `<line class="hgrid" x1="${HISTORY_PAD.l}" x2="${HISTORY_W - HISTORY_PAD.r}" y1="${yy.toFixed(1)}" y2="${yy.toFixed(1)}"/>`;
        body += `<text class="haxis" x="4" y="${(yy + 3).toFixed(1)}">${fmt(max * (1 - step / 4), 0)}</text>`;
    }
    for (let step = 0; step <= 5; step += 1) {
        const index = Math.round((points.length - 1) * step / 5);
        body += `<text class="haxis" x="${(x(index) - 16).toFixed(1)}" y="${HISTORY_H - 4}">t${thousands(points[index].tick)}</text>`;
    }
    // The peak band fills mean..peak, so one spike cannot rescale the mean line.
    const up = points.map((p, i) => `${i ? "L" : "M"}${x(i).toFixed(1)},${y(p.tick_ms).toFixed(1)}`).join("");
    const down = points
        .map((p, i) => ({ p, i }))
        .reverse()
        .map(({ p, i }) => `L${x(i).toFixed(1)},${y(p.peak_ms).toFixed(1)}`)
        .join("");
    body += `<path class="hband" d="${up}${down}Z"/>`;
    const line = (value, color) => `<path class="hline" stroke="${color}" d="${points
        .map((p, i) => `${i ? "L" : "M"}${x(i).toFixed(1)},${y(value(p)).toFixed(1)}`)
        .join("")}"/>`;
    // A dot on the axis marks every tick that has a full report-grade sample.
    const firstTick = points[0].tick;
    const lastTick = points[points.length - 1].tick;
    const span = Math.max(1, lastTick - firstTick);
    for (const mark of reportPoints) {
        if (mark.tick < firstTick || mark.tick > lastTick)
            continue;
        const px = HISTORY_PAD.l + (HISTORY_W - HISTORY_PAD.l - HISTORY_PAD.r) * ((mark.tick - firstTick) / span);
        body += `<circle class="hmark" cx="${px.toFixed(1)}" cy="${HISTORY_H - HISTORY_PAD.b - 2}" r="1.7"/>`;
    }
    body += line((p) => p.tick_ms, "#49b6ff");
    body += line((p) => p.batch?.mean_ms ?? 0, "#ff5d73");
    if (historySelection !== null) {
        const index = historySelection - historyLo;
        if (index >= 0 && index < points.length) {
            const point = points[index];
            body += `<line class="hsel" x1="${x(index).toFixed(1)}" x2="${x(index).toFixed(1)}" y1="${HISTORY_PAD.t}" y2="${HISTORY_H - HISTORY_PAD.b}"/>`;
            body += `<circle class="hdot" cx="${x(index).toFixed(1)}" cy="${y(point.tick_ms).toFixed(1)}" fill="#49b6ff"/>`;
        }
    }
    host.innerHTML = `<svg viewBox="0 0 ${HISTORY_W} ${HISTORY_H}" preserveAspectRatio="none">${body}</svg>`;
    if (detail) {
        const selected = historySelection === null ? historyPoints.length - 1 : historySelection;
        const point = points[Math.min(Math.max(selected - historyLo, 0), points.length - 1)];
        const rows = [
            [t("rep.histTick"), `${fmt(point.tick_ms, 2)} ms`],
            [t("rep.histPeak"), `${fmt(point.peak_ms, 2)} ms`],
            [t("rep.histBatch"), point.batch ? `${fmt(point.batch.mean_ms, 2)} ms` : "—"],
            [t("rep.histEntities"), thousands(point.entities)],
            [t("rep.histPoints"), thousands(historyPoints.length)],
        ];
        // One line of facts: five short pairs stacked vertically pushed the chart's
        // own panel taller than the data it describes.
        detail.innerHTML =
            `<div class="history-facts">` +
                rows
                    .map(([key, value]) => `<span class="hf"><span class="hk">${escapeHtml(key)}</span><b>${escapeHtml(value)}</b></span>`)
                    .join("") +
                `</div><p class="note">${escapeHtml(t("rep.histBatchNote"))}</p>`;
    }
}
let bubbleTimer = null;
/** A short-lived bubble under an anchor: used where a control is not ready. */
function showBubble(anchor, text) {
    let bubble = document.getElementById("ui-bubble");
    if (!bubble) {
        bubble = document.createElement("div");
        bubble.id = "ui-bubble";
        bubble.className = "ui-bubble";
        document.body.appendChild(bubble);
    }
    bubble.textContent = text;
    bubble.hidden = false;
    const rect = anchor.getBoundingClientRect();
    bubble.style.left = `${Math.min(window.innerWidth - 220, Math.max(8, rect.left))}px`;
    bubble.style.top = `${rect.bottom + 6}px`;
    if (bubbleTimer !== null)
        window.clearTimeout(bubbleTimer);
    bubbleTimer = window.setTimeout(() => {
        bubble.hidden = true;
        bubbleTimer = null;
    }, 2600);
}
function setupHistoryChart() {
    const host = document.getElementById("history-chart");
    if (!host)
        return;
    const tip = document.createElement("div");
    tip.className = "history-tip";
    tip.hidden = true;
    // The chart redraws through `innerHTML`; the tip must live outside it.
    (host.parentElement ?? host).appendChild(tip);
    const px = (event) => {
        const svg = host.querySelector("svg");
        if (!svg)
            return 0;
        return (event.clientX - svg.getBoundingClientRect().left) / svg.getBoundingClientRect().width * HISTORY_W;
    };
    const indexAt = (value) => {
        const count = historyHi - historyLo + 1;
        if (count <= 0)
            return 0;
        return Math.max(0, Math.min(count - 1, Math.round((value - HISTORY_PAD.l) / (HISTORY_W - HISTORY_PAD.l - HISTORY_PAD.r) * (count - 1))));
    };
    host.addEventListener("pointerdown", (event) => {
        const value = px(event);
        historyDrag = [value, value];
    });
    host.addEventListener("pointermove", (event) => {
        if (historyDrag) {
            historyDrag[1] = px(event);
            return;
        }
        if (historyHi < historyLo)
            return;
        const index = historyLo + indexAt(px(event));
        const point = historyPoints[index];
        if (!point)
            return;
        tip.innerHTML =
            `<b>t${thousands(point.tick)}</b> · ${escapeHtml(t("rep.histTick"))} ${fmt(point.tick_ms, 2)} ms` +
                ` · ${escapeHtml(t("rep.histPeak"))} ${fmt(point.peak_ms, 2)} ms<br>` +
                `${escapeHtml(t("rep.histBatch"))} ${point.batch ? `${fmt(point.batch.mean_ms, 2)} ms` : "—"}` +
                ` · ${escapeHtml(t("rep.histEntities"))} ${thousands(point.entities)}`;
        const panelRect = (host.parentElement ?? host).getBoundingClientRect();
        let left = event.clientX - panelRect.left + 14;
        if (left + 240 > panelRect.width)
            left = event.clientX - panelRect.left - 250;
        tip.style.left = `${Math.max(4, left)}px`;
        tip.style.top = `${Math.max(4, event.clientY - panelRect.top - 44)}px`;
        tip.hidden = false;
    });
    host.addEventListener("pointerleave", () => {
        tip.hidden = true;
    });
    host.addEventListener("pointerup", (event) => {
        const value = historyDrag ? px(event) : 0;
        if (historyDrag && Math.abs(historyDrag[1] - historyDrag[0]) > 14) {
            const from = indexAt(Math.min(historyDrag[0], historyDrag[1]));
            const to = indexAt(Math.max(historyDrag[0], historyDrag[1]));
            if (to > from) {
                const lo = historyLo;
                historyHi = lo + to;
                historyLo = lo + from;
                historySelection = null;
            }
        }
        else {
            historySelection = historyLo + indexAt(value);
        }
        historyDrag = null;
        drawHistoryChart();
    });
    host.addEventListener("dblclick", () => {
        historyLo = 0;
        historyHi = historyPoints.length - 1;
        historySelection = null;
        drawHistoryChart();
    });
    document.getElementById("report-point")?.addEventListener("click", reportSelectedPoint);
    document.getElementById("export-history")?.addEventListener("click", (event) => showBubble(event.currentTarget, t("rep.notImplemented")));
}
/** A one-sample report: the 1 Hz summary plus its neighbours.
 *
 *  It deliberately is not the full report: houses, production and the phase
 *  ledger are measured live only, so history holds just these numbers. */
/** Download the report for the selected point: the full match report when a
 *  report-grade sample exists near it, else the 1 Hz summary. */
function reportSelectedPoint() {
    if (historyPoints.length === 0)
        return;
    const index = Math.max(0, Math.min(historySelection === null ? historyPoints.length - 1 : historySelection, historyPoints.length - 1));
    const tick = historyPoints[index].tick;
    const sample = nearestReportPoint(tick);
    if (sample) {
        // Same preview as the live report: PNG, clipboard and HTML save.
        openShotPreview("report", reportViewOf(sample));
        return;
    }
    const button = document.getElementById("report-point");
    if (button)
        showBubble(button, t("rep.noReportPoint"));
}
function renderReportSoon() {
    const wait = REPORT_RENDER_INTERVAL_MS - (performance.now() - reportRenderedAt);
    if (wait <= 0) {
        reportRenderedAt = performance.now();
        renderReport();
        return;
    }
    if (reportRenderTimer !== null)
        return;
    reportRenderTimer = window.setTimeout(() => {
        reportRenderTimer = null;
        reportRenderedAt = performance.now();
        renderReport();
    }, wait);
}
function renderReport() {
    const facts = document.getElementById("report-facts");
    const table = document.getElementById("report-houses");
    const foot = document.getElementById("report-foot");
    if (!facts || !table || !foot)
        return;
    const snapshot = lastSnapshot;
    const profile = snapshot?.profile ?? null;
    const render = snapshot?.render ?? null;
    const headLine = document.getElementById("report-head");
    const note = document.getElementById("report-note");
    const housesPanel = table.closest("section");
    const phasesTable = document.getElementById("report-phases");
    const phasesPanel = phasesTable?.closest("section");
    const { sim, render: rendered, simTotal, renderTotal } = buildTimingSlices(profile, render);
    drawPie("rep-pie-frame", "rep-frame-legend", rendered, renderTotal);
    drawPie("rep-pie-sim", "rep-sim-legend", sim, simTotal);
    document.getElementById("rep-frame-total").textContent = measuredCost(renderTotal, render?.frames ?? 0);
    document.getElementById("rep-sim-total").textContent = measuredCost(simTotal, profile?.frames ?? 0);
    const hasSamples = !!(profile?.frames || render?.frames);
    if (housesPanel)
        housesPanel.hidden = !snapshot;
    if (phasesPanel)
        phasesPanel.hidden = !hasSamples;
    document.getElementById("report")?.classList.toggle("only-pies", !snapshot);
    renderPhaseTable(phasesTable, profile, render, snapshot?.path_batch ?? null);
    drawHistoryChart();
    if (!snapshot) {
        facts.innerHTML = `<div class='row'><span>${t("rep.waiting")}</span></div>`;
        table.textContent = "";
        foot.textContent = "";
        if (headLine)
            headLine.textContent = "";
        if (note)
            note.textContent = "";
        return;
    }
    const rows = [
        [t("hdr.map"), `${fmt(snapshot.map_width, 0)}x${fmt(snapshot.map_height, 0)}`],
        [t("rep.tickP50"), snapshot.timing ? `${fmt(snapshot.timing.p50_ms, 2)} ms` : "—"],
        [t("rep.sim"), measuredCost(profile?.mean_frame_ms ?? 0, profile?.frames ?? 0)],
        [t("rep.peak"), measuredCost(profile?.peak_frame_ms ?? 0, profile?.frames ?? 0)],
        [t("rep.frames"), thousands(profile?.frames ?? 0)],
        [t("rep.renderSample"), measuredCost(renderTotal, render?.frames ?? 0)],
        [t("rep.renders"), thousands(render?.frames ?? 0)],
    ];
    facts.innerHTML = rows
        .map(([key, value]) => `<div class='row'><span>${key}</span><b>${value}</b></div>`)
        .join("");
    const head = `<tr><th>${t("th.house")}</th><th>${t("rep.kind")}</th>` +
        `<th>${t("rep.buildings")}</th><th>${t("rep.credits")}</th><th>${t("rep.score")}</th></tr>`;
    table.innerHTML = head + snapshot.houses
        .filter((house) => !isPassiveHouse(house))
        .map((house) => `<tr><td>${escapeHtml(house.name)}</td>` +
        `<td>${house.is_human ? t("tag.human") : t("tag.ai")}</td>` +
        `<td>${fmt(house.counts.structure, 0)}</td>` +
        `<td>${fmt(house.credits, 0)}</td><td>${fmt(house.score, 0)}</td></tr>`)
        .join("");
    if (headLine) {
        const parts = [
            `tick <b>${thousands(snapshot.tick)}</b>`,
            `${t("rep.fps")} <b>${fmt(snapshot.timing?.fps ?? 0, 0)}</b> fps`,
            `<b>${fmt(snapshot.timing?.tick_hz ?? 0, 1)}</b> tick/s`,
        ];
        headLine.innerHTML = parts.join(`<span class="sep">·</span>`);
    }
    if (note)
        note.textContent = t("rep.note");
    foot.textContent = t("rep.source");
}
// ---------------------------------------------------------------- socket
let statusOpen = false;
let statusOverride = null;
let sessionToken = null;
let reconnectTimer = null;
let connectionTimer = null;
let reconnectAttempts = 0;
let disposed = false;
const SOCKET_PROTOCOL = "vera-telemetry.v1";
const MAX_RECONNECT_ATTEMPTS = 6;
let everConnected = false;
/** Snapshots seen since the last second closed, and the rate that second made. */
let snapTicks = 0;
let snapHz = 0;
function renderStatus() {
    // The pill's colour is the connection state, so the state class goes on the
    // pill itself and not only on the dot inside it.
    document.getElementById("status").classList.toggle("open", statusOpen);
    document.getElementById("dot").classList.toggle("open", statusOpen);
    document.getElementById("statustext").textContent =
        (statusOverride ? t(statusOverride.key, statusOverride.vars) : null) ??
            (statusOpen
                ? snapHz > 0
                    ? t("status.liveHz", { n: snapHz })
                    : t("status.live")
                : everConnected
                    ? t("status.reconnecting")
                    : t("status.connecting"));
}
function setStatus(open, key, vars) {
    statusOpen = open;
    if (open)
        everConnected = true;
    statusOverride = key ? { key, vars } : null;
    renderStatus();
}
/** The link keeps the credential in this tab so a reload reconnects. */
const SESSION_TOKEN_KEY = "vera20k.session";
/**
 * Consume the session link and keep its credential for this tab only.
 *
 * The fragment is removed from the address bar, and the credential never
 * enters a request, history or another tab: `sessionStorage` is per-tab and
 * dies with it. A link without a token (a reload, or a bare URL) falls back
 * to the stored credential; a stale one from a previous game simply fails to
 * connect, and the game's printed link replaces it.
 */
function consumeSessionToken() {
    const valid = (value) => value !== null && /^[a-f0-9]{64}$/i.test(value);
    const url = new URL(location.href);
    const tokens = new URLSearchParams(url.hash.slice(1)).getAll("token");
    if (url.hash) {
        url.hash = "";
        try {
            history.replaceState(history.state, "", url.pathname + url.search);
        }
        catch {
            // Do not connect if the credential could not be removed from history.
            return null;
        }
    }
    if (tokens.length === 1 && valid(tokens[0])) {
        try {
            sessionStorage.setItem(SESSION_TOKEN_KEY, tokens[0]);
        }
        catch {
            // Storage denied: the link still works for this load.
        }
        return tokens[0];
    }
    try {
        const stored = sessionStorage.getItem(SESSION_TOKEN_KEY);
        return valid(stored) ? stored : null;
    }
    catch {
        return null;
    }
}
function clearConnectionTimer() {
    if (connectionTimer !== null)
        window.clearTimeout(connectionTimer);
    connectionTimer = null;
}
function scheduleReconnect() {
    if (disposed || !sessionToken || reconnectTimer !== null)
        return;
    if (reconnectAttempts >= MAX_RECONNECT_ATTEMPTS) {
        setStatus(false, "status.connectionFailed");
        return;
    }
    const delay = Math.min(30_000, 1000 * 2 ** reconnectAttempts);
    reconnectAttempts += 1;
    setStatus(false, "status.reconnecting");
    reconnectTimer = window.setTimeout(() => {
        reconnectTimer = null;
        connect();
    }, delay);
}
function connect() {
    if (disposed)
        return;
    if (!sessionToken || !["http:", "https:"].includes(location.protocol)) {
        setStatus(false, "status.sessionRequired");
        return;
    }
    if (socket && (socket.readyState === WebSocket.CONNECTING || socket.readyState === WebSocket.OPEN)) {
        return;
    }
    const endpoint = new URL("/ws", location.href);
    endpoint.protocol = location.protocol === "https:" ? "wss:" : "ws:";
    let next;
    try {
        next = new WebSocket(endpoint, [SOCKET_PROTOCOL, `vera-auth.${sessionToken}`]);
    }
    catch {
        // Never retry without authentication or with a different host.
        setStatus(false, "status.connectionFailed");
        return;
    }
    socket = next;
    // Picture tiles arrive as binary frames; JSON snapshots keep arriving as
    // strings on the same socket.
    next.binaryType = "arraybuffer";
    let terminalFailure = false;
    connectionTimer = window.setTimeout(() => {
        connectionTimer = null;
        if (socket === next && next.readyState === WebSocket.CONNECTING)
            next.close();
    }, 10_000);
    next.onopen = () => {
        if (disposed || socket !== next)
            return;
        clearConnectionTimer();
        if (next.protocol !== SOCKET_PROTOCOL) {
            terminalFailure = true;
            setStatus(false, "status.sessionRejected");
            next.close(1002, "Unexpected protocol");
            return;
        }
        // A reconnect must re-arm the subscription: the server keeps no state
        // beyond a single socket.
        if (screenSubscribed)
            next.send(SCREEN_ON);
        if (audioSubscribed)
            next.send(AUDIO_ON);
        setStatus(true);
    };
    next.onclose = (event) => {
        if (socket !== next)
            return;
        clearConnectionTimer();
        socket = null;
        updateDebugTools(null, false);
        resetScreenPicture();
        if (disposed)
            return;
        if (terminalFailure || event.code === 1008 || event.code === 1002) {
            setStatus(false, "status.sessionRejected");
            return;
        }
        scheduleReconnect();
    };
    next.onerror = () => {
        if (socket === next && !disposed)
            next.close();
    };
    next.onmessage = (event) => {
        if (disposed || socket !== next)
            return;
        if (event.data instanceof ArrayBuffer) {
            // Both streams are binary and small enough to tell apart by magic: the
            // picture is megabytes, the audio a few kilobytes, so test audio first.
            if (event.data.byteLength >= AUDIO_HEADER_BYTES &&
                new DataView(event.data).getUint32(0, true) === AUDIO_MAGIC) {
                queueAudioBlock(event.data);
                return;
            }
            if (currentView === "screen")
                drawScreenTile(event.data);
            return;
        }
        if (typeof event.data !== "string")
            return;
        let snapshot;
        try {
            snapshot = JSON.parse(event.data);
        }
        catch {
            return;
        }
        if (!snapshot || typeof snapshot !== "object")
            return;
        if (snapshot.version !== SCHEMA_VERSION) {
            updateDebugTools(null, false);
            setStatus(true, "status.unsupported", { v: String(snapshot.version) });
            return;
        }
        if (!Array.isArray(snapshot.houses) || !Array.isArray(snapshot.spots))
            return;
        reconnectAttempts = 0;
        // A replaced world restarts the authoritative tick — the same boundary the
        // server resets its live window at — so the log buffers and the error chip
        // start over rather than carrying the previous match's count.
        if (lastSnapshot && snapshot.tick < lastSnapshot.tick)
            clearLogs();
        lastSnapshot = snapshot;
        updateDebugTools(snapshot, true);
        snapTicks += 1;
        acceptLogs(snapshot.logs);
        setStatus(true);
        // The detail view's history must keep flowing while the data wall shows,
        // or its charts restart at every switch.
        sampleHouseEconomy(snapshot);
        // The wall draws both of its pieces per snapshot. The chart only ran from
        // `renderDetail`, which is a view switch or a resize, so the cards moved
        // under a frozen trace.
        if (currentView === "detail") {
            drawEconomyChart(snapshot);
            renderDetailCards(snapshot);
        }
        // The modal repaints on its own, not through `renderDetail`: that path only
        // runs on a view switch or a resize, which froze the production gauges and
        // the squad list until the modal was reopened. It self-guards on an open
        // modal, so this costs nothing while none is showing.
        renderHouseModal();
        ensureMap3D()?.draw(snapshot);
        drawMapLegend(snapshot);
        if (snapshot.timing) {
            chartSamples.push({ tick: snapshot.timing.tick_ms, p99: snapshot.timing.p99_ms });
            if (chartSamples.length > CHART_WINDOW)
                chartSamples.shift();
        }
        updateHeader(snapshot);
        updateAlerts(snapshot);
        updateCost(snapshot);
        updateProcess(snapshot.process);
        updateTerrain(snapshot.debug);
        updatePopulation(snapshot);
        updateFrameProfile(snapshot.profile, snapshot.render);
        ingestHistory(snapshot);
        ingestReportPoints(snapshot);
        drawChart(snapshot.timing);
        // Live snapshots, so the report wall just rides the stream: no polling,
        // and no waiting for a match to end before it has anything to show.
        if (currentView === "report")
            renderReportSoon();
    };
}
// ------------------------------------------------------------ bootstrap
applyStaticTranslations();
window.requestAnimationFrame(screenPresentLoop);
syncSwitcher();
renderStatus();
setupViews();
setupHistoryChart();
setupPager();
setupDebugTools((envelope) => {
    if (socket?.readyState === WebSocket.OPEN)
        socket.send(JSON.stringify(envelope));
});
for (const button of document.querySelectorAll("#lang [data-locale]")) {
    button.addEventListener("click", () => {
        setLocale(button.dataset.locale);
    });
}
// A language switch re-renders every dynamic panel from the latest snapshot;
// the 3D scene is language-free and keeps running.
onLocaleChange(() => {
    syncSwitcher();
    renderStatus();
    // The detail cards bake labels into their DOM; force a structural rebuild.
    detailCardKeys = [];
    if (currentView === "detail" && lastSnapshot)
        renderDetailCards(lastSnapshot);
    renderHouseModal();
    if (currentView === "report")
        renderReportSoon();
    // Static translation just rewrote the picture's status label; put the live
    // size and tile rate back if a picture is already on screen.
    if (currentView === "screen")
        updateScreenMeta();
    if (!lastSnapshot)
        return;
    updateTerrain(lastSnapshot.debug);
    updatePopulation(lastSnapshot);
    updateFrameProfile(lastSnapshot.profile, lastSnapshot.render);
    drawChart(lastSnapshot.timing);
});
window.addEventListener("resize", () => {
    if (currentView === "detail" && lastSnapshot)
        renderDetail(lastSnapshot);
});
// One-second window on the push rate. A 1s period is already past every
// hidden-tab timer clamp, so the reading stays true when the tab is in the
// background.
const statusTimer = window.setInterval(() => {
    snapHz = snapTicks;
    snapTicks = 0;
    screenTilesHz = screenTiles;
    screenTiles = 0;
    if (currentView === "screen")
        updateScreenMeta();
    renderStatus();
    // A second without a snapshot is the same evidence the pill uses: the stream
    // is not carrying this match any more, so nothing the chips say is current.
    if (!statusOpen || snapHz === 0)
        markAlertsStale();
}, 1000);
sessionToken = consumeSessionToken();
connect();
window.addEventListener("pagehide", () => {
    disposed = true;
    updateDebugTools(null, false);
    sessionToken = null;
    window.clearInterval(statusTimer);
    if (screenSubscribeTimer !== null)
        window.clearInterval(screenSubscribeTimer);
    screenSubscribeTimer = null;
    if (reconnectTimer !== null)
        window.clearTimeout(reconnectTimer);
    reconnectTimer = null;
    clearConnectionTimer();
    if (reportRenderTimer !== null)
        window.clearTimeout(reportRenderTimer);
    reportRenderTimer = null;
    if (logSearchTimer !== null)
        window.clearTimeout(logSearchTimer);
    logSearchTimer = null;
    const previous = socket;
    socket = null;
    previous?.close(1000, "Dashboard closed");
});
window.addEventListener("pageshow", (event) => {
    if (event.persisted && disposed)
        setStatus(false, "status.sessionRequired");
});
/** Read-only handle for the screenshot harness: headless browsers refuse
 *  downloads, so this is the only way to assert on the generated report. It
 *  exposes no state the panel does not already render. */
window.veraReport = () => buildReportHtml(lastSnapshot);
/** Read-only handle for the screenshot harness, same contract as `veraReport`:
 *  the full report for the stored point nearest `tick`. */
window.veraPointReport =
    (tick) => pointReportHtml(tick);
