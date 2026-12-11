export interface MenuMusicTrack {
  id: string;
  title: string;
  src: string;
  durationSec: number;
  optional?: boolean;
  artist?: string;
  license?: string;
  licenseUrl?: string;
  sourceLabel?: string;
  sourceUrl?: string;
}

export const MENU_MUSIC_PLAYLIST: readonly MenuMusicTrack[] = [
  {
    id: 'claimed-by-the-void',
    title: 'Claimed by the Void',
    src: '/assets/audio/claimed-by-the-void.mp3',
    durationSec: 195,
    artist: 'vitalezzz',
    license: 'CC0 1.0',
    licenseUrl: 'https://creativecommons.org/publicdomain/zero/1.0/',
    sourceLabel: 'OpenGameArt',
    sourceUrl: 'https://opengameart.org/content/claimed-by-the-void',
  },
  {
    id: 'target-position',
    title: 'Target Position',
    src: '/assets/audio/target-position.mp3',
    durationSec: 90,
    artist: 'Alexandr Zhelanov',
    license: 'CC BY 3.0',
    licenseUrl: 'https://creativecommons.org/licenses/by/3.0/',
    sourceLabel: 'OpenGameArt',
    sourceUrl: 'https://opengameart.org/content/target-position',
  },
  {
    id: 'circuits',
    title: 'Circuits',
    src: '/assets/audio/circuits.mp3',
    durationSec: 350,
    optional: true,
    artist: 'Alexander Nakarada',
    license: 'CC BY 4.0',
    licenseUrl: 'https://creativecommons.org/licenses/by/4.0/',
    sourceLabel: 'creatorchords.com',
    sourceUrl: 'https://creatorchords.com/music/circuits/',
  },
  {
    id: 'anemo',
    title: 'Anemo',
    src: '/assets/audio/anemo.mp3',
    durationSec: 278,
    optional: true,
    artist: 'Alexander Nakarada',
    license: 'CC BY 4.0',
    licenseUrl: 'https://creativecommons.org/licenses/by/4.0/',
    sourceLabel: 'creatorchords.com',
    sourceUrl: 'https://creatorchords.com/music/anemo/',
  },
];

export const MENU_MUSIC_CORE_PLAYLIST: readonly MenuMusicTrack[] = MENU_MUSIC_PLAYLIST.filter((t) => !t.optional);
export const MENU_MUSIC_EXTRA_TRACKS: readonly MenuMusicTrack[] = MENU_MUSIC_PLAYLIST.filter((t) => Boolean(t.optional));

export function getMenuMusicPlaylist(includeExtra: boolean): readonly MenuMusicTrack[] {
  return includeExtra ? MENU_MUSIC_PLAYLIST : MENU_MUSIC_CORE_PLAYLIST;
}

export const MENU_MUSIC_TRACK: MenuMusicTrack = MENU_MUSIC_PLAYLIST[0];

export const DEFAULT_MENU_MUSIC_VOLUME = 35;

/**
 * Global output gain multiplier so hot-mastered launcher soundtrack files play
 * at 50% of raw curve loudness across all slider positions.
 */
export const MENU_MUSIC_GAIN_SCALE = 0.5;

export function clampMenuMusicVolume(raw: number): number {
  if (!Number.isFinite(raw)) return DEFAULT_MENU_MUSIC_VOLUME;
  return Math.max(0, Math.min(100, Math.round(raw)));
}

/**
 * Perceptual volume curve scaled by `MENU_MUSIC_GAIN_SCALE` (50%) so slider
 * settings sit comfortably as ambient menu music without playing too loud.
 */
export function menuMusicGainForPercent(percent: number): number {
  const clamped = clampMenuMusicVolume(percent);
  if (clamped <= 0) return 0;
  return Math.min(1, Math.max(0, Math.pow(clamped / 100, 1.45) * MENU_MUSIC_GAIN_SCALE));
}

export interface MenuMusicAudioLike {
  src: string;
  loop: boolean;
  preload: string;
  volume: number;
  currentTime?: number;
  readonly paused: boolean;
  play(): Promise<void> | void;
  pause(): void;
  load?: () => void;
  addEventListener?: (type: string, listener: () => void) => void;
  removeEventListener?: (type: string, listener: () => void) => void;
}

