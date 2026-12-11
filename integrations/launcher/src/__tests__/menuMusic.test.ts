import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  DEFAULT_MENU_MUSIC_VOLUME,
  MENU_MUSIC_CORE_PLAYLIST,
  MENU_MUSIC_EXTRA_TRACKS,
  MENU_MUSIC_GAIN_SCALE,
  MENU_MUSIC_PLAYLIST,
  MENU_MUSIC_TRACK,
  MenuMusicController,
  clampMenuMusicVolume,
  getMenuMusicPlaylist,
  menuMusicGainForPercent,
  type MenuMusicAudioLike,
} from '../features/menuMusic';

class FakeAudio implements MenuMusicAudioLike {
  src: string;
  loop = false;
  preload = '';
  volume = 0;
  currentTime = 0;
  paused = true;
  playCalls = 0;
  pauseCalls = 0;
  loadCalls = 0;
  private readonly listeners = new Map<string, Set<() => void>>();
  nextPlayBehavior: () => Promise<void> | void = () => {
    this.paused = false;
    return Promise.resolve();
  };

  constructor(src: string) {
    this.src = src;
  }

  play(): Promise<void> | void {
    this.playCalls++;
    return this.nextPlayBehavior();
  }

  pause(): void {
    this.pauseCalls++;
    this.paused = true;
  }

  load(): void {
    this.loadCalls++;
  }

  addEventListener(type: string, listener: () => void): void {
    if (!this.listeners.has(type)) this.listeners.set(type, new Set());
    this.listeners.get(type)!.add(listener);
  }

  removeEventListener(type: string, listener: () => void): void {
    this.listeners.get(type)?.delete(listener);
  }

  triggerEnded(): void {
    this.paused = true;
    for (const fn of Array.from(this.listeners.get('ended') || [])) {
      fn();
    }
  }

  endedListenerCount(): number {
    return this.listeners.get('ended')?.size ?? 0;
  }
}

