import { clampAudioVolume } from './audioCues';

export const UI_CLICK_SOUND_URL = '/assets/audio/ui/tick-feather.wav';

export interface UiClickSoundConfig {
  enabled: boolean;
  volume: number;
}

export interface UiClickPlayOptions {
  force?: boolean;
}

export const UI_CLICK_COOLDOWN_MS = 35;
export const UI_CLICK_MAX_LOAD_RETRIES = 3;
export const UI_CLICK_MAX_GAIN = 0.22;
export const UI_CLICK_PLAYBACK_RATE = 0.68;

export const UI_CLICKABLE_SELECTOR = [
  'button',
  'select',
  'a[href]',
  'input[type="checkbox"]',
  'input[type="radio"]',
  '[role="button"]',
  '[role="tab"]',
  '[role="option"]',
  '[role="radio"]',
  '[role="switch"]',
  '[data-lobby-row]',
  '[data-player-card]',
  '[data-pick-map]',
  '[data-pick-local-map]',
  '[data-opt-toggle]',
  '[data-ban-toggle]',
  '[data-room-allow-spec]',
  '[data-lobby-player-card]',
  '[data-social-player]',
].join(', ');

export const UI_CLICK_SILENT_SELECTOR = '[data-audio-test], [data-ui-click-silent], #audio-cues-btn';

/**
 * Perceptual volume curve calibrated for the CC0 Feather Tick sample (-8.3 dBFS peak / -16 dBFS active RMS)
 * in the Deep Quiet tuning (0.22 max gain, ~-10.3 dB quieter than initial 0.72) so rapid clicks stay subtle
 * beneath menu music and lobby cues.
 */
export function uiClickGainForVolume(rawVolume: number): number {
  const clamped = clampAudioVolume(rawVolume);
  if (clamped <= 0) return 0;
  return Math.pow(clamped / 100, 1.35) * UI_CLICK_MAX_GAIN;
}

function isDisabledControl(el: HTMLElement): boolean {
  if (el.hasAttribute('disabled')) return true;
  if (Boolean((el as HTMLButtonElement).disabled)) return true;
  if (el.getAttribute('aria-disabled') === 'true') return true;
  if (el.classList.contains('is-disabled') || el.classList.contains('cursor-not-allowed')) return true;
  if (el.closest('[aria-disabled="true"], fieldset[disabled]')) return true;
  try {
    if (el.matches(':disabled')) return true;
  } catch {
    // ignore selector mismatch in minimal DOM shims
  }
  return false;
}

/**
 * Resolves the interactive launcher control for a DOM click target, or returns `null`
 * for non-interactive elements, disabled controls, and controls that opt out of click audio.
 */
export function findUiClickTarget(target: EventTarget | null): HTMLElement | null {
  if (!target || typeof target !== 'object') return null;
  let el: Element | null = null;
  if ('closest' in target && typeof (target as Element).closest === 'function') {
    el = target as Element;
  } else if ('parentElement' in target && (target as Node).parentElement) {
    el = (target as Node).parentElement;
  }
  if (!el) return null;

  const clickable = el.closest(UI_CLICKABLE_SELECTOR) as HTMLElement | null;
  if (!clickable) return null;
  if (clickable.closest(UI_CLICK_SILENT_SELECTOR)) return null;
  if (isDisabledControl(clickable)) return null;
  return clickable;
}

export interface UiClickAudioContextLike {
  state: AudioContextState | 'interrupted' | string;
  currentTime: number;
  destination: AudioDestinationNode;
  resume(): Promise<void>;
  decodeAudioData(
    audioData: ArrayBuffer,
    successCallback?: (decodedData: AudioBuffer) => void,
    errorCallback?: (error: unknown) => void
  ): Promise<AudioBuffer> | void;
  createBufferSource(): AudioBufferSourceNode;
  createGain(): GainNode;
}

/** Supports both modern Promise-returning and legacy callback-only `decodeAudioData` (older WebKit). */
function decodeAudioBuffer(
  ctx: UiClickAudioContextLike,
  audioData: ArrayBuffer
): Promise<AudioBuffer | null> {
  return new Promise<AudioBuffer | null>((resolve) => {
    let settled = false;
    const finish = (buf: AudioBuffer | null) => {
      if (settled) return;
      settled = true;
      resolve(buf);
    };
    try {
      const maybePromise = ctx.decodeAudioData(
        audioData,
        (decoded) => finish(decoded ?? null),
        () => finish(null)
      );
      if (maybePromise && typeof maybePromise.then === 'function') {
        maybePromise.then(
          (decoded) => finish(decoded ?? null),
          () => finish(null)
        );
      }
    } catch {
      finish(null);
    }
  });
}

