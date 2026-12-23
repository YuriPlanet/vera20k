import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import {
  DEFAULT_UI_LANG,
  I18N,
  UI_LANG_OPTIONS,
  detectSystemUiLang,
  normalizeUiLang,
  pickLang,
} from '../i18n/translations';
import { ONLINE_COVER_ASSETS, getOnlineCoverForLang } from '../state/catalog';
import { state } from '../state/store';
import { renderVeraOnlineCoverPanelHtml } from '../views/onlineAlerts';
import { UI_CLICK_SOUND_URL } from '../features/uiClickSound';
import { MENU_MUSIC_PLAYLIST } from '../features/menuMusic';
import {
  CAMPAIGN_FACTION_BANNERS,
  CAMPAIGN_MISSION_ART,
  CAMPAIGN_THEATER_BACKDROPS,
} from '../features/campaignMeta';
import {
  applyAtmoVioletDom,
  ATMO_PULSE_DURATION_SEC,
  ATMO_PULSE_LEAD_IN_SEC,
  ATMO_PULSE_PERIOD_SEC,
  computeAtmoPulse,
  computeEarthRotationMatrix,
  computeTacticalSchedule,
  EARTH_SPIN_RATE,
  formatAtmoVioletCss,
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

    expect(fs.existsSync(path.join(repoRoot, 'public/assets/vera-online-cover.webp'))).toBe(false);
    const expectedOnlineCovers = Object.values(ONLINE_COVER_ASSETS).sort();
    const coverBuffers: Buffer[] = [];
    for (const [code, src] of Object.entries(ONLINE_COVER_ASSETS)) {
      const coverPath = path.join(repoRoot, 'public', src.replace(/^\/+/, ''));
      expect(fs.existsSync(coverPath), `${code} (${src}) must exist`).toBe(true);
      const buf = fs.readFileSync(coverPath);
      expect(coverBuffers.some((prev) => prev.equals(buf)), `${code} cover must be distinct`).toBe(false);
      coverBuffers.push(buf);
      const dims = readWebpDimensions(coverPath);
      expect(dims.width, `${code} cover width`).toBeGreaterThanOrEqual(800);
      expect(dims.height, `${code} cover height`).toBeGreaterThanOrEqual(1200);
      expect(dims.width * 3, `${code} cover 2:3 aspect ratio`).toBe(dims.height * 2);
    }
    const diskOnlineCovers = fs
      .readdirSync(path.join(repoRoot, 'public/assets'))
      .filter((name) => /^vera-online-cover.*\.webp$/.test(name))
      .map((name) => `/assets/${name}`)
      .sort();
    expect(diskOnlineCovers).toEqual(expectedOnlineCovers);

    expect(getOnlineCoverForLang('en')).toBe(ONLINE_COVER_ASSETS.us);
    expect(getOnlineCoverForLang('en-GB')).toBe(ONLINE_COVER_ASSETS.us);
    expect(getOnlineCoverForLang('zh-CN')).toBe(ONLINE_COVER_ASSETS.cn);
    expect(getOnlineCoverForLang('zh_CN')).toBe(ONLINE_COVER_ASSETS.cn);
    expect(getOnlineCoverForLang('  ZH_cn  ')).toBe(ONLINE_COVER_ASSETS.cn);
    expect(getOnlineCoverForLang('zh')).toBe(ONLINE_COVER_ASSETS.cn);
    expect(getOnlineCoverForLang('zh-Hans')).toBe(ONLINE_COVER_ASSETS.cn);
    expect(getOnlineCoverForLang('zh-Hans-CN')).toBe(ONLINE_COVER_ASSETS.cn);
    expect(getOnlineCoverForLang('de')).toBe(ONLINE_COVER_ASSETS.de);
    expect(getOnlineCoverForLang('de-AT')).toBe(ONLINE_COVER_ASSETS.de);
    expect(getOnlineCoverForLang('th')).toBe(ONLINE_COVER_ASSETS.th);
    expect(getOnlineCoverForLang('th-TH')).toBe(ONLINE_COVER_ASSETS.th);
    expect(getOnlineCoverForLang('vi')).toBe(ONLINE_COVER_ASSETS.vn);
    expect(getOnlineCoverForLang('vi-VN')).toBe(ONLINE_COVER_ASSETS.vn);
    for (const otherLang of [
      'zh-TW',
      'zh-HK',
      'zh-Hant',
      'zh-Hant-TW',
      'es',
      'pt-BR',
      'ru',
      'ko',
      'ar',
      'tr',
      'sv',
      'fr',
      '',
      null,
      undefined,
    ]) {
      expect(getOnlineCoverForLang(otherLang), `fallback for ${String(otherLang)}`).toBe(ONLINE_COVER_ASSETS.de);
    }

    const coverNoticesText = fs.readFileSync(path.join(repoRoot, 'THIRD_PARTY_NOTICES.md'), 'utf8');
    expect(coverNoticesText).toContain('public/assets/vera-online-cover-{us,cn,de,th,vn}.webp');

    const prevLang = state.lang;
    try {
      (state as { lang: string }).lang = 'es';
      const fallbackHtml = renderVeraOnlineCoverPanelHtml({ imgId: 'test-fallback-cover', panelClass: '' });
      expect(fallbackHtml).toContain(`src="${ONLINE_COVER_ASSETS.de}"`);
      (state as { lang: string }).lang = 'zh-TW';
      const twFallbackHtml = renderVeraOnlineCoverPanelHtml({ imgId: 'test-tw-cover', panelClass: '' });
      expect(twFallbackHtml).toContain(`src="${ONLINE_COVER_ASSETS.de}"`);
    } finally {
      state.lang = prevLang;
    }

    const onlineLogoPath = path.join(repoRoot, 'public/assets/vera-online-logo.png');
    expect(fs.existsSync(onlineLogoPath), 'vera-online-logo.png must exist').toBe(true);
    const onlineLogoBuf = fs.readFileSync(onlineLogoPath);
    expect(onlineLogoBuf.subarray(0, 8).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]))).toBe(true);
    expect(onlineLogoBuf.readUInt32BE(16), 'vera-online-logo.png width').toBeGreaterThanOrEqual(254);
    expect(onlineLogoBuf.readUInt32BE(20), 'vera-online-logo.png height').toBeGreaterThanOrEqual(76);
    expect(onlineLogoBuf[25], 'vera-online-logo.png RGBA color type').toBe(6);

    const referencedCampaignAssets = new Set<string>();
    for (const [key, src] of [
      ...Object.entries(CAMPAIGN_FACTION_BANNERS),
      ...Object.entries(CAMPAIGN_THEATER_BACKDROPS),
      ...Object.entries(CAMPAIGN_MISSION_ART),
    ]) {
      referencedCampaignAssets.add(src);
      const p = path.join(repoRoot, 'public', src.replace(/^\/+/, ''));
      expect(fs.existsSync(p), `${key} (${src}) must exist`).toBe(true);
      const dims = readWebpDimensions(p);
      expect(dims.width, `${key} width`).toBeGreaterThanOrEqual(1280);
      expect(dims.height, `${key} height`).toBeGreaterThanOrEqual(720);
    }

    // Ensure no unreferenced orphan WebP files accumulate under public/assets/campaign/
    const campaignAssetRoot = path.join(repoRoot, 'public/assets/campaign');
    const diskCampaignWebps: string[] = [];
    const walkCampaign = (dir: string): void => {
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) walkCampaign(full);
        else if (entry.name.endsWith('.webp')) {
          diskCampaignWebps.push('/' + path.relative(path.join(repoRoot, 'public'), full).replace(/\\/g, '/'));
        }
      }
    };
    walkCampaign(campaignAssetRoot);
    expect(diskCampaignWebps.sort()).toEqual([...referencedCampaignAssets].sort());

    expect(MENU_MUSIC_PLAYLIST.map((t) => t.id)).toEqual([
      'claimed-by-the-void',
      'target-position',
      'circuits',
      'anemo',
    ]);
    const noticesText = fs.readFileSync(path.join(repoRoot, 'THIRD_PARTY_NOTICES.md'), 'utf8');
    for (const track of MENU_MUSIC_PLAYLIST) {
      const menuTrackPath = path.join(repoRoot, 'public', track.src.replace(/^\/+/, ''));
      expect(fs.existsSync(menuTrackPath), `${track.src} must exist`).toBe(true);
      const mp3Buf = fs.readFileSync(menuTrackPath);
      expect(mp3Buf.byteLength, `${track.src} size`).toBeGreaterThan(100_000);
      const hasId3 = mp3Buf.subarray(0, 3).toString('ascii') === 'ID3';
      const hasMpegSync = mp3Buf[0] === 0xff && (mp3Buf[1] & 0xe0) === 0xe0;
      expect(hasId3 || hasMpegSync, `${track.src} must have valid MP3 header`).toBe(true);
      expect(track.artist, `${track.id} artist`).toBeTruthy();
      expect(track.license, `${track.id} license`).toBeTruthy();
      expect(track.licenseUrl, `${track.id} licenseUrl`).toMatch(/^https:\/\//);
      expect(track.sourceUrl, `${track.id} sourceUrl`).toMatch(/^https:\/\//);
      expect(noticesText, `THIRD_PARTY_NOTICES.md must document ${path.basename(menuTrackPath)}`).toContain(
        path.basename(menuTrackPath)
      );
    }
    expect(noticesText).toContain('Alexander Nakarada');
    expect(noticesText).toContain('CC BY 4.0');
    expect(noticesText).toContain('Modifications:');
    expect(noticesText).toContain('public/assets/campaign/factions/');
    expect(noticesText).toContain('public/assets/campaign/theaters/');
    expect(noticesText).toContain('public/assets/campaign/missions/');

    const wavPath = path.join(repoRoot, 'public', UI_CLICK_SOUND_URL.replace(/^\/+/, ''));
    expect(fs.existsSync(wavPath), `${UI_CLICK_SOUND_URL} must exist`).toBe(true);
    const wavBuf = fs.readFileSync(wavPath);
    expect(wavBuf.byteLength, `${UI_CLICK_SOUND_URL} must be non-empty WAV`).toBeGreaterThan(512);
    expect(wavBuf.subarray(0, 4).toString('ascii')).toBe('RIFF');
    expect(wavBuf.subarray(8, 12).toString('ascii')).toBe('WAVE');
  });

  it('keeps the launcher and engine language inventories aligned except for engine-only Ukrainian', () => {
    // #6421 added Ukrainian to the engine. Keep the difference explicit
    // until the launcher has a complete Ukrainian catalog of its own.
    const engineI18nDir = path.resolve(__dirname, '../../../../src/i18n');
    const engineLangCodes = fs
      .readdirSync(engineI18nDir)
      .filter((f) => /^vera20k\.[^.]+\.ini$/.test(f))
      .map((f) => f.slice('vera20k.'.length, -'.ini'.length))
      .sort();
    const launcherCodes = UI_LANG_OPTIONS.map((o) => o.code);
    expect([...launcherCodes, 'uk'].sort()).toEqual(engineLangCodes);
  });

  it('maintains complete key and value-type parity across all launcher languages and script-aware CSS typography', () => {
    const expectedOrder = [
      'en',
      'zh-CN',
      'zh-TW',
      'de',
      'es',
      'pt-BR',
      'ru',
      'ko',
      'ar',
      'th',
      'vi',
      'tr',
      'sv',
    ] as const;
    const nonEnglishLangs = expectedOrder.filter((l) => l !== 'en');

    const enShape = collectShape(I18N.en);
    for (const lang of nonEnglishLangs) {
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
    for (const lang of nonEnglishLangs) {
      walkStrings(I18N.en, I18N[lang], lang);
    }

    expect(DEFAULT_UI_LANG).toBe('en');
    expect(UI_LANG_OPTIONS.map((o) => o.code)).toEqual([...expectedOrder]);
    expect(normalizeUiLang('de')).toBe('de');
    expect(normalizeUiLang('de-DE')).toBe('de');
    expect(normalizeUiLang('DE_AT')).toBe('de');
    expect(normalizeUiLang('zh-CN')).toBe('zh-CN');
    expect(normalizeUiLang('zh')).toBe('zh-CN');
    expect(normalizeUiLang('zh-Hans-SG')).toBe('zh-CN');
    expect(normalizeUiLang('  zh-TW  ')).toBe('zh-TW');
    expect(normalizeUiLang('zh-HK')).toBe('zh-TW');
    expect(normalizeUiLang('zh-MO')).toBe('zh-TW');
    expect(normalizeUiLang('zh_Hant_TW')).toBe('zh-TW');
    expect(normalizeUiLang('zh_TW.UTF-8')).toBe('zh-TW');
    expect(normalizeUiLang('de_DE.UTF-8@euro')).toBe('de');
    expect(normalizeUiLang('de.UTF-8')).toBe('de');
    expect(normalizeUiLang('es')).toBe('es');
    expect(normalizeUiLang('es-MX')).toBe('es');
    expect(normalizeUiLang('pt')).toBe('pt-BR');
    expect(normalizeUiLang('pt-BR')).toBe('pt-BR');
    expect(normalizeUiLang('pt_PT')).toBe('pt-BR');
    expect(normalizeUiLang('ru')).toBe('ru');
    expect(normalizeUiLang('ru-RU')).toBe('ru');
    expect(normalizeUiLang('ko')).toBe('ko');
    expect(normalizeUiLang('ko-KR')).toBe('ko');
    expect(normalizeUiLang('ar')).toBe('ar');
    expect(normalizeUiLang('ar-EG')).toBe('ar');
    expect(normalizeUiLang('th')).toBe('th');
    expect(normalizeUiLang('th-TH')).toBe('th');
    expect(normalizeUiLang('vi')).toBe('vi');
    expect(normalizeUiLang('vi-VN')).toBe('vi');
    expect(normalizeUiLang('VI_VN')).toBe('vi');
    expect(normalizeUiLang('tr')).toBe('tr');
    expect(normalizeUiLang('tr-TR')).toBe('tr');
    expect(normalizeUiLang('sv')).toBe('sv');
    expect(normalizeUiLang('sv-SE')).toBe('sv');
    expect(normalizeUiLang('en')).toBe('en');
    expect(normalizeUiLang('  en-US  ')).toBe('en');
    expect(normalizeUiLang('fr')).toBeNull();
    expect(normalizeUiLang('')).toBeNull();
    expect(normalizeUiLang('   ')).toBeNull();
    expect(normalizeUiLang(null)).toBeNull();
    expect(normalizeUiLang(undefined)).toBeNull();

    // OS/WebView locale auto-detection picks first supported candidate and falls back to 'en'
    expect(detectSystemUiLang(['de-DE', 'en-US'])).toBe('de');
    expect(detectSystemUiLang(['fr-FR', 'zh-Hant-HK', 'en-US'])).toBe('zh-TW');
    expect(detectSystemUiLang(['zh-Hans-CN'])).toBe('zh-CN');
    expect(detectSystemUiLang(['pt-BR'])).toBe('pt-BR');
    expect(detectSystemUiLang(['es-AR'])).toBe('es');
    expect(detectSystemUiLang(['ru-RU'])).toBe('ru');
    expect(detectSystemUiLang(['ko-KR'])).toBe('ko');
    expect(detectSystemUiLang(['ar-SA'])).toBe('ar');
    expect(detectSystemUiLang(['tr-TR'])).toBe('tr');
    expect(detectSystemUiLang(['sv-SE'])).toBe('sv');
    expect(detectSystemUiLang(['fr-FR', 'ja-JP'])).toBe('en');
    expect(detectSystemUiLang([])).toBe('en');
    expect(detectSystemUiLang(null)).toBe('en');

    expect(pickLang('en', 'E', 'Z', 'D', 'T', 'V')).toBe('E');
    expect(pickLang('zh-CN', 'E', 'Z', 'D', 'T', 'V')).toBe('Z');
    expect(pickLang('de', 'E', 'Z', 'D', 'T', 'V')).toBe('D');
    expect(pickLang('th', 'E', 'Z', 'D', 'T', 'V')).toBe('T');
    expect(pickLang('vi', 'E', 'Z', 'D', 'T', 'V')).toBe('V');
    // Fallback to English when optional th/vi arguments are omitted
    expect(pickLang('th', 'E', 'Z', 'D')).toBe('E');
    expect(pickLang('vi', 'E', 'Z', 'D')).toBe('E');

    // New languages translate inline phrases & common dynamic patterns cleanly and resist prototype keys
    for (const lang of ['zh-TW', 'es', 'pt-BR', 'ru', 'ko', 'ar', 'tr', 'sv'] as const) {
      const translatedDisplayLang = pickLang(lang, 'Display Language', '界面语言', 'Anzeigesprache');
      expect(translatedDisplayLang).not.toBe('Display Language');
      expect(translatedDisplayLang.length).toBeGreaterThan(0);
      for (const requiredKey of [
        'Share launcher opens, update outcomes and online game exit types with VERA20k. Optional. No account or device ID is sent.',
        'Cycle Display Language',
        'Switch Display Language',
        'Competitive Standard',
        'Fast Chaos',
        'No Superweapons',
        'Special Ops',
      ]) {
        const val = pickLang(lang, requiredKey, requiredKey, requiredKey);
        expect(val, `${lang} phrase "${requiredKey}" must translate`).not.toBe(requiredKey);
        expect(val, `${lang} phrase "${requiredKey}" must not leak old 5-lang list`).not.toContain('中文 / EN / DE');
      }
      const translatedCurrent = pickLang(lang, 'Current: English', '当前：English', 'Aktuell: English');
      expect(translatedCurrent).not.toBe('Current: English');
      expect(translatedCurrent).toContain('English');
      const translatedAudio = pickLang(
        lang,
        'Lobby Audio Cues: On (70%) — Click to mute',
        '大厅提示音：开启 (70%) — 点击静音',
        'Lobby-Signaltöne: Ein (70 %) — Klicken zum Stummschalten'
      );
      expect(translatedAudio).not.toBe('Lobby Audio Cues: On (70%) — Click to mute');
      expect(translatedAudio).toContain('70%');
      expect(pickLang(lang, 'constructor', 'z', 'd')).toBe('constructor');
      expect(pickLang(lang, 'toString', 'z', 'd')).toBe('toString');
    }

    // Verify script-aware CSS typography scaling for CJK (zh-CN / zh-TW), Korean (ko), Arabic (ar), Thai (th), and Vietnamese (vi)
    const cssPath = path.resolve(__dirname, '../styles.css');
    const cssText = fs.readFileSync(cssPath, 'utf8');
    expect(cssText).toContain('html[lang="zh-CN"] body');
    expect(cssText).toContain('html[lang="zh-TW"] body');
    expect(cssText).toContain('html[lang="zh-CN"] .top-nav-tab.top-nav-tab');
    expect(cssText).toContain('html[lang="zh-TW"] .top-nav-tab.top-nav-tab');
    expect(cssText).toContain('html[lang="zh-CN"] .sub-nav-tab.sub-nav-tab');
    expect(cssText).toContain('html[lang="zh-CN"] .text-xs');
    expect(cssText).toContain('html[lang="zh-CN"] .text-\\[10px\\]');
    expect(cssText).toContain('html[lang="zh-CN"] .text-\\[11px\\]');
    expect(cssText).toContain('html[lang="ko"] body');
    expect(cssText).toContain('html[lang="ar"] body');
    expect(cssText).toContain('html[lang="ar"] :is(');
    expect(cssText).toContain('unicode-bidi: plaintext');
    expect(cssText).toContain('html[lang="ar"] .top-nav-tab');
    expect(cssText).toContain('html[lang="th"] .top-nav-tab');
    expect(cssText).toContain('html[lang="th"] .title-glow');
    expect(cssText).toContain('html[lang="th"] .text-\\[9px\\]');
    expect(cssText).toContain('html[lang="vi"] .top-nav-tab.top-nav-tab');
    expect(cssText).toContain('.vera-select-item.is-highlighted:not(:disabled):not(.is-disabled) .vera-flag');
    expect(cssText).toContain('.lang-flag-gloss::after');
    expect(cssText).toContain('@media (prefers-reduced-motion: reduce)');
    expect(cssText).toContain('letter-spacing: 0');
    expect(cssText).not.toContain('html[lang="zh-CN"] .spawn-pin');
    expect(cssText).not.toContain('html[lang="zh-TW"] .spawn-pin');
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
    expect(ATMO_PULSE_DURATION_SEC).toBe(32);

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
    // Balanced 32s active violet bloom + 28s exact-zero calm classic blue per 60-second cycle
    expect(activeSamples).toBeGreaterThan(calmSamples);
    expect(calmSamples).toBeGreaterThan(activeSamples * 0.75);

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

    // Noop fallback controller clears any stale --atmo-violet inline styles and root active class cleanly
    document.body.innerHTML =
      '<div id="earth-glow" style="--atmo-violet: 0.88;"></div>' +
      '<button id="brand-home-btn" style="--atmo-violet: 0.88; --atmo-violet-glow-a: 0.63; --atmo-violet-glow-b: 0.37;"><img class="brand-logo-aurora" /></button>' +
      '<div id="launch-transition-overlay"><img class="brand-logo-aurora" style="--atmo-violet: 0.88;" /></div>';
    document.documentElement.classList.add('atmo-violet-active');
    try {
      const ctrl = initSpinningEarth('full');
      const glowEl = document.getElementById('earth-glow');
      const brandBtn = document.getElementById('brand-home-btn');
      const overlayLogo = document.querySelector<HTMLElement>('#launch-transition-overlay .brand-logo-aurora');
      expect(glowEl?.style.getPropertyValue('--atmo-violet')).toBe('0');
      expect(brandBtn?.style.getPropertyValue('--atmo-violet')).toBe('0');
      expect(brandBtn?.style.getPropertyValue('--atmo-violet-glow-a')).toBe('0');
      expect(overlayLogo?.style.getPropertyValue('--atmo-violet')).toBe('0');
      expect(document.documentElement.classList.contains('atmo-violet-active')).toBe(false);
      // Leaf-scoped custom property writes never spam --atmo-violet onto <html>
      expect(document.documentElement.style.getPropertyValue('--atmo-violet')).toBe('');

      // Synchronized purple aurora propagation helper clamps bounds and updates leaf targets together
      expect(applyAtmoVioletDom(0.5)).toBe('0.50');
      expect(glowEl?.style.getPropertyValue('--atmo-violet')).toBe('0.50');
      expect(brandBtn?.style.getPropertyValue('--atmo-violet')).toBe('0.50');
      expect(brandBtn?.style.getPropertyValue('--atmo-violet-glow-a')).toBe('0.360');
      expect(brandBtn?.style.getPropertyValue('--atmo-violet-glow-b')).toBe('0.210');
      expect(overlayLogo?.style.getPropertyValue('--atmo-violet')).toBe('0.50');
      expect(document.documentElement.classList.contains('atmo-violet-active')).toBe(true);

      expect(applyAtmoVioletDom(1.75)).toBe('1.00');
      expect(brandBtn?.style.getPropertyValue('--atmo-violet')).toBe('1.00');
      expect(brandBtn?.style.getPropertyValue('--atmo-violet-glow-a')).toBe('0.720');
      expect(brandBtn?.style.getPropertyValue('--atmo-violet-glow-b')).toBe('0.420');
      expect(document.documentElement.classList.contains('atmo-violet-active')).toBe(true);

      expect(formatAtmoVioletCss(0.005)).toEqual({
        clamped: 0.005,
        active: true,
        css: '0.01',
        glowAlphaInner: '0.004',
        glowAlphaOuter: '0.002',
      });
      for (const inactive of [0, 0.0049, -0.5, Number.NaN, Number.NEGATIVE_INFINITY, Number.POSITIVE_INFINITY]) {
        expect(applyAtmoVioletDom(inactive)).toBe('0');
        expect(glowEl?.style.getPropertyValue('--atmo-violet')).toBe('0');
        expect(brandBtn?.style.getPropertyValue('--atmo-violet')).toBe('0');
        expect(brandBtn?.style.getPropertyValue('--atmo-violet-glow-a')).toBe('0');
        expect(brandBtn?.style.getPropertyValue('--atmo-violet-glow-b')).toBe('0');
        expect(document.documentElement.classList.contains('atmo-violet-active')).toBe(false);
      }

      ctrl.setMode('static');
      expect(ctrl.isPaused()).toBe(true);
      ctrl.setMode('full');
      expect(ctrl.isPaused()).toBe(false);
    } finally {
      document.documentElement.classList.remove('atmo-violet-active');
      document.documentElement.style.removeProperty('--atmo-violet');
      document.body.innerHTML = '';
    }

    // Verify 20K logo HTML & CSS are wired to the synchronized --atmo-violet aurora signal
    const htmlSrc = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
    const cssSrc = fs.readFileSync(path.join(repoRoot, 'src/styles.css'), 'utf8');
    expect((htmlSrc.match(/class="[^"]*\bbrand-logo-aurora\b/g) || []).length).toBeGreaterThanOrEqual(2);
    expect(htmlSrc).not.toContain('group-hover:brightness-115');
    expect(cssSrc).toContain('#brand-home-btn:hover');
    expect(cssSrc).toContain('html.atmo-violet-active .brand-logo-aurora');
    expect(cssSrc).toContain('hue-rotate(calc(var(--atmo-violet, 0) *');
    expect(cssSrc).toContain('var(--atmo-violet-glow-a, 0)');
    expect(cssSrc).toContain('var(--atmo-violet-glow-b, 0)');
  });

  it('enforces a strict production WebView CSP and bundles legal/third-party notices in tauri.conf.json', () => {
    const tauriDir = path.join(repoRoot, 'src-tauri');
    const conf = JSON.parse(fs.readFileSync(path.join(tauriDir, 'tauri.conf.json'), 'utf8')) as {
      app?: { security?: { csp?: string | null; devCsp?: string | null } };
      bundle?: {
        license?: string;
        resources?: Record<string, string>;
        icon?: string[];
      };
    };

    const parseDirectives = (policy: string) =>
      new Map(
        policy
          .split(';')
          .map((part) => part.trim())
          .filter(Boolean)
          .map((part) => {
            const [name, ...values] = part.split(' ');
            expect(values.every(Boolean), `CSP directive ${name} has double spaces`).toBe(true);
            return [name, values] as const;
          })
      );

    const csp = conf.app?.security?.csp;
    expect(typeof csp).toBe('string');
    const directives = parseDirectives(String(csp));

    expect(directives.get('default-src')).toEqual(["'self'", 'tauri:', 'http://tauri.localhost']);
    expect(directives.get('script-src')).toEqual(["'self'", 'tauri:', 'http://tauri.localhost']);
    expect(directives.get('script-src')).not.toContain("'unsafe-inline'");
    expect(directives.get('script-src')).not.toContain("'unsafe-eval'");
    expect(directives.get('style-src')).toEqual(
      expect.arrayContaining(["'self'", 'tauri:', 'http://tauri.localhost', "'unsafe-inline'"])
    );
    expect(directives.get('img-src')).toEqual(
      expect.arrayContaining([
        "'self'",
        'tauri:',
        'http://tauri.localhost',
        'data:',
        'blob:',
        'https:',
        'http://127.0.0.1:*',
        'http://localhost:*',
        'http://[::1]:*',
      ])
    );
    expect(directives.get('media-src')).toEqual(
      expect.arrayContaining(["'self'", 'tauri:', 'http://tauri.localhost', 'blob:'])
    );
    expect(directives.get('connect-src')).toEqual(
      expect.arrayContaining(["'self'", 'tauri:', 'http://tauri.localhost', 'ipc:', 'http://ipc.localhost'])
    );
    expect(directives.get('object-src')).toEqual(["'none'"]);
    expect(directives.get('frame-src')).toEqual(["'none'"]);
    expect(directives.get('base-uri')).toEqual(["'self'"]);
    expect(directives.get('form-action')).toEqual(["'self'"]);

    // Dev CSP allows local Vite HMR (including TAURI_DEV_HOST port 1421 & IPv6) while keeping production CSP strict
    const devCsp = conf.app?.security?.devCsp;
    expect(typeof devCsp).toBe('string');
    const devDirectives = parseDirectives(String(devCsp));
    expect(devDirectives.get('connect-src')).toEqual(
      expect.arrayContaining([
        "'self'",
        'tauri:',
        'http://tauri.localhost',
        'ipc:',
        'http://ipc.localhost',
        'ws://localhost:1420',
        'ws://localhost:1421',
        'ws://[::1]:1420',
        'http://localhost:1420',
      ])
    );

    // index.html and all non-test TS templates must stay compatible with strict `script-src`
    const htmlSrc = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
    expect(htmlSrc).not.toMatch(/<script(?![^>]*\bsrc=)[^>]*>/i);
    expect(htmlSrc).not.toMatch(/\son[a-z]+\s*=\s*["']/i);
    expect(htmlSrc).not.toMatch(/(?:href|src|action)\s*=\s*["']\s*javascript:/i);

    const walkTs = (dir: string): string[] => {
      const out: string[] = [];
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        if (entry.name === '__tests__') continue;
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) out.push(...walkTs(full));
        else if (entry.name.endsWith('.ts')) out.push(full);
      }
      return out;
    };
    for (const tsFile of walkTs(path.join(repoRoot, 'src'))) {
      const text = fs.readFileSync(tsFile, 'utf8');
      const rel = path.relative(repoRoot, tsFile);
      expect(text, `${rel} must not emit inline HTML on*= event handlers`).not.toMatch(
        /<[^>\n]*\son[a-z]+\s*=\s*["']/i
      );
      expect(text, `${rel} must not emit javascript: URLs`).not.toMatch(
        /(?:href|src|action)\s*=\s*["']\s*javascript:/i
      );
    }

    // Legal & third-party notices are explicitly bundled at resource root
    expect(conf.bundle?.license).toBe('GPL-3.0-only');
    const resources = conf.bundle?.resources ?? {};
    expect(Object.values(resources)).toEqual(
      expect.arrayContaining(['THIRD_PARTY_NOTICES.md', 'LEGAL.md', 'LICENSE-GPL'])
    );
    for (const [srcRel, destRel] of Object.entries(resources)) {
      const abs = path.resolve(tauriDir, srcRel);
      expect(fs.existsSync(abs), `Bundled resource ${srcRel} -> ${destRel} must exist`).toBe(true);
      expect(fs.statSync(abs).size, `Bundled resource ${srcRel} must be non-empty`).toBeGreaterThan(100);
    }

    // Every configured bundle icon path must exist
    for (const iconRel of conf.bundle?.icon ?? []) {
      const abs = path.resolve(tauriDir, iconRel);
      expect(fs.existsSync(abs), `Bundled icon ${iconRel} must exist`).toBe(true);
    }
  });
});

describe('Startup reveal', () => {
  it('starts covered and hidden, with the cover in the window background colour', () => {
    const htmlSrc = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
    const cssSrc = fs.readFileSync(path.join(repoRoot, 'src/styles.css'), 'utf8');
    const conf = JSON.parse(fs.readFileSync(path.join(repoRoot, 'src-tauri/tauri.conf.json'), 'utf8')) as {
      app: { windows: Array<{ label?: string; visible?: boolean; backgroundColor?: string }> };
    };
    const libSrc = fs.readFileSync(path.join(repoRoot, 'src-tauri/src/lib.rs'), 'utf8');

    expect(htmlSrc).toMatch(/<html\b[^>]*\bclass="[^"]*\bapp-booting\b/);
    const coverRule = cssSrc.match(/html\.app-booting body::after,\s*html\.app-revealing body::after\s*\{([^}]*)\}/);
    expect(coverRule, 'the startup cover rule').not.toBeNull();
    const coverColour = coverRule![1].match(/background:\s*(#[0-9a-f]{6})/i)?.[1];
    expect(coverRule![1]).toContain('position: fixed');
    expect(cssSrc).toMatch(/html\.app-revealing body::after\s*\{[^}]*opacity:\s*0/);

    const main = conf.app.windows.find((w) => (w.label ?? 'main') === 'main');
    expect(main?.visible).toBe(false);
    expect(main?.backgroundColor?.toLowerCase()).toBe(coverColour?.toLowerCase());
    // The page shows the window itself, and a fallback shows it if the page never does.
    expect(libSrc).toMatch(/generate_handler!\[[\s\S]*\breveal_main_window,/);
    expect(libSrc).toContain('MAIN_WINDOW_REVEAL_FALLBACK');
  });

  it('reports the globe as drawn at once when there is no globe to wait for', async () => {
    document.body.innerHTML = '';
    await expect(initSpinningEarth('full').whenFirstFrame()).resolves.toBeUndefined();
  });

  /** Starts the real globe on a fake WebGL context with fake texture images the test controls. */
  function startFakeGlobe(opts: { decode?: boolean } = {}) {
    const calls: string[] = [];
    const fakeGl = new Proxy({} as Record<string, unknown>, {
      get(_target, prop) {
        if (typeof prop !== 'string' || prop === 'then') return undefined;
        if (/^[A-Z0-9_]+$/.test(prop)) return 1;
        return (..._args: unknown[]) => {
          if (prop === 'texImage2D' || prop === 'readPixels' || prop === 'drawArrays') calls.push(prop);
          if (prop === 'getParameter') return 16384;
          if (prop === 'getShaderParameter' || prop === 'getProgramParameter') return true;
          if (prop === 'isContextLost' || prop === 'getExtension') return null;
          if (prop === 'getAttribLocation') return 0;
          if (prop.startsWith('create') || prop.startsWith('get')) return {};
          return undefined;
        };
      },
    });
    const images: FakeImage[] = [];
    class FakeImage {
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      src = '';
      naturalWidth = 8;
      naturalHeight = 4;
      finishDecode: (ok: boolean) => void = () => {};
      private readonly decoding = new Promise<void>((resolve, reject) => {
        this.finishDecode = (ok) => (ok ? resolve() : reject(new Error('decode failed')));
      });
      constructor() {
        images.push(this);
        if (opts.decode === false) (this as { decode?: unknown }).decode = undefined;
      }
      decode(): Promise<void> {
        return this.decoding;
      }
    }
    vi.stubGlobal('Image', FakeImage);
    document.body.innerHTML = '<div id="earth-backdrop"></div><canvas id="earth-canvas"></canvas>';
    const canvas = document.getElementById('earth-canvas') as HTMLCanvasElement;
    canvas.getContext = (() => fakeGl) as unknown as HTMLCanvasElement['getContext'];
    const ctrl = initSpinningEarth('full');
    ctrl.setPaused('test', true);
    let drawn = false;
    void ctrl.whenFirstFrame().then(() => {
      drawn = true;
    });
    expect(images.map((img) => img.src)).toEqual(['/assets/earth/8k_day.webp', '/assets/earth/4k_clouds.webp']);
    return {
      calls,
      uploads: () => calls.filter((c) => c === 'texImage2D').length,
      day: images[0],
      clouds: images[1],
      canvas,
      drawn: () => drawn,
    };
  }

  function stopFakeGlobe(): void {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    document.body.innerHTML = '';
  }

  it('reports the globe as drawn only after its textures are decoded, uploaded and finished on the GPU', async () => {
    vi.useFakeTimers();
    try {
      const globe = startFakeGlobe();
      globe.day.onload?.();
      globe.clouds.onload?.();
      await vi.advanceTimersByTimeAsync(100);
      expect(globe.uploads(), 'nothing is uploaded before the textures are decoded').toBe(0);

      globe.day.finishDecode(true);
      await vi.advanceTimersByTimeAsync(1);
      expect(globe.uploads()).toBe(1);
      expect(globe.drawn()).toBe(false);

      // A texture that fails to decode ahead of time is still uploaded the old way.
      globe.clouds.finishDecode(false);
      await vi.advanceTimersByTimeAsync(1);
      expect(globe.uploads()).toBe(2);
      expect(globe.calls.lastIndexOf('readPixels')).toBeGreaterThan(globe.calls.lastIndexOf('texImage2D'));
      expect(globe.drawn()).toBe(true);
      expect(globe.canvas.classList.contains('ready')).toBe(true);

      // The decode timers that are left do not upload anything again.
      await vi.advanceTimersByTimeAsync(1000);
      expect(globe.uploads()).toBe(2);
    } finally {
      stopFakeGlobe();
    }
  });

  it('uploads a texture whose decode does not finish after a short wait, and only once', async () => {
    vi.useFakeTimers();
    try {
      const globe = startFakeGlobe();
      globe.day.onload?.();
      globe.clouds.onload?.();
      globe.clouds.finishDecode(true);
      await vi.advanceTimersByTimeAsync(450);
      expect(globe.uploads()).toBe(1);
      expect(globe.drawn()).toBe(false);

      await vi.advanceTimersByTimeAsync(100);
      expect(globe.uploads()).toBe(2);
      expect(globe.drawn()).toBe(true);

      globe.day.finishDecode(true);
      await vi.advanceTimersByTimeAsync(1);
      expect(globe.uploads()).toBe(2);
    } finally {
      stopFakeGlobe();
    }
  });

  it('uploads at once where images cannot be decoded ahead, and settles if a texture fails to load', async () => {
    vi.useFakeTimers();
    try {
      const globe = startFakeGlobe({ decode: false });
      globe.day.onload?.();
      globe.clouds.onload?.();
      expect(globe.uploads()).toBe(2);
      await vi.advanceTimersByTimeAsync(1);
      expect(globe.drawn()).toBe(true);
    } finally {
      stopFakeGlobe();
    }

    vi.useFakeTimers();
    try {
      const globe = startFakeGlobe();
      globe.clouds.onerror?.();
      await vi.advanceTimersByTimeAsync(1);
      // The globe stays hidden behind its backdrop, and startup stops waiting for it.
      expect(globe.drawn()).toBe(true);
      expect(globe.uploads()).toBe(0);
      expect(globe.canvas.classList.contains('ready')).toBe(false);
    } finally {
      stopFakeGlobe();
    }
  });
});