describe('MenuMusicController', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('clamps menu music volume and applies a smooth perceptual gain curve', () => {
    expect(clampMenuMusicVolume(Number.NaN)).toBe(DEFAULT_MENU_MUSIC_VOLUME);
    expect(clampMenuMusicVolume(-10)).toBe(0);
    expect(clampMenuMusicVolume(150)).toBe(100);
    expect(clampMenuMusicVolume(35.4)).toBe(35);

    expect(MENU_MUSIC_GAIN_SCALE).toBeCloseTo(0.5, 5);
    expect(menuMusicGainForPercent(0)).toBe(0);
    expect(menuMusicGainForPercent(100)).toBeCloseTo(0.5, 5);
    expect(menuMusicGainForPercent(DEFAULT_MENU_MUSIC_VOLUME)).toBeCloseTo(
      Math.pow(DEFAULT_MENU_MUSIC_VOLUME / 100, 1.45) * 0.5,
      5
    );
    const mid = menuMusicGainForPercent(50);
    expect(mid).toBeCloseTo(Math.pow(0.5, 1.45) * 0.5, 5);
    expect(mid).toBeGreaterThan(0.1);
    expect(mid).toBeLessThan(0.25);
  });

  it('loops Claimed by the Void, preserves fade-in across unchanged applyConfig, suppresses duplicate fade-outs, and resumes smoothly mid-fade', async () => {
    vi.useFakeTimers();
    let fake!: FakeAudio;
    const ctrl = new MenuMusicController({
      track: MENU_MUSIC_TRACK,
      createAudio: (src) => {
        fake = new FakeAudio(src);
        return fake;
      },
      preloadBlob: false,
      fadeInMs: 600,
      fadeOutMs: 300,
    });

    expect(MENU_MUSIC_TRACK.id).toBe('claimed-by-the-void');
    expect(MENU_MUSIC_TRACK.title).toBe('Claimed by the Void');
    expect(MENU_MUSIC_TRACK.src).toBe('/assets/audio/claimed-by-the-void.mp3');

    ctrl.applyConfig(true, 40);
    await Promise.resolve();
    expect(fake.src).toBe(MENU_MUSIC_TRACK.src);
    expect(fake.loop).toBe(true);
    expect(fake.volume).toBe(0);

    // Calling applyConfig with unchanged volume during fade-in must NOT snap volume
    ctrl.applyConfig(true, 40);
    expect(fake.volume).toBe(0);

    vi.advanceTimersByTime(300);
    const target40 = menuMusicGainForPercent(40);
    expect(fake.volume).toBeGreaterThan(target40 * 0.3);
    expect(fake.volume).toBeLessThan(target40 * 0.8);

    vi.advanceTimersByTime(350);
    expect(fake.volume).toBeCloseTo(target40, 4);

    // Pause starts 300ms fade-out; redundant applyConfig(true, 40) must NOT reset fade-out
    ctrl.setPaused('engine-running', true);
    vi.advanceTimersByTime(150);
    const midFadeVol = fake.volume;
    expect(midFadeVol).toBeGreaterThan(0);
    expect(midFadeVol).toBeLessThan(target40);
    ctrl.applyConfig(true, 40);
    expect(fake.paused).toBe(false);

    // Resuming mid-fade-out ramps smoothly from midFadeVol instead of snapping to 0 or full target
    ctrl.setPaused('engine-running', false);
    await Promise.resolve();
    expect(fake.volume).toBeCloseTo(midFadeVol, 4);
    vi.advanceTimersByTime(650);
    expect(fake.volume).toBeCloseTo(target40, 4);

    // Multi-reason pause: engine-running + doc-hidden completes fade-out and stays paused until both clear
    ctrl.setPaused('engine-running', true);
    ctrl.setPaused('doc-hidden', true);
    vi.advanceTimersByTime(350);
    expect(fake.paused).toBe(true);
    expect(fake.volume).toBe(0);

    ctrl.setPaused('engine-running', false);
    expect(fake.paused).toBe(true);
    ctrl.setPaused('doc-hidden', false);
    await Promise.resolve();
    expect(fake.paused).toBe(false);
    // Subsequent applyConfig with same volume after unpausing preserves fade-in
    ctrl.applyConfig(true, 40);
    expect(fake.volume).toBe(0);
    vi.advanceTimersByTime(650);
    expect(fake.volume).toBeCloseTo(target40, 4);

    ctrl.dispose();
  });

  it('recovers from NotAllowedError on bubble-phase click and does not loop on NotSupportedError', async () => {
    let fake!: FakeAudio;
    let mode: 'not-allowed' | 'not-supported' | 'ok' = 'not-allowed';
    const listeners = new Map<string, Set<EventListener>>();
    const origWindow = globalThis.window;
    const mockWin = {
      addEventListener: (type: string, fn: EventListener) => {
        if (!listeners.has(type)) listeners.set(type, new Set());
        listeners.get(type)!.add(fn);
      },
      removeEventListener: (type: string, fn: EventListener) => {
        listeners.get(type)?.delete(fn);
      },
    };
    Object.defineProperty(globalThis, 'window', { value: mockWin, configurable: true });

    try {
      const ctrl = new MenuMusicController({
        createAudio: (src) => {
          fake = new FakeAudio(src);
          fake.nextPlayBehavior = () => {
            if (mode === 'not-allowed') {
              const err = new Error('Autoplay blocked');
              err.name = 'NotAllowedError';
              return Promise.reject(err);
            }
            if (mode === 'not-supported') {
              const err = new Error('Unsupported format');
              err.name = 'NotSupportedError';
              return Promise.reject(err);
            }
            fake.paused = false;
            return Promise.resolve();
          };
          return fake;
        },
        preloadBlob: false,
        fadeInMs: 0,
        fadeOutMs: 0,
      });

      ctrl.applyConfig(true, 35);
      await Promise.resolve();
      await Promise.resolve();
      expect(ctrl.isAwaitingGesture()).toBe(true);
      expect(listeners.get('click')?.size).toBe(1);
      expect(listeners.get('pointerdown')).toBeUndefined();

      // Bubble-phase click unlocks cleanly
      mode = 'ok';
      for (const fn of Array.from(listeners.get('click') || [])) {
        fn({} as Event);
      }
      await Promise.resolve();
      expect(ctrl.isAwaitingGesture()).toBe(false);
      expect(ctrl.isPlaying()).toBe(true);
      expect(listeners.get('click')?.size).toBe(0);

      // NotSupportedError must NOT arm gesture retry listeners
      ctrl.applyConfig(false, 35);
      mode = 'not-supported';
      ctrl.applyConfig(true, 35);
      await Promise.resolve();
      await Promise.resolve();
      expect(ctrl.isAwaitingGesture()).toBe(false);
      expect(listeners.get('click')?.size).toBe(0);

      ctrl.dispose();
    } finally {
      Object.defineProperty(globalThis, 'window', { value: origWindow, configurable: true });
    }
  });

  it('does not let a stale play() promise pause newer playback on rapid Enable->Mute->Enable, and clears ducking on volume change/pause', async () => {
    vi.useFakeTimers();
    let fake!: FakeAudio;
    const resolvers: Array<() => void> = [];
    const ctrl = new MenuMusicController({
      createAudio: (src) => {
        fake = new FakeAudio(src);
        fake.nextPlayBehavior = () =>
          new Promise<void>((resolve) => {
            resolvers.push(() => {
              fake.paused = false;
              resolve();
            });
          });
        return fake;
      },
      preloadBlob: false,
      fadeInMs: 0,
      fadeOutMs: 0,
    });

    // Rapid Enable (seq=1) -> Mute (seq=2) -> Enable (seq=3)
    ctrl.applyConfig(true, 50);
    ctrl.applyConfig(false, 50);
    ctrl.applyConfig(true, 50);
    expect(resolvers.length).toBe(2);

    // Resolve newer play() first, then stale seq=1 resolves later -> must NOT pause active playback!
    resolvers[1]();
    await Promise.resolve();
    expect(ctrl.isPlaying()).toBe(true);
    const volBefore = fake.volume;

    resolvers[0]();
    await Promise.resolve();
    expect(fake.paused).toBe(false);
    expect(ctrl.isPlaying()).toBe(true);
    expect(fake.volume).toBeCloseTo(volBefore, 5);

    // Ducking is immediately cleared when user adjusts volume slider or pauses/resumes
    ctrl.duck(1400);
    expect(fake.volume).toBeCloseTo(menuMusicGainForPercent(50) * 0.28, 5);

    ctrl.applyConfig(true, 80);
    expect(fake.volume).toBeCloseTo(menuMusicGainForPercent(80), 5);

    // Duck then pause & resume before duck timer expires -> resumes at full 80% gain, not 28%
    ctrl.duck(1400);
    expect(fake.volume).toBeCloseTo(menuMusicGainForPercent(80) * 0.28, 5);
    fake.nextPlayBehavior = () => {
      fake.paused = false;
      return Promise.resolve();
    };
    ctrl.setPaused('engine-running', true);
    ctrl.setPaused('engine-running', false);
    await Promise.resolve();
    expect(fake.volume).toBeCloseTo(menuMusicGainForPercent(80), 5);

    ctrl.dispose();
  });

  it('defaults to the 2-track core playlist and loops all 4 tracks when optional bonus tracks are enabled', async () => {
    let createCalls = 0;
    let fake!: FakeAudio;
    const stateChanges: string[] = [];
    const ctrl = new MenuMusicController({
      includeExtraTracks: true,
      createAudio: (src) => {
        createCalls++;
        fake = new FakeAudio(src);
        return fake;
      },
      preloadBlob: false,
      fadeInMs: 0,
      fadeOutMs: 0,
      onStateChange: () => {
        stateChanges.push(`${ctrl.getTrackIndex()}:${ctrl.getTrack().id}`);
      },
    });

    expect(MENU_MUSIC_CORE_PLAYLIST.map((t) => t.id)).toEqual(['claimed-by-the-void', 'target-position']);
    expect(MENU_MUSIC_EXTRA_TRACKS.map((t) => t.id)).toEqual(['circuits', 'anemo']);
    expect(getMenuMusicPlaylist(false)).toEqual(MENU_MUSIC_CORE_PLAYLIST);
    expect(getMenuMusicPlaylist(true)).toEqual(MENU_MUSIC_PLAYLIST);
    expect(MENU_MUSIC_PLAYLIST).toHaveLength(4);
    expect(MENU_MUSIC_PLAYLIST.map((t) => t.title)).toEqual([
      'Claimed by the Void',
      'Target Position',
      'Circuits',
      'Anemo',
    ]);
    expect(MENU_MUSIC_PLAYLIST[1].src).toBe('/assets/audio/target-position.mp3');
    expect(MENU_MUSIC_PLAYLIST[2].src).toBe('/assets/audio/circuits.mp3');
    expect(MENU_MUSIC_PLAYLIST[3].src).toBe('/assets/audio/anemo.mp3');
    expect(ctrl.getTracks()).toEqual(MENU_MUSIC_PLAYLIST);
    expect(ctrl.getTrackIndex()).toBe(0);

    // Multi-track mode disables native single-track audio.loop and advances on `ended`
    ctrl.applyConfig(true, 45);
    await Promise.resolve();
    expect(createCalls).toBe(1);
    expect(fake.loop).toBe(false);
    expect(fake.src).toBe('/assets/audio/claimed-by-the-void.mp3');
    expect(fake.endedListenerCount()).toBe(1);

    // Track 1 ends -> switches to Track 2 (Target Position) on the SAME audio element
    fake.currentTime = 195;
    fake.triggerEnded();
    await Promise.resolve();
    expect(createCalls).toBe(1);
    expect(ctrl.getTrackIndex()).toBe(1);
    expect(ctrl.getTrack().title).toBe('Target Position');
    expect(fake.src).toBe('/assets/audio/target-position.mp3');
    expect(fake.currentTime).toBe(0);
    expect(fake.loadCalls).toBe(1);
    expect(fake.paused).toBe(false);
    expect(ctrl.isPlaying()).toBe(true);

    // Track 2 ends -> switches to Track 3 (Circuits)
    fake.currentTime = 90;
    fake.triggerEnded();
    await Promise.resolve();
    expect(createCalls).toBe(1);
    expect(ctrl.getTrackIndex()).toBe(2);
    expect(ctrl.getTrack().title).toBe('Circuits');
    expect(fake.src).toBe('/assets/audio/circuits.mp3');
    expect(fake.currentTime).toBe(0);
    expect(fake.loadCalls).toBe(2);
    expect(ctrl.isPlaying()).toBe(true);

    // Track 3 ends -> switches to Track 4 (Anemo)
    fake.currentTime = 350;
    fake.triggerEnded();
    await Promise.resolve();
    expect(createCalls).toBe(1);
    expect(ctrl.getTrackIndex()).toBe(3);
    expect(ctrl.getTrack().title).toBe('Anemo');
    expect(fake.src).toBe('/assets/audio/anemo.mp3');
    expect(fake.currentTime).toBe(0);
    expect(fake.loadCalls).toBe(3);
    expect(ctrl.isPlaying()).toBe(true);

    // Track 4 ends -> loops seamlessly back to Track 1 (Claimed by the Void)
    fake.currentTime = 278;
    fake.triggerEnded();
    await Promise.resolve();
    expect(createCalls).toBe(1);
    expect(ctrl.getTrackIndex()).toBe(0);
    expect(ctrl.getTrack().title).toBe('Claimed by the Void');
    expect(fake.src).toBe('/assets/audio/claimed-by-the-void.mp3');
    expect(fake.currentTime).toBe(0);
    expect(fake.loadCalls).toBe(4);
    expect(ctrl.isPlaying()).toBe(true);

    // nextTrack() and selectTrack() normalize wraparound/negative/NaN safely
    expect(ctrl.nextTrack().id).toBe('target-position');
    await Promise.resolve();
    expect(fake.src).toBe('/assets/audio/target-position.mp3');
    expect(ctrl.nextTrack().id).toBe('circuits');
    await Promise.resolve();
    expect(fake.src).toBe('/assets/audio/circuits.mp3');
    expect(ctrl.selectTrack(-1).id).toBe('anemo');
    await Promise.resolve();
    expect(fake.src).toBe('/assets/audio/anemo.mp3');
    expect(ctrl.selectTrack(4).id).toBe('claimed-by-the-void');
    await Promise.resolve();
    expect(fake.src).toBe('/assets/audio/claimed-by-the-void.mp3');
    expect(ctrl.selectTrack(Number.NaN).id).toBe('claimed-by-the-void');
    await Promise.resolve();
    expect(fake.src).toBe('/assets/audio/claimed-by-the-void.mp3');

    // Selecting Track 3 while muted does not start playback; unmuting starts directly on Track 3
    ctrl.applyConfig(false, 45);
    expect(fake.paused).toBe(true);
    const playCallsBeforeMutedSelect = fake.playCalls;
    ctrl.selectTrack(2);
    expect(ctrl.getTrackIndex()).toBe(2);
    expect(fake.playCalls).toBe(playCallsBeforeMutedSelect);
    // Ended while paused is ignored
    fake.triggerEnded();
    expect(ctrl.getTrackIndex()).toBe(2);

    ctrl.applyConfig(true, 45);
    await Promise.resolve();
    expect(fake.src).toBe('/assets/audio/circuits.mp3');
    expect(ctrl.isPlaying()).toBe(true);
    expect(stateChanges.some((s) => s === '2:circuits')).toBe(true);

    // dispose() removes ended listener and ignores future ended events
    ctrl.dispose();
    expect(fake.endedListenerCount()).toBe(0);
    fake.triggerEnded();
    expect(ctrl.getTrackIndex()).toBe(2);
  });

  it('preloads playlist tracks into blob: URLs, switches seamlessly on ended, and revokes all blobs on dispose()', async () => {
    let fake!: FakeAudio;
    let createCalls = 0;
    const origFetch = globalThis.fetch;
    const origCreateObjectURL = URL.createObjectURL;
    const origRevokeObjectURL = URL.revokeObjectURL;
    const revokeSpy = vi.fn();
    let blobSeq = 0;

    const fetchSpy = vi.fn(async (url: string | URL | Request) => ({
      ok: true,
      blob: async () => new Blob([`mp3:${String(url)}`], { type: 'audio/mpeg' }),
    }));
    globalThis.fetch = fetchSpy as unknown as typeof fetch;
    URL.createObjectURL = vi.fn(() => `blob:tauri://localhost/mock-track-${++blobSeq}`);
    URL.revokeObjectURL = revokeSpy;

    try {
      const ctrl = new MenuMusicController({
        includeExtraTracks: true,
        createAudio: (src) => {
          createCalls++;
          fake = new FakeAudio(src);
          return fake;
        },
        preloadBlob: true,
        fadeInMs: 0,
        fadeOutMs: 0,
      });

      ctrl.applyConfig(true, 35);
      await new Promise((resolve) => setTimeout(resolve, 0));

      expect(createCalls).toBe(1);
      expect(fake.src).toBe('blob:tauri://localhost/mock-track-1');
      expect(ctrl.isPlaying()).toBe(true);
      // Background preload of Track 2 (Target Position) ran once Track 1 began playing
      expect(fetchSpy).toHaveBeenCalledWith('/assets/audio/claimed-by-the-void.mp3');
      expect(fetchSpy).toHaveBeenCalledWith('/assets/audio/target-position.mp3');

      // Track 1 ends -> uses Track 2's preloaded blob: URL immediately and preloads Track 3 (Circuits)
      fake.triggerEnded();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(createCalls).toBe(1);
      expect(ctrl.getTrack().id).toBe('target-position');
      expect(fake.src).toBe('blob:tauri://localhost/mock-track-2');
      expect(fetchSpy).toHaveBeenCalledWith('/assets/audio/circuits.mp3');
      expect(fetchSpy).toHaveBeenCalledTimes(3);

      // Track 2 ends -> uses Track 3's preloaded blob: URL, evicts Track 1, and preloads Track 4 (Anemo)
      fake.triggerEnded();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(ctrl.getTrack().id).toBe('circuits');
      expect(fake.src).toBe('blob:tauri://localhost/mock-track-3');
      expect(revokeSpy).toHaveBeenCalledWith('blob:tauri://localhost/mock-track-1');
      expect(fetchSpy).toHaveBeenCalledWith('/assets/audio/anemo.mp3');
      expect(fetchSpy).toHaveBeenCalledTimes(4);

      // Track 3 ends -> uses Track 4's preloaded blob: URL, evicts Track 2, and preloads Track 1 for wraparound
      fake.triggerEnded();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(ctrl.getTrack().id).toBe('anemo');
      expect(fake.src).toBe('blob:tauri://localhost/mock-track-4');
      expect(revokeSpy).toHaveBeenCalledWith('blob:tauri://localhost/mock-track-2');
      expect(fetchSpy).toHaveBeenCalledTimes(5);

      // Track 4 ends -> loops back to Track 1's preloaded blob: URL and evicts Track 3
      fake.triggerEnded();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(ctrl.getTrack().id).toBe('claimed-by-the-void');
      expect(fake.src).toBe('blob:tauri://localhost/mock-track-5');
      expect(revokeSpy).toHaveBeenCalledWith('blob:tauri://localhost/mock-track-3');

      ctrl.dispose();
      expect(revokeSpy).toHaveBeenCalledWith('blob:tauri://localhost/mock-track-4');
      expect(revokeSpy).toHaveBeenCalledWith('blob:tauri://localhost/mock-track-5');
    } finally {
      globalThis.fetch = origFetch;
      URL.createObjectURL = origCreateObjectURL;
      URL.revokeObjectURL = origRevokeObjectURL;
    }
  });

  it('does not hard-cut an active fade-out when a stale play() settles, auto-restores ducking, and supports unlockFromUserGesture()', async () => {
    vi.useFakeTimers();
    let fake!: FakeAudio;
    let pendingResolve: (() => void) | null = null;
    let blockNext = false;

    const ctrl = new MenuMusicController({
      createAudio: (src) => {
        fake = new FakeAudio(src);
        fake.nextPlayBehavior = () => {
          if (blockNext) {
            const err = new Error('Autoplay blocked');
            err.name = 'NotAllowedError';
            return Promise.reject(err);
          }
          if (pendingResolve === null && !fake.paused) {
            return new Promise<void>((resolve) => {
              pendingResolve = () => resolve();
            });
          }
          fake.paused = false;
          return Promise.resolve();
        };
        return fake;
      },
      preloadBlob: false,
      fadeInMs: 0,
      fadeOutMs: 300,
    });

    const target50 = menuMusicGainForPercent(50);
    ctrl.applyConfig(true, 50);
    await Promise.resolve();
    expect(fake.volume).toBeCloseTo(target50, 4);

    // Pause -> mid-fade resume (pending play) -> pause again -> stale play resolves mid-fade-out
    ctrl.setPaused('engine-running', true);
    vi.advanceTimersByTime(150);
    expect(fake.paused).toBe(false);
    ctrl.setPaused('engine-running', false);
    expect(pendingResolve).not.toBeNull();
    ctrl.setPaused('engine-running', true);

    const volBeforeStaleResolve = fake.volume;
    expect(volBeforeStaleResolve).toBeGreaterThan(0);
    pendingResolve!();
    await Promise.resolve();

    // Must NOT hard-pause or snap volume to 0 while fadeOutAndPause owns the ramp
    expect(fake.paused).toBe(false);
    expect(fake.volume).toBeGreaterThan(0);

    // Completing the fade pauses cleanly at volume 0
    vi.advanceTimersByTime(350);
    expect(fake.paused).toBe(true);
    expect(fake.volume).toBe(0);

    // Auto-restore after duck(durationMs)
    pendingResolve = () => {};
    ctrl.setPaused('engine-running', false);
    await Promise.resolve();
    expect(fake.volume).toBeCloseTo(target50, 4);
    ctrl.duck(600);
    vi.advanceTimersByTime(150);
    expect(fake.volume).toBeCloseTo(target50 * 0.28, 4);
    vi.advanceTimersByTime(500);
    expect(fake.volume).toBeCloseTo(target50, 4);

    // unlockFromUserGesture() starts playback cleanly when awaiting autoplay gesture
    ctrl.applyConfig(false, 50);
    vi.advanceTimersByTime(350);
    blockNext = true;
    ctrl.applyConfig(true, 50);
    await Promise.resolve();
    await Promise.resolve();
    expect(ctrl.isAwaitingGesture()).toBe(true);

    blockNext = false;
    expect(ctrl.unlockFromUserGesture()).toBe(true);
    await Promise.resolve();
    expect(ctrl.isAwaitingGesture()).toBe(false);
    expect(ctrl.isPlaying()).toBe(true);

    ctrl.dispose();
  });

  it('normalizes untyped blob MIME to audio/mpeg and falls back cleanly on fetch error', async () => {
    const origFetch = globalThis.fetch;
    const origCreateObjectURL = URL.createObjectURL;
    const seenBlobs: Blob[] = [];
    const seenSrcs: string[] = [];

    globalThis.fetch = vi
      .fn()
      .mockResolvedValueOnce({
        ok: true,
        blob: async () => new Blob(['mp3-bytes'], { type: 'application/octet-stream' }),
      })
      .mockRejectedValueOnce(new Error('network glitch')) as unknown as typeof fetch;
    URL.createObjectURL = vi.fn((blob: Blob) => {
      seenBlobs.push(blob);
      return 'blob:tauri://localhost/typed-mp3';
    });

    try {
      const ctrl1 = new MenuMusicController({
        track: MENU_MUSIC_TRACK,
        createAudio: (src) => {
          seenSrcs.push(src);
          return new FakeAudio(src);
        },
        preloadBlob: true,
        fadeInMs: 0,
        fadeOutMs: 0,
      });
      ctrl1.applyConfig(true, 35);
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(seenBlobs[0]?.type).toBe('audio/mpeg');
      expect(seenSrcs[0]).toBe('blob:tauri://localhost/typed-mp3');
      ctrl1.dispose();

      const ctrl2 = new MenuMusicController({
        track: MENU_MUSIC_TRACK,
        createAudio: (src) => {
          seenSrcs.push(src);
          return new FakeAudio(src);
        },
        preloadBlob: true,
        fadeInMs: 0,
        fadeOutMs: 0,
      });
      ctrl2.applyConfig(true, 35);
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(seenSrcs[1]).toBe(MENU_MUSIC_TRACK.src);
      ctrl2.dispose();
    } finally {
      globalThis.fetch = origFetch;
      URL.createObjectURL = origCreateObjectURL;
    }
  });

  it('restores full volume when re-selecting the active track while ducked, clears gesture listeners on selectTrack, and ignores stale async blob/fade-out races', async () => {
    vi.useFakeTimers();
    let fake!: FakeAudio;
    const target50 = menuMusicGainForPercent(50);

    // 1) Re-selecting current track during cue ducking restores volume instead of trapping at 28%
    const ctrl = new MenuMusicController({
      createAudio: (src) => {
        fake = new FakeAudio(src);
        return fake;
      },
      preloadBlob: false,
      fadeInMs: 200,
      fadeOutMs: 300,
    });

    ctrl.applyConfig(true, 50);
    await Promise.resolve();
    vi.advanceTimersByTime(250);
    expect(fake.volume).toBeCloseTo(target50, 4);

    ctrl.duck(1400);
    vi.advanceTimersByTime(150);
    expect(fake.volume).toBeCloseTo(target50 * 0.28, 4);

    // Click already-active track #1 while ducked -> ramps back up to full 50% target gain
    ctrl.selectTrack(0, true);
    vi.advanceTimersByTime(250);
    expect(fake.volume).toBeCloseTo(target50, 4);

    // `ended` firing mid-fade-out must be ignored
    ctrl.setPaused('engine-running', true);
    vi.advanceTimersByTime(100);
    fake.triggerEnded();
    expect(ctrl.getTrackIndex()).toBe(0);
    vi.advanceTimersByTime(250);
    expect(fake.paused).toBe(true);
    ctrl.dispose();

    // 2) selectTrack(index, true) clears awaitingGesture bubble listeners synchronously
    vi.useRealTimers();
    const listeners = new Map<string, Set<EventListener>>();
    const origWindow = globalThis.window;
    Object.defineProperty(globalThis, 'window', {
      value: {
        addEventListener: (type: string, fn: EventListener) => {
          if (!listeners.has(type)) listeners.set(type, new Set());
          listeners.get(type)!.add(fn);
        },
        removeEventListener: (type: string, fn: EventListener) => {
          listeners.get(type)?.delete(fn);
        },
      },
      configurable: true,
    });
    let gestureFake!: FakeAudio;
    let blockAutoplay = true;
    try {
      const gCtrl = new MenuMusicController({
        createAudio: (src) => {
          gestureFake = new FakeAudio(src);
          gestureFake.nextPlayBehavior = () => {
            if (blockAutoplay) {
              const err = new Error('Autoplay blocked');
              err.name = 'NotAllowedError';
              return Promise.reject(err);
            }
            gestureFake.paused = false;
            return Promise.resolve();
          };
          return gestureFake;
        },
        preloadBlob: false,
        fadeInMs: 0,
        fadeOutMs: 0,
      });

      gCtrl.applyConfig(true, 40);
      await Promise.resolve();
      await Promise.resolve();
      expect(gCtrl.isAwaitingGesture()).toBe(true);
      expect(listeners.get('click')?.size).toBe(1);

      blockAutoplay = false;
      const playBefore = gestureFake.playCalls;
      gCtrl.selectTrack(1, true);
      // Listeners cleared synchronously before click bubbles to window
      expect(listeners.get('click')?.size).toBe(0);
      for (const fn of Array.from(listeners.get('click') || [])) {
        fn({} as Event);
      }
      await Promise.resolve();
      expect(gestureFake.playCalls).toBe(playBefore + 1);
      expect(gCtrl.getTrackIndex()).toBe(1);
      expect(gCtrl.isPlaying()).toBe(true);
      gCtrl.dispose();
    } finally {
      Object.defineProperty(globalThis, 'window', { value: origWindow, configurable: true });
    }

    // 3) Rapid Track 1 -> Track 2 -> Track 1 while Track 2 blob fetch is still in flight
    const origFetch = globalThis.fetch;
    const origCreateObjectURL = URL.createObjectURL;
    const origRevokeObjectURL = URL.revokeObjectURL;
    let resolveTrack2Fetch!: () => void;
    let blobSeq = 0;
    globalThis.fetch = vi.fn((url: string | URL | Request) => {
      if (String(url).includes('target-position')) {
        return new Promise((resolve) => {
          resolveTrack2Fetch = () =>
            resolve({
              ok: true,
              blob: async () => new Blob(['t2'], { type: 'audio/mpeg' }),
            });
        });
      }
      return Promise.resolve({
        ok: true,
        blob: async () => new Blob(['t1'], { type: 'audio/mpeg' }),
      });
    }) as unknown as typeof fetch;
    URL.createObjectURL = vi.fn(() => `blob:tauri://localhost/race-${++blobSeq}`);
    URL.revokeObjectURL = vi.fn();

    try {
      let raceFake!: FakeAudio;
      const rCtrl = new MenuMusicController({
        createAudio: (src) => {
          raceFake = new FakeAudio(src);
          return raceFake;
        },
        preloadBlob: true,
        fadeInMs: 0,
        fadeOutMs: 0,
      });

      rCtrl.applyConfig(true, 40);
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(raceFake.src).toBe('blob:tauri://localhost/race-1');

      // Switch to Track 2 (still fetching) -> pauses Track 1 immediately; stale `ended` ignored
      rCtrl.selectTrack(1, true);
      expect(raceFake.paused).toBe(true);
      raceFake.triggerEnded();
      expect(rCtrl.getTrackIndex()).toBe(1);

      // Switch right back to cached Track 1 BEFORE Track 2 fetch completes
      rCtrl.selectTrack(0, true);
      await Promise.resolve();
      expect(rCtrl.getTrackIndex()).toBe(0);
      expect(raceFake.src).toBe('blob:tauri://localhost/race-1');
      expect(rCtrl.isPlaying()).toBe(true);

      // Late Track 2 blob resolution must NOT hijack Track 1 playback
      resolveTrack2Fetch();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(rCtrl.getTrackIndex()).toBe(0);
      expect(raceFake.src).toBe('blob:tauri://localhost/race-1');
      rCtrl.dispose();
    } finally {
      globalThis.fetch = origFetch;
      URL.createObjectURL = origCreateObjectURL;
      URL.revokeObjectURL = origRevokeObjectURL;
    }

    // 4) Direct jump from Track #1 -> uncached Track #3 -> Track #4 while Track #3 fetch is still in flight
    let resolveTrack3Fetch!: () => void;
    let jumpBlobSeq = 0;
    const jumpFetchSpy = vi.fn((url: string | URL | Request) => {
      if (String(url).includes('circuits')) {
        return new Promise((resolve) => {
          resolveTrack3Fetch = () =>
            resolve({
              ok: true,
              blob: async () => new Blob(['t3'], { type: 'audio/mpeg' }),
            });
        });
      }
      return Promise.resolve({
        ok: true,
        blob: async () => new Blob([String(url)], { type: 'audio/mpeg' }),
      });
    });
    globalThis.fetch = jumpFetchSpy as unknown as typeof fetch;
    URL.createObjectURL = vi.fn(() => `blob:tauri://localhost/jump-${++jumpBlobSeq}`);
    URL.revokeObjectURL = vi.fn();

    try {
      let jumpFake!: FakeAudio;
      const jCtrl = new MenuMusicController({
        includeExtraTracks: true,
        createAudio: (src) => {
          jumpFake = new FakeAudio(src);
          return jumpFake;
        },
        preloadBlob: true,
        fadeInMs: 0,
        fadeOutMs: 0,
      });

      jCtrl.applyConfig(true, 40);
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(jCtrl.getTrack().id).toBe('claimed-by-the-void');

      // Direct click on uncached Track #3 pauses Track #1 immediately while fetching Circuits
      jCtrl.selectTrack(2, true);
      expect(jumpFake.paused).toBe(true);
      expect(jCtrl.getTrack().id).toBe('circuits');

      // User immediately clicks Track #4 (Anemo) before Circuits finishes downloading
      jCtrl.selectTrack(3, true);
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(jCtrl.getTrack().id).toBe('anemo');
      expect(jCtrl.isPlaying()).toBe(true);
      const anemoBlobSrc = jumpFake.src;

      // Late Circuits resolution must NOT hijack Anemo playback
      resolveTrack3Fetch();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(jCtrl.getTrack().id).toBe('anemo');
      expect(jumpFake.src).toBe(anemoBlobSrc);
      jCtrl.dispose();
    } finally {
      globalThis.fetch = origFetch;
      URL.createObjectURL = origCreateObjectURL;
      URL.revokeObjectURL = origRevokeObjectURL;
    }
  });

  it('evicts superseded in-flight blob fetches on rapid skips (out-of-order settlement) and on mute/pause', async () => {
    const origFetch = globalThis.fetch;
    const origCreateObjectURL = URL.createObjectURL;
    const origRevokeObjectURL = URL.revokeObjectURL;
    const resolvers = new Map<string, () => void>();
    const activeBlobs = new Set<string>();
    const createdForUrls: string[] = [];
    let blobSeq = 0;

    globalThis.fetch = vi.fn((url: string | URL) => {
      const s = String(url);
      if (s.includes('circuits.mp3') || s.includes('anemo.mp3')) {
        return new Promise((resolve) => {
          resolvers.set(s, () =>
            resolve({
              ok: true,
              blob: async () => new Blob([s], { type: 'audio/mpeg' }),
            })
          );
        });
      }
      return Promise.resolve({
        ok: true,
        blob: async () => new Blob([s], { type: 'audio/mpeg' }),
      });
    }) as unknown as typeof fetch;

    URL.createObjectURL = vi.fn((blob: Blob) => {
      const b = `blob:tauri://localhost/race-${++blobSeq}`;
      activeBlobs.add(b);
      createdForUrls.push(`${b}:${blob.size}`);
      return b;
    });
    URL.revokeObjectURL = vi.fn((u: string) => {
      activeBlobs.delete(u);
    });

    try {
      let fake!: FakeAudio;
      const ctrl = new MenuMusicController({
        includeExtraTracks: true,
        createAudio: (src) => {
          fake = new FakeAudio(src);
          return fake;
        },
        preloadBlob: true,
        fadeInMs: 0,
        fadeOutMs: 0,
      });

      ctrl.applyConfig(true, 40);
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(ctrl.getTrack().id).toBe('claimed-by-the-void');
      expect(activeBlobs.size).toBeLessThanOrEqual(2);

      // Rapid skip: click Track #3 (circuits) then Track #4 (anemo) while BOTH are still pending
      ctrl.selectTrack(2, true);
      ctrl.selectTrack(3, true);
      const countBeforeLateSettle = createdForUrls.length;

      // Track #3 settles FIRST (before Track #4): must be discarded without allocating a blob URL
      resolvers.get('/assets/audio/circuits.mp3')?.();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(createdForUrls.length).toBe(countBeforeLateSettle);
      expect(activeBlobs.size).toBeLessThanOrEqual(2);

      // Muting while Track #4 is still in flight cancels its pending preload so late resolution allocates no blob
      ctrl.applyConfig(false, 40);
      resolvers.get('/assets/audio/anemo.mp3')?.();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(createdForUrls.length).toBe(countBeforeLateSettle);
      expect(activeBlobs.size).toBeLessThanOrEqual(2);

      // Re-enabling starts a fresh fetch for Track #4, and pausing mid-fetch also drops it cleanly
      resolvers.clear();
      ctrl.applyConfig(true, 40);
      ctrl.setPaused('engine-running', true);
      resolvers.get('/assets/audio/anemo.mp3')?.();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(createdForUrls.length).toBe(countBeforeLateSettle);
      expect(activeBlobs.size).toBeLessThanOrEqual(2);

      ctrl.dispose();
      expect(activeBlobs.size).toBe(0);
    } finally {
      globalThis.fetch = origFetch;
      URL.createObjectURL = origCreateObjectURL;
      URL.revokeObjectURL = origRevokeObjectURL;
    }
  });

  it('toggles optional bonus tracks via setTracks() without interrupting core tracks and falls back to track #1 when disabling a playing bonus track', async () => {
    let fake!: FakeAudio;
    const origFetch = globalThis.fetch;
    const origCreateObjectURL = URL.createObjectURL;
    const origRevokeObjectURL = URL.revokeObjectURL;
    const revokeSpy = vi.fn();
    let blobSeq = 0;

    globalThis.fetch = vi.fn(async (url: string | URL | Request) => ({
      ok: true,
      blob: async () => new Blob([`mp3:${String(url)}`], { type: 'audio/mpeg' }),
    })) as unknown as typeof fetch;
    URL.createObjectURL = vi.fn(() => `blob:tauri://localhost/toggle-${++blobSeq}`);
    URL.revokeObjectURL = revokeSpy;

    try {
      // Default controller starts with only the 2 core tracks
      const ctrl = new MenuMusicController({
        createAudio: (src) => {
          fake = new FakeAudio(src);
          return fake;
        },
        preloadBlob: true,
        fadeInMs: 0,
        fadeOutMs: 0,
      });
      expect(ctrl.getTracks().map((t) => t.id)).toEqual(['claimed-by-the-void', 'target-position']);

      ctrl.applyConfig(true, 40);
      await new Promise((resolve) => setTimeout(resolve, 0));
      ctrl.selectTrack(1, true);
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(ctrl.getTrack().id).toBe('target-position');
      const playsBeforeExpand = fake.playCalls;
      const loadsBeforeExpand = fake.loadCalls;

      // Enabling bonus tracks while playing Track #2 preserves playback seamlessly and preloads Track #3
      ctrl.setTracks(getMenuMusicPlaylist(true));
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(ctrl.getTracks()).toHaveLength(4);
      expect(ctrl.getTrack().id).toBe('target-position');
      expect(fake.playCalls).toBe(playsBeforeExpand);
      expect(fake.loadCalls).toBe(loadsBeforeExpand);

      // Switch to Track #3 (Circuits), then disable bonus tracks -> falls back cleanly to Track #1 and evicts extra blobs
      ctrl.selectTrack(2, true);
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(ctrl.getTrack().id).toBe('circuits');
      const circuitsBlob = fake.src;

      ctrl.setTracks(getMenuMusicPlaylist(false));
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(ctrl.getTracks().map((t) => t.id)).toEqual(['claimed-by-the-void', 'target-position']);
      expect(ctrl.getTrackIndex()).toBe(0);
      expect(ctrl.getTrack().id).toBe('claimed-by-the-void');
      expect(ctrl.isPlaying()).toBe(true);
      expect(revokeSpy).toHaveBeenCalledWith(circuitsBlob);

      // Turning bonus tracks off while muted on Track #4 resets to Track #1 without starting playback
      ctrl.setTracks(getMenuMusicPlaylist(true));
      ctrl.applyConfig(false, 40);
      ctrl.selectTrack(3, false);
      expect(ctrl.getTrack().id).toBe('anemo');
      const playsWhileMuted = fake.playCalls;
      ctrl.setTracks(getMenuMusicPlaylist(false));
      expect(ctrl.getTrackIndex()).toBe(0);
      expect(ctrl.getTrack().id).toBe('claimed-by-the-void');
      expect(fake.playCalls).toBe(playsWhileMuted);
      expect(fake.paused).toBe(true);

      // Shrinking to a 1-track list while playing evicts the removed Track #2 blob too
      ctrl.applyConfig(true, 40);
      await new Promise((resolve) => setTimeout(resolve, 0));
      const track2PreloadedCount = revokeSpy.mock.calls.length;
      ctrl.setTracks([MENU_MUSIC_CORE_PLAYLIST[0]]);
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(ctrl.getTracks()).toHaveLength(1);
      expect(revokeSpy.mock.calls.length).toBeGreaterThan(track2PreloadedCount);

      ctrl.dispose();
    } finally {
      globalThis.fetch = origFetch;
      URL.createObjectURL = origCreateObjectURL;
      URL.revokeObjectURL = origRevokeObjectURL;
    }
  });

  it('cancels in-flight preload fetches on eviction, avoids duplicate startPlayback during pending load, and clears gesture listeners on user setTracks fallback', async () => {
    const origFetch = globalThis.fetch;
    const origCreateObjectURL = URL.createObjectURL;
    const origRevokeObjectURL = URL.revokeObjectURL;
    const origWindow = globalThis.window;

    let resolveCircuitsFetch!: () => void;
    let resolveTrack1Refetch!: () => void;
    let track1FetchCount = 0;
    const createUrlSpy = vi.fn(() => `blob:tauri://localhost/evict-${createUrlSpy.mock.calls.length + 1}`);
    const revokeSpy = vi.fn();

    globalThis.fetch = vi.fn((url: string | URL | Request) => {
      const s = String(url);
      if (s.includes('circuits')) {
        return new Promise((resolve) => {
          resolveCircuitsFetch = () =>
            resolve({
              ok: true,
              blob: async () => new Blob(['circuits'], { type: 'audio/mpeg' }),
            });
        });
      }
      if (s.includes('claimed-by-the-void')) {
        track1FetchCount++;
        if (track1FetchCount >= 2) {
          return new Promise((resolve) => {
            resolveTrack1Refetch = () =>
              resolve({
                ok: true,
                blob: async () => new Blob(['t1-refetch'], { type: 'audio/mpeg' }),
              });
          });
        }
      }
      return Promise.resolve({
        ok: true,
        blob: async () => new Blob([s], { type: 'audio/mpeg' }),
      });
    }) as unknown as typeof fetch;
    URL.createObjectURL = createUrlSpy;
    URL.revokeObjectURL = revokeSpy;

    try {
      let fake!: FakeAudio;
      const ctrl = new MenuMusicController({
        createAudio: (src) => {
          fake = new FakeAudio(src);
          return fake;
        },
        preloadBlob: true,
        fadeInMs: 0,
        fadeOutMs: 0,
      });

      // Play Track #2, enable bonus tracks (starts in-flight Circuits preload), then disable before Circuits settles
      ctrl.applyConfig(true, 40);
      await new Promise((resolve) => setTimeout(resolve, 0));
      ctrl.selectTrack(1, true);
      await new Promise((resolve) => setTimeout(resolve, 0));
      const blobsBefore = createUrlSpy.mock.calls.length;

      ctrl.setTracks(getMenuMusicPlaylist(true), true);
      ctrl.setTracks(getMenuMusicPlaylist(false), true);
      resolveCircuitsFetch();
      await new Promise((resolve) => setTimeout(resolve, 0));
      // Evicted in-flight Circuits fetch must NOT allocate an orphaned blob URL
      expect(createUrlSpy.mock.calls.length).toBe(blobsBefore);

      // Re-enable, jump to Track #4 (evicts Track #1), then disable -> pending Track #1 refetch;
      // immediate applyConfig() must NOT double-trigger startPlayback/play()
      ctrl.setTracks(getMenuMusicPlaylist(true), true);
      ctrl.selectTrack(3, true);
      await new Promise((resolve) => setTimeout(resolve, 0));
      const playCallsBeforeDisable = fake.playCalls;
      ctrl.setTracks(getMenuMusicPlaylist(false), true);
      ctrl.applyConfig(true, 40);
      resolveTrack1Refetch();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(ctrl.getTrack().id).toBe('claimed-by-the-void');
      expect(fake.playCalls).toBe(playCallsBeforeDisable + 1);
      ctrl.dispose();

      // User-triggered setTracks fallback clears awaitingGesture bubble listener synchronously
      const listeners = new Map<string, Set<EventListener>>();
      Object.defineProperty(globalThis, 'window', {
        value: {
          addEventListener: (type: string, fn: EventListener) => {
            if (!listeners.has(type)) listeners.set(type, new Set());
            listeners.get(type)!.add(fn);
          },
          removeEventListener: (type: string, fn: EventListener) => {
            listeners.get(type)?.delete(fn);
          },
        },
        configurable: true,
      });

      let gFake!: FakeAudio;
      let blockPlay = true;
      const gCtrl = new MenuMusicController({
        includeExtraTracks: true,
        createAudio: (src) => {
          gFake = new FakeAudio(src);
          gFake.nextPlayBehavior = () => {
            if (blockPlay) {
              const err = new Error('Autoplay blocked');
              err.name = 'NotAllowedError';
              return Promise.reject(err);
            }
            gFake.paused = false;
            return Promise.resolve();
          };
          return gFake;
        },
        preloadBlob: false,
        fadeInMs: 0,
        fadeOutMs: 0,
      });

      gCtrl.selectTrack(2, false);
      gCtrl.applyConfig(true, 40);
      await Promise.resolve();
      await Promise.resolve();
      expect(gCtrl.isAwaitingGesture()).toBe(true);
      expect(listeners.get('click')?.size).toBe(1);

      blockPlay = false;
      const playsBefore = gFake.playCalls;
      gCtrl.setTracks(getMenuMusicPlaylist(false), true);
      expect(listeners.get('click')?.size).toBe(0);
      for (const fn of Array.from(listeners.get('click') || [])) {
        fn({} as Event);
      }
      await Promise.resolve();
      expect(gFake.playCalls).toBe(playsBefore + 1);
      expect(gCtrl.getTrack().id).toBe('claimed-by-the-void');
      expect(gCtrl.isPlaying()).toBe(true);
      gCtrl.dispose();
    } finally {
      globalThis.fetch = origFetch;
      URL.createObjectURL = origCreateObjectURL;
      URL.revokeObjectURL = origRevokeObjectURL;
      Object.defineProperty(globalThis, 'window', { value: origWindow, configurable: true });
    }
  });
});
