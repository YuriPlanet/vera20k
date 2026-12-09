// =========================================================================
// Real-Time 60 FPS Ultra-HD 8K 3D Spinning Planet Earth (WebGL2 + WebGL1)
// Non-interactive orbital blue Earth backdrop (no night city lights)
// Assets: /assets/earth/{8k_day.webp, 4k_clouds.webp}
// Attribution: Solar System Scope (CC BY 4.0) / NASA Visible Earth
// =========================================================================

export type BackdropMode = 'full' | 'low-power' | 'static';

export const EARTH_SPIN_RATE = 0.0063; // rad/s (~0.0010 turns/s = 0.36°/s classic top-left -> bottom-right spin)
export const PRECESS_RATE = 0.00018; // rad/s (~9.7 h ultra-subtle meridian drift; 35x slower than spin)
export const OBLIQ_DRIFT_RATE = 0.00011; // rad/s (~15.9 h ultra-subtle obliquity drift; 57x slower than spin)

// Periodic ~1-minute orbital magnetospheric aurora / violet hue sweep around Earth's limb
export const ATMO_PULSE_PERIOD_SEC = 60.0; // Repeats once every 60 seconds
export const ATMO_PULSE_DURATION_SEC = 32.0; // Smooth ~32s bloom, sweep, and fade (28s pure classic blue)
export const ATMO_PULSE_LEAD_IN_SEC = 12.0; // Calm classic-blue lead-in after launch before first sweep
const GOLDEN_ANGLE_RAD = 2.39996323;
/** How long a loaded texture waits for its off-thread decode before it is uploaded anyway. */
const TEXTURE_DECODE_WAIT_MS = 500;

export interface AtmoPulseState {
  /** Smooth C³ bell envelope in [0, 1] (0 during the 28s calm blue phase, 1 at crest). */
  strength: number;
  /** Monotonic sweep progress in [0, 1) across the active window (0 when inactive). */
  phase: number;
  /** Non-negative 0-based event counter used to vary aurora curtain harmonics each minute. */
  cycle: number;
}

/**
 * Computes the periodic ~1-minute atmospheric purple resonance envelope at `elapsedSec`
 * of active animation time. Spends 32s in a smooth C³ violet aurora bloom/sweep/fade
 * and rests at exact 0 for 28s of every 60s cycle.
 */
export function computeAtmoPulse(elapsedSec: number): AtmoPulseState {
  if (!Number.isFinite(elapsedSec) || elapsedSec < ATMO_PULSE_LEAD_IN_SEC) {
    return { strength: 0, phase: 0, cycle: 0 };
  }
  const shifted = elapsedSec - ATMO_PULSE_LEAD_IN_SEC;
  const cycle = Math.floor(shifted / ATMO_PULSE_PERIOD_SEC);
  const inCycle = shifted - cycle * ATMO_PULSE_PERIOD_SEC;
  if (inCycle >= ATMO_PULSE_DURATION_SEC) {
    return { strength: 0, phase: 0, cycle };
  }
  const phase = inCycle / ATMO_PULSE_DURATION_SEC;
  const bell = 0.5 - 0.5 * Math.cos(2.0 * Math.PI * phase);
  const strength = bell * bell * (3.0 - 2.0 * bell);
  return { strength, phase, cycle };
}

// =========================================================================
// RA2: Yuri's Revenge Cohesive Night-Side Under-Cloud & Atmospheric Glows
// - Strictly night/twilight cloud-veiled & coastline-hugging glows anchored
//   to 52 iconic RA2/YR world locations (sunlit continents stay untouched)
// =========================================================================

export type TacticalEventName =
  | 'none'
  | 'psychic-beacon'
  | 'chrono-shift'
  | 'weather-storm'
  | 'iron-curtain';

export const TACTICAL_SLOT_SEC = 9.5; // One localized night-side glow every 9.5s
export const TACTICAL_DURATION_SEC = 5.8; // ~5.8s active glow + 3.7s calm orbital pause
export const TACTICAL_LEAD_IN_SEC = 2.2; // Subtle initial settle before first glow

export interface Ra2Theater {
  readonly name: string;
  readonly lat: number;
  readonly lon: number;
  readonly q: readonly [number, number, number];
}

function latLonToBodyVec(latDeg: number, lonDeg: number): readonly [number, number, number] {
  const latRad = (latDeg * Math.PI) / 180;
  const lonRad = (lonDeg * Math.PI) / 180;
  const cosLat = Math.cos(latRad);
  return [cosLat * Math.sin(lonRad), Math.sin(latRad), cosLat * Math.cos(lonRad)];
}

const RAW_THEATERS: readonly (readonly [string, number, number])[] = [
  // North & Central America (RA2 Allied/Soviet/Yuri campaign theaters)
  ['Washington D.C.', 38.9, -77.0],
  ['New York', 40.7, -74.0],
  ['Chicago', 41.9, -87.6],
  ['St. Louis', 38.6, -90.2],
  ['Colorado Springs', 38.8, -104.8],
  ['San Francisco', 37.8, -122.4],
  ['Hollywood', 34.1, -118.3],
  ['Seattle', 47.6, -122.3],
  ['Florida Keys', 25.8, -80.2],
  ['Mexico City', 19.4, -99.1],
  ['Havana', 23.1, -82.4],
  ['Anchorage', 61.2, -149.9],
  // Europe (Allied/Soviet/Yuri strongholds)
  ['London', 51.5, -0.1],
  ['Paris', 48.9, 2.3],
  ['Black Forest', 48.0, 8.2],
  ['Berlin', 52.5, 13.4],
  ['Transylvania', 45.6, 25.6],
  ['Moscow', 55.8, 37.6],
  ['St. Petersburg', 59.9, 30.3],
  ['Volgograd', 48.7, 44.5],
  ['Murmansk', 68.9, 33.1],
  ['Madrid', 40.4, -3.7],
  // Africa & Middle East
  ['Cairo', 30.0, 31.2],
  ['Casablanca', 33.6, -7.6],
  ['Lagos', 6.5, 3.4],
  ['Nairobi', -1.3, 36.8],
  ['Cape Town', -33.9, 18.4],
  ['Riyadh', 24.7, 46.7],
  // Asia & Oceania
  ['Baikonur', 45.9, 63.3],
  ['Novosibirsk', 55.0, 82.9],
  ['Vladivostok', 43.1, 131.9],
  ['Kamchatka', 53.0, 158.6],
  ['Mumbai', 19.1, 72.9],
  ['Singapore', 1.3, 103.8],
  ['Beijing', 39.9, 116.4],
  ['Seoul', 37.6, 127.0],
  ['Tokyo', 35.7, 139.7],
  ['Darwin', -12.5, 130.8],
  ['Perth', -31.9, 115.9],
  ['Sydney', -33.9, 151.2],
  ['Melbourne', -37.8, 145.0],
  ['Wellington', -41.3, 174.8],
  // Pacific, Atlantic & Antarctic RA2:YR Campaign Bases (Easter Island, Antarctica Dominator, Pearl Harbor)
  ['Pearl Harbor', 21.3, -157.8],
  ['Guam', 13.4, 144.8],
  ['South Pacific', -17.5, -149.6],
  ['Easter Island', -27.1, -109.4],
  ['Reykjavik', 64.1, -21.9],
  ['Antarctic Peninsula', -64.8, -64.0],
  ['McMurdo', -77.8, 166.7],
  ['Queen Maud Land', -70.8, 11.8],
  // South America
  ['Bogota', 4.7, -74.1],
  ['Rio de Janeiro', -22.9, -43.2],
  ['Buenos Aires', -34.6, -58.4],
  ['Santiago', -33.4, -70.7],
];

export const RA2_THEATERS: readonly Ra2Theater[] = RAW_THEATERS.map(([name, lat, lon]) => ({
  name,
  lat,
  lon,
  q: latLonToBodyVec(lat, lon),
}));

const EVENT_NAMES: readonly TacticalEventName[] = [
  'none',
  'psychic-beacon',
  'chrono-shift',
  'weather-storm',
  'iron-curtain',
];

export interface TacticalScheduleState {
  /** 0 = inactive, 1 = Yuri Psychic Beacon, 2 = Allied Chronosphere, 3 = Weather Storm, 4 = Soviet Iron Curtain. */
  kind: 0 | 1 | 2 | 3 | 4;
  kindName: TacticalEventName;
  /** Smooth C¹/C² envelope in [0, 1] (0 between events). */
  env: number;
  /** Normalized progress in [0, 1) within the active event window. */
  phase: number;
  /** Monotonic 0-based event slot index (-1 during initial lead-in). */
  slot: number;
}

function smooth01(x: number): number {
  const t = Math.max(0, Math.min(1, x));
  return t * t * (3 - 2 * t);
}

export function computeTacticalSchedule(elapsedSec: number): TacticalScheduleState {
  if (!Number.isFinite(elapsedSec) || elapsedSec < TACTICAL_LEAD_IN_SEC) {
    return { kind: 0, kindName: 'none', env: 0, phase: 0, slot: -1 };
  }
  const shifted = elapsedSec - TACTICAL_LEAD_IN_SEC;
  const slot = Math.floor(shifted / TACTICAL_SLOT_SEC);
  const inSlot = shifted - slot * TACTICAL_SLOT_SEC;
  if (inSlot >= TACTICAL_DURATION_SEC) {
    return { kind: 0, kindName: 'none', env: 0, phase: 0, slot };
  }
  const phase = inSlot / TACTICAL_DURATION_SEC;
  const fadeIn = phase < 0.14 ? smooth01(phase / 0.14) : 1.0;
  const fadeOut = phase > 0.74 ? 1.0 - smooth01((phase - 0.74) / 0.26) : 1.0;
  const kind = (((slot % 4) + 4) % 4 + 1) as 1 | 2 | 3 | 4;
  return {
    kind,
    kindName: EVENT_NAMES[kind],
    env: fadeIn * fadeOut,
    phase,
    slot,
  };
}