export interface MenuMusicControllerOptions {
  track?: MenuMusicTrack;
  tracks?: readonly MenuMusicTrack[];
  includeExtraTracks?: boolean;
  createAudio?: (src: string) => MenuMusicAudioLike | null;
  preloadBlob?: boolean;
  fadeInMs?: number;
  fadeOutMs?: number;
  onStateChange?: () => void;
}

function isHeadlessDomEnv(): boolean {
  return typeof navigator !== 'undefined' && /jsdom|happy-?dom/i.test(navigator.userAgent || '');
}

function needsBlobPreloadForScheme(): boolean {
  if (typeof location === 'undefined') return false;
  const proto = String(location.protocol || '').toLowerCase();
  const host = String(location.hostname || '').toLowerCase();
  return proto === 'tauri:' || proto === 'asset:' || host === 'tauri.localhost';
}

function defaultCreateAudio(src: string): MenuMusicAudioLike | null {
  if (typeof Audio === 'undefined' || isHeadlessDomEnv()) return null;
  try {
    const audio = new Audio(src);
    audio.loop = false;
    audio.preload = 'auto';
    audio.volume = 0;
    return audio;
  } catch {
    return null;
  }
}

function isAutoplayBlockedError(err: unknown): boolean {
  if (!err) return true;
  const name = typeof err === 'object' && 'name' in err ? String((err as { name?: unknown }).name || '') : '';
  if (name === 'NotSupportedError') return false;
  if (name === 'NotAllowedError') return true;
  const msg = String(err).toLowerCase();
  if (msg.includes('notsupported') || msg.includes('no supported source')) return false;
  return msg.includes('notallowed') || msg.includes('gesture') || msg.includes('interact') || msg.includes('autoplay');
}

/**
 * Manages looping main-menu music playlist playback with smooth fades,
 * per-track `blob:` preloading for custom-scheme WebViews (e.g. Tauri
 * `tauri://localhost` without HTTP Range), single-element track switching so
 * WebKit preserves autoplay unlock across `ended` transitions, bubble-phase
 * autoplay-gesture unlock, automatic pausing while VERA20k runs or the
 * launcher is hidden, and brief ducking whenever lobby cues chime.
 */
export class MenuMusicController {
  private tracks: readonly MenuMusicTrack[];
  private readonly createAudioFn: (src: string) => MenuMusicAudioLike | null;
  private readonly useBlobPreload: boolean;
  private readonly fadeInMs: number;
  private readonly fadeOutMs: number;
  private readonly onStateChange?: () => void;

  private trackIndex = 0;
  private audio: MenuMusicAudioLike | null = null;
  private loadedLogicalSrc: string | null = null;
  private pendingLoadLogicalSrc: string | null = null;
  private readonly blobUrls = new Map<string, string>();
  private readonly blobPreloadPromises = new Map<string, Promise<string>>();
  private enabled = false;
  private volumePercent = DEFAULT_MENU_MUSIC_VOLUME;
  private readonly pauseReasons = new Set<string>();
  private awaitingGesture = false;
  private gestureWired = false;
  private fadingOut = false;
  private ducked = false;
  private duckTimer: ReturnType<typeof setTimeout> | null = null;
  private fadeTimer: ReturnType<typeof setInterval> | null = null;
  private seq = 0;
  private disposed = false;

  constructor(opts: MenuMusicControllerOptions = {}) {
    if (opts.tracks && opts.tracks.length > 0) {
      this.tracks = opts.tracks;
    } else if (opts.track) {
      this.tracks = [opts.track];
    } else {
      this.tracks = getMenuMusicPlaylist(Boolean(opts.includeExtraTracks));
    }
    this.createAudioFn = opts.createAudio || defaultCreateAudio;
    this.useBlobPreload =
      opts.preloadBlob ??
      (!opts.createAudio &&
        !isHeadlessDomEnv() &&
        needsBlobPreloadForScheme() &&
        typeof fetch === 'function' &&
        typeof URL !== 'undefined' &&
        typeof URL.createObjectURL === 'function');
    this.fadeInMs = opts.fadeInMs ?? 600;
    this.fadeOutMs = opts.fadeOutMs ?? 320;
    this.onStateChange = opts.onStateChange;
  }

