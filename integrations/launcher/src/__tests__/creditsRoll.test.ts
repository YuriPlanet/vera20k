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
  CREDITS_CONTRIBUTOR_POOL,
  CREDITS_MAX_FRAME_DT_SEC,
  CREDITS_SPEED_OPTIONS,
  CREDITS_UI_ENABLED,
  WATCH_LIVE_SPOTLIGHT_COUNT,
  buildCreditsTrackHtml,
  clampCreditsOffset,
  computeCreditsProgress,
  createCreditsRollController,
  getCreditsCopy,
  nextCreditsSpeed,
  pickWatchLiveCreditsSpotlight,
  renderWatchLiveCreditsShowcaseHtml,
  shuffleContributors,
  stepCreditsOffset,
  type CreditsMusicSnapshot,
} from '../features/creditsRoll';
import { UI_LANG_OPTIONS, type UiLang } from '../i18n/translations';

describe('VERA20K orbital credits data integrity', () => {
  it('matches contributor metadata count, has unique handles, and never exposes commit emails', () => {
    expect(CREDITS_UI_ENABLED).toBe(false);
    expect(ALL_VERA_CONTRIBUTORS.length).toBe(CREDITS_METADATA.contributorCount);
    expect(ALL_VERA_CONTRIBUTORS.length).toBe(1 + CORE_CONTRIBUTORS.length + COMMUNITY_CONTRIBUTORS.length);
    expect(PROJECT_LEAD.handle).toBe('hrusten');
    expect(ALL_VERA_CONTRIBUTORS[ALL_VERA_CONTRIBUTORS.length - 1]).toBe(PROJECT_LEAD);

    const seen = new Set<string>();
    for (const c of ALL_VERA_CONTRIBUTORS) {
      const key = c.handle.toLowerCase();
      expect(seen.has(key), `Duplicate contributor handle: ${c.handle}`).toBe(false);
      seen.add(key);
      expect(c.workedOn.trim().length, `Empty workedOn for ${c.handle}`).toBeGreaterThan(8);
      expect(c.handle).not.toContain('@');
      expect(c.workedOn).not.toMatch(/\S+@\S+\.\S+/);
    }

    // Spot-check key contributors from git/PR audit (including zzzzzzh123 from git history)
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

  it('renders localized credits track with lead at bottom, no per-contributor PR badges or working-on sections, and Watch Live showcase across all 5 languages', () => {
    for (const opt of UI_LANG_OPTIONS) {
      const lang: UiLang = opt.code;
      const copy = getCreditsCopy(lang);
      expect(copy.kicker.length).toBeGreaterThan(2);

      const trackHtml = buildCreditsTrackHtml(lang);
      expect(trackHtml).toContain('hrusten');
      expect(trackHtml).toContain('zzzzzzh123');
      expect(trackHtml).toContain('This product includes software developed by the Ares Contributors.');
      expect(trackHtml).toContain('Electronic Arts');

      // Project lead appears at the bottom — after all randomized contributors, upstream, media, and thanks, right before closing card
      const contributorAIdx = trackHtml.indexOf('1372704087');
      const contributorBIdx = trackHtml.indexOf('zhonglijiezhao');
      const upstreamIdx = trackHtml.indexOf('This product includes software developed by the Ares Contributors.');
      const mediaIdx = trackHtml.indexOf('vitalezzz');
      const thanksIdx = trackHtml.indexOf('OpenRA');
      const leadIdx = trackHtml.indexOf('Halvor Nikolai Rusten');
      const closingIdx = trackHtml.indexOf('Electronic Arts');
      expect(contributorAIdx).toBeGreaterThan(-1);
      expect(contributorBIdx).toBeGreaterThan(-1);
      expect(upstreamIdx).toBeGreaterThan(contributorAIdx);
      expect(upstreamIdx).toBeGreaterThan(contributorBIdx);
      expect(mediaIdx).toBeGreaterThan(upstreamIdx);
      expect(thanksIdx).toBeGreaterThan(mediaIdx);
      expect(leadIdx).toBeGreaterThan(thanksIdx);
      expect(closingIdx).toBeGreaterThan(leadIdx);

      // No per-contributor PR count badges or currently-working-on blocks across all 5 languages
      const trackHost = document.createElement('div');
      trackHost.innerHTML = trackHtml;
      const cards = Array.from(trackHost.querySelectorAll('.credits-person-card'));
      expect(cards.length).toBe(ALL_VERA_CONTRIBUTORS.length);
      for (const card of cards) {
        const header = card.firstElementChild?.textContent || '';
        expect(header).not.toMatch(/\b\d[\d,]*\s*(?:PRs?|个\s*PR)\b/);
        expect(header).not.toMatch(/\bWIP\b|开发中|กำลังพัฒนา|กำลังทำ|Đang làm/);
      }
      expect(trackHtml).not.toContain('credits-working-on');
      for (const forbidden of [
        'Working on:',
        '正在推进',
        'Arbeitet an:',
        'กำลังพัฒนา',
        'กำลังทำ',
        'Đang phát triển',
      ]) {
        expect(trackHtml).not.toContain(forbidden);
      }

      const showcaseHtml = renderWatchLiveCreditsShowcaseHtml(lang);
      expect(showcaseHtml).toContain('id="watch-credits-showcase"');
      expect(showcaseHtml).not.toContain('floating-glass');
      expect(showcaseHtml).toContain('id="watch-open-credits-btn"');
      expect(showcaseHtml).toContain('id="watch-open-replays-btn"');
      expect(showcaseHtml).not.toContain('hrusten');
      const showcaseHost = document.createElement('div');
      showcaseHost.innerHTML = showcaseHtml;
      const spotlightHandles = Array.from(showcaseHost.querySelectorAll('#watch-credits-showcase .grid > div > div:first-child')).map(
        (el) => el.textContent?.trim() || ''
      );
      const validHandles = new Set(CREDITS_CONTRIBUTOR_POOL.map((c) => c.handle));
      expect(spotlightHandles.length).toBe(WATCH_LIVE_SPOTLIGHT_COUNT);
      expect(new Set(spotlightHandles).size).toBe(WATCH_LIVE_SPOTLIGHT_COUNT);
      for (const h of spotlightHandles) {
        expect(validHandles.has(h), `Unexpected showcase handle ${h}`).toBe(true);
      }
      expect(showcaseHtml).not.toMatch(/\b187\s*(?:PRs|个\s*PR|PR)\b/);
      for (const forbidden of ['Now:', '进行中：', 'Aktiv:', 'กำลังทำ:', 'Đang làm:']) {
        expect(showcaseHtml).not.toContain(forbidden);
      }
    }
  });

  it('randomizes the 51 non-lead contributor locations across both the credits roll and Watch Live spotlight', () => {
    const makePrng = (seed: number) => {
      let s = seed >>> 0;
      return () => {
        s = (Math.imul(1664525, s) + 1013904223) >>> 0;
        return s / 0x100000000;
      };
    };

    expect(CREDITS_CONTRIBUTOR_POOL.length).toBe(CREDITS_METADATA.contributorCount - 1);

    // Non-mutating shuffle preserves exact membership and handles out-of-range RNG values
    const origHandles = CREDITS_CONTRIBUTOR_POOL.map((c) => c.handle);
    const shuffledA = shuffleContributors(CREDITS_CONTRIBUTOR_POOL, makePrng(11));
    const shuffledB = shuffleContributors(CREDITS_CONTRIBUTOR_POOL, makePrng(29));
    expect(CREDITS_CONTRIBUTOR_POOL.map((c) => c.handle)).toEqual(origHandles);
    expect(new Set(shuffledA.map((c) => c.handle))).toEqual(new Set(origHandles));
    expect(shuffledA.map((c) => c.handle)).not.toEqual(origHandles);
    expect(shuffledA.map((c) => c.handle)).not.toEqual(shuffledB.map((c) => c.handle));

    const weirdRngVals = [Number.NaN, -5, Number.NEGATIVE_INFINITY, 1.5, Number.POSITIVE_INFINITY, 0.5];
    let idx = 0;
    const clampedShuffle = shuffleContributors(['a', 'b', 'c', 'd'], () => weirdRngVals[idx++ % weirdRngVals.length]);
    expect(clampedShuffle.length).toBe(4);
    expect(new Set(clampedShuffle)).toEqual(new Set(['a', 'b', 'c', 'd']));
    expect(pickWatchLiveCreditsSpotlight(0, makePrng(1))).toEqual([]);
    expect(pickWatchLiveCreditsSpotlight(-3, makePrng(1))).toEqual([]);
    expect(pickWatchLiveCreditsSpotlight(999, makePrng(1)).length).toBe(CREDITS_CONTRIBUTOR_POOL.length);
    expect(pickWatchLiveCreditsSpotlight(Number.NaN, makePrng(1)).length).toBe(WATCH_LIVE_SPOTLIGHT_COUNT);

    // buildCreditsTrackHtml renders all contributors in the randomized order with lead still at the bottom
    const extractTrackHandles = (html: string) => {
      const div = document.createElement('div');
      div.innerHTML = html;
      return Array.from(div.querySelectorAll('.credits-person-handle')).map((el) => el.textContent?.trim() || '');
    };
    const handlesA = extractTrackHandles(buildCreditsTrackHtml('en', { rng: makePrng(101) }));
    const handlesB = extractTrackHandles(buildCreditsTrackHtml('en', { rng: makePrng(202) }));
    expect(handlesA.length).toBe(CREDITS_METADATA.contributorCount);
    expect(handlesA[handlesA.length - 1]).toBe(PROJECT_LEAD.handle);
    expect(handlesB[handlesB.length - 1]).toBe(PROJECT_LEAD.handle);
    expect(handlesA.slice(0, -1)).not.toEqual(handlesB.slice(0, -1));
    expect(handlesA.slice(0, -1)).not.toEqual(origHandles);

    // Watch Live spotlight samples randomly across both former core and community contributors
    const spot1 = pickWatchLiveCreditsSpotlight(6, makePrng(7));
    const spot2 = pickWatchLiveCreditsSpotlight(6, makePrng(42));
    expect(spot1.length).toBe(6);
    expect(spot2.length).toBe(6);
    expect(spot1.map((c) => c.handle)).not.toEqual(spot2.map((c) => c.handle));
    const communitySet = new Set(COMMUNITY_CONTRIBUTORS.map((c) => c.handle));
    const sampledAcrossDraws = [
      ...pickWatchLiveCreditsSpotlight(6, makePrng(1)),
      ...pickWatchLiveCreditsSpotlight(6, makePrng(2)),
      ...pickWatchLiveCreditsSpotlight(6, makePrng(3)),
    ];
    expect(sampledAcrossDraws.some((c) => communitySet.has(c.handle))).toBe(true);
    expect(sampledAcrossDraws.every((c) => c.handle !== PROJECT_LEAD.handle)).toBe(true);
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
      trackTitle: 'Target Position',
      trackArtist: 'Alexandr Zhelanov',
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
      musicState.trackTitle = 'Claimed by the Void';
      musicState.trackArtist = 'vitalezzz';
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
    expect(overlay.querySelector('#credits-music-label')?.textContent).toContain('Target Position');
    overlay.querySelector<HTMLButtonElement>('#credits-music-next')!.click();
    expect(onNextTrack).toHaveBeenCalledTimes(1);
    expect(overlay.querySelector('#credits-music-label')?.textContent).toContain('Claimed by the Void');

    overlay.querySelector<HTMLButtonElement>('#credits-music-toggle')!.click();
    expect(onToggleMusic).toHaveBeenCalledTimes(1);
    expect(overlay.querySelector<HTMLButtonElement>('#credits-music-next')!.disabled).toBe(true);

    // Loop button toggles loop
    const loopBtn = overlay.querySelector<HTMLButtonElement>('#credits-loop-btn')!;
    expect(ctrl.getState().loop).toBe(true);
    loopBtn.click();
    expect(ctrl.getState().loop).toBe(false);

    // Locale refresh updates labels while keeping the overlay open and preserving the current shuffled contributor order
    const handlesBeforeLocale = Array.from(
      document.querySelectorAll('#credits-roll-overlay .credits-person-handle')
    ).map((el) => el.textContent?.trim() || '');
    lang = 'zh-CN';
    ctrl.refreshLocale();
    expect(document.getElementById('credits-roll-overlay')?.textContent).toContain('轨道制作人员名单');
    const handlesAfterLocale = Array.from(
      document.querySelectorAll('#credits-roll-overlay .credits-person-handle')
    ).map((el) => el.textContent?.trim() || '');
    expect(handlesAfterLocale).toEqual(handlesBeforeLocale);

    // Restart resets offset to 0, preserves current contributor order, and resumes playback
    ctrl.restart();
    expect(ctrl.getState().offsetPx).toBe(0);
    expect(ctrl.getState().playing).toBe(true);
    const handlesAfterRestart = Array.from(
      document.querySelectorAll('#credits-roll-overlay .credits-person-handle')
    ).map((el) => el.textContent?.trim() || '');
    expect(handlesAfterRestart).toEqual(handlesBeforeLocale);

    // Escape closes cleanly and removes overlay + body class
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(ctrl.isOpen()).toBe(false);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(document.body.classList.contains('credits-roll-active')).toBe(false);
    expect(document.getElementById('credits-roll-overlay')).toBeNull();
  });

  it('preserves play button child nodes across rAF frames, handles loop fade + mid-fade scrub, and stops at end when loop=false', () => {
    vi.useFakeTimers();
    const rafQueue: FrameRequestCallback[] = [];
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {
      rafQueue.push(cb);
      return rafQueue.length;
    });
    vi.stubGlobal('cancelAnimationFrame', vi.fn());

    const ctrl = createCreditsRollController({
      getLang: () => 'en',
      getMusicState: () => musicState,
      onToggleMusic: vi.fn(),
      onNextTrack: vi.fn(),
    });
    ctrl.open();

    const overlay = document.getElementById('credits-roll-overlay')!;
    const viewport = overlay.querySelector('#credits-roll-viewport') as HTMLElement;
    const track = overlay.querySelector('#credits-roll-track') as HTMLElement;
    const playIconBefore = overlay.querySelector('#credits-play-icon')!;
    const playLabelBefore = overlay.querySelector('#credits-play-label')!;
    Object.defineProperty(viewport, 'clientHeight', { configurable: true, value: 600 });
    Object.defineProperty(track, 'scrollHeight', { configurable: true, value: 610 });

    // Trigger two rAF frames to advance without replacing child spans
    expect(rafQueue.length).toBeGreaterThan(0);
    rafQueue.shift()!(1000);
    rafQueue.shift()!(1050);
    expect(overlay.querySelector('#credits-play-icon')).toBe(playIconBefore);
    expect(overlay.querySelector('#credits-play-label')).toBe(playLabelBefore);
    expect(ctrl.getState().offsetPx).toBeGreaterThan(0);

    // Advance past the 10px end so loop=true enters fade pause
    for (let i = 0; i < 10 && rafQueue.length > 0; i++) {
      rafQueue.shift()!(1100 + i * 100);
    }
    expect(overlay.classList.contains('credits-looping-fade')).toBe(true);

    // Scrubbing mid-fade cancels the fade, moves offset, and resumes ticking
    ctrl.scrubToProgress(0.2);
    expect(overlay.classList.contains('credits-looping-fade')).toBe(false);
    expect(ctrl.getState().playing).toBe(true);
    expect(rafQueue.length).toBeGreaterThan(0);

    // Drive to end again and verify full loop timer resets to 0
    for (let i = 0; i < 10 && rafQueue.length > 0; i++) {
      rafQueue.shift()!(2500 + i * 100);
    }
    expect(overlay.classList.contains('credits-looping-fade')).toBe(true);
    vi.advanceTimersByTime(1500);
    expect(overlay.classList.contains('credits-looping-fade')).toBe(false);
    expect(ctrl.getState().offsetPx).toBe(0);
    expect(rafQueue.length).toBeGreaterThan(0);

    // External pause during fade clears fade class cleanly
    for (let i = 0; i < 10 && rafQueue.length > 0; i++) {
      rafQueue.shift()!(5000 + i * 100);
    }
    expect(overlay.classList.contains('credits-looping-fade')).toBe(true);
    ctrl.setPausedExternal(true);
    expect(overlay.classList.contains('credits-looping-fade')).toBe(false);
    ctrl.setPausedExternal(false);
    expect(ctrl.getState().offsetPx).toBe(0);

    // With loop=false, reaching end stops playback and updates Play button label
    ctrl.toggleLoop();
    expect(ctrl.getState().loop).toBe(false);
    for (let i = 0; i < 10 && rafQueue.length > 0; i++) {
      rafQueue.shift()!(7000 + i * 100);
    }
    expect(ctrl.getState().playing).toBe(false);
    expect(overlay.querySelector('#credits-play-label')?.textContent).toBe('Play');

    ctrl.close();
    vi.useRealTimers();
  });

  it('handles slow multi-step pointer drags without toggling play, click-to-toggle, wheel, focus restoration, modifier keys, and awaiting-gesture music label', () => {
    const triggerBtn = document.createElement('button');
    triggerBtn.id = 'test-trigger-btn';
    document.body.appendChild(triggerBtn);
    triggerBtn.focus();

    musicState = {
      enabled: true,
      awaitingGesture: true,
      trackTitle: 'Target Position',
      trackArtist: 'Alexandr Zhelanov',
      trackIndex: 0,
      trackCount: 2,
    };

    const ctrl = createCreditsRollController({
      getLang: () => 'en',
      getMusicState: () => musicState,
      onToggleMusic: vi.fn(),
      onNextTrack: vi.fn(),
    });
    ctrl.open();

    const overlay = document.getElementById('credits-roll-overlay')!;
    const viewport = overlay.querySelector('#credits-roll-viewport') as HTMLElement;
    const track = overlay.querySelector('#credits-roll-track') as HTMLElement;
    Object.defineProperty(viewport, 'clientHeight', { configurable: true, value: 600 });
    Object.defineProperty(track, 'scrollHeight', { configurable: true, value: 2600 });

    // Focus moved inside dialog; awaitingGesture shows Play Score
    expect(document.activeElement).toBe(overlay.querySelector('#credits-play-toggle'));
    expect(overlay.querySelector('#credits-music-toggle')?.textContent).toContain('Play Score');

    // Slow 10-step drag of 2px/event (20px total) scrolls without toggling play/pause on release
    viewport.dispatchEvent(new PointerEvent('pointerdown', { button: 0, clientY: 300 }));
    for (let i = 1; i <= 10; i++) {
      window.dispatchEvent(new PointerEvent('pointermove', { clientY: 300 - i * 2 }));
    }
    window.dispatchEvent(new PointerEvent('pointerup', { clientY: 280 }));
    expect(ctrl.getState().offsetPx).toBeCloseTo(20, 1);
    expect(ctrl.getState().playing).toBe(true);

    // Pure click (0px drag) toggles play/pause
    viewport.dispatchEvent(new PointerEvent('pointerdown', { button: 0, clientY: 200 }));
    window.dispatchEvent(new PointerEvent('pointerup', { clientY: 200 }));
    expect(ctrl.getState().playing).toBe(false);

    // Wheel scrolls forward
    viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: 100, cancelable: true }));
    expect(ctrl.getState().offsetPx).toBeGreaterThan(20);

    // Modifier keys (Cmd+= / Ctrl+- / Ctrl+Space) must NOT alter speed or play state
    window.dispatchEvent(new KeyboardEvent('keydown', { key: '=', metaKey: true }));
    window.dispatchEvent(new KeyboardEvent('keydown', { key: '-', ctrlKey: true }));
    window.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', code: 'Space', ctrlKey: true }));
    expect(ctrl.getState().speed).toBe(1);
    expect(ctrl.getState().playing).toBe(false);

    // Closing restores focus to the trigger button
    ctrl.close();
    expect(document.activeElement).toBe(triggerBtn);
  });

  it('re-shuffles contributor order on each fresh open() of the credits roll controller', () => {
    let seed = 17;
    const rng = () => {
      seed = (Math.imul(1664525, seed) + 1013904223) >>> 0;
      return seed / 0x100000000;
    };
    const ctrl = createCreditsRollController({
      getLang: () => 'en',
      getMusicState: () => musicState,
      onToggleMusic: vi.fn(),
      onNextTrack: vi.fn(),
      rng,
    });
    const readOrder = () =>
      Array.from(document.querySelectorAll('#credits-roll-overlay .credits-person-handle')).map(
        (el) => el.textContent?.trim() || ''
      );

    ctrl.open();
    const firstOrder = readOrder();
    ctrl.close();

    ctrl.open();
    const secondOrder = readOrder();
    ctrl.close();

    expect(firstOrder.length).toBe(CREDITS_METADATA.contributorCount);
    expect(secondOrder.length).toBe(CREDITS_METADATA.contributorCount);
    expect(firstOrder.slice(0, -1)).not.toEqual(secondOrder.slice(0, -1));
    expect(firstOrder[firstOrder.length - 1]).toBe(PROJECT_LEAD.handle);
    expect(secondOrder[secondOrder.length - 1]).toBe(PROJECT_LEAD.handle);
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