export interface TheaterSelection {
  siteA: readonly [number, number, number];
  siteB: readonly [number, number, number];
  theaterIndexA: number;
  theaterIndexB: number;
}

// Matches shader camera/sphere/sun constants: ro=(0,0,3.60), focal=1.95, center=(0.47,-0.98,0), R=1.64
const SUN_LEN = Math.hypot(-0.94, 0.22, -0.26);
const SUN_X = -0.94 / SUN_LEN;
const SUN_Y = 0.22 / SUN_LEN;
const SUN_Z = -0.26 / SUN_LEN;

function worldNormalToBody(
  rotMat: Float32Array,
  nx: number,
  ny: number,
  nz: number
): readonly [number, number, number] {
  const qx = rotMat[0] * nx + rotMat[3] * ny + rotMat[6] * nz;
  const qy = rotMat[1] * nx + rotMat[4] * ny + rotMat[7] * nz;
  const qz = rotMat[2] * nx + rotMat[5] * ny + rotMat[8] * nz;
  const l = Math.hypot(qx, qy, qz) || 1;
  return [qx / l, qy / l, qz / l];
}

/**
 * Selects visible front-hemisphere continental RA2:YR theaters for `slot`, returning
 * unit 3D Earth body-space vectors (`q`-space) so effects stay locked to rotating geography.
 */
export function selectVisibleTheaters(
  rotMat: Float32Array,
  slot: number,
  prevTheaterIndex = -1,
  aspect = 1.6
): TheaterSelection {
  interface Candidate {
    idx: number;
    q: readonly [number, number, number];
    score: number;
  }
  const visible: Candidate[] = [];
  const safeSlot = Math.max(0, Math.floor(slot));
  const safeAspect = Number.isFinite(aspect) && aspect > 0.3 ? aspect : 1.6;
  const roz = 3.6 + Math.min(0.5, Math.max(0, (1.55 - safeAspect) * 0.55));
  const xMin = -Math.max(0.22, Math.min(0.68, 0.5 * safeAspect - 0.10));
  const xMax = Math.max(0.22, Math.min(0.74, 0.5 * safeAspect - 0.08));
  const xScale = Math.min(1, safeAspect / 1.55);

  for (let i = 0; i < RA2_THEATERS.length; i += 1) {
    const q = RA2_THEATERS[i].q;
    // Camera-space normal N = M^T * q
    const nx = rotMat[0] * q[0] + rotMat[1] * q[1] + rotMat[2] * q[2];
    const ny = rotMat[3] * q[0] + rotMat[4] * q[1] + rotMat[5] * q[2];
    const nz = rotMat[6] * q[0] + rotMat[7] * q[1] + rotMat[8] * q[2];

    const hx = 0.47 + 1.64 * nx;
    const hy = -0.98 + 1.64 * ny;
    const hz = 1.64 * nz;
    const vz = roz - hz;
    const vLen = Math.hypot(-hx, -hy, vz) || 1;
    const ndotv = (nx * -hx + ny * -hy + nz * vz) / vLen;
    if (ndotv <= 0.34) continue;

    const px = (hx / vz) * 1.95;
    const py = (hy / vz) * 1.95;
    if (px < xMin || px > xMax || py < -0.43 || py > 0.36) continue;

    const ndotl = nx * SUN_X + ny * SUN_Y + nz * SUN_Z;
    // Match shader nightOnly = 1 - smoothstep(-0.20, 0.02, ndotl) so every chosen site renders visibly
    if (ndotl > -0.05) continue;
    const lightingBonus = ndotl >= -0.78 && ndotl <= -0.14 ? 0.56 : 0.34;
    const variety = ((i * 17 + safeSlot * 23) % RA2_THEATERS.length) / RA2_THEATERS.length;
    const repeatPenalty = i === prevTheaterIndex ? -0.80 : 0.0;
    const score = ndotv * 0.34 + lightingBonus + variety * 0.68 + repeatPenalty;
    visible.push({ idx: i, q, score });
  }

  visible.sort((a, b) => b.score - a.score);

  let siteA: readonly [number, number, number];
  let idxA = -1;
  if (visible.length > 0) {
    siteA = visible[0].q;
    idxA = visible[0].idx;
  } else {
    // Strictly night-hemisphere fallback normal (nx >= 0.01 ensures ndotl <= -0.10 -> nightOnly >= 0.57)
    const fx = (0.03 + 0.03 * Math.sin(safeSlot * 1.9 + 0.4)) * xScale;
    const fy = 0.42 + 0.08 * Math.cos(safeSlot * 2.3 + 1.1);
    const fz = Math.sqrt(Math.max(0.08, 1 - fx * fx - fy * fy));
    siteA = worldNormalToBody(rotMat, fx, fy, fz);
  }

  let siteB: readonly [number, number, number] | null = null;
  let idxB = -1;
  for (let j = 0; j < visible.length; j += 1) {
    const cand = visible[j];
    if (cand.idx === idxA) continue;
    const chord = Math.hypot(cand.q[0] - siteA[0], cand.q[1] - siteA[1], cand.q[2] - siteA[2]);
    if (chord >= 0.20 && chord <= 0.80) {
      siteB = cand.q;
      idxB = cand.idx;
      break;
    }
  }

  if (!siteB) {
    // Companion night theater separated cleanly along latitude while staying strictly in night (bxRaw >= 0.01)
    const ax = rotMat[0] * siteA[0] + rotMat[1] * siteA[1] + rotMat[2] * siteA[2];
    const ay = rotMat[3] * siteA[0] + rotMat[4] * siteA[1] + rotMat[5] * siteA[2];
    const bxLimL = 0.01 * xScale;
    const bxLimR = 0.07 * xScale;
    const bxRaw = Math.max(bxLimL, Math.min(bxLimR, ax > 0.04 * xScale ? bxLimL : bxLimR));
    const byRaw = ay > 0.44 ? Math.max(0.28, ay - 0.18) : Math.min(0.60, Math.max(0.46, ay + 0.18));
    const bzRaw = Math.sqrt(Math.max(0.12, 1 - bxRaw * bxRaw - byRaw * byRaw));
    const bLen = Math.hypot(bxRaw, byRaw, bzRaw) || 1;
    siteB = worldNormalToBody(rotMat, bxRaw / bLen, byRaw / bLen, bzRaw / bLen);
  }

  return { siteA, siteB, theaterIndexA: idxA, theaterIndexB: idxB };
}

// Classic view orientation from the original launcher (tiltX = +0.25, tiltZ = -0.05):
// keeps the screen-space spin axis strictly top-left -> bottom-right at every instant.
const VIEW_TILT_X = 0.25;
const VIEW_TILT_Z = -0.05;

function mulMat3Col(
  a0: number, a1: number, a2: number,
  a3: number, a4: number, a5: number,
  a6: number, a7: number, a8: number,
  b0: number, b1: number, b2: number,
  b3: number, b4: number, b5: number,
  b6: number, b7: number, b8: number,
  out: Float32Array
): Float32Array {
  out[0] = a0 * b0 + a3 * b1 + a6 * b2;
  out[1] = a1 * b0 + a4 * b1 + a7 * b2;
  out[2] = a2 * b0 + a5 * b1 + a8 * b2;

  out[3] = a0 * b3 + a3 * b4 + a6 * b5;
  out[4] = a1 * b3 + a4 * b4 + a7 * b5;
  out[5] = a2 * b3 + a5 * b4 + a8 * b5;

  out[6] = a0 * b6 + a3 * b7 + a6 * b8;
  out[7] = a1 * b6 + a4 * b7 + a7 * b8;
  out[8] = a2 * b6 + a5 * b7 + a8 * b8;
  return out;
}

// Precomputed column-major R_view = R_x(-VIEW_TILT_X) * R_z(-VIEW_TILT_Z)
const R_VIEW = (() => {
  const cz = Math.cos(-VIEW_TILT_Z);
  const sz = Math.sin(-VIEW_TILT_Z);
  const cx = Math.cos(-VIEW_TILT_X);
  const sx = Math.sin(-VIEW_TILT_X);
  return mulMat3Col(
    1, 0, 0,  0, cx, sx,  0, -sx, cx,
    cz, sz, 0,  -sz, cz, 0,  0, 0, 1,
    new Float32Array(9)
  );
})();

/**
 * Computes column-major 3x3 orthonormal rotation matrix:
 *   M = R_y(precess) * R_x(obliquity(obliqPhase)) * R_y(-spin) * R_view
 * for WebGL `uniformMatrix3fv(uRot, false, out)`.
 * Because `R_y(-spin)` acts right next to the fixed classic `R_view`, screen-space motion
 * always glides smoothly top-left -> bottom-right while the slow left-side geographic
 * transform gently varies the path across all continents and poles.
 */