  getTrack(): MenuMusicTrack {
    return this.tracks[this.trackIndex];
  }

  getTracks(): readonly MenuMusicTrack[] {
    return this.tracks;
  }

  getTrackIndex(): number {
    return this.trackIndex;
  }

  /**
   * Replaces the active playlist (e.g. toggling optional bonus tracks on/off).
   * Preserves the currently playing track seamlessly when it remains in the new
   * list; otherwise switches cleanly back to track #1 and evicts removed blobs.
   */
  setTracks(nextTracks: readonly MenuMusicTrack[], fromUserGesture = false): MenuMusicTrack {
    if (this.disposed || nextTracks.length === 0) return this.getTrack();
    const sameList =
      nextTracks.length === this.tracks.length &&
      nextTracks.every((t, i) => t.id === this.tracks[i].id && t.src === this.tracks[i].src);
    if (sameList) return this.getTrack();

    const current = this.getTrack();
    const preservedIdx = nextTracks.findIndex((t) => t.id === current.id && t.src === current.src);
    this.tracks = nextTracks;

    if (preservedIdx >= 0) {
      this.trackIndex = preservedIdx;
      if (this.audio) {
        this.audio.loop = this.tracks.length <= 1;
      }
      if (this.isPlaying()) {
        this.preloadNextTrack();
      } else {
        this.evictUnusedBlobs();
      }
      this.onStateChange?.();
      return this.getTrack();
    }

    this.trackIndex = 0;
    this.clearDuck();
    this.pendingLoadLogicalSrc = null;
    this.loadedLogicalSrc = null;
    if (this.audio) {
      try {
        this.audio.pause();
        this.audio.volume = 0;
      } catch {
        // ignore
      }
    }
    this.evictUnusedBlobs();

    if (this.shouldPlay()) {
      if (fromUserGesture) {
        this.clearGestureUnlock();
      }
      this.startPlayback(true);
    } else {
      this.seq++;
      this.fadingOut = false;
      this.cancelFade();
    }
    this.onStateChange?.();
    return this.getTrack();
  }

  nextTrack(fromUserGesture = true): MenuMusicTrack {
    return this.selectTrack((this.trackIndex + 1) % this.tracks.length, fromUserGesture);
  }

  selectTrack(index: number, fromUserGesture = true): MenuMusicTrack {
    const len = this.tracks.length;
    const safeIndex = Number.isFinite(index) ? Math.trunc(index) : 0;
    const normalized = ((safeIndex % len) + len) % len;
    if (this.disposed) return this.tracks[this.trackIndex];
    const changed = normalized !== this.trackIndex;
    const wasDucked = this.ducked;
    this.trackIndex = normalized;
    this.clearDuck();

    if (!this.shouldPlay()) {
      if (changed) {
        this.seq++;
        this.fadingOut = false;
        this.cancelFade();
        this.pendingLoadLogicalSrc = null;
        this.loadedLogicalSrc = null;
        if (this.audio) {
          try {
            this.audio.pause();
            this.audio.volume = 0;
          } catch {
            // ignore
          }
        }
      }
      this.onStateChange?.();
      return this.tracks[this.trackIndex];
    }

    if (changed || !this.audio || this.audio.paused || this.fadingOut) {
      if (fromUserGesture) {
        this.clearGestureUnlock();
      }
      this.startPlayback(changed);
    } else if (wasDucked) {
      this.rampVolumeTo(this.targetGain(), Math.min(350, this.fadeInMs));
    }
    this.onStateChange?.();
    return this.tracks[this.trackIndex];
  }

