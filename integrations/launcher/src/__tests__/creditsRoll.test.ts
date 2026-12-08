import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  ALL_VERA_CONTRIBUTORS,
  COMMUNITY_CONTRIBUTORS,
  COMMUNITY_THANKS,
  CORE_CONTRIBUTORS,
  CREDITS_METADATA,
  LAUNCHER_MEDIA_CREDITS,
  PROJECT_LEAD,
  UPSTREAM_EXTENSIONS,
} from '../features/creditsData';
import {
  CREDITS_MAX_FRAME_DT_SEC,
  CREDITS_SPEED_OPTIONS,
  buildCreditsTrackHtml,
  clampCreditsOffset,
  computeCreditsProgress,
  createCreditsRollController,
  formatPrBadge,
  getCreditsCopy,
  nextCreditsSpeed,
  renderWatchLiveCreditsShowcaseHtml,
  stepCreditsOffset,
  type CreditsMusicSnapshot,
} from '../features/creditsRoll';
import { UI_LANG_OPTIONS, type UiLang } from '../i18n/translations';

describe('VERA20K orbital credits data integrity', () => {
  it('matches contributor metadata count, has unique handles, and never exposes commit emails', () => {
    expect(ALL_VERA_CONTRIBUTORS.length).toBe(CREDITS_METADATA.contributorCount);
    expect(ALL_VERA_CONTRIBUTORS.length).toBe(1 + CORE_CONTRIBUTORS.length + COMMUNITY_CONTRIBUTORS.length);
    expect(PROJECT_LEAD.handle).toBe('hrusten');

    const seen = new Set<string>();
    for (const c of ALL_VERA_CONTRIBUTORS) {
      const key = c.handle.toLowerCase();
      expect(seen.has(key), `Duplicate contributor handle: ${c.handle}`).toBe(false);
      seen.add(key);
      expect(c.workedOn.trim().length, `Empty workedOn for ${c.handle}`).toBeGreaterThan(8);
      expect(c.handle).not.toContain('@');
      expect(c.workedOn).not.toMatch(/\S+@\S+\.\S+/);
      if (c.workingOn) {
        expect(c.workingOn.trim().length).toBeGreaterThan(5);
        expect(c.workingOn).not.toMatch(/\S+@\S+\.\S+/);
      }
    }

    // Spot-check key contributors from git/PR audit (including zzzzzzh123 from git history & active WIP authors)
    for (const handle of [
      'hrusten',
      '1372704087',
      'libi',
      'zzzzzzh123',
      'EncoreAlpha',
      'HaoJun0823',
      'spy442299',
      '996666925',
      'hathlife',
      'ain-soph',
      'Fisheatingcats',
      'zhonglijiezhao',
    ]) {
      expect(seen.has(handle.toLowerCase()), `Expected contributor ${handle}`).toBe(true);
    }

    const withWorkingOn = ALL_VERA_CONTRIBUTORS.filter((c) => Boolean(c.workingOn));
    expect(withWorkingOn.length).toBeGreaterThanOrEqual(10);
  });

  it('includes required upstream notices for Ares, Phobos, Kratos PP, NPatch, and launcher media', () => {
    const byId = new Map(UPSTREAM_EXTENSIONS.map((g) => [g.id, g]));
    expect(byId.get('ares')?.notice).toBe('This product includes software developed by the Ares Contributors.');
    expect(byId.get('phobos')?.notice).toBe('This product includes software developed by the Phobos Developers.');
    expect(byId.get('kratos')?.notice).toBe('This product includes software developed by the Kratos Authors.');
    expect(byId.get('npatch')?.roles.some((r) => r.names.includes('CnCVK (VK)'))).toBe(true);
    expect(byId.get('ares')?.roles.some((r) => r.names.includes('AlexB'))).toBe(true);

    expect(LAUNCHER_MEDIA_CREDITS.some((m) => m.author.includes('vitalezzz'))).toBe(true);
    expect(LAUNCHER_MEDIA_CREDITS.some((m) => m.author.includes('Alexandr Zhelanov'))).toBe(true);
    expect(LAUNCHER_MEDIA_CREDITS.some((m) => m.author.includes('Alexander Nakarada'))).toBe(true);
    expect(LAUNCHER_MEDIA_CREDITS.some((m) => m.author.includes('Solar System Scope'))).toBe(true);
    expect(COMMUNITY_THANKS.length).toBeGreaterThanOrEqual(4);
  });
});