export function computeEarthRotationMatrix(
  spin: number,
  precess: number,
  obliqPhase: number,
  out: Float32Array = new Float32Array(9)
): Float32Array {
  // Step 1: S = R_y(-spin) * R_view
  const cs = Math.cos(-spin);
  const ss = Math.sin(-spin);
  const s0 = cs * R_VIEW[0] + ss * R_VIEW[2];
  const s1 = R_VIEW[1];
  const s2 = -ss * R_VIEW[0] + cs * R_VIEW[2];
  const s3 = cs * R_VIEW[3] + ss * R_VIEW[5];
  const s4 = R_VIEW[4];
  const s5 = -ss * R_VIEW[3] + cs * R_VIEW[5];
  const s6 = cs * R_VIEW[6] + ss * R_VIEW[8];
  const s7 = R_VIEW[7];
  const s8 = -ss * R_VIEW[6] + cs * R_VIEW[8];

  // Step 2: G = R_y(precess) * R_x(obliquity)
  const obliq = 0.95 + 0.70 * Math.sin(obliqPhase);
  const co = Math.cos(obliq);
  const so = Math.sin(obliq);
  const cp = Math.cos(precess);
  const sp = Math.sin(precess);
  // R_x(obliq) cols: (1,0,0), (0,co,so), (0,-so,co)
  // R_y(precess) * R_x(obliq) cols:
  const g0 = cp;
  const g1 = 0;
  const g2 = -sp;
  const g3 = sp * so;
  const g4 = co;
  const g5 = cp * so;
  const g6 = sp * co;
  const g7 = -so;
  const g8 = cp * co;

  // Step 3: M = G * S
  return mulMat3Col(
    g0, g1, g2,  g3, g4, g5,  g6, g7, g8,
    s0, s1, s2,  s3, s4, s5,  s6, s7, s8,
    out
  );
}

export interface EarthController {
  setPaused(reason: string, paused: boolean): void;
  setMode(mode: BackdropMode): void;
  isPaused(): boolean;
  getMode(): BackdropMode;
  /**
   * Settles once the globe has drawn its first frame, or once it is clear that it never will (no
   * canvas, no WebGL, a texture that failed to load), so startup can show the page together with it.
   */
  whenFirstFrame(): Promise<void>;
}

export interface AtmoVioletCssValues {
  clamped: number;
  active: boolean;
  css: string;
  glowAlphaInner: string;
  glowAlphaOuter: string;
}

/**
 * Clamps and formats the shared atmospheric violet envelope into CSS custom property values.
 * Threshold `>= 0.005` guarantees active frames always format to `>= '0.01'` (never `'0.00'`)
 * while keeping DOM mutations minimal (~0.26° per step on the 20K logo).
 */
export function formatAtmoVioletCss(strength: number): AtmoVioletCssValues {
  const clamped = Number.isFinite(strength) ? Math.min(1, Math.max(0, strength)) : 0;
  const active = clamped >= 0.005;
  if (!active) {
    return { clamped: 0, active: false, css: '0', glowAlphaInner: '0', glowAlphaOuter: '0' };
  }
  return {
    clamped,
    active: true,
    css: clamped.toFixed(2),
    glowAlphaInner: (clamped * 0.72).toFixed(3),
    glowAlphaOuter: (clamped * 0.42).toFixed(3),
  };
}

export interface AtmoVioletTargets {
  glowEl?: HTMLElement | null;
  logoTargets?: readonly (HTMLElement | null)[];
}

function resolveDefaultLogoTargets(): HTMLElement[] {
  if (typeof document === 'undefined') return [];
  const targets: HTMLElement[] = [];
  const brandBtn = document.getElementById('brand-home-btn');
  if (brandBtn) targets.push(brandBtn);
  const overlayLogo = document.querySelector<HTMLElement>('#launch-transition-overlay .brand-logo-aurora');
  if (overlayLogo) targets.push(overlayLogo);
  return targets;
}

/**
 * Synchronizes `--atmo-violet` and pre-scaled drop-shadow alpha custom properties directly onto
 * the cached leaf elements (`#earth-glow`, `#brand-home-btn`, and the launch-overlay logo) rather
 * than mutating `<html>` on every animation frame, while toggling `atmo-violet-active` on `<html>`
 * only twice per minute (on aurora enter/exit).
 */
export function applyAtmoVioletDom(strength: number, targets?: AtmoVioletTargets): string {
  const fmt = formatAtmoVioletCss(strength);
  const root = typeof document !== 'undefined' ? document.documentElement : null;
  if (root) {
    root.classList.toggle('atmo-violet-active', fmt.active);
  }
  const targetGlow =
    targets && 'glowEl' in targets
      ? targets.glowEl
      : typeof document !== 'undefined'
        ? document.getElementById('earth-glow')
        : null;
  targetGlow?.style.setProperty('--atmo-violet', fmt.css);

  const logoEls =
    targets && targets.logoTargets !== undefined
      ? targets.logoTargets
      : resolveDefaultLogoTargets();
  for (const el of logoEls) {
    if (!el) continue;
    el.style.setProperty('--atmo-violet', fmt.css);
    el.style.setProperty('--atmo-violet-glow-a', fmt.glowAlphaInner);
    el.style.setProperty('--atmo-violet-glow-b', fmt.glowAlphaOuter);
  }
  return fmt.css;
}

function createNoopController(initialMode: BackdropMode = 'full'): EarthController {
  const pauseReasons = new Set<string>();
  let mode: BackdropMode = initialMode;
  applyAtmoVioletDom(0);
  const syncClasses = () => {
    const paused = mode === 'static' || pauseReasons.size > 0;
    document.body.classList.toggle('backdrop-paused', paused);
    document.body.classList.toggle('backdrop-static', mode === 'static');
  };
  syncClasses();
  return {
    setPaused(reason, paused) {
      if (paused) pauseReasons.add(reason);
      else pauseReasons.delete(reason);
      syncClasses();
    },
    setMode(next) {
      mode = next;
      syncClasses();
    },
    isPaused() {
      return mode === 'static' || pauseReasons.size > 0;
    },
    getMode() {
      return mode;
    },
    whenFirstFrame() {
      return Promise.resolve();
    },
  };
}