  applyConfig(enabled: boolean, volumePercent: number): void {
    if (this.disposed) return;
    const clampedVol = clampMenuMusicVolume(volumePercent);
    const volChanged = clampedVol !== this.volumePercent;
    const prevShouldPlay = this.shouldPlay();
    this.enabled = Boolean(enabled);
    this.volumePercent = clampedVol;
    const nextShouldPlay = this.shouldPlay();

    if (volChanged) {
      this.clearDuck();
    }

    if (!nextShouldPlay) {
      this.pendingLoadLogicalSrc = null;
      this.cancelPendingBlobPreloads();
      this.evictUnusedBlobs();
      this.clearGestureUnlock();
      this.clearDuck();
      if (prevShouldPlay || (this.audio && !this.audio.paused && !this.fadingOut)) {
        this.fadeOutAndPause();
      } else if (!this.fadingOut) {
        this.cancelFade();
        if (this.audio) this.audio.volume = 0;
      }
      return;
    }

    const currentSrc = this.getTrack().src;
    if (prevShouldPlay && !this.fadingOut && this.pendingLoadLogicalSrc === currentSrc) {
      return;
    }
    const needsTrackReload = this.loadedLogicalSrc !== currentSrc;
    if (!prevShouldPlay || this.fadingOut || !this.audio || this.audio.paused || needsTrackReload) {
      this.startPlayback(needsTrackReload);
    } else if (volChanged) {
      // Already playing and user adjusted the volume slider: apply immediately
      this.cancelFade();
      this.audio.volume = this.targetGain();
    }
  }

  setPaused(reason: string, paused: boolean): void {
    if (this.disposed) return;
    const had = this.pauseReasons.has(reason);
    if (paused === had) return;
    const prevShouldPlay = this.shouldPlay();
    if (paused) {
      this.pauseReasons.add(reason);
    } else {
      this.pauseReasons.delete(reason);
    }
    const nextShouldPlay = this.shouldPlay();
    if (prevShouldPlay && !nextShouldPlay) {
      this.pendingLoadLogicalSrc = null;
      this.cancelPendingBlobPreloads();
      this.evictUnusedBlobs();
      this.clearGestureUnlock();
      this.clearDuck();
      this.fadeOutAndPause();
    } else if (!prevShouldPlay && nextShouldPlay) {
      const needsTrackReload = this.loadedLogicalSrc !== this.getTrack().src;
      this.startPlayback(needsTrackReload);
    }
  }

  isPausedBy(reason: string): boolean {
    return this.pauseReasons.has(reason);
  }

  shouldPlay(): boolean {
    return this.enabled && this.volumePercent > 0 && this.pauseReasons.size === 0;
  }

  isPlaying(): boolean {
    return Boolean(this.audio && !this.audio.paused && !this.fadingOut && this.shouldPlay());
  }

  isAwaitingGesture(): boolean {
    return this.awaitingGesture && this.shouldPlay();
  }

  /**
   * Explicitly starts playback inside a user gesture (e.g. clicking the header
   * music button while awaiting autoplay unlock) without muting.
   */
  unlockFromUserGesture(): boolean {
    if (this.disposed || !this.shouldPlay()) return false;
    this.clearGestureUnlock();
    const needsTrackReload = this.loadedLogicalSrc !== this.getTrack().src;
    this.startPlayback(needsTrackReload);
    return true;
  }

  getEffectiveVolume(): number {
    return this.audio ? this.audio.volume : 0;
  }

  /**
   * Briefly lowers menu music while a lobby alert cue chimes, then smoothly
   * restores it.
   */
  duck(durationMs = 1400): void {
    if (this.disposed || !this.isPlaying() || !this.audio) return;
    this.ducked = true;
    this.rampVolumeTo(this.targetGain(), Math.min(120, this.fadeOutMs));
    if (this.duckTimer !== null) clearTimeout(this.duckTimer);
    this.duckTimer = setTimeout(() => {
      this.duckTimer = null;
      this.ducked = false;
      if (!this.disposed && this.isPlaying() && this.audio) {
        this.rampVolumeTo(this.targetGain(), Math.min(350, this.fadeInMs));
      }
    }, Math.max(200, durationMs));
  }