describe('Orbital credits scroll math & 5-language localization', () => {
  it('advances smoothly, clamps huge frame deltas, and detects completion', () => {
    const step1 = stepCreditsOffset({
      offsetPx: 100,
      maxOffsetPx: 1000,
      dtSec: 0.05,
      speed: 1,
      basePxPerSec: 40,
    });
    expect(step1.offsetPx).toBeCloseTo(102, 5);
    expect(step1.reachedEnd).toBe(false);

    // Huge tab-switch dt gets capped to CREDITS_MAX_FRAME_DT_SEC
    const stepCapped = stepCreditsOffset({
      offsetPx: 100,
      maxOffsetPx: 1000,
      dtSec: 5.0,
      speed: 2.5,
      basePxPerSec: 40,
    });
    expect(stepCapped.offsetPx).toBeCloseTo(100 + CREDITS_MAX_FRAME_DT_SEC * 40 * 2.5, 5);

    const stepEnd = stepCreditsOffset({
      offsetPx: 998,
      maxOffsetPx: 1000,
      dtSec: 0.1,
      speed: 1,
      basePxPerSec: 40,
    });
    expect(stepEnd.offsetPx).toBe(1000);
    expect(stepEnd.reachedEnd).toBe(true);
  });

  it('cycles speeds and clamps progress cleanly', () => {
    expect(CREDITS_SPEED_OPTIONS).toEqual([0.75, 1, 1.5, 2.5]);
    expect(nextCreditsSpeed(1, 1)).toBe(1.5);
    expect(nextCreditsSpeed(2.5, 1)).toBe(0.75);
    expect(nextCreditsSpeed(0.75, -1)).toBe(2.5);

    expect(clampCreditsOffset(-20, 500)).toBe(0);
    expect(clampCreditsOffset(700, 500)).toBe(500);
    expect(clampCreditsOffset(Number.NaN, 500)).toBe(0);
    expect(computeCreditsProgress(250, 500)).toBeCloseTo(0.5, 5);
    expect(computeCreditsProgress(100, 0)).toBe(0);
  });

  it('renders localized credits track and Watch Live showcase across all 5 languages', () => {
    for (const opt of UI_LANG_OPTIONS) {
      const lang: UiLang = opt.code;
      const copy = getCreditsCopy(lang);
      expect(copy.kicker.length).toBeGreaterThan(2);
      expect(copy.workingOnLabel.length).toBeGreaterThan(1);
      expect(formatPrBadge(1, lang).length).toBeGreaterThan(2);
      expect(formatPrBadge(47, lang)).toContain('47');
      expect(formatPrBadge(undefined, lang).length).toBeGreaterThan(1);

      const trackHtml = buildCreditsTrackHtml(lang);
      expect(trackHtml).toContain('hrusten');
      expect(trackHtml).toContain('zzzzzzh123');
      expect(trackHtml).toContain('This product includes software developed by the Ares Contributors.');
      expect(trackHtml).toContain('Electronic Arts');

      const showcaseHtml = renderWatchLiveCreditsShowcaseHtml(lang);
      expect(showcaseHtml).toContain('id="watch-open-credits-btn"');
      expect(showcaseHtml).toContain('id="watch-open-replays-btn"');
      expect(showcaseHtml).toContain('hrusten');
    }
  });
});