export function initSpinningEarth(initialMode: BackdropMode = 'full'): EarthController {
  const canvas = document.getElementById('earth-canvas') as HTMLCanvasElement | null;
  if (!canvas) return createNoopController(initialMode);

  const ctxOpts: WebGLContextAttributes = {
    alpha: false,
    antialias: false,
    powerPreference: 'high-performance',
  };

  let isGL2 = true;
  let gl: WebGL2RenderingContext | WebGLRenderingContext | null = canvas.getContext(
    'webgl2',
    ctxOpts
  ) as WebGL2RenderingContext | null;
  if (!gl) {
    isGL2 = false;
    gl =
      (canvas.getContext('webgl', ctxOpts) as WebGLRenderingContext | null) ||
      (canvas.getContext('experimental-webgl', ctxOpts) as WebGLRenderingContext | null);
  }
  if (!gl) return createNoopController(initialMode); // Keeps static #earth-backdrop cosmic gradient fallback seamlessly

  const glCtx = gl;

  const vsSrc = isGL2
    ? `#version 300 es
      in vec2 aPos;
      out vec2 vUv;
      void main() {
        vUv = aPos * 0.5 + 0.5;
        gl_Position = vec4(aPos, 0.0, 1.0);
      }
    `
    : `
      attribute vec2 aPos;
      varying vec2 vUv;
      void main() {
        vUv = aPos * 0.5 + 0.5;
        gl_Position = vec4(aPos, 0.0, 1.0);
      }
    `;

  const fsHeader = isGL2
    ? `#version 300 es
      precision highp float;
      in vec2 vUv;
      out vec4 fragColor;
    `
    : `
      precision highp float;
      varying vec2 vUv;
    `;

  const fsSampleFns = isGL2
    ? `
      vec3 sampleOffset(sampler2D tex, vec2 uv, vec2 duvdx, vec2 duvdy) {
        return textureGrad(tex, vec2(fract(uv.x), clamp(uv.y, 0.0005, 0.9995)), duvdx, duvdy).rgb;
      }
    `
    : `
      vec3 sampleOffset(sampler2D tex, vec2 uv, vec2 duvdx, vec2 duvdy) {
        return texture2D(tex, vec2(fract(uv.x), clamp(uv.y, 0.0005, 0.9995))).rgb;
      }
    `;

  const fsBody = `
    uniform vec2 uRes;
    uniform mat3 uRot;
    uniform float uCloudSpin;
    uniform float uAtmoPulse;
    uniform float uAtmoPhase;
    uniform float uAtmoSeed;
    uniform float uEventKind;
    uniform float uEventEnv;
    uniform float uEventPhase;
    uniform vec3 uEventSiteA;
    uniform vec3 uEventSiteB;
    uniform float uNightActive;
    uniform float uBeaconPulse;
    uniform sampler2D uDayTex;
    uniform sampler2D uCloudTex;

    const float PI = 3.14159265359;
    const vec2 TEXEL_8K = vec2(1.0 / 8192.0, 1.0 / 4096.0);

    // Organic terrain-clustered night glow veiled under real 4K clouds (zero geometric circles)
    vec3 evalNightOutpost(
      vec3 q,
      vec3 site,
      vec3 factionCol,
      float phaseOff,
      float cloudAlpha,
      float landMask,
      float microCluster
    ) {
      vec3 diff = q - normalize(site);
      float dSq = dot(diff, diff);
      if (dSq > 0.0014) return vec3(0.0);
      float pulse = 0.78 + 0.22 * sin(uBeaconPulse + phaseOff);
      float groundFiligree = exp(-dSq * 38000.0) * (0.25 + 0.95 * microCluster) * landMask * 0.46;
      float cloudDiffused = exp(-dSq * 4800.0) * (0.10 + 0.52 * cloudAlpha) * (0.35 + 0.65 * landMask) * 0.38;
      return factionCol * (groundFiligree * (1.0 - cloudAlpha * 0.82) + cloudDiffused) * pulse;
    }

    float hash21(vec2 p) {
      p = fract(p * vec2(234.34, 435.345));
      p += dot(p, p + 34.23);
      return fract(p.x * p.y);
    }

    float oceanNoise(vec3 p) {
      vec3 i = floor(p);
      vec3 f = fract(p);
      f = f * f * (3.0 - 2.0 * f);
      float n000 = hash21(i.xy + i.z * 37.0);
      float n100 = hash21(i.xy + vec2(1.0, 0.0) + i.z * 37.0);
      float n010 = hash21(i.xy + vec2(0.0, 1.0) + i.z * 37.0);
      float n110 = hash21(i.xy + vec2(1.0, 1.0) + i.z * 37.0);
      float n001 = hash21(i.xy + (i.z + 1.0) * 37.0);
      float n101 = hash21(i.xy + vec2(1.0, 0.0) + (i.z + 1.0) * 37.0);
      float n011 = hash21(i.xy + vec2(0.0, 1.0) + (i.z + 1.0) * 37.0);
      float n111 = hash21(i.xy + vec2(1.0, 1.0) + (i.z + 1.0) * 37.0);
      float nx00 = mix(n000, n100, f.x);
      float nx10 = mix(n010, n110, f.x);
      float nx01 = mix(n001, n101, f.x);
      float nx11 = mix(n011, n111, f.x);
      return mix(mix(nx00, nx10, f.y), mix(nx01, nx11, f.y), f.z);
    }

    ${fsSampleFns}

    vec3 renderStars(vec2 sp) {
      vec3 col = vec3(0.001, 0.003, 0.008);

      // Whisper-subtle deep-space nebula dust band (harmonizes with sapphire/violet atmosphere)
      float neb1 = oceanNoise(vec3(sp * 2.4 + vec2(1.7, -0.8), 1.3));
      float neb2 = oceanNoise(vec3(sp * 5.6 - vec2(0.9, 2.1), 3.7));
      float dust = smoothstep(0.28, 0.86, neb1 * 0.65 + neb2 * 0.35);
      vec3 dustTint = mix(vec3(0.0035, 0.0085, 0.022), vec3(0.010, 0.005, 0.026), uAtmoPulse * 0.75);
      col += dustTint * dust;

      vec2 g1 = sp * 240.0;
      vec2 id1 = floor(g1);
      vec2 f1 = fract(g1) - 0.5;
      float r1 = hash21(id1);
      if (r1 > 0.968) {
        vec2 off = vec2(hash21(id1 + 11.3), hash21(id1 + 27.9)) - 0.5;
        float d = length(f1 - off * 0.65);
        float br = smoothstep(0.18, 0.02, d) * pow((r1 - 0.968) / 0.032, 0.85);
        vec3 tint = mix(vec3(0.76, 0.88, 1.0), vec3(0.96, 0.97, 1.0), hash21(id1 + 5.1));
        col += tint * br * 0.95;
      }

      vec2 g2 = sp * 118.0 + vec2(31.4, 17.8);
      vec2 id2 = floor(g2);
      vec2 f2 = fract(g2) - 0.5;
      float r2 = hash21(id2);
      if (r2 > 0.984) {
        vec2 off = vec2(hash21(id2 + 7.2), hash21(id2 + 23.1)) - 0.5;
        float d = length(f2 - off * 0.60);
        float br = smoothstep(0.15, 0.015, d) * ((r2 - 0.984) / 0.016);
        vec3 tint = mix(vec3(0.76, 0.88, 1.0), vec3(0.96, 0.97, 1.0), hash21(id2 + 9.4));
        col += tint * br * 1.40;
      }

      vec2 g3 = sp * 50.0 + vec2(17.3, 9.1);
      vec2 id3 = floor(g3);
      vec2 f3 = fract(g3) - 0.5;
      float r3 = hash21(id3);
      if (r3 > 0.992) {
        vec2 off = vec2(hash21(id3 + 3.7), hash21(id3 + 19.4)) - 0.5;
        float d = length(f3 - off * 0.55);
        float tw = 0.82 + 0.18 * sin(uCloudSpin * 18.0 + r3 * 90.0);
        float core = smoothstep(0.095, 0.01, d);
        float halo = exp(-d * 18.0) * 0.24;
        vec3 tint = mix(vec3(0.76, 0.88, 1.0), vec3(0.96, 0.97, 1.0), hash21(id3 + 2.3));
        col += tint * (core + halo) * tw * 1.80;
      }
      return col;
    }

    vec3 aces(vec3 x) {
      return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
    }

    void main() {
      float aspect = uRes.x / max(uRes.y, 1.0);
      vec2 p = (vUv - 0.5) * vec2(aspect, 1.0);

      float narrowAdj = clamp((1.55 - aspect) * 0.55, 0.0, 0.50);
      vec3 ro = vec3(0.0, 0.0, 3.60 + narrowAdj);
      vec3 rd = normalize(vec3(p.x, p.y, -1.95));

      vec3 center = vec3(0.47, -0.98, 0.0);
      float R = 1.64;
      vec3 sunDir = normalize(vec3(-0.94, 0.22, -0.26));

      vec3 col = renderStars(p);

      vec3 oc = ro - center;
      float b = dot(oc, rd);
      float c = dot(oc, oc) - R * R;
      float disc = b * b - c;

      float tClosest = max(-b, 0.0);
      vec3 closestPt = ro + rd * tClosest;
      float distToCenter = length(closestPt - center);

      // Travelling magnetospheric wave direction sweeping left -> crown -> twilight right
      float sweepAngle = mix(3.15, 0.55, uAtmoPhase);
      vec2 waveDir = vec2(cos(sweepAngle), sin(sweepAngle));

      if (disc > 0.0) {
        float t = -b - sqrt(disc);
        vec3 hit = ro + rd * t;
        vec3 N = normalize(hit - center);
        vec3 V = normalize(ro - hit);
        float ndotl = dot(N, sunDir);
        float ndotv = max(dot(N, V), 0.0);

        vec3 q = uRot * N;

        float lon = atan(q.x, abs(q.x) + abs(q.z) < 1e-6 ? 1.0 : q.z) / (2.0 * PI) + 0.5;
        float lat = acos(clamp(q.y, -1.0, 1.0)) / PI;
        vec2 earthUv = vec2(lon, lat);
        vec2 cloudUv = vec2(lon - uCloudSpin, lat);

        ${
          isGL2
            ? `
        vec2 duvdx = dFdx(earthUv);
        vec2 duvdy = dFdy(earthUv);
        duvdx.x = fract(duvdx.x + 0.5) - 0.5;
        duvdy.x = fract(duvdy.x + 0.5) - 0.5;
        vec2 dcuvdx = dFdx(cloudUv);
        vec2 dcuvdy = dFdy(cloudUv);
        dcuvdx.x = fract(dcuvdx.x + 0.5) - 0.5;
        dcuvdy.x = fract(dcuvdy.x + 0.5) - 0.5;
        `
            : `
        vec2 duvdx = vec2(0.0); vec2 duvdy = vec2(0.0);
        vec2 dcuvdx = vec2(0.0); vec2 dcuvdy = vec2(0.0);
        `
        }

        vec3 dayTex = sampleOffset(uDayTex, earthUv, duvdx, duvdy);

        float minC = min(dayTex.r, min(dayTex.g, dayTex.b));
        float maxRG = max(dayTex.r, dayTex.g);
        float isIce = smoothstep(0.56, 0.78, minC);
        float isOcean = smoothstep(0.04, 0.16, dayTex.b - maxRG) * (1.0 - isIce);

        float poleFade = smoothstep(0.02, 0.09, lat) * (1.0 - smoothstep(0.90, 0.98, lat));

        // Subtle 8K topographic mountain relief shading on continents (faded near exact poles)
        vec3 dR = sampleOffset(uDayTex, earthUv + vec2(TEXEL_8K.x * 1.5, 0.0), duvdx, duvdy);
        vec3 dL = sampleOffset(uDayTex, earthUv - vec2(TEXEL_8K.x * 1.5, 0.0), duvdx, duvdy);
        vec3 dU = sampleOffset(uDayTex, earthUv - vec2(0.0, TEXEL_8K.y * 1.5), duvdx, duvdy);
        vec3 dD = sampleOffset(uDayTex, earthUv + vec2(0.0, TEXEL_8K.y * 1.5), duvdx, duvdy);
        float hR = dot(dR, vec3(0.3, 0.5, 0.2));
        float hL = dot(dL, vec3(0.3, 0.5, 0.2));
        float hU = dot(dU, vec3(0.3, 0.5, 0.2));
        float hD = dot(dD, vec3(0.3, 0.5, 0.2));
        float relief = clamp(1.0 + ((hL - hR) * 1.2 + (hU - hD) * 0.6) * (1.0 - isOcean) * poleFade * 1.15, 0.80, 1.24);

        // Deep orbital sapphire-blue ocean locked directly to Earth body coordinates q
        float bathy = oceanNoise(q * 5.2) * 0.65
                    + oceanNoise(q * 11.5 + vec3(3.1, 1.7, 4.3)) * 0.35;
        vec3 oceanDeep = (vec3(0.006, 0.024, 0.088) + dayTex * vec3(0.045, 0.135, 0.265))
                       * (0.84 + 0.32 * bathy);
        float shallow = smoothstep(0.18, 0.42, dayTex.g) * isOcean;
        oceanDeep = mix(oceanDeep, dayTex * vec3(0.62, 0.90, 1.12), shallow * 0.80);

        vec3 landRich = pow(dayTex, vec3(1.10)) * vec3(1.02, 1.03, 1.04) * relief;
        vec3 iceRich  = dayTex * vec3(0.98, 1.03, 1.12) * (0.94 + 0.12 * relief);
        vec3 albedo = mix(landRich, oceanDeep, isOcean);
        albedo = mix(albedo, iceRich, isIce);

        // 4K drifting satellite clouds + 3D cast drop-shadow
        float cloudRaw = sampleOffset(uCloudTex, cloudUv, dcuvdx, dcuvdy).r;
        float cloudAlpha = smoothstep(0.20, 0.90, cloudRaw) * poleFade * 0.78;

        vec2 shadowUv = cloudUv + vec2(0.0018, -0.0009);
        float cloudShadRaw = sampleOffset(uCloudTex, shadowUv, dcuvdx, dcuvdy).r;
        float cloudShadow = smoothstep(0.24, 0.88, cloudShadRaw) * poleFade;
        float cloudLitBump = clamp(1.0 + (cloudRaw - cloudShadRaw) * 0.55, 0.84, 1.18);

        float dayDiff = smoothstep(-0.08, 0.48, ndotl);
        float dayMask = smoothstep(-0.07, 0.14, ndotl);
        float nightMask = smoothstep(0.06, -0.14, ndotl);
        float termGlow = exp(-pow((ndotl + 0.01) * 14.0, 2.0));

        float shadowMul = 1.0 - cloudShadow * (1.0 - cloudAlpha * 0.78) * 0.44 * dayMask;
        vec3 surfaceLit = albedo * shadowMul * (pow(dayDiff, 0.66) * 1.62);

        vec3 H = normalize(sunDir + V);
        float ndoth = max(dot(N, H), 0.0);
        float oceanMaskLit = isOcean * (1.0 - cloudAlpha * 0.88) * smoothstep(0.02, 0.40, ndotl);
        surfaceLit += vec3(0.74, 0.90, 1.0) * (pow(ndoth, 96.0) * 0.42 + pow(ndoth, 18.0) * 0.14) * oceanMaskLit;

        float cloudDiff = smoothstep(-0.09, 0.36, ndotl);
        vec3 cloudTint = mix(vec3(0.94, 0.98, 1.03), vec3(0.68, 0.84, 1.02), termGlow * 0.26);
        vec3 cloudLit = cloudTint * pow(cloudDiff, 0.58) * 1.72 * cloudLitBump;
        vec3 dayCol = mix(surfaceLit, cloudLit, cloudAlpha);

        // Clean deep-blue night hemisphere (no city lights / streetlights)
        vec3 nightBase = vec3(0.0015, 0.004, 0.011)
                       + vec3(0.006, 0.012, 0.024) * (1.0 - isOcean) * (1.0 - isIce * 0.4)
                       + vec3(0.008, 0.016, 0.032) * cloudAlpha * smoothstep(-0.48, 0.12, ndotl);

        vec3 planetCol = dayCol + nightBase * nightMask;

        // Strictly night & deep-twilight atmospheric/under-cloud integration (sunlit continents remain 100% untouched)
        float nightOnly = 1.0 - smoothstep(-0.20, 0.02, ndotl);
        float landMask = (1.0 - isOcean) * (1.0 - isIce * 0.85);
        float cloudRelief = clamp((cloudRaw - cloudShadRaw) * 2.4 + 0.35, 0.0, 1.25);

        // 1) Whisper-subtle organic sub-cloud faction command regions on the dark night hemisphere
        if (nightOnly > 0.002 && uNightActive > 0.5) {
          float microCluster = smoothstep(0.42, 0.80, oceanNoise(q * 130.0));
          // Cohesive launcher palette: soft cerulean cyan, warm copper-amber, muted amethyst
          vec3 cAllied = vec3(0.28, 0.72, 1.06);
          vec3 cSoviet = vec3(1.02, 0.38, 0.18);
          vec3 cYuri   = vec3(0.68, 0.34, 1.04);
          vec3 outposts = vec3(0.0);
          outposts += evalNightOutpost(q, vec3(-0.7583, 0.6280, 0.1751), cAllied, 0.0, cloudAlpha, landMask, microCluster);
          outposts += evalNightOutpost(q, vec3(-0.0011, 0.7826, 0.6225), cAllied, 1.7, cloudAlpha, landMask, microCluster);
          outposts += evalNightOutpost(q, vec3(0.5256, 0.5835, -0.6191), cAllied, 3.1, cloudAlpha, landMask, microCluster);
          outposts += evalNightOutpost(q, vec3(0.3999, -0.5577, -0.7273), cAllied, 4.6, cloudAlpha, landMask, microCluster);
          outposts += evalNightOutpost(q, vec3(0.3429, 0.8271, 0.4454), cSoviet, 0.8, cloudAlpha, landMask, microCluster);
          outposts += evalNightOutpost(q, vec3(-0.9117, 0.3923, 0.1216), cSoviet, 2.3, cloudAlpha, landMask, microCluster);
          outposts += evalNightOutpost(q, vec3(0.6872, 0.6414, -0.3412), cSoviet, 3.9, cloudAlpha, landMask, microCluster);
          outposts += evalNightOutpost(q, vec3(0.5435, 0.6833, -0.4876), cSoviet, 5.2, cloudAlpha, landMask, microCluster);
          outposts += evalNightOutpost(q, vec3(0.3023, 0.7145, 0.6310), cYuri, 1.2, cloudAlpha, landMask, microCluster);
          outposts += evalNightOutpost(q, vec3(0.4486, 0.5000, 0.7408), cYuri, 2.8, cloudAlpha, landMask, microCluster);
          outposts += evalNightOutpost(q, vec3(-0.8396, -0.4555, -0.2957), cYuri, 4.2, cloudAlpha, landMask, microCluster);
          outposts += evalNightOutpost(q, vec3(-0.6672, 0.6129, -0.4234), cYuri, 5.7, cloudAlpha, landMask, microCluster);
          planetCol += outposts * nightOnly;
        }

        // 2) High-latitude night/twilight polar auroral curtains (bridges the dark globe surface into the 1-min purple limb)
        if (nightOnly > 0.002 && uAtmoPulse > 0.002) {
          float absLat = abs(q.y);
          float ovalD = (absLat - 0.79) / 0.095;
          float ovalBand = exp(-ovalD * ovalD) * smoothstep(0.55, 0.72, absLat);
          if (ovalBand > 0.002) {
            float aurFlow = uAtmoPhase * 7.6 + uAtmoSeed;
            float aurLon = lon * 2.0 * PI;
            float fold1 = sin(aurLon * 7.0 - aurFlow + sin(aurLon * 3.0 + aurFlow * 0.6) * 1.4);
            float fold2 = cos(aurLon * 13.0 + aurFlow * 1.2 + sin(aurLon * 5.0) * 1.1);
            float veil = pow(max(0.5 + 0.30 * fold1 + 0.20 * fold2, 0.0), 2.1);
            float chapman = min(1.0 / max(ndotv, 0.26), 3.2) * 0.42;
            vec3 polarAur = mix(vec3(0.24, 0.38, 0.96), vec3(0.56, 0.24, 1.02), veil);
            // Floats above the night clouds while softly tinting cloud tops underneath
            planetCol += polarAur * ovalBand * veil * chapman * uAtmoPulse * nightOnly * (0.28 + 0.22 * cloudAlpha);
          }
        }

        // 3) Organic cloud-veiled & coastline-hugging night phenomena (zero geometric bullseye circles)
        if (uEventEnv > 0.001 && nightOnly > 0.002) {
          float w1 = oceanNoise(q * 32.0 + vec3(uEventPhase * 0.8));
          float w2 = oceanNoise(q * 74.0 - vec3(uEventPhase * 1.3));
          float terrainDetail = clamp(abs(hL - hR) * 14.0 + abs(hU - hD) * 10.0 + w2 * 0.55, 0.15, 1.25);

          if (uEventKind < 1.5) {
            // Yuri sub-cloud amethyst surge: soft organically warped atmospheric bloom lighting real 4K cloud undersides
            float dA = length(q - uEventSiteA);
            if (dA < 0.13) {
              float dOrg = max(dA + (w1 - 0.5) * 0.026 + (cloudRaw - 0.45) * 0.016, 0.0);
              float coreGlow = exp(-(dOrg * dOrg) / (0.018 * 0.018)) * (0.35 + 0.65 * terrainDetail) * (0.35 + 0.65 * landMask);
              float driftWave = sin(dOrg * 95.0 - uEventPhase * 7.5 + w1 * 2.6) * 0.5 + 0.5;
              float mistAura = exp(-(dOrg * dOrg) / (0.052 * 0.052)) * (0.42 + 0.58 * driftWave * w2);
              vec3 clearPart = vec3(0.68, 0.30, 1.06) * coreGlow * (1.0 - cloudAlpha * 0.80) * 0.42;
              vec3 cloudPart = mix(vec3(0.46, 0.18, 0.92), vec3(0.76, 0.44, 1.10), cloudRelief * 0.65)
                             * (0.16 + 0.92 * cloudAlpha) * mistAura * 0.52;
              planetCol += (clearPart + cloudPart) * uEventEnv * nightOnly;
            }
          } else if (uEventKind < 2.5) {
            // Allied Chrono ionospheric cloud-scatter: paired soft cerulean sub-cloud blooms + gossamer upper-air wisp
            float dA = length(q - uEventSiteA);
            if (dA < 0.12) {
              float dOrgA = max(dA + (w1 - 0.5) * 0.024, 0.0);
              float inEnv = smoothstep(0.0, 0.14, uEventPhase) * (1.0 - smoothstep(0.46, 0.72, uEventPhase));
              float crestA = exp(-((uEventPhase - 0.30) * (uEventPhase - 0.30)) / (0.14 * 0.14));
              float bloomA = exp(-(dOrgA * dOrgA) / (0.044 * 0.044)) * (0.35 * inEnv + 0.75 * crestA);
              float coreA = exp(-(dOrgA * dOrgA) / (0.013 * 0.013)) * (0.30 + 0.70 * w2) * (0.3 + 0.7 * inEnv + crestA);
              vec3 chrA = vec3(0.56, 0.90, 1.14) * coreA * (1.0 - cloudAlpha * 0.78) * 0.38
                        + vec3(0.22, 0.68, 1.06) * bloomA * (0.18 + 0.95 * cloudAlpha * cloudRelief) * 0.54;
              planetCol += chrA * uEventEnv * nightOnly;
            }

            vec3 arcCross = cross(uEventSiteA, uEventSiteB);
            float arcCrossLen = length(arcCross);
            if (arcCrossLen > 1e-4 && uEventPhase > 0.16 && uEventPhase < 0.76 && dot(q, uEventSiteA + uEventSiteB) > 0.0) {
              vec3 arcNorm = arcCross / arcCrossLen;
              float wispShift = (w1 - 0.5) * 0.008;
              float perpWisp = (dot(q, arcNorm) + wispShift) / 0.013;
              vec3 chordAB = uEventSiteB - uEventSiteA;
              float sArc = dot(q - uEventSiteA, chordAB) / max(dot(chordAB, chordAB), 1e-4);
              if (sArc >= 0.0 && sArc <= 1.0) {
                float head = (uEventPhase - 0.18) / 0.30;
                float leadEdge = 1.0 - smoothstep(head - 0.04, head + 0.08, sArc);
                float tailEdge = smoothstep(head - 0.85, head - 0.08, sArc);
                float arcFade = smoothstep(0.16, 0.28, uEventPhase) * (1.0 - smoothstep(0.56, 0.76, uEventPhase));
                float wisp = exp(-perpWisp * perpWisp) * (0.35 + 0.65 * w2) * leadEdge * tailEdge * arcFade;
                planetCol += vec3(0.28, 0.72, 1.08) * wisp * 0.28 * uEventEnv * nightOnly;
              }
            }

            float dB = length(q - uEventSiteB);
            if (dB < 0.12 && uEventPhase > 0.24) {
              float dOrgB = max(dB + (w2 - 0.5) * 0.024, 0.0);
              float outEnv = smoothstep(0.24, 0.38, uEventPhase);
              float crestB = exp(-((uEventPhase - 0.42) * (uEventPhase - 0.42)) / (0.15 * 0.15));
              float bloomB = exp(-(dOrgB * dOrgB) / (0.046 * 0.046)) * (0.35 * outEnv + 0.78 * crestB);
              float coreB = exp(-(dOrgB * dOrgB) / (0.014 * 0.014)) * (0.30 + 0.70 * w1) * (0.25 * outEnv + crestB);
              vec3 chrB = vec3(0.58, 0.92, 1.14) * coreB * (1.0 - cloudAlpha * 0.78) * 0.38
                        + vec3(0.24, 0.70, 1.08) * bloomB * (0.18 + 0.95 * cloudAlpha * cloudRelief) * 0.56;
              planetCol += chrB * uEventEnv * nightOnly;
            }
          } else if (uEventKind < 3.5) {
            // Weather Control night storm: strictly illuminates real 4K cloud formations from within (zero synthetic discs)
            float dA = length(q - uEventSiteA);
            if (dA < 0.14) {
              float region = exp(-(dA * dA) / (0.056 * 0.056)) * uEventEnv;
              float realCloudMask = smoothstep(0.14, 0.58, cloudRaw + w1 * 0.18);
              if (realCloudMask > 0.01) {
                float tL = uEventPhase * 14.0;
                float s1 = max(sin(tL * 5.1 + sin(tL * 2.2) * 1.4), 0.0);
                float s2 = max(sin(tL * 6.6 + 2.1 + cos(tL * 2.8) * 1.3), 0.0);
                float s3 = max(sin(tL * 7.9 + 4.2 + sin(tL * 3.3) * 1.2), 0.0);
                float f1 = s1 * s1 * s1 * s1 * smoothstep(0.36, 0.76, w1);
                float f2 = s2 * s2 * s2 * s2 * smoothstep(0.34, 0.74, w2);
                float f3 = s3 * s3 * s3 * s3 * exp(-(dA * dA) / (0.022 * 0.022));
                float internalFlash = (f1 * 0.95 + f2 * 0.90 + f3 * 1.05) * region * realCloudMask;
                float cloudScatter = (0.14 + f1 + f2 + f3) * region * realCloudMask * cloudRelief * 0.44;
                planetCol += (vec3(0.62, 0.86, 1.14) * internalFlash + vec3(0.22, 0.58, 1.02) * cloudScatter) * nightOnly;
              }
            }
          } else {
            // Warm copper-amber / crimson stronghold under-cloud glow (harmonizes with launcher's amber CTA accent)
            float dA = length(q - uEventSiteA);
            if (dA < 0.12) {
              float dOrg = max(dA + (w1 - 0.5) * 0.024 + (w2 - 0.5) * 0.012, 0.0);
              float pulse = 0.76 + 0.24 * sin(uEventPhase * 4.0 * PI);
              float emberGround = exp(-(dOrg * dOrg) / (0.017 * 0.017)) * terrainDetail * (0.30 + 0.70 * landMask) * 0.44;
              float emberCloud = exp(-(dOrg * dOrg) / (0.046 * 0.046)) * (0.14 + 0.92 * cloudAlpha * cloudRelief) * 0.46;
              vec3 emberCol = mix(vec3(0.96, 0.24, 0.14), vec3(1.06, 0.54, 0.20), w2 * 0.65);
              planetCol += emberCol * (emberGround * (1.0 - cloudAlpha * 0.82) + emberCloud) * pulse * uEventEnv * nightOnly;
            }
          }
        }

        // Subtle orbital sky-blue inner atmospheric limb (shifts smoothly toward amethyst during 1-min sweep)
        float fresnelBroad = pow(1.0 - ndotv, 3.3);
        float fresnelTight = pow(1.0 - ndotv, 6.8);
        float fresnelRazor = pow(1.0 - ndotv, 13.0);
        float sunLimb = smoothstep(-0.26, 0.30, ndotl);
        float brightLimb = smoothstep(-0.08, 0.28, ndotl);

        float limbLen = length(N.xy);
        vec2 limbDir = limbLen > 1e-4 ? (N.xy / limbLen) : vec2(-0.7071, 0.7071);
        float grazingMask = smoothstep(0.25, 0.75, limbLen);
        float alignIn = clamp(dot(limbDir, waveDir), -1.0, 1.0);
        float broadWaveIn = exp(-(1.0 - alignIn) * 2.2);
        float crestWaveIn = exp(-(1.0 - alignIn) * 9.0);
        float arcVisIn = 0.42 + 0.58 * smoothstep(-0.75, 0.35, ndotl);
        // Keep ~22% classic sapphire-blue mixed in at crest so the shift is a refined blue-violet
        float purpleMixIn = uAtmoPulse * grazingMask * (0.26 + 0.52 * broadWaveIn);
        float crestGlowIn = uAtmoPulse * grazingMask * crestWaveIn * arcVisIn;

        vec3 blueScatter = mix(vec3(0.04, 0.18, 0.56), vec3(0.18, 0.58, 0.98), sunLimb);
        vec3 purpScatter = mix(vec3(0.16, 0.10, 0.62), vec3(0.42, 0.30, 1.02), sunLimb);
        vec3 scatterTint = mix(blueScatter, purpScatter, purpleMixIn);
        planetCol = mix(planetCol, scatterTint * 1.10, fresnelBroad * (0.05 + 0.22 * sunLimb));

        vec3 blueRim = mix(vec3(0.06, 0.28, 0.76), vec3(0.22, 0.68, 1.04), sunLimb);
        vec3 purpRim = mix(vec3(0.24, 0.14, 0.82), vec3(0.50, 0.34, 1.08), sunLimb);
        vec3 rimCol = mix(blueRim, purpRim, purpleMixIn);
        planetCol += rimCol * fresnelTight * (0.16 + 1.45 * sunLimb + 0.28 * crestGlowIn);

        vec3 razorCol = mix(vec3(0.84, 0.95, 1.04), vec3(0.89, 0.84, 1.10), purpleMixIn * 0.85);
        planetCol += razorCol * fresnelRazor * (0.06 + 2.10 * brightLimb + 0.32 * crestGlowIn);

        col = planetCol;
      } else {
        float h = max(distToCenter - R, 0.0);
        vec3 haloDir = normalize(closestPt - center);
        float haloDot = dot(haloDir, sunDir);
        float sunSide = smoothstep(-0.26, 0.32, haloDot);
        float brightArc = smoothstep(-0.06, 0.32, haloDot);

        float haloLen = length(haloDir.xy);
        vec2 limbDir = haloLen > 1e-4 ? (haloDir.xy / haloLen) : vec2(-0.7071, 0.7071);
        float alignOut = clamp(dot(limbDir, waveDir), -1.0, 1.0);
        float broadWave = exp(-(1.0 - alignOut) * 2.2);
        float crestWave = exp(-(1.0 - alignOut) * 9.0);
        float arcVis = 0.42 + 0.58 * smoothstep(-0.75, 0.35, haloDot);
        float purpleMix = uAtmoPulse * (0.26 + 0.52 * broadWave);
        float crestGlow = uAtmoPulse * crestWave * arcVis;

        float gCore = exp(-h * 90.0) * (0.09 + 2.15 * brightArc + 0.32 * crestGlow);
        float gMid  = exp(-h * 32.0) * (0.08 + 1.25 * sunSide + 0.26 * crestGlow) * (1.0 + 0.12 * purpleMix);
        float gFar  = exp(-h * 14.5) * (0.02 + 0.24 * sunSide + 0.09 * uAtmoPulse * broadWave * arcVis) * (1.0 + 0.22 * purpleMix);

        vec3 coreCol = mix(vec3(0.82, 0.95, 1.04), vec3(0.89, 0.84, 1.10), purpleMix * 0.85);
        vec3 midBlue = mix(vec3(0.06, 0.26, 0.74), vec3(0.14, 0.56, 0.98), sunSide);
        vec3 midPurp = mix(vec3(0.24, 0.14, 0.82), vec3(0.46, 0.30, 1.04), sunSide);
        vec3 farCol  = mix(vec3(0.04, 0.18, 0.56), vec3(0.18, 0.08, 0.62), purpleMix);

        vec3 outerAtmo = coreCol * gCore
                       + mix(midBlue, midPurp, purpleMix) * gMid
                       + farCol * gFar;

        if (uAtmoPulse > 0.0005) {
          float theta = atan(limbDir.y, limbDir.x);
          float flow = uAtmoPhase * 8.4 + uAtmoSeed;

          // Integer angular harmonics ensure exact 2*PI periodicity with zero seam at +-PI
          float w1 = sin(theta * 12.0 - flow + sin(theta * 4.0 + flow * 0.7) * 1.45);
          float w2 = sin(theta * 23.0 + flow * 1.30 + cos(theta * 7.0 - flow * 0.85) * 1.15);
          float w3 = cos(theta * 37.0 - flow * 1.85 + sin(theta * 11.0 + flow) * 0.90);
          float curtains = pow(max(0.5 + 0.28 * w1 + 0.15 * w2 + 0.07 * w3, 0.0), 2.5);
          float fineRays = pow(max(0.5 + 0.26 * w2 + 0.24 * w3, 0.0), 4.2);

          // Undulating orbital altitude ripple so the aurora ribbon breathes organically along the arc
          float altWave = 0.017 + 0.0045 * sin(theta * 6.0 - flow * 0.9 + sin(theta * 3.0) * 0.8);
          float waveEnv = uAtmoPulse * arcVis * (0.18 + 0.82 * broadWave);

          // Detached thermospheric aurora ribbon hovering above the horizon
          float archD = (h - altWave) / 0.0095;
          float archProfile = smoothstep(0.001, 0.006, h) * exp(-archD * archD);
          vec3 archCol = mix(vec3(0.34, 0.42, 1.06), vec3(0.70, 0.46, 1.12), crestWave * 0.55 + curtains * 0.45);
          outerAtmo += archCol * archProfile * waveEnv * (0.16 + 0.30 * crestWave + 0.48 * curtains);

          // Sculpted radial magnetospheric aurora ray pillars rising into starry space
          float curtainAlt = smoothstep(0.004, 0.020, h) * exp(-h * 15.5);
          float altTint = clamp((h - 0.008) * 14.0, 0.0, 1.0);
          vec3 curtainCol = mix(vec3(0.32, 0.40, 1.04), vec3(0.58, 0.18, 1.00), altTint);
          outerAtmo += curtainCol * curtainAlt * waveEnv * (curtains * 0.72 + fineRays * 0.46 * (0.35 + 0.65 * crestWave));

          // Gentle wide indigo-violet outer corona breath visible behind floating UI glass
          float wideCorona = exp(-h * 6.2) * uAtmoPulse * (0.28 + 0.72 * broadWave) * arcVis;
          outerAtmo += vec3(0.16, 0.07, 0.48) * wideCorona * 0.10;
        }

        col += outerAtmo;
      }

      col = aces(col);
      col = pow(col, vec3(0.96));

      ${isGL2 ? 'fragColor = vec4(col, 1.0);' : 'gl_FragColor = vec4(col, 1.0);'}
    }
  `;

  function compile(type: number, src: string): WebGLShader | null {
    const sh = glCtx.createShader(type);
    if (!sh) return null;
    glCtx.shaderSource(sh, src);
    glCtx.compileShader(sh);
    if (!glCtx.getShaderParameter(sh, glCtx.COMPILE_STATUS)) {
      console.error('Earth shader error:', glCtx.getShaderInfoLog(sh));
      return null;
    }
    return sh;
  }

  const vs = compile(glCtx.VERTEX_SHADER, vsSrc);
  const fs = compile(glCtx.FRAGMENT_SHADER, fsHeader + fsBody);
  if (!vs || !fs) return createNoopController(initialMode);

  const prog = glCtx.createProgram();
  if (!prog) return createNoopController(initialMode);
  glCtx.attachShader(prog, vs);
  glCtx.attachShader(prog, fs);
  glCtx.linkProgram(prog);
  if (!glCtx.getProgramParameter(prog, glCtx.LINK_STATUS)) {
    console.error('Earth program error:', glCtx.getProgramInfoLog(prog));
    return createNoopController(initialMode);
  }
  glCtx.useProgram(prog);

  const buf = glCtx.createBuffer();
  glCtx.bindBuffer(glCtx.ARRAY_BUFFER, buf);
  glCtx.bufferData(
    glCtx.ARRAY_BUFFER,
    new Float32Array([-1, -1, 1, -1, -1, 1, -1, 1, 1, -1, 1, 1]),
    glCtx.STATIC_DRAW
  );
  const aPos = glCtx.getAttribLocation(prog, 'aPos');
  glCtx.enableVertexAttribArray(aPos);
  glCtx.vertexAttribPointer(aPos, 2, glCtx.FLOAT, false, 0, 0);

  const uRes = glCtx.getUniformLocation(prog, 'uRes');
  const uRot = glCtx.getUniformLocation(prog, 'uRot');
  const uCloudSpin = glCtx.getUniformLocation(prog, 'uCloudSpin');
  const uAtmoPulse = glCtx.getUniformLocation(prog, 'uAtmoPulse');
  const uAtmoPhase = glCtx.getUniformLocation(prog, 'uAtmoPhase');
  const uAtmoSeed = glCtx.getUniformLocation(prog, 'uAtmoSeed');
  const uEventKind = glCtx.getUniformLocation(prog, 'uEventKind');
  const uEventEnv = glCtx.getUniformLocation(prog, 'uEventEnv');
  const uEventPhase = glCtx.getUniformLocation(prog, 'uEventPhase');
  const uEventSiteA = glCtx.getUniformLocation(prog, 'uEventSiteA');
  const uEventSiteB = glCtx.getUniformLocation(prog, 'uEventSiteB');
  const uNightActive = glCtx.getUniformLocation(prog, 'uNightActive');
  const uBeaconPulse = glCtx.getUniformLocation(prog, 'uBeaconPulse');
  const uDayTex = glCtx.getUniformLocation(prog, 'uDayTex');
  const uCloudTex = glCtx.getUniformLocation(prog, 'uCloudTex');

  const anisoExt =
    glCtx.getExtension('EXT_texture_filter_anisotropic') ||
    glCtx.getExtension('WEBKIT_EXT_texture_filter_anisotropic') ||
    glCtx.getExtension('MOZ_EXT_texture_filter_anisotropic');
  const maxAniso = anisoExt
    ? Math.min(8, (glCtx.getParameter(anisoExt.MAX_TEXTURE_MAX_ANISOTROPY_EXT) as number) || 4)
    : 0;
  const maxTexSize = (glCtx.getParameter(glCtx.MAX_TEXTURE_SIZE) as number) || 4096;

  function createTex(unit: number, uniformLoc: WebGLUniformLocation | null): WebGLTexture | null {
    const t = glCtx.createTexture();
    glCtx.activeTexture(glCtx.TEXTURE0 + unit);
    glCtx.bindTexture(glCtx.TEXTURE_2D, t);
    glCtx.texParameteri(glCtx.TEXTURE_2D, glCtx.TEXTURE_WRAP_S, glCtx.REPEAT);
    glCtx.texParameteri(glCtx.TEXTURE_2D, glCtx.TEXTURE_WRAP_T, glCtx.CLAMP_TO_EDGE);
    glCtx.texParameteri(
      glCtx.TEXTURE_2D,
      glCtx.TEXTURE_MIN_FILTER,
      isGL2 ? glCtx.LINEAR_MIPMAP_LINEAR : glCtx.LINEAR
    );
    glCtx.texParameteri(glCtx.TEXTURE_2D, glCtx.TEXTURE_MAG_FILTER, glCtx.LINEAR);
    if (isGL2 && anisoExt && maxAniso > 1) {
      glCtx.texParameterf(glCtx.TEXTURE_2D, anisoExt.TEXTURE_MAX_ANISOTROPY_EXT, maxAniso);
    }
    glCtx.uniform1i(uniformLoc, unit);
    return t;
  }

  const dayTexture = createTex(0, uDayTex);
  const cloudTexture = createTex(1, uCloudTex);
  const glowEl = document.getElementById('earth-glow');
  const logoTargets = resolveDefaultLogoTargets();
  const violetTargets: AtmoVioletTargets = { glowEl, logoTargets };
  let lastGlowCss = '';

  function syncAmbientGlow(strength: number): void {
    const fmt = formatAtmoVioletCss(strength);
    if (fmt.css !== lastGlowCss) {
      lastGlowCss = fmt.css;
      applyAtmoVioletDom(fmt.clamped, violetTargets);
    }
  }
  syncAmbientGlow(0);

  function uploadImage(unit: number, tex: WebGLTexture | null, img: HTMLImageElement): void {
    glCtx.activeTexture(glCtx.TEXTURE0 + unit);
    glCtx.bindTexture(glCtx.TEXTURE_2D, tex);
    let source: HTMLImageElement | HTMLCanvasElement = img;
    if (img.naturalWidth > maxTexSize || img.naturalHeight > maxTexSize) {
      const scale = Math.min(maxTexSize / img.naturalWidth, maxTexSize / img.naturalHeight);
      const off = document.createElement('canvas');
      off.width = Math.max(1, Math.floor(img.naturalWidth * scale));
      off.height = Math.max(1, Math.floor(img.naturalHeight * scale));
      off.getContext('2d')?.drawImage(img, 0, 0, off.width, off.height);
      source = off;
    }
    glCtx.texImage2D(glCtx.TEXTURE_2D, 0, glCtx.RGB, glCtx.RGB, glCtx.UNSIGNED_BYTE, source);
    if (isGL2) glCtx.generateMipmap(glCtx.TEXTURE_2D);
  }

  const TWO_PI = Math.PI * 2;
  const nowSec = Date.now() / 1000;
  const rotMatBuf = new Float32Array(9);
  const orb = {
    spin: (((nowSec * EARTH_SPIN_RATE) % TWO_PI) + TWO_PI) % TWO_PI,
    precess: (((nowSec * PRECESS_RATE) % TWO_PI) + TWO_PI) % TWO_PI,
    obliqPhase: (((nowSec * OBLIQ_DRIFT_RATE) % TWO_PI) + TWO_PI) % TWO_PI,
    cloudSpin: 0.0,
    effectTime: 0.0,
    ready: false,
  };

  const pauseReasons = new Set<string>();
  let mode: BackdropMode = initialMode;
  let rafId: number | null = null;
  let lastDrawTs = performance.now();

  function shouldAnimate(): boolean {
    return orb.ready && mode !== 'static' && pauseReasons.size === 0;
  }

  function syncBodyClasses(): void {
    const paused = mode === 'static' || pauseReasons.size > 0;
    document.body.classList.toggle('backdrop-paused', paused);
    document.body.classList.toggle('backdrop-static', mode === 'static');
  }

  let lockedEventSlot = -1;
  let lastTheaterIndex = -1;
  let lockedSiteA: readonly [number, number, number] = [0, 0, 1];
  let lockedSiteB: readonly [number, number, number] = [0, 1, 0];

  function drawNow(): void {
    const isStatic = mode === 'static';
    const rotMat = computeEarthRotationMatrix(orb.spin, orb.precess, orb.obliqPhase, rotMatBuf);
    const pulse = isStatic ? { strength: 0, phase: 0, cycle: 0 } : computeAtmoPulse(orb.effectTime);
    const tac = isStatic
      ? { kind: 0 as const, kindName: 'none' as const, env: 0, phase: 0, slot: -1 }
      : computeTacticalSchedule(orb.effectTime);

    if (tac.kind !== 0 && tac.slot !== lockedEventSlot) {
      const viewAspect = canvas!.width / Math.max(canvas!.height, 1);
      const picked = selectVisibleTheaters(rotMat, tac.slot, lastTheaterIndex, viewAspect);
      lockedEventSlot = tac.slot;
      lockedSiteA = picked.siteA;
      lockedSiteB = picked.siteB;
      if (picked.theaterIndexA >= 0) {
        lastTheaterIndex = picked.theaterIndexA;
      }
    }

    syncAmbientGlow(pulse.strength);
    glCtx.uniform2f(uRes, canvas!.width, canvas!.height);
    glCtx.uniformMatrix3fv(uRot, false, rotMat);
    glCtx.uniform1f(uCloudSpin, orb.cloudSpin);
    glCtx.uniform1f(uAtmoPulse, pulse.strength);
    glCtx.uniform1f(uAtmoPhase, pulse.phase);
    glCtx.uniform1f(uAtmoSeed, (pulse.cycle * GOLDEN_ANGLE_RAD) % TWO_PI);
    glCtx.uniform1f(uEventKind, tac.kind);
    glCtx.uniform1f(uEventEnv, tac.env);
    glCtx.uniform1f(uEventPhase, tac.phase);
    glCtx.uniform3f(uEventSiteA, lockedSiteA[0], lockedSiteA[1], lockedSiteA[2]);
    glCtx.uniform3f(uEventSiteB, lockedSiteB[0], lockedSiteB[1], lockedSiteB[2]);
    glCtx.uniform1f(uNightActive, isStatic ? 0.0 : 1.0);
    glCtx.uniform1f(uBeaconPulse, (orb.effectTime * 1.45) % TWO_PI);
    glCtx.drawArrays(glCtx.TRIANGLES, 0, 6);
  }

  function resize(): void {
    const dprCap = mode === 'low-power' ? 1.0 : 2.5;
    const dpr = Math.min(window.devicePixelRatio || 1, dprCap);
    const w = Math.max(1, Math.floor(window.innerWidth * dpr));
    const h = Math.max(1, Math.floor(window.innerHeight * dpr));
    if (canvas!.width !== w || canvas!.height !== h) {
      canvas!.width = w;
      canvas!.height = h;
      glCtx.viewport(0, 0, w, h);
    }
    if (orb.ready) drawNow();
  }
  resize();
  window.addEventListener('resize', resize);

  function stopLoop(): void {
    if (rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
  }

  function frame(now: number): void {
    if (!shouldAnimate()) {
      rafId = null;
      return;
    }

    if (mode === 'low-power' && now - lastDrawTs < 50) {
      rafId = requestAnimationFrame(frame);
      return;
    }

    const dt = Math.min(0.1, Math.max(0, (now - lastDrawTs) / 1000));
    lastDrawTs = now;

    orb.spin = (orb.spin + dt * EARTH_SPIN_RATE) % TWO_PI;
    orb.precess = (orb.precess + dt * PRECESS_RATE) % TWO_PI;
    orb.obliqPhase = (orb.obliqPhase + dt * OBLIQ_DRIFT_RATE) % TWO_PI;
    orb.cloudSpin += dt * 0.00018;
    orb.effectTime += dt;

    drawNow();
    rafId = requestAnimationFrame(frame);
  }

  function syncLoop(): void {
    syncBodyClasses();
    if (shouldAnimate()) {
      if (rafId === null) {
        lastDrawTs = performance.now();
        rafId = requestAnimationFrame(frame);
      }
    } else {
      stopLoop();
    }
  }

  syncBodyClasses();

  const sources = [
    { unit: 0, tex: dayTexture, src: '/assets/earth/8k_day.webp' },
    { unit: 1, tex: cloudTexture, src: '/assets/earth/4k_clouds.webp' },
  ];
  let settleFirstFrame: () => void = () => {};
  const firstFrame = new Promise<void>((resolve) => {
    settleFirstFrame = resolve;
  });
  let loaded = 0;
  sources.forEach((item) => {
    const img = new Image();
    const upload = () => {
      uploadImage(item.unit, item.tex, img);
      loaded += 1;
      if (loaded === sources.length) {
        orb.ready = true;
        drawNow();
        // Reading a pixel back waits for the GPU to finish the texture uploads. Startup does this
        // wait while the window is still hidden, instead of in the first frame after it shows.
        glCtx.readPixels(0, 0, 1, 1, glCtx.RGBA, glCtx.UNSIGNED_BYTE, new Uint8Array(4));
        canvas.classList.add('ready');
        syncLoop();
        settleFirstFrame();
      }
    };
    // Decoding the large textures off the main thread first leaves the upload only copying pixels,
    // so it no longer holds the rest of startup up while texImage2D decodes them. Some engines only
    // decode for a page on screen, so the globe waits for that a short while at most.
    img.onload = () => {
      let uploaded = false;
      const uploadOnce = () => {
        if (uploaded) return;
        uploaded = true;
        upload();
      };
      if (typeof img.decode !== 'function') {
        uploadOnce();
        return;
      }
      img.decode().then(uploadOnce, uploadOnce);
      window.setTimeout(uploadOnce, TEXTURE_DECODE_WAIT_MS);
    };
    // Without both textures the globe stays hidden behind the #earth-backdrop gradient.
    img.onerror = () => settleFirstFrame();
    img.src = item.src;
  });

  return {
    setPaused(reason: string, paused: boolean): void {
      if (paused) pauseReasons.add(reason);
      else pauseReasons.delete(reason);
      syncLoop();
    },
    setMode(next: BackdropMode): void {
      const changed = mode !== next;
      const staticToggled = (mode === 'static') !== (next === 'static');
      mode = next;
      if (staticToggled) {
        orb.effectTime = 0.0;
        lockedEventSlot = -1;
        syncAmbientGlow(0);
      }
      if (changed) {
        resize();
      }
      syncLoop();
    },
    isPaused(): boolean {
      return mode === 'static' || pauseReasons.size > 0;
    },
    getMode(): BackdropMode {
      return mode;
    },
    whenFirstFrame(): Promise<void> {
      return firstFrame;
    },
  };
}