  dispose(): void {
    this.disposed = true;
    this.seq++;
    this.fadingOut = false;
    this.pendingLoadLogicalSrc = null;
    this.cancelFade();
    this.clearGestureUnlock();
    this.clearDuck();
    if (this.audio) {
      try {
        this.audio.removeEventListener?.('ended', this.handleTrackEnded);
        this.audio.pause();
        this.audio.volume = 0;
      } catch {
        // ignore
      }
    }
    if (typeof URL !== 'undefined' && typeof URL.revokeObjectURL === 'function') {
      for (const url of this.blobUrls.values()) {
        try {
          URL.revokeObjectURL(url);
        } catch {
          // ignore
        }
      }
    }
    this.blobUrls.clear();
    this.blobPreloadPromises.clear();
  }

  private clearDuck(): void {
    this.ducked = false;
    if (this.duckTimer !== null) {
      clearTimeout(this.duckTimer);
      this.duckTimer = null;
    }
  }

  private targetGain(): number {
    const base = menuMusicGainForPercent(this.volumePercent);
    return this.ducked ? base * 0.28 : base;
  }

  private resolvePlaybackSrc(logicalSrc: string): Promise<string> {
    if (!this.useBlobPreload) return Promise.resolve(logicalSrc);
    const cached = this.blobUrls.get(logicalSrc);
    if (cached) return Promise.resolve(cached);
    const pending = this.blobPreloadPromises.get(logicalSrc);
    if (pending) return pending;
    const p = fetch(logicalSrc)
      .then((resp) => {
        if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
        return resp.blob();
      })
      .then((blob) => {
        if (this.disposed || this.blobPreloadPromises.get(logicalSrc) !== p) return logicalSrc;
        const typedBlob =
          blob.type && blob.type !== 'application/octet-stream'
            ? blob
            : new Blob([blob], { type: 'audio/mpeg' });
        const url = URL.createObjectURL(typedBlob);
        this.blobUrls.set(logicalSrc, url);
        return url;
      })
      .catch(() => {
        if (this.blobPreloadPromises.get(logicalSrc) === p) {
          this.blobPreloadPromises.delete(logicalSrc);
        }
        return logicalSrc;
      });
    this.blobPreloadPromises.set(logicalSrc, p);
    return p;
  }

  private cancelPendingBlobPreloads(): void {
    if (!this.useBlobPreload || this.disposed) return;
    for (const logicalSrc of Array.from(this.blobPreloadPromises.keys())) {
      if (!this.blobUrls.has(logicalSrc)) {
        this.blobPreloadPromises.delete(logicalSrc);
      }
    }
  }

  private evictUnusedBlobs(): void {
    if (!this.useBlobPreload || this.disposed) return;
    if (this.blobUrls.size === 0 && this.blobPreloadPromises.size === 0) return;
    const keep = new Set<string>();
    const cur = this.tracks[this.trackIndex];
    const next = this.tracks.length > 1 ? this.tracks[(this.trackIndex + 1) % this.tracks.length] : null;
    if (cur) keep.add(cur.src);
    if (next) keep.add(next.src);
    if (this.loadedLogicalSrc) keep.add(this.loadedLogicalSrc);
    if (this.pendingLoadLogicalSrc) keep.add(this.pendingLoadLogicalSrc);

    for (const logicalSrc of Array.from(this.blobPreloadPromises.keys())) {
      if (!keep.has(logicalSrc)) {
        this.blobPreloadPromises.delete(logicalSrc);
      }
    }

    for (const [logicalSrc, blobUrl] of Array.from(this.blobUrls.entries())) {
      if (keep.has(logicalSrc)) continue;
      this.blobUrls.delete(logicalSrc);
      this.blobPreloadPromises.delete(logicalSrc);
      if (typeof URL !== 'undefined' && typeof URL.revokeObjectURL === 'function') {
        try {
          URL.revokeObjectURL(blobUrl);
        } catch {
          // ignore
        }
      }
    }
  }