describe('Orbital credits controller DOM lifecycle & controls', () => {
  let lang: UiLang = 'en';
  let musicState: CreditsMusicSnapshot;

  beforeEach(() => {
    document.body.innerHTML = '';
    document.body.className = '';
    lang = 'en';
    musicState = {
      enabled: true,
      trackTitle: 'Claimed by the Void',
      trackArtist: 'vitalezzz',
      trackIndex: 0,
      trackCount: 2,
    };
  });

  afterEach(() => {
    document.body.innerHTML = '';
    document.body.className = '';
    vi.restoreAllMocks();
  });

  it('opens, drives play/pause/speed/loop/scrub/music controls, responds to keyboard shortcuts, and closes cleanly', () => {
    const onToggleMusic = vi.fn(() => {
      musicState.enabled = !musicState.enabled;
    });
    const onNextTrack = vi.fn(() => {
      musicState.trackIndex = (musicState.trackIndex + 1) % musicState.trackCount;
      musicState.trackTitle = 'Target Position';
      musicState.trackArtist = 'Alexandr Zhelanov';
    });
    const onEnsureMusicPlaying = vi.fn();
    const onClose = vi.fn();

    const ctrl = createCreditsRollController({
      getLang: () => lang,
      getMusicState: () => musicState,
      onToggleMusic,
      onNextTrack,
      onEnsureMusicPlaying,
      onClose,
    });

    expect(ctrl.isOpen()).toBe(false);
    ctrl.open();
    expect(ctrl.isOpen()).toBe(true);
    expect(document.body.classList.contains('credits-roll-active')).toBe(true);
    expect(onEnsureMusicPlaying).toHaveBeenCalledTimes(1);

    const overlay = document.getElementById('credits-roll-overlay')!;
    expect(overlay).toBeTruthy();

    // Mock layout dimensions so scrubbing & wheel scrolling have a real scroll range
    const viewport = overlay.querySelector('#credits-roll-viewport') as HTMLElement;
    const track = overlay.querySelector('#credits-roll-track') as HTMLElement;
    Object.defineProperty(viewport, 'clientHeight', { configurable: true, value: 600 });
    Object.defineProperty(track, 'scrollHeight', { configurable: true, value: 2600 });

    // Scrub to 50% (maxOffset = 2000 -> offset = 1000)
    ctrl.scrubToProgress(0.5);
    expect(ctrl.getState().offsetPx).toBeCloseTo(1000, 1);
    expect(track.style.transform).toMatch(/^translate3d\(0,\s*-1000(?:\.00)?px,\s*0\)$/);

    // Mouse wheel down scrolls forward
    ctrl.scrollByDelta(120);
    expect(ctrl.getState().offsetPx).toBeCloseTo(1120, 1);

    // Speed button cycles 1 -> 1.5
    const speedBtn = overlay.querySelector<HTMLButtonElement>('#credits-speed-btn')!;
    expect(speedBtn.textContent).toBe('1×');
    speedBtn.click();
    expect(ctrl.getState().speed).toBe(1.5);
    expect(speedBtn.textContent).toBe('1.5×');

    // Space toggles play/pause
    expect(ctrl.getState().playing).toBe(true);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', code: 'Space' }));
    expect(ctrl.getState().playing).toBe(false);

    // Music buttons invoke callbacks and update displayed soundtrack
    expect(overlay.querySelector('#credits-music-label')?.textContent).toContain('Claimed by the Void');
    overlay.querySelector<HTMLButtonElement>('#credits-music-next')!.click();
    expect(onNextTrack).toHaveBeenCalledTimes(1);
    expect(overlay.querySelector('#credits-music-label')?.textContent).toContain('Target Position');

    overlay.querySelector<HTMLButtonElement>('#credits-music-toggle')!.click();
    expect(onToggleMusic).toHaveBeenCalledTimes(1);
    expect(overlay.querySelector<HTMLButtonElement>('#credits-music-next')!.disabled).toBe(true);

    // Loop button toggles loop
    const loopBtn = overlay.querySelector<HTMLButtonElement>('#credits-loop-btn')!;
    expect(ctrl.getState().loop).toBe(true);
    loopBtn.click();
    expect(ctrl.getState().loop).toBe(false);

    // Locale refresh updates labels while keeping the overlay open
    lang = 'zh-CN';
    ctrl.refreshLocale();
    expect(document.getElementById('credits-roll-overlay')?.textContent).toContain('轨道制作人员名单');

    // Restart resets offset to 0 and resumes playback
    ctrl.restart();
    expect(ctrl.getState().offsetPx).toBe(0);
    expect(ctrl.getState().playing).toBe(true);

    // Escape closes cleanly and removes overlay + body class
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(ctrl.isOpen()).toBe(false);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(document.body.classList.contains('credits-roll-active')).toBe(false);
    expect(document.getElementById('credits-roll-overlay')).toBeNull();
  });

  it('starts paused with reduced-motion notice when prefers-reduced-motion matches', () => {
    const origMatchMedia = window.matchMedia;
    vi.stubGlobal(
      'matchMedia',
      vi.fn().mockImplementation((q: string) => ({
        matches: q.includes('prefers-reduced-motion'),
        media: q,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      }))
    );

    const ctrl = createCreditsRollController({
      getLang: () => 'en',
      getMusicState: () => musicState,
      onToggleMusic: vi.fn(),
      onNextTrack: vi.fn(),
    });
    ctrl.open();
    expect(ctrl.getState().playing).toBe(false);
    expect(document.getElementById('credits-roll-overlay')?.textContent).toContain('Reduced motion detected');
    ctrl.close();

    vi.stubGlobal('matchMedia', origMatchMedia);
  });
});
