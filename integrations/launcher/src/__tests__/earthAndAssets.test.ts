import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { I18N, UI_LANG_OPTIONS, normalizeUiLang, pickLang } from '../i18n/translations';
import { UI_CLICK_SOUND_URL } from '../features/uiClickSound';
import { MENU_MUSIC_PLAYLIST } from '../features/menuMusic';
import {
  ATMO_PULSE_DURATION_SEC,
  ATMO_PULSE_LEAD_IN_SEC,
  ATMO_PULSE_PERIOD_SEC,
  computeAtmoPulse,
  computeEarthRotationMatrix,
  computeTacticalSchedule,
  EARTH_SPIN_RATE,
  initSpinningEarth,
  OBLIQ_DRIFT_RATE,
  PRECESS_RATE,
  RA2_THEATERS,
  selectVisibleTheaters,
  TACTICAL_DURATION_SEC,
  TACTICAL_LEAD_IN_SEC,
  TACTICAL_SLOT_SEC,
} from '../earth/spinningEarth';

const repoRoot = path.resolve(__dirname, '../..');

function readWebpDimensions(filePath: string): { width: number; height: number } {
  const buf = fs.readFileSync(filePath);
  expect(buf.subarray(0, 4).toString('ascii')).toBe('RIFF');
  expect(buf.subarray(8, 12).toString('ascii')).toBe('WEBP');
  const chunk = buf.subarray(12, 16).toString('ascii');

  if (chunk === 'VP8X') {
    const width = 1 + (buf[24] | (buf[25] << 8) | (buf[26] << 16));
    const height = 1 + (buf[27] | (buf[28] << 8) | (buf[29] << 16));
    return { width, height };
  }
  if (chunk === 'VP8 ') {
    // Lossy VP8 bitstream header starts at byte 20; frame tag is 3 bytes + 3-byte start code 9d 01 2a
    const width = buf.readUInt16LE(26) & 0x3fff;
    const height = buf.readUInt16LE(28) & 0x3fff;
    return { width, height };
  }
  if (chunk === 'VP8L') {
    const bits = buf.readUInt32LE(21);
    const width = (bits & 0x3fff) + 1;
    const height = ((bits >> 14) & 0x3fff) + 1;
    return { width, height };
  }
  throw new Error(`Unsupported WebP chunk type: ${chunk}`);
}

function collectShape(obj: unknown, prefix = ''): Record<string, string> {
  const out: Record<string, string> = {};
  if (obj && typeof obj === 'object' && !Array.isArray(obj)) {
    for (const [k, v] of Object.entries(obj as Record<string, unknown>)) {
      const key = prefix ? `${prefix}.${k}` : k;
      if (v && typeof v === 'object' && !Array.isArray(v)) {
        Object.assign(out, collectShape(v, key));
      } else {
        out[key] = Array.isArray(v) ? 'array' : typeof v;
      }
    }
  }
  return out;
}