  private preloadNextTrack(): void {
    if (!this.useBlobPreload || this.disposed) return;
    this.evictUnusedBlobs();
    if (this.tracks.length <= 1) return;
    const nextTrack = this.tracks[(this.trackIndex + 1) % this.tracks.length];
    if (nextTrack && !this.blobUrls.has(nextTrack.src)) {
      void this.resolvePlaybackSrc(nextTrack.src);
    }
  }

  private ensureAudio(resolvedSrc: string, logicalSrc: string, forceReload: boolean): MenuMusicAudioLike | null {
    const shouldLoopSingle = this.tracks.length <= 1;
    if (!this.audio) {
      const el = this.createAudioFn(resolvedSrc);
      if (!el) return null;
      el.loop = shouldLoopSingle;
      el.preload = 'auto';
      el.volume = 0;
      el.addEventListener?.('ended', this.handleTrackEnded);
      this.audio = el;
      this.loadedLogicalSrc = logicalSrc;
      return el;
    }

    this.audio.loop = shouldLoopSingle;
    if (forceReload || this.loadedLogicalSrc !== logicalSrc) {
      try {
        this.audio.pause();
      } catch {
        // ignore
      }
      this.audio.src = resolvedSrc;
      if (typeof this.audio.currentTime === 'number') {
        try {
          this.audio.currentTime = 0;
        } catch {
          // ignore
        }
      }
      try {
        this.audio.load?.();
      } catch {
        // ignore
      }
      this.loadedLogicalSrc = logicalSrc;
    }
    return this.audio;
  }

  private startPlayback(forceSwitch = false): void {
    if (!this.shouldPlay()) return;
    this.fadingOut = false;
    this.cancelFade();
    const mySeq = ++this.seq;
    const track = this.getTrack();
    const cachedBlob = this.blobUrls.get(track.src);

    // Preload into a blob: URL before play on custom schemes (e.g. tauri://localhost
    // where HTTP Range requests are unavailable). Pause any prior track immediately
    // on track switch so it cannot fire a stale `ended` event during the async load.
    if (this.useBlobPreload && !cachedBlob) {
      this.pendingLoadLogicalSrc = track.src;
      if (forceSwitch && this.audio && this.loadedLogicalSrc !== track.src) {
        this.loadedLogicalSrc = null;
        try {
          this.audio.pause();
          this.audio.volume = 0;
        } catch {
          // ignore
        }
      }
      this.evictUnusedBlobs();
      void this.resolvePlaybackSrc(track.src).then((resolvedSrc) => {
        if (this.pendingLoadLogicalSrc === track.src && mySeq === this.seq) {
          this.pendingLoadLogicalSrc = null;
        }
        if (this.disposed || mySeq !== this.seq || !this.shouldPlay()) return;
        this.beginPlayOnAudio(resolvedSrc, track.src, mySeq, forceSwitch);
      });
      return;
    }

    this.pendingLoadLogicalSrc = null;
    const src = cachedBlob || track.src;
    this.beginPlayOnAudio(src, track.src, mySeq, forceSwitch);
  }

  private beginPlayOnAudio(resolvedSrc: string, logicalSrc: string, mySeq: number, forceSwitch: boolean): void {
    const audio = this.ensureAudio(resolvedSrc, logicalSrc, forceSwitch);
    if (!audio) return;

    // Preserve current volume when resuming mid-fade-out on the same track; reset to 0 on track switch or paused start
    if (audio.paused || forceSwitch) {
      audio.volume = this.fadeInMs > 0 ? 0 : this.targetGain();
    }

    let res: Promise<void> | void;
    try {
      res = audio.play();
    } catch (err) {
      if (isAutoplayBlockedError(err)) {
        this.markAwaitingGesture();
      }
      return;
    }

    if (res && typeof (res as Promise<void>).then === 'function') {
      void (res as Promise<void>)
        .then(() => {
          if (this.disposed) {
            this.cancelFade();
            try {
              audio.pause();
              audio.volume = 0;
            } catch {
              // ignore
            }
            return;
          }
          if (!this.shouldPlay()) {
            // If fadeOutAndPause() is already ramping volume down, let it finish smoothly
            if (!this.fadingOut) {
              this.cancelFade();
              try {
                audio.pause();
                audio.volume = 0;
              } catch {
                // ignore
              }
            }
            return;
          }
          if (mySeq !== this.seq) return;
          this.clearGestureUnlock();
          this.rampVolumeTo(this.targetGain(), this.fadeInMs);
          this.preloadNextTrack();
          this.onStateChange?.();
        })
        .catch((err) => {
          if (this.disposed || mySeq !== this.seq || !this.shouldPlay()) return;
          if (isAutoplayBlockedError(err)) {
            this.markAwaitingGesture();
          }
        });
    } else {
      this.clearGestureUnlock();
      this.rampVolumeTo(this.targetGain(), this.fadeInMs);
      this.preloadNextTrack();
      this.onStateChange?.();
    }
  }