export interface UiClickSoundPlayerDeps {
  createAudioContext?: () => UiClickAudioContextLike | null;
  fetchBuffer?: (url: string) => Promise<ArrayBuffer | null>;
  now?: () => number;
}

function defaultCreateAudioContext(): UiClickAudioContextLike | null {
  if (typeof window === 'undefined') return null;
  const Ctor =
    window.AudioContext ||
    (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (typeof Ctor !== 'function') return null;
  try {
    return new Ctor();
  } catch {
    return null;
  }
}

function isHeadlessDomEnv(): boolean {
  return typeof navigator !== 'undefined' && /jsdom|happy-?dom/i.test(navigator.userAgent || '');
}

async function defaultFetchBuffer(url: string): Promise<ArrayBuffer | null> {
  if (typeof fetch !== 'function' || isHeadlessDomEnv()) return null;
  try {
    const resp = await fetch(url);
    if (!resp.ok) return null;
    return await resp.arrayBuffer();
  } catch {
    return null;
  }
}

export class UiClickSoundPlayer {
  private audioCtx: UiClickAudioContextLike | null = null;
  private rawBytes: ArrayBuffer | null = null;
  private rawInFlight: Promise<ArrayBuffer | null> | null = null;
  private fetchFailures = 0;
  private decodedByCtx = new WeakMap<object, AudioBuffer>();
  private decodeInFlight = new WeakMap<object, Promise<AudioBuffer | null>>();
  private decodeFailuresByCtx = new WeakMap<object, number>();
  private lastPlayedAt = -Infinity;

  private readonly createAudioContext: () => UiClickAudioContextLike | null;
  private readonly fetchBuffer: (url: string) => Promise<ArrayBuffer | null>;
  private readonly now: () => number;

  constructor(deps: UiClickSoundPlayerDeps = {}) {
    this.createAudioContext = deps.createAudioContext ?? defaultCreateAudioContext;
    this.fetchBuffer = deps.fetchBuffer ?? defaultFetchBuffer;
    this.now = deps.now ?? (() => Date.now());
  }

  /** Pre-fetches the Feather Tick WAV (and decodes it if an AudioContext is already open). */
  preload(): void {
    const ctx = this.audioCtx && this.audioCtx.state !== 'closed' ? this.audioCtx : null;
    if (ctx) {
      void this.ensureDecoded(ctx);
    } else {
      void this.fetchRawBytes();
    }
  }

  /** Lazily initializes, resumes the AudioContext, and pre-decodes the Feather Tick WAV on early gestures. */
  unlock(): void {
    const ctx = this.ensureContext();
    if (!ctx) return;
    if (ctx.state === 'running' && this.decodedByCtx.has(ctx)) return;
    if (ctx.state !== 'running') {
      void ctx.resume().catch(() => {});
    }
    if (!this.decodedByCtx.has(ctx)) {
      void this.ensureDecoded(ctx);
    }
  }

  resetCooldown(): void {
    this.lastPlayedAt = -Infinity;
  }

  /** Plays the Feather Tick click sound when enabled and volume > 0. */
  play(cfg: UiClickSoundConfig, opts: UiClickPlayOptions = {}): boolean {
    const force = Boolean(opts.force);
    const nowMs = this.now();

    if (!force && !cfg.enabled) return false;
    const gainValue = uiClickGainForVolume(cfg.volume);
    if (gainValue <= 0) return false;

    if (!force && nowMs - this.lastPlayedAt < UI_CLICK_COOLDOWN_MS) {
      return false;
    }

    const ctx = this.ensureContext();
    if (!ctx) return false;

    try {
      const cachedBuffer = this.decodedByCtx.get(ctx) ?? null;
      if (ctx.state === 'running' && cachedBuffer) {
        if (!force) this.lastPlayedAt = nowMs;
        this.scheduleBuffer(ctx, cachedBuffer, gainValue);
        return true;
      }

      // Resume and/or finish decoding, then play only while the click is still fresh.
      const maxWaitMs = force ? 1000 : 220;
      const resumePromise = ctx.state === 'running' ? Promise.resolve() : ctx.resume().catch(() => {});
      void Promise.all([resumePromise, this.ensureDecoded(ctx)])
        .then(([, buffer]) => {
          if (!buffer || ctx.state !== 'running') return;
          const nowAfterReady = this.now();
          const elapsed = nowAfterReady - nowMs;
          if (elapsed < 0 || elapsed >= maxWaitMs) return;
          if (!force) {
            if (nowAfterReady - this.lastPlayedAt < UI_CLICK_COOLDOWN_MS) return;
            this.lastPlayedAt = nowAfterReady;
          }
          this.scheduleBuffer(ctx, buffer, gainValue);
        })
        .catch(() => {});
      return false;
    } catch {
      return false;
    }
  }

  private ensureContext(): UiClickAudioContextLike | null {
    if (this.audioCtx && this.audioCtx.state === 'closed') {
      this.audioCtx = null;
    }
    if (!this.audioCtx) {
      this.audioCtx = this.createAudioContext();
    }
    return this.audioCtx;
  }

  private fetchRawBytes(): Promise<ArrayBuffer | null> {
    if (this.rawBytes) return Promise.resolve(this.rawBytes);
    if (this.rawInFlight) return this.rawInFlight;
    if (this.fetchFailures >= UI_CLICK_MAX_LOAD_RETRIES) return Promise.resolve(null);

    const req = Promise.resolve()
      .then(() => this.fetchBuffer(UI_CLICK_SOUND_URL))
      .then((buf) => {
        this.rawInFlight = null;
        if (buf && buf.byteLength > 0) {
          this.rawBytes = buf;
          this.fetchFailures = 0;
          return buf;
        }
        this.fetchFailures += 1;
        return null;
      })
      .catch(() => {
        this.rawInFlight = null;
        this.fetchFailures += 1;
        return null;
      });
    this.rawInFlight = req;
    return req;
  }

  private ensureDecoded(ctx: UiClickAudioContextLike): Promise<AudioBuffer | null> {
    const existing = this.decodedByCtx.get(ctx);
    if (existing) return Promise.resolve(existing);

    const pending = this.decodeInFlight.get(ctx);
    if (pending) return pending;

    if ((this.decodeFailuresByCtx.get(ctx) ?? 0) >= UI_CLICK_MAX_LOAD_RETRIES) {
      return Promise.resolve(null);
    }

    const req = this.fetchRawBytes()
      .then((raw) => {
        if (!raw || ctx.state === 'closed') return null;
        // Copy cached ArrayBuffer because decodeAudioData detaches its input buffer.
        return decodeAudioBuffer(ctx, raw.slice(0));
      })
      .then((decoded) => {
        this.decodeInFlight.delete(ctx);
        if (decoded) {
          this.decodedByCtx.set(ctx, decoded);
          this.decodeFailuresByCtx.delete(ctx);
          return decoded;
        }
        if (this.rawBytes && ctx.state !== 'closed') {
          this.decodeFailuresByCtx.set(ctx, (this.decodeFailuresByCtx.get(ctx) ?? 0) + 1);
        }
        return null;
      })
      .catch(() => {
        this.decodeInFlight.delete(ctx);
        if (this.rawBytes && ctx.state !== 'closed') {
          this.decodeFailuresByCtx.set(ctx, (this.decodeFailuresByCtx.get(ctx) ?? 0) + 1);
        }
        return null;
      });

    this.decodeInFlight.set(ctx, req);
    return req;
  }

  private scheduleBuffer(ctx: UiClickAudioContextLike, buffer: AudioBuffer, gainValue: number): void {
    const src = ctx.createBufferSource();
    src.buffer = buffer;
    if (src.playbackRate) {
      if (typeof src.playbackRate.setValueAtTime === 'function') {
        src.playbackRate.setValueAtTime(UI_CLICK_PLAYBACK_RATE, ctx.currentTime);
      } else {
        src.playbackRate.value = UI_CLICK_PLAYBACK_RATE;
      }
    }

    const gain = ctx.createGain();
    gain.gain.setValueAtTime(Math.max(0.0001, gainValue), ctx.currentTime);

    src.connect(gain);
    gain.connect(ctx.destination);
    src.onended = () => {
      try {
        src.disconnect?.();
        gain.disconnect?.();
      } catch {
        // ignore
      }
    };
    src.start(0);
  }
}