describe('Earth shader, HD assets, and i18n regression guards', () => {
  it('keeps spinning Earth non-interactive and free of night streetlights / fallback jpg', () => {
    const src = fs.readFileSync(path.join(repoRoot, 'src/earth/spinningEarth.ts'), 'utf8');
    expect(src).not.toMatch(/addEventListener\(\s*['"](pointerdown|pointermove|mousemove|mousedown|wheel)['"]/);
    expect(src).not.toContain('8k_night.webp');
    expect(src).not.toContain('earth_fallback.jpg');
    expect(src).toContain('8k_day.webp');
    expect(src).toContain('4k_clouds.webp');
  });

  it('keeps deleted Earth assets absent and all 4 static map previews in HD (>= 1200x896)', () => {
    expect(fs.existsSync(path.join(repoRoot, 'public/assets/earth/8k_night.webp'))).toBe(false);
    expect(fs.existsSync(path.join(repoRoot, 'public/assets/earth/earth_fallback.jpg'))).toBe(false);
    expect(fs.existsSync(path.join(repoRoot, 'public/assets/earth/8k_day.webp'))).toBe(true);
    expect(fs.existsSync(path.join(repoRoot, 'public/assets/earth/4k_clouds.webp'))).toBe(true);

    for (const name of ['snow', 'urban', 'desert', 'veralive']) {
      const p = path.join(repoRoot, `public/assets/maps/${name}.webp`);
      expect(fs.existsSync(p), `${name}.webp must exist`).toBe(true);
      const dims = readWebpDimensions(p);
      expect(dims.width, `${name}.webp width`).toBeGreaterThanOrEqual(1200);
      expect(dims.height, `${name}.webp height`).toBeGreaterThanOrEqual(896);
    }

    const onlineCoverPath = path.join(repoRoot, 'public/assets/vera-online-cover.webp');
    expect(fs.existsSync(onlineCoverPath), 'vera-online-cover.webp must exist').toBe(true);
    const onlineCoverDims = readWebpDimensions(onlineCoverPath);
    expect(onlineCoverDims.width, 'vera-online-cover.webp width').toBeGreaterThanOrEqual(800);
    expect(onlineCoverDims.height, 'vera-online-cover.webp height').toBeGreaterThanOrEqual(1200);

    expect(MENU_MUSIC_PLAYLIST.map((t) => t.id)).toEqual(['claimed-by-the-void', 'target-position']);
    for (const track of MENU_MUSIC_PLAYLIST) {
      const menuTrackPath = path.join(repoRoot, 'public', track.src.replace(/^\/+/, ''));
      expect(fs.existsSync(menuTrackPath), `${track.src} must exist`).toBe(true);
      expect(fs.statSync(menuTrackPath).size, `${track.src} size`).toBeGreaterThan(100_000);
    }

    const wavPath = path.join(repoRoot, 'public', UI_CLICK_SOUND_URL.replace(/^\/+/, ''));
    expect(fs.existsSync(wavPath), `${UI_CLICK_SOUND_URL} must exist`).toBe(true);
    const wavBuf = fs.readFileSync(wavPath);
    expect(wavBuf.byteLength, `${UI_CLICK_SOUND_URL} must be non-empty WAV`).toBeGreaterThan(512);
    expect(wavBuf.subarray(0, 4).toString('ascii')).toBe('RIFF');
    expect(wavBuf.subarray(8, 12).toString('ascii')).toBe('WAVE');
  });

  it('maintains complete key and value-type parity across en, de, zh-CN, th, and vi translations and script-aware CSS typography', () => {
    const enShape = collectShape(I18N.en);
    for (const lang of ['de', 'zh-CN', 'th', 'vi'] as const) {
      const targetShape = collectShape(I18N[lang]);
      expect(Object.keys(targetShape).sort(), `Key parity for ${lang}`).toEqual(Object.keys(enShape).sort());
      for (const key of Object.keys(enShape)) {
        expect(targetShape[key], `Type mismatch for i18n key ${lang}.${key}`).toBe(enShape[key]);
      }
    }

    // Ensure all non-English locales contain no soft hyphens or empty translations where English is non-empty
    const walkStrings = (enNode: unknown, locNode: unknown, prefix = ''): void => {
      if (typeof enNode === 'string') {
        expect(typeof locNode, `${prefix} must be string`).toBe('string');
        const locStr = locNode as string;
        if (enNode.length > 0) expect(locStr.length, `${prefix} must be non-empty`).toBeGreaterThan(0);
        expect(locStr, `${prefix} must not contain soft hyphen`).not.toContain('\u00AD');
      } else if (enNode && typeof enNode === 'object' && !Array.isArray(enNode)) {
        for (const [k, v] of Object.entries(enNode as Record<string, unknown>)) {
          walkStrings(v, (locNode as Record<string, unknown>)[k], prefix ? `${prefix}.${k}` : k);
        }
      }
    };
    for (const lang of ['de', 'zh-CN', 'th', 'vi'] as const) {
      walkStrings(I18N.en, I18N[lang], lang);
    }

    expect(UI_LANG_OPTIONS.map((o) => o.code)).toEqual(['en', 'de', 'zh-CN', 'th', 'vi']);
    expect(normalizeUiLang('de')).toBe('de');
    expect(normalizeUiLang('de-DE')).toBe('de');
    expect(normalizeUiLang('DE_AT')).toBe('de');
    expect(normalizeUiLang('zh-CN')).toBe('zh-CN');
    expect(normalizeUiLang('zh')).toBe('zh-CN');
    expect(normalizeUiLang('th')).toBe('th');
    expect(normalizeUiLang('th-TH')).toBe('th');
    expect(normalizeUiLang('vi')).toBe('vi');
    expect(normalizeUiLang('vi-VN')).toBe('vi');
    expect(normalizeUiLang('VI_VN')).toBe('vi');
    expect(normalizeUiLang('en')).toBe('en');
    expect(normalizeUiLang('fr')).toBeNull();
    expect(normalizeUiLang(null)).toBeNull();
    expect(pickLang('en', 'E', 'Z', 'D', 'T', 'V')).toBe('E');
    expect(pickLang('zh-CN', 'E', 'Z', 'D', 'T', 'V')).toBe('Z');
    expect(pickLang('de', 'E', 'Z', 'D', 'T', 'V')).toBe('D');
    expect(pickLang('th', 'E', 'Z', 'D', 'T', 'V')).toBe('T');
    expect(pickLang('vi', 'E', 'Z', 'D', 'T', 'V')).toBe('V');
    // Fallback to English when optional th/vi arguments are omitted
    expect(pickLang('th', 'E', 'Z', 'D')).toBe('E');
    expect(pickLang('vi', 'E', 'Z', 'D')).toBe('E');

    // Verify script-aware CSS typography scaling for Chinese (zh-CN) and Thai (th)
    const cssPath = path.resolve(__dirname, '../styles.css');
    const cssText = fs.readFileSync(cssPath, 'utf8');
    expect(cssText).toContain('html[lang="zh-CN"] body');
    expect(cssText).toContain('html[lang="zh-CN"] .top-nav-tab.top-nav-tab');
    expect(cssText).toContain('html[lang="zh-CN"] .sub-nav-tab.sub-nav-tab');
    expect(cssText).toContain('html[lang="zh-CN"] .text-xs');
    expect(cssText).toContain('html[lang="zh-CN"] .text-\\[10px\\]');
    expect(cssText).toContain('html[lang="zh-CN"] .text-\\[11px\\]');
    expect(cssText).toContain('html[lang="th"] .top-nav-tab');
    expect(cssText).toContain('html[lang="th"] .title-glow');
    expect(cssText).toContain('html[lang="th"] .text-\\[9px\\]');
    expect(cssText).toContain('html[lang="vi"] .top-nav-tab.top-nav-tab');
    expect(cssText).toContain('.vera-select-item.is-highlighted:not(:disabled):not(.is-disabled) .vera-flag');
    expect(cssText).toContain('.lang-flag-gloss::after');
    expect(cssText).toContain('@media (prefers-reduced-motion: reduce)');
    expect(cssText).toContain('letter-spacing: 0');
    expect(cssText).not.toContain('html[lang="zh-CN"] .spawn-pin');
    // Ensure Latin system font ("Segoe UI") precedes CJK fonts globally so Windows WebView2 never triggers mid-word glyph fallback in Vietnamese
    const bodyBlock = cssText.slice(0, cssText.indexOf('/* Sleek cobalt scrollbars */'));
    expect(bodyBlock.indexOf('"Segoe UI"')).toBeGreaterThan(-1);
    expect(bodyBlock.indexOf('"Segoe UI"')).toBeLessThan(bodyBlock.indexOf('"Microsoft YaHei UI"'));
  });

  it('produces orthonormal 3D Earth rotation matrices, always glides top-left to bottom-right, and visits all continents including Antarctica', () => {
    // Verify orthonormality (M^T * M = I and det = +1) across sample angles
    for (const [sp, pr, ob] of [
      [0, 0, 0],
      [1.23, 2.45, 0.7],
      [3.7, 5.1, 2.2],
      [5.9, 0.8, 4.9],
    ]) {
      const m = computeEarthRotationMatrix(sp, pr, ob);
      expect(m.length).toBe(9);
      const dot = (a: number, b: number) =>
        m[a * 3] * m[b * 3] + m[a * 3 + 1] * m[b * 3 + 1] + m[a * 3 + 2] * m[b * 3 + 2];
      expect(dot(0, 0)).toBeCloseTo(1, 5);
      expect(dot(1, 1)).toBeCloseTo(1, 5);
      expect(dot(2, 2)).toBeCloseTo(1, 5);
      expect(dot(0, 1)).toBeCloseTo(0, 5);
      expect(dot(0, 2)).toBeCloseTo(0, 5);
      expect(dot(1, 2)).toBeCloseTo(0, 5);
      const det =
        m[0] * (m[4] * m[8] - m[7] * m[5]) -
        m[3] * (m[1] * m[8] - m[7] * m[2]) +
        m[6] * (m[1] * m[5] - m[4] * m[2]);
      expect(det).toBeCloseTo(1, 5);
    }

    const norm = (x: number, y: number, z: number) => {
      const l = Math.hypot(x, y, z);
      return [x / l, y / l, z / l] as const;
    };
    const samples = [norm(-0.55, 0.58, 0.60), norm(-0.78, 0.34, 0.52)];

    const stepVelocity = (
      [nx, ny, nz]: readonly [number, number, number],
      spin: number,
      precess: number,
      obliqPhase: number,
      dSpin: number,
      dPrecess: number,
      dObliqPhase: number
    ) => {
      const m0 = computeEarthRotationMatrix(spin, precess, obliqPhase);
      const m1 = computeEarthRotationMatrix(spin + dSpin, precess + dPrecess, obliqPhase + dObliqPhase);
      // Continent point q0 = M(t) * N0; 1 second later it sits at N1 = M(t+1)^T * q0
      const qx = m0[0] * nx + m0[3] * ny + m0[6] * nz;
      const qy = m0[1] * nx + m0[4] * ny + m0[7] * nz;
      const qz = m0[2] * nx + m0[5] * ny + m0[8] * nz;
      const n1x = m1[0] * qx + m1[1] * qy + m1[2] * qz;
      const n1y = m1[3] * qx + m1[4] * qy + m1[5] * qz;
      const dx = n1x - nx;
      const dy = n1y - ny;
      return {
        dx,
        dy,
        headingDeg: (Math.atan2(dy, dx) * 180) / Math.PI,
        speed: Math.hypot(dx, dy),
      };
    };

    // Baseline zero-drift velocity from the original 665957f spin curve on both sunlit samples
    const baselines = samples.map((s) => stepVelocity(s, 0, 0, 0, EARTH_SPIN_RATE, 0, 0));

    // Always stay locked tightly to the original curve across a full 16-hour drift cycle (wobble-free)
    for (let t = 0; t <= 16 * 3600; t += 300) {
      samples.forEach((sample, idx) => {
        const { dx, dy, headingDeg, speed } = stepVelocity(
          sample,
          t * EARTH_SPIN_RATE,
          t * PRECESS_RATE,
          t * OBLIQ_DRIFT_RATE,
          EARTH_SPIN_RATE,
          PRECESS_RATE,
          OBLIQ_DRIFT_RATE
        );
        expect(dx).toBeGreaterThan(0); // moves right
        expect(dy).toBeLessThan(0); // moves down (top-left -> bottom-right)
        expect(Math.abs(headingDeg - baselines[idx].headingDeg)).toBeLessThan(4.5);
        expect(Math.abs(speed / baselines[idx].speed - 1)).toBeLessThan(0.06);
      });
    }

    // Verify global coverage across all continents and Antarctica over a full 16-hour obliquity cycle
    // starting from a shifted phase (t0 = 6h trough) using two visible, sunlit normals:
    // upper-left disc (vUv ~ 0.32, 0.48) and lower-left sunlit limb (vUv ~ 0.18, 0.20, ndotl ~ 0.68)
    const visited = {
      africa: false,
      india: false,
      asia: false,
      antarctica: false,
      australia: false,
      europe: false,
      northAmerica: false,
      southAmerica: false,
    };

    const buf = new Float32Array(9);
    for (let t = 6 * 3600; t <= 22 * 3600; t += 30) {
      const m = computeEarthRotationMatrix(
        (t * EARTH_SPIN_RATE) % (Math.PI * 2),
        (t * PRECESS_RATE) % (Math.PI * 2),
        (t * OBLIQ_DRIFT_RATE) % (Math.PI * 2),
        buf
      );
      for (const [nx, ny, nz] of samples) {
        const qx = m[0] * nx + m[3] * ny + m[6] * nz;
        const qy = m[1] * nx + m[4] * ny + m[7] * nz;
        const qz = m[2] * nx + m[5] * ny + m[8] * nz;
        const latDeg = 90 - (Math.acos(Math.max(-1, Math.min(1, qy))) * 180) / Math.PI;
        const lonDeg = (Math.atan2(qx, qz) * 180) / Math.PI;

        if (latDeg >= -30 && latDeg <= 30 && lonDeg >= -15 && lonDeg <= 45) visited.africa = true;
        if (latDeg >= 6 && latDeg <= 32 && lonDeg >= 68 && lonDeg <= 92) visited.india = true;
        if (latDeg >= 15 && latDeg <= 60 && lonDeg >= 90 && lonDeg <= 145) visited.asia = true;
        if (latDeg <= -65) visited.antarctica = true;
        if (latDeg >= -40 && latDeg <= -12 && lonDeg >= 114 && lonDeg <= 154) visited.australia = true;
        if (latDeg >= 36 && latDeg <= 65 && lonDeg >= -10 && lonDeg <= 40) visited.europe = true;
        if (latDeg >= 20 && latDeg <= 60 && lonDeg >= -125 && lonDeg <= -65) visited.northAmerica = true;
        if (latDeg >= -45 && latDeg <= 10 && lonDeg >= -80 && lonDeg <= -35) visited.southAmerica = true;
      }
    }

    expect(visited).toEqual({
      africa: true,
      india: true,
      asia: true,
      antarctica: true,
      australia: true,
      europe: true,
      northAmerica: true,
      southAmerica: true,
    });
  });

  it('pulses the atmospheric purple aurora smoothly once every 60s without pops or angular seams', () => {
    expect(ATMO_PULSE_PERIOD_SEC).toBe(60);
    expect(ATMO_PULSE_DURATION_SEC).toBeGreaterThanOrEqual(12);
    expect(ATMO_PULSE_DURATION_SEC).toBeLessThanOrEqual(22);

    // Non-finite, negative, and initial calm-blue lead-in stay at exact 0
    for (const t of [Number.NaN, Number.NEGATIVE_INFINITY, -5, 0, 5, ATMO_PULSE_LEAD_IN_SEC - 1e-6]) {
      expect(computeAtmoPulse(t)).toEqual({ strength: 0, phase: 0, cycle: 0 });
    }

    // Peaks once every 60 seconds with incrementing cycle index (used for golden-angle harmonic variation)
    for (let c = 0; c < 5; c += 1) {
      const tStart = ATMO_PULSE_LEAD_IN_SEC + c * ATMO_PULSE_PERIOD_SEC;
      const tMid = tStart + ATMO_PULSE_DURATION_SEC * 0.5;
      const tEnd = tStart + ATMO_PULSE_DURATION_SEC;
      const tRest = tEnd + 15;

      expect(computeAtmoPulse(tStart).strength).toBeCloseTo(0, 8);
      const mid = computeAtmoPulse(tMid);
      expect(mid.cycle).toBe(c);
      expect(mid.phase).toBeCloseTo(0.5, 6);
      expect(mid.strength).toBeCloseTo(1.0, 6);

      const rest = computeAtmoPulse(tEnd);
      expect(rest.strength).toBe(0);
      expect(rest.phase).toBe(0);
      expect(rest.cycle).toBe(c);
      expect(computeAtmoPulse(tRest).strength).toBe(0);
    }

    // C³ continuity check at 60 FPS across 3 full minutes: bounded in [0, 1] with zero step pops
    const dt = 1 / 60;
    let prev = computeAtmoPulse(0).strength;
    let activeSamples = 0;
    let calmSamples = 0;
    for (let t = dt; t <= 180 + ATMO_PULSE_LEAD_IN_SEC; t += dt) {
      const cur = computeAtmoPulse(t);
      expect(cur.strength).toBeGreaterThanOrEqual(0);
      expect(cur.strength).toBeLessThanOrEqual(1);
      expect(cur.phase).toBeGreaterThanOrEqual(0);
      expect(cur.phase).toBeLessThan(1);
      expect(Math.abs(cur.strength - prev)).toBeLessThan(0.006);
      if (t >= ATMO_PULSE_LEAD_IN_SEC) {
        if (cur.strength > 0) activeSamples += 1;
        else calmSamples += 1;
      }
      prev = cur.strength;
    }
    // Calm classic blue dominates the majority (~73%) of every 60-second cycle
    expect(calmSamples).toBeGreaterThan(activeSamples * 2);

    // Shader source guard: uniforms wired and all theta harmonics use exact integers (2*PI seam-free)
    const src = fs.readFileSync(path.join(repoRoot, 'src/earth/spinningEarth.ts'), 'utf8');
    for (const u of [
      'uAtmoPulse',
      'uAtmoPhase',
      'uAtmoSeed',
      'uEventKind',
      'uEventEnv',
      'uEventPhase',
      'uEventSiteA',
      'uEventSiteB',
      'uNightActive',
      'uBeaconPulse',
    ]) {
      expect(src).toContain(`uniform float ${u};`.replace('float uEventSite', 'vec3 uEventSite'));
      expect(src).toContain(`getUniformLocation(prog, '${u}')`);
    }
    const thetaMultipliers = [
      ...[...src.matchAll(/theta\s*\*\s*([0-9.]+)/g)].map((m) => Number(m[1])),
      ...[...src.matchAll(/([0-9.]+)\s*\*\s*theta/g)].map((m) => Number(m[1])),
    ];
    expect(thetaMultipliers.length).toBeGreaterThan(0);
    expect(src).not.toMatch(/theta\s*\//);
    for (const mult of thetaMultipliers) {
      expect(Number.isInteger(mult), `theta multiplier ${mult} must be integer to avoid +-PI seam`).toBe(true);
    }
  });

  it('schedules all 4 RA2:YR night-side signatures smoothly and anchors them inside visible viewport bounds', () => {
    expect(RA2_THEATERS.length).toBeGreaterThanOrEqual(36);
    for (const th of RA2_THEATERS) {
      expect(Math.hypot(th.q[0], th.q[1], th.q[2])).toBeCloseTo(1, 6);
    }

    // Lead-in and non-finite inputs remain inactive
    for (const t of [Number.NaN, -3, 0, TACTICAL_LEAD_IN_SEC - 1e-6]) {
      expect(computeTacticalSchedule(t)).toEqual({
        kind: 0,
        kindName: 'none',
        env: 0,
        phase: 0,
        slot: -1,
      });
    }

    // Cycles cleanly through Yuri Psychic Beacon -> Allied Chronosphere -> Weather Storm -> Soviet Iron Curtain
    const seenKinds = new Set<string>();
    for (let slot = 0; slot < 4; slot += 1) {
      const tMid = TACTICAL_LEAD_IN_SEC + slot * TACTICAL_SLOT_SEC + TACTICAL_DURATION_SEC * 0.45;
      const mid = computeTacticalSchedule(tMid);
      expect(mid.slot).toBe(slot);
      expect(mid.kind).toBe(slot + 1);
      expect(mid.env).toBeCloseTo(1, 5);
      seenKinds.add(mid.kindName);

      const tGap = TACTICAL_LEAD_IN_SEC + slot * TACTICAL_SLOT_SEC + TACTICAL_DURATION_SEC + 1.0;
      const gap = computeTacticalSchedule(tGap);
      expect(gap.kind).toBe(0);
      expect(gap.env).toBe(0);
    }
    expect([...seenKinds]).toEqual([
      'psychic-beacon',
      'chrono-shift',
      'weather-storm',
      'iron-curtain',
    ]);

    // Smooth envelope without step pops at 60 FPS
    let prevEnv = 0;
    for (let t = 0; t <= 60; t += 1 / 60) {
      const st = computeTacticalSchedule(t);
      expect(st.env).toBeGreaterThanOrEqual(0);
      expect(st.env).toBeLessThanOrEqual(1);
      expect(Math.abs(st.env - prevEnv)).toBeLessThan(0.08);
      prevEnv = st.env;
    }

    // Across a full 16-hour Earth drift cycle, selected sites always project onto the visible front viewport
    const rotBuf = new Float32Array(9);
    let prevIdx = -1;
    let continentalHits = 0;
    let totalSamples = 0;
    for (let slot = 0; slot < 64; slot += 1) {
      const t = slot * 900; // every 15 minutes across 16 hours
      const m = computeEarthRotationMatrix(
        (t * EARTH_SPIN_RATE) % (Math.PI * 2),
        (t * PRECESS_RATE) % (Math.PI * 2),
        (t * OBLIQ_DRIFT_RATE) % (Math.PI * 2),
        rotBuf
      );
      const sel = selectVisibleTheaters(m, slot, prevIdx);
      totalSamples += 1;
      if (sel.theaterIndexA >= 0) {
        continentalHits += 1;
        prevIdx = sel.theaterIndexA;
      }

      for (const site of [sel.siteA, sel.siteB]) {
        expect(Math.hypot(site[0], site[1], site[2])).toBeCloseTo(1, 5);
        const nx = m[0] * site[0] + m[1] * site[1] + m[2] * site[2];
        const ny = m[3] * site[0] + m[4] * site[1] + m[5] * site[2];
        const nz = m[6] * site[0] + m[7] * site[1] + m[8] * site[2];
        const hx = 0.47 + 1.64 * nx;
        const hy = -0.98 + 1.64 * ny;
        const hz = 1.64 * nz;
        const vz = 3.6 - hz;
        const ndotv = (nx * -hx + ny * -hy + nz * vz) / Math.hypot(-hx, -hy, vz);
        expect(ndotv).toBeGreaterThan(0.25);
        const sunLen = Math.hypot(-0.94, 0.22, -0.26);
        const ndotl = (nx * -0.94 + ny * 0.22 + nz * -0.26) / sunLen;
        // Every selected theater must sit inside the shader's nightOnly > 0 mask (ndotl < 0.02)
        expect(ndotl).toBeLessThanOrEqual(-0.04);
      }
      // Chronosphere origin and destination are separated by a clear non-zero geodesic arc
      const chordAB = Math.hypot(
        sel.siteB[0] - sel.siteA[0],
        sel.siteB[1] - sel.siteA[1],
        sel.siteB[2] - sel.siteA[2]
      );
      expect(chordAB).toBeGreaterThan(0.14);
      expect(chordAB).toBeLessThan(1.2);

      // Narrow aspect ratios (4:3 and 1:1 split-screen) stay strictly inside horizontal viewport bounds
      for (const narrowAspect of [4 / 3, 1.0]) {
        const narrowSel = selectVisibleTheaters(m, slot, prevIdx, narrowAspect);
        const roz = 3.6 + Math.min(0.5, Math.max(0, (1.55 - narrowAspect) * 0.55));
        for (const site of [narrowSel.siteA, narrowSel.siteB]) {
          const nx = m[0] * site[0] + m[1] * site[1] + m[2] * site[2];
          const ny = m[3] * site[0] + m[4] * site[1] + m[5] * site[2];
          const nz = m[6] * site[0] + m[7] * site[1] + m[8] * site[2];
          const hx = 0.47 + 1.64 * nx;
          const hy = -0.98 + 1.64 * ny;
          const hz = 1.64 * nz;
          const vz = roz - hz;
          const px = (hx / vz) * 1.95;
          const py = (hy / vz) * 1.95;
          expect(Math.abs(px)).toBeLessThanOrEqual(0.5 * narrowAspect);
          expect(Math.abs(py)).toBeLessThanOrEqual(0.48);
          const sunLen = Math.hypot(-0.94, 0.22, -0.26);
          const ndotl = (nx * -0.94 + ny * 0.22 + nz * -0.26) / sunLen;
          expect(ndotl).toBeLessThanOrEqual(-0.04);
        }
      }
    }
    expect(continentalHits).toBeGreaterThan(totalSamples * 0.55);

    // Guard against 1 - dot() float32 cancellation on night outposts
    const shaderSrc = fs.readFileSync(path.join(repoRoot, 'src/earth/spinningEarth.ts'), 'utf8');
    expect(shaderSrc).toContain('q - normalize(site)');
    expect(shaderSrc).not.toContain('uMeteorTime');
    expect(shaderSrc).not.toContain('uSatDir');

    // Noop fallback controller clears any stale --atmo-violet inline style cleanly
    document.body.innerHTML = '<div id="earth-glow" style="--atmo-violet: 0.88;"></div>';
    try {
      const ctrl = initSpinningEarth('full');
      expect(document.getElementById('earth-glow')?.style.getPropertyValue('--atmo-violet')).toBe('0');
      ctrl.setMode('static');
      expect(ctrl.isPaused()).toBe(true);
      ctrl.setMode('full');
      expect(ctrl.isPaused()).toBe(false);
    } finally {
      document.body.innerHTML = '';
    }
  });
});