  private readonly handleTrackEnded = (): void => {
    if (this.disposed || this.tracks.length <= 1 || !this.shouldPlay() || this.fadingOut) return;
    if (this.loadedLogicalSrc !== this.getTrack().src) return;
    this.trackIndex = (this.trackIndex + 1) % this.tracks.length;
    this.clearDuck();
    this.startPlayback(true);
    this.onStateChange?.();
  };

  private fadeOutAndPause(): void {
    const audio = this.audio;
    if (!audio) return;
    if (this.fadingOut) return;
    const mySeq = ++this.seq;
    if (audio.paused || this.fadeOutMs <= 0) {
      this.fadingOut = false;
      this.cancelFade();
      audio.volume = 0;
      try {
        audio.pause();
      } catch {
        // ignore
      }
      this.onStateChange?.();
      return;
    }
    this.fadingOut = true;
    this.rampVolumeTo(0, this.fadeOutMs, () => {
      this.fadingOut = false;
      if (this.disposed || mySeq !== this.seq) return;
      if (!this.shouldPlay()) {
        try {
          audio.pause();
        } catch {
          // ignore
        }
        this.onStateChange?.();
      }
    });
  }

  private rampVolumeTo(target: number, durationMs: number, onDone?: () => void): void {
    this.cancelFade();
    const audio = this.audio;
    if (!audio) {
      onDone?.();
      return;
    }
    const clampedTarget = Math.min(1, Math.max(0, target));
    if (durationMs <= 0 || Math.abs(audio.volume - clampedTarget) < 0.005) {
      audio.volume = clampedTarget;
      onDone?.();
      return;
    }
    const startVol = audio.volume;
    const startMs = Date.now();
    const stepMs = 30;
    this.fadeTimer = setInterval(() => {
      if (this.disposed || !this.audio) {
        this.cancelFade();
        return;
      }
      const progress = Math.min(1, (Date.now() - startMs) / durationMs);
      const nextVol = startVol + (clampedTarget - startVol) * progress;
      this.audio.volume = Math.min(1, Math.max(0, nextVol));
      if (progress >= 1) {
        this.cancelFade();
        onDone?.();
      }
    }, stepMs);
  }

  private cancelFade(): void {
    if (this.fadeTimer !== null) {
      clearInterval(this.fadeTimer);
      this.fadeTimer = null;
    }
  }

  private readonly handleGestureUnlock = (): void => {
    this.clearGestureUnlock();
    if (!this.disposed && this.shouldPlay()) {
      const needsTrackReload = this.loadedLogicalSrc !== this.getTrack().src;
      this.startPlayback(needsTrackReload);
    }
  };

  private markAwaitingGesture(): void {
    this.awaitingGesture = true;
    if (!this.gestureWired && typeof window !== 'undefined') {
      this.gestureWired = true;
      // Bubble-phase click/keydown so explicit mute controls run first and nav clicks are never dropped mid-press
      window.addEventListener('click', this.handleGestureUnlock);
      window.addEventListener('keydown', this.handleGestureUnlock);
    }
    this.onStateChange?.();
  }

  private clearGestureUnlock(): void {
    this.awaitingGesture = false;
    if (this.gestureWired && typeof window !== 'undefined') {
      this.gestureWired = false;
      window.removeEventListener('click', this.handleGestureUnlock);
      window.removeEventListener('keydown', this.handleGestureUnlock);
    }
  }
}
