import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import type { HdMapPreview, LocalMapEntry } from '../backend/tauriBridge';
import { AUDIO_CUE_ORDER, AUDIO_CUE_SPECS, LOOKAHEAD_SEC, LobbyAudioCueManager, MASTER_GAIN_SCALE, clampAudioVolume, computeToneEnvelope, isWhisperOrMention, type AudioContextLike } from '../features/audioCues';
import { installCustomSelects } from '../features/customSelect';
import {
  assertNoDuplicateIds, flushAsync, indexHtml, mockEarthCtrl, mocks, mountFreshDom, repoRoot, resetLauncherState,
  type LauncherTestApp,
} from './helpers/launcherHarness';

vi.mock('../backend/tauriBridge', async () => (await import('./helpers/launcherHarness')).mocks);
vi.mock('../earth/spinningEarth', async () => {
  const { mockEarthCtrl } = await import('./helpers/launcherHarness');
  return { initSpinningEarth: vi.fn(() => mockEarthCtrl) };
});

let app: LauncherTestApp;
let initialModuleLang = '';

beforeAll(async () => {
  (window as unknown as { __VERA_DISABLE_AUTOBOOT__?: boolean }).__VERA_DISABLE_AUTOBOOT__ = true;
  mountFreshDom();
  const mod = await import('../main');
  app = mod.__test;
  initialModuleLang = app.state.lang;
});

beforeEach(() => {
  resetLauncherState(app);
});

afterEach(() => {
  app.stopTelemetryPoll();
});

describe('Chrome, Audio Cues, Localization, Branding & Startup Reveal', () => {
  it('replaces native OS select popups with the custom Orbital Glass dropdown portal across selects and action menus', () => {
    installCustomSelects();
    app.setTopSection('skirmish', 'skirmish');
    const startSel = document.querySelector<HTMLSelectElement>('#main-stage [data-sk-start]')!;
    expect(startSel).not.toBeNull();

    // Left mousedown intercepts native OS menu and opens #vera-select-menu
    const md = new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true });
    startSel.dispatchEvent(md);
    expect(md.defaultPrevented).toBe(true);

    const menu = document.getElementById('vera-select-menu')!;
    expect(menu).not.toBeNull();
    expect(menu.classList.contains('hidden')).toBe(false);
    expect(startSel.getAttribute('data-dropdown-open')).toBe('true');

    const opts = Array.from(menu.querySelectorAll<HTMLButtonElement>('[data-select-opt-idx]'));
    expect(opts.length).toBeGreaterThanOrEqual(3);
    const opt2 = opts.find((b) => b.textContent?.includes('#2'))!;
    expect(opt2).not.toBeNull();

    // Clicking an option updates seat start, fires change, and closes menu
    opt2.click();
    expect(menu.classList.contains('hidden')).toBe(true);
    const seatId = startSel.dataset.skStart!;
    const updatedSeat = app.state.skirmish.seats.find((s) => s.id === seatId)!;
    expect(updatedSeat.start).toBe(2);

    // Action menus (Quick Team Setup) hide the empty disabled placeholder title and close cleanly on Escape
    const setupSel = document.getElementById('sk-team-menu') as HTMLSelectElement;
    expect(setupSel).not.toBeNull();
    expect(setupSel.options[0].textContent).toBe('Quick Team Setup');
    setupSel.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
    expect(menu.classList.contains('hidden')).toBe(false);
    const setupTexts = Array.from(menu.querySelectorAll<HTMLButtonElement>('[data-select-opt-idx]')).map(
      (b) => b.textContent?.trim() || ''
    );
    expect(setupTexts.length).toBeGreaterThan(0);
    expect(setupTexts).not.toContain('Quick Team Setup');

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    expect(menu.classList.contains('hidden')).toBe(true);
  });

  it('synthesizes lobby audio cues, enforces cooldowns/focus/engine gating, and triggers desktop alerts & UI controls', async () => {
    // 1. Pure helpers
    expect(clampAudioVolume(-15)).toBe(0);
    expect(clampAudioVolume(140)).toBe(100);
    expect(clampAudioVolume(Number.NaN)).toBe(70);
    expect(clampAudioVolume(64.6)).toBe(65);

    // Sustain-backed ADSR envelope & true time-domain overlapping peak check (no clipping at 100%)
    expect(MASTER_GAIN_SCALE).toBeGreaterThanOrEqual(0.5);
    expect(MASTER_GAIN_SCALE).toBeLessThanOrEqual(0.75);
    const envTiming = computeToneEnvelope(1.0, 0.14, 0.7);
    expect(envTiming.attackEnd).toBeGreaterThan(1.0);
    expect(envTiming.sustainEnd).toBeGreaterThan(envTiming.attackEnd + 0.02);
    expect(envTiming.releaseEnd).toBeGreaterThan(envTiming.sustainEnd + 0.05);
    expect(envTiming.sustainGain).toBeGreaterThan(0.45);
    const sampleEnv = (t: number, start: number, dur: number, peak: number): number => {
      const e = computeToneEnvelope(start, dur, peak);
      if (t < start || t > e.releaseEnd) return 0;
      if (t <= e.attackEnd) return peak * ((t - start) / (e.attackEnd - start));
      if (t <= e.sustainEnd) {
        return peak + (e.sustainGain - peak) * ((t - e.attackEnd) / (e.sustainEnd - e.attackEnd));
      }
      const frac = (t - e.sustainEnd) / (e.releaseEnd - e.sustainEnd);
      return e.sustainGain * Math.pow(0.0001 / e.sustainGain, frac);
    };
    for (const kind of AUDIO_CUE_ORDER) {
      const spec = AUDIO_CUE_SPECS[kind];
      let maxSum = 0;
      for (let t = 0; t <= 1.2; t += 0.002) {
        let sum = 0;
        for (const step of spec.tones) {
          sum += sampleEnv(t, step.offsetSec, step.durationSec, step.gain);
          if (step.overtoneRatio && step.overtoneGain) {
            sum += sampleEnv(t, step.offsetSec, step.durationSec * 0.9, step.overtoneGain);
          }
        }
        maxSum = Math.max(maxSum, sum * MASTER_GAIN_SCALE);
      }
      expect(maxSum).toBeGreaterThan(0.35);
      expect(maxSum).toBeLessThan(0.95);
    }

    expect(isWhisperOrMention('hello there', 'Halvor', true)).toBe(true);
    expect(isWhisperOrMention('hey @halvor ready?', 'Halvor', false)).toBe(true);
    expect(isWhisperOrMention('Halvor: map swap?', 'Halvor', false)).toBe(true);
    expect(isWhisperOrMention('halvorian empire rises', 'Halvor', false)).toBe(false);
    expect(isWhisperOrMention('shalvor says hi', 'Halvor', false)).toBe(false);
    expect(isWhisperOrMention('Halvor_2 joined', 'Halvor', false)).toBe(false);
    expect(isWhisperOrMention('pinging everyone', '', false)).toBe(false);
    expect(isWhisperOrMention('你好 指挥官，准备了吗', '指挥官', false)).toBe(true);
    expect(isWhisperOrMention('你好指挥官，准备了吗', '指挥官', false)).toBe(true);
    expect(isWhisperOrMention('@指挥官在吗', '指挥官', false)).toBe(true);
    expect(isWhisperOrMention('@Halvor准备了吗', 'Halvor', false)).toBe(true);
    expect(isWhisperOrMention('Halvor在吗', 'Halvor', false)).toBe(true);
    expect(isWhisperOrMention('你好Halvor在吗', 'Halvor', false)).toBe(true);

    // 2. Manager synthesis, gating, cooldowns, AudioContext states & attention routing
    let nowMs = 10_000;
    const oscStarts: number[] = [];
    const oscStops: number[] = [];
    const oscEndedCallbacks: (() => void)[] = [];
    const gainSetCalls: [number, number][] = [];
    const gainLinearCalls: [number, number][] = [];
    const gainExpCalls: [number, number][] = [];
    const filterFreqCalls: [number, number][] = [];
    let disconnectedNodes = 0;
    const attentionCalls: boolean[] = [];
    const notifCalls: { title: string; body?: string }[] = [];
    const makeFakeAudioCtx = (initialState: string = 'running'): AudioContextLike & { _state: string } => {
      const ctx = {
        _state: initialState,
        get state() {
          return this._state;
        },
        set state(v: string) {
          this._state = v;
        },
        currentTime: 1.0,
        destination: {} as AudioDestinationNode,
        resume: vi.fn(async () => {
          ctx._state = 'running';
        }),
        createOscillator: () => {
          const osc = {
            type: 'sine',
            frequency: { setValueAtTime: vi.fn() },
            connect: vi.fn(),
            disconnect: vi.fn(() => {
              disconnectedNodes += 1;
            }),
            onended: null as (() => void) | null,
            start: (t: number) => {
              oscStarts.push(t);
              if (osc.onended) oscEndedCallbacks.push(osc.onended);
            },
            stop: (t: number) => {
              oscStops.push(t);
            },
          };
          return osc as unknown as OscillatorNode;
        },
        createGain: () =>
          ({
            gain: {
              setValueAtTime: vi.fn((v: number, t: number) => gainSetCalls.push([v, t])),
              linearRampToValueAtTime: vi.fn((v: number, t: number) => gainLinearCalls.push([v, t])),
              exponentialRampToValueAtTime: vi.fn((v: number, t: number) => gainExpCalls.push([v, t])),
            },
            connect: vi.fn(),
            disconnect: vi.fn(() => {
              disconnectedNodes += 1;
            }),
          }) as unknown as GainNode,
        createBiquadFilter: () =>
          ({
            type: 'lowpass',
            frequency: { setValueAtTime: vi.fn((v: number, t: number) => filterFreqCalls.push([v, t])) },
            Q: { setValueAtTime: vi.fn() },
            connect: vi.fn(),
            disconnect: vi.fn(() => {
              disconnectedNodes += 1;
            }),
          }) as unknown as BiquadFilterNode,
      };
      return ctx as unknown as AudioContextLike & { _state: string };
    };

    let createdContexts = 0;
    let activeMockCtx = makeFakeAudioCtx('running');
    const mgr = new LobbyAudioCueManager({
      createAudioContext: () => {
        createdContexts += 1;
        return activeMockCtx;
      },
      now: () => nowMs,
      requestAttention: (critical) => {
        attentionCalls.push(critical);
        return true;
      },
      sendNotification: (title, body) => {
        notifCalls.push({ title, body });
        return true;
      },
    });

    const baseCfg = {
      enabled: true,
      volume: 70,
      onlyWhenUnfocused: false,
      desktopAlertsEnabled: true,
      events: { ...mocks.DEFAULT_AUDIO_CUE_EVENTS },
    };

    // Normal matchFound when unfocused triggers audio + critical attention + notification
    const r1 = mgr.trigger('matchFound', baseCfg, {
      isUnfocused: true,
      isEngineRunning: false,
      title: 'Quick Match Found',
      body: 'Opponent: SovietAce',
    });
    expect(r1).toEqual({ playedAudio: true, requestedAttention: true, sentNotification: true });
    expect(oscStarts.length).toBeGreaterThanOrEqual(4);
    expect(oscStarts[0]).toBeCloseTo(1.0 + LOOKAHEAD_SEC, 5);
    expect(oscStops[0]).toBeGreaterThan(oscStarts[0] + 0.15);
    expect(filterFreqCalls[0]?.[0]).toBe(4800);
    expect(gainSetCalls[0]?.[0]).toBeCloseTo(0.7 * MASTER_GAIN_SCALE, 5);
    expect(gainLinearCalls.length).toBeGreaterThanOrEqual(8);
    expect(gainExpCalls.every(([v]) => v > 0)).toBe(true);
    expect(attentionCalls).toEqual([true]);
    expect(notifCalls).toEqual([{ title: 'Quick Match Found', body: 'Opponent: SovietAce' }]);

    // Cooldown suppresses immediate duplicate
    const r2 = mgr.trigger('matchFound', baseCfg, {
      isUnfocused: true,
      isEngineRunning: false,
    });
    expect(r2.playedAudio).toBe(false);
    expect(r2.suppressedReason).toBe('cooldown');

    // Advancing clock beyond cooldown allows re-trigger; focused skips attention/notif
    nowMs += 4000;
    const r3 = mgr.trigger('playerJoined', baseCfg, {
      isUnfocused: false,
      isEngineRunning: false,
      title: 'Player Joined',
    });
    expect(r3).toEqual({ playedAudio: true, requestedAttention: false, sentNotification: false });

    // onlyWhenUnfocused blocks sound while focused AND does NOT consume cooldown
    nowMs += 4000;
    const r4 = mgr.trigger(
      'whisper',
      { ...baseCfg, onlyWhenUnfocused: true },
      { isUnfocused: false, isEngineRunning: false }
    );
    expect(r4.playedAudio).toBe(false);
    expect(r4.suppressedReason).toBe('focused');
    // Alt-tabbing 500ms later (< 1200ms cooldown) must still play & alert!
    nowMs += 500;
    const r4b = mgr.trigger(
      'whisper',
      { ...baseCfg, onlyWhenUnfocused: true },
      { isUnfocused: true, isEngineRunning: false, title: 'Whisper' }
    );
    expect(r4b.playedAudio).toBe(true);
    expect(r4b.requestedAttention).toBe(true);

    // Firing onended callbacks cleans up oscillators, gains, filter, and master nodes
    const beforeDisc = disconnectedNodes;
    while (oscEndedCallbacks.length > 0) {
      oscEndedCallbacks.shift()?.();
    }
    expect(disconnectedNodes).toBeGreaterThan(beforeDisc);

    // Suspended context never schedules onto paused timeline; stale (>1s) resumes drop silently
    nowMs += 5000;
    let resolveSuspendedResume!: () => void;
    const suspendedCtx = makeFakeAudioCtx('suspended');
    suspendedCtx.resume = vi.fn(
      () =>
        new Promise<void>((res) => {
          resolveSuspendedResume = () => {
            suspendedCtx._state = 'running';
            res();
          };
        })
    );
    const staleStartsBefore = oscStarts.length;
    const suspMgr = new LobbyAudioCueManager({
      createAudioContext: () => suspendedCtx,
      now: () => nowMs,
    });
    const rSusp = suspMgr.trigger('playerJoined', baseCfg, {
      isUnfocused: false,
      isEngineRunning: false,
    });
    expect(rSusp.playedAudio).toBe(false);
    expect(oscStarts.length).toBe(staleStartsBefore);
    // Resume arrives 2 seconds later -> stale cue is dropped (no burst!)
    nowMs += 2000;
    resolveSuspendedResume();
    await flushAsync();
    expect(oscStarts.length).toBe(staleStartsBefore);

    // Fresh unfocused async resume with desktopAlertsEnabled + requestAttention must NOT self-cancel!
    nowMs += 5000;
    const bgSuspCtx = makeFakeAudioCtx('suspended');
    let resolveBgResume!: () => void;
    bgSuspCtx.resume = vi.fn(
      () =>
        new Promise<void>((res) => {
          resolveBgResume = () => {
            bgSuspCtx._state = 'running';
            res();
          };
        })
    );
    const bgMgr = new LobbyAudioCueManager({
      createAudioContext: () => bgSuspCtx,
      now: () => nowMs,
      requestAttention: () => true,
    });
    const bgStartsBefore = oscStarts.length;
    const rBg = bgMgr.trigger('matchFound', baseCfg, {
      isUnfocused: true,
      isEngineRunning: false,
      title: 'Quick Match Found',
    });
    expect(rBg.requestedAttention).toBe(true);
    expect(rBg.playedAudio).toBe(false);
    nowMs += 80;
    resolveBgResume();
    await flushAsync();
    expect(oscStarts.length).toBeGreaterThan(bgStartsBefore);

    // Forced Test button resume succeeds within 1500ms (e.g. Bluetooth wake at 1200ms)
    nowMs += 5000;
    const forceSuspCtx = makeFakeAudioCtx('suspended');
    let resolveForceResume!: () => void;
    forceSuspCtx.resume = vi.fn(
      () =>
        new Promise<void>((res) => {
          resolveForceResume = () => {
            forceSuspCtx._state = 'running';
            res();
          };
        })
    );
    const forceMgr = new LobbyAudioCueManager({
      createAudioContext: () => forceSuspCtx,
      now: () => nowMs,
    });
    const forceStartsBefore = oscStarts.length;
    forceMgr.trigger('playerJoined', baseCfg, { isUnfocused: false, isEngineRunning: false, force: true });
    nowMs += 1200;
    resolveForceResume();
    await flushAsync();
    expect(oscStarts.length).toBeGreaterThan(forceStartsBefore);

    // Interrupted WebKit context calls resume() on unlock(); closed context is recreated
    activeMockCtx._state = 'interrupted';
    mgr.unlock();
    expect(activeMockCtx.resume).toHaveBeenCalled();
    const ctxCountBeforeClose = createdContexts;
    activeMockCtx._state = 'closed';
    activeMockCtx = makeFakeAudioCtx('running');
    nowMs += 5000;
    const rRecreated = mgr.trigger('playerJoined', baseCfg, {
      isUnfocused: false,
      isEngineRunning: false,
    });
    expect(rRecreated.playedAudio).toBe(true);
    expect(createdContexts).toBe(ctxCountBeforeClose + 1);

    // Engine running suppresses lobby pings & attention
    nowMs += 4000;
    const r5 = mgr.trigger('whisper', baseCfg, {
      isUnfocused: true,
      isEngineRunning: true,
      title: 'Whisper',
    });
    expect(r5).toEqual({
      playedAudio: false,
      requestedAttention: false,
      sentNotification: false,
      suppressedReason: 'engine_running',
    });

    // Disabled event suppresses both audio & attention
    nowMs += 4000;
    const r6 = mgr.trigger(
      'whisper',
      { ...baseCfg, events: { ...baseCfg.events, whisper: false } },
      { isUnfocused: true, isEngineRunning: false, title: 'Whisper' }
    );
    expect(r6.suppressedReason).toBe('event_disabled');
    expect(r6.requestedAttention).toBe(false);

    // Muted audio still requests unfocused desktop attention
    nowMs += 4000;
    const r7 = mgr.trigger(
      'allReady',
      { ...baseCfg, enabled: false },
      { isUnfocused: true, isEngineRunning: false, title: 'All Ready' }
    );
    expect(r7.playedAudio).toBe(false);
    expect(r7.suppressedReason).toBe('disabled');
    expect(r7.requestedAttention).toBe(true);
    expect(attentionCalls[attentionCalls.length - 1]).toBe(false);

    // Force preview bypasses mute/cooldown/engineRunning, respects volume === 0
    const r8 = mgr.trigger(
      'allReady',
      { ...baseCfg, enabled: false, volume: 60 },
      { isUnfocused: false, isEngineRunning: true, force: true }
    );
    expect(r8.playedAudio).toBe(true);
    const r9 = mgr.trigger(
      'allReady',
      { ...baseCfg, volume: 0 },
      { isUnfocused: false, isEngineRunning: false, force: true }
    );
    expect(r9.playedAudio).toBe(false);
    expect(r9.suppressedReason).toBe('volume_zero');

    // 3. Boot hydration + top-bar quick mute button & Settings -> Launcher & Performance UI
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: null,
      ra2Dir: null,
      playerName: 'Halvor',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      customMapsDir: null,
      hideOnLaunch: false,
      audioCuesEnabled: true,
      audioCuesVolume: 65,
      audioCuesOnlyWhenUnfocused: false,
      desktopAlertsEnabled: true,
      audioCueEvents: { whisper: false },
    });
    await app.boot();
    expect(app.state.engine.audioCuesVolume).toBe(65);
    expect(app.state.engine.uiClickSoundsEnabled).toBe(true); // omitted field defaults to true
    expect(app.state.engine.audioCueEvents.whisper).toBe(false);
    expect(app.state.engine.audioCueEvents.matchFound).toBe(true);
    // Explicit uiClickSoundsEnabled: false hydrates cleanly from saved config
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: null,
      ra2Dir: null,
      playerName: 'Halvor',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      customMapsDir: null,
      hideOnLaunch: false,
      audioCuesEnabled: true,
      audioCuesVolume: 65,
      uiClickSoundsEnabled: false,
    });
    await app.boot();
    expect(app.state.engine.uiClickSoundsEnabled).toBe(false);
    app.state.engine.uiClickSoundsEnabled = true;
    app.state.engine.audioCueEvents = { ...mocks.DEFAULT_AUDIO_CUE_EVENTS };
    app.state.engine.audioCuesVolume = 70;
    app.renderAll();
    const audioBtn = document.getElementById('audio-cues-btn') as HTMLButtonElement;
    expect(audioBtn).not.toBeNull();
    expect(audioBtn.getAttribute('aria-pressed')).toBe('true');
    audioBtn.click();
    expect(app.state.engine.audioCuesEnabled).toBe(false);
    expect(audioBtn.getAttribute('aria-pressed')).toBe('false');
    expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ audioCuesEnabled: false }));
    audioBtn.click();
    expect(app.state.engine.audioCuesEnabled).toBe(true);

    app.openAccountModal('launcher');
    assertNoDuplicateIds('settings/launcher-audio-cues');

    // Toggling #ln-audio-enabled updates label in-place WITHOUT wiping unsaved #ln-discord-app-id
    const discordInp = document.querySelector<HTMLInputElement>('#modal-root #ln-discord-app-id')!;
    discordInp.value = '555555555555555555';
    const audioEnabledCb = document.querySelector<HTMLInputElement>('#modal-root #ln-audio-enabled')!;
    audioEnabledCb.checked = false;
    audioEnabledCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.audioCuesEnabled).toBe(false);
    expect(document.querySelector('#modal-root #ln-audio-enabled-label')?.textContent).toBe('Muted');
    expect(document.querySelector<HTMLInputElement>('#modal-root #ln-discord-app-id')?.value).toBe(
      '555555555555555555'
    );
    audioEnabledCb.checked = true;
    audioEnabledCb.dispatchEvent(new Event('change'));
    expect(document.querySelector('#modal-root #ln-audio-enabled-label')?.textContent).toBe('On');

    // Volume slider change persists AND immediately updates top-bar button tooltip
    const volSlider = document.querySelector<HTMLInputElement>('#modal-root #ln-audio-vol')!;
    volSlider.value = '85';
    volSlider.dispatchEvent(new Event('input'));
    expect(volSlider.style.getPropertyValue('--pos')).toBe('85%');
    volSlider.dispatchEvent(new Event('change'));
    expect(app.state.engine.audioCuesVolume).toBe(85);
    expect(audioBtn.title).toContain('85%');

    const unfocusCb = document.querySelector<HTMLInputElement>('#modal-root #ln-audio-unfocused')!;
    unfocusCb.checked = true;
    unfocusCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.audioCuesOnlyWhenUnfocused).toBe(true);

    // Subtle UI button click toggle & preview button persist and delegate cleanly
    const uiClickSpy = vi.spyOn(app.uiClickSound, 'play');
    const uiClickCb = document.querySelector<HTMLInputElement>('#modal-root #ln-ui-click-sounds')!;
    expect(uiClickCb).not.toBeNull();
    expect(uiClickCb.checked).toBe(true);
    // Real click on the wrapping <label> toggles OFF silently (data-ui-click-silent suppresses capture click)
    uiClickCb.closest('label')!.click();
    expect(app.state.engine.uiClickSoundsEnabled).toBe(false);
    expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ uiClickSoundsEnabled: false }));
    expect(uiClickSpy).not.toHaveBeenCalled();

    // Real click toggles ON and plays one preview click
    uiClickCb.click();
    expect(app.state.engine.uiClickSoundsEnabled).toBe(true);
    expect(uiClickSpy).toHaveBeenCalledTimes(1);
    expect(uiClickSpy).toHaveBeenCalledWith(
      expect.objectContaining({ enabled: true, volume: 85 }),
      expect.objectContaining({ force: true })
    );

    // Re-enabling #ln-ui-click-sounds while master audio is muted stays silent
    app.state.engine.audioCuesEnabled = false;
    uiClickCb.click(); // off
    uiClickSpy.mockClear();
    uiClickCb.click(); // on while muted
    expect(app.state.engine.uiClickSoundsEnabled).toBe(true);
    expect(uiClickSpy).not.toHaveBeenCalled();
    app.state.engine.audioCuesEnabled = true;

    // Clicking #ln-audio-enabled checkbox directly is also suppressed from UI click sound
    uiClickSpy.mockClear();
    const audioEnabledLabel = document.querySelector<HTMLInputElement>('#modal-root #ln-audio-enabled')!.closest('label')!;
    audioEnabledLabel.click(); // mute
    expect(app.state.engine.audioCuesEnabled).toBe(false);
    expect(uiClickSpy).not.toHaveBeenCalled();
    audioEnabledLabel.click(); // unmute
    expect(app.state.engine.audioCuesEnabled).toBe(true);
    expect(uiClickSpy).not.toHaveBeenCalled();

    uiClickSpy.mockClear();
    const uiClickTestBtn = document.querySelector<HTMLButtonElement>('#modal-root #ln-ui-click-test')!;
    uiClickTestBtn.click();
    expect(uiClickTestBtn.classList.contains('btn-cobalt')).toBe(true);
    expect(uiClickSpy).toHaveBeenCalledTimes(1);
    expect(uiClickSpy).toHaveBeenCalledWith(
      expect.objectContaining({ enabled: true, volume: 85 }),
      expect.objectContaining({ force: true })
    );

    // #ln-ui-click-test at 0% volume warns in EN, zh-CN, and DE without calling play
    uiClickSpy.mockClear();
    app.state.engine.audioCuesVolume = 0;
    uiClickTestBtn.click();
    expect(uiClickSpy).not.toHaveBeenCalled();
    expect(document.getElementById('toast-root')?.textContent).toContain('0%');
    app.state.lang = 'de';
    app.openAccountModal('launcher');
    document.querySelector<HTMLButtonElement>('#modal-root #ln-ui-click-test')!.click();
    expect(document.getElementById('toast-root')?.textContent).toContain('0 %');
    app.state.lang = 'zh-CN';
    app.openAccountModal('launcher');
    document.querySelector<HTMLButtonElement>('#modal-root #ln-ui-click-test')!.click();
    expect(document.getElementById('toast-root')?.textContent).toContain('提示音音量为 0%');
    app.state.lang = 'en';
    app.state.engine.audioCuesVolume = 85;
    app.openAccountModal('launcher');

    // Clicking a regular button plays the subtle UI click even when audioCuesOnlyWhenUnfocused is true,
    // while clicking #audio-cues-btn or a text input does not trigger it.
    uiClickSpy.mockClear();
    document.getElementById('settings-top-btn')!.click();
    expect(uiClickSpy).toHaveBeenCalledWith(
      expect.objectContaining({ enabled: true, volume: 85 }),
      expect.objectContaining({ force: false })
    );
    uiClickSpy.mockClear();
    audioBtn.click(); // mute master audio -> silent on #audio-cues-btn itself
    expect(uiClickSpy).not.toHaveBeenCalled();
    document.getElementById('settings-top-btn')!.click(); // muted -> enabled: false
    expect(uiClickSpy).toHaveBeenCalledWith(
      expect.objectContaining({ enabled: false }),
      expect.objectContaining({ force: false })
    );
    audioBtn.click(); // re-enable master audio
    uiClickSpy.mockClear();
    document.getElementById('bottom-chat-input')!.click();
    expect(uiClickSpy).not.toHaveBeenCalled();

    // Capture-phase delegation still plays when a child button calls stopPropagation() (like customSelect options)
    const stopPropBtn = document.createElement('button');
    stopPropBtn.type = 'button';
    stopPropBtn.className = 'vera-select-item';
    stopPropBtn.addEventListener('click', (ev) => ev.stopPropagation());
    document.body.appendChild(stopPropBtn);
    uiClickSpy.mockClear();
    stopPropBtn.click();
    expect(uiClickSpy).toHaveBeenCalledTimes(1);
    stopPropBtn.remove();

    // Command Palette audio mute & preview items opt out of UI click sound
    app.openCommandPalette();
    const cmdSilentBtns = document.querySelectorAll<HTMLButtonElement>('#modal-root [data-cmd-pos][data-ui-click-silent="1"]');
    expect(cmdSilentBtns.length).toBe(2);
    uiClickSpy.mockClear();
    cmdSilentBtns[1].click(); // Preview Quick Match Found Audio Cue
    expect(uiClickSpy).not.toHaveBeenCalled();

    // pointerdown unlocks uiClickSound when enabled
    const unlockSpy = vi.spyOn(app.uiClickSound, 'unlock');
    window.dispatchEvent(new Event('pointerdown'));
    expect(unlockSpy).toHaveBeenCalledTimes(1);
    unlockSpy.mockRestore();

    uiClickSpy.mockRestore();
    app.openAccountModal('launcher');

    const desktopAlertsCb = document.querySelector<HTMLInputElement>('#modal-root #ln-desktop-alerts')!;
    desktopAlertsCb.checked = false;
    desktopAlertsCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.desktopAlertsEnabled).toBe(false);
    desktopAlertsCb.checked = true;
    desktopAlertsCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.desktopAlertsEnabled).toBe(true);

    const whisperCb = document.querySelector<HTMLInputElement>('#modal-root [data-audio-event="whisper"]')!;
    whisperCb.checked = false;
    whisperCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.audioCueEvents.whisper).toBe(false);

    // Every defined cue has a Test button; clicking Test invokes forced trigger
    const previewSpy = vi.spyOn(app.audioCueManager, 'trigger');
    for (const kind of AUDIO_CUE_ORDER) {
      expect(document.querySelector(`#modal-root [data-audio-test="${kind}"]`)).not.toBeNull();
    }
    const mfTestBtn = document.querySelector<HTMLButtonElement>('#modal-root [data-audio-test="matchFound"]')!;
    mfTestBtn.click();
    expect(mfTestBtn.classList.contains('btn-cobalt')).toBe(true);
    expect(mfTestBtn.classList.contains('btn-steel')).toBe(false);
    expect(previewSpy).toHaveBeenCalledWith(
      'matchFound',
      expect.any(Object),
      expect.objectContaining({ force: true })
    );
    // Clicking Test while volume is 0% warns (EN & ZH) instead of silently doing nothing
    previewSpy.mockClear();
    app.state.engine.audioCuesVolume = 0;
    mfTestBtn.click();
    expect(previewSpy).not.toHaveBeenCalled();
    expect(document.getElementById('toast-root')?.textContent).toContain('0%');
    app.state.lang = 'zh-CN';
    app.openAccountModal('launcher');
    document.querySelector<HTMLButtonElement>('#modal-root [data-audio-test="matchFound"]')!.click();
    expect(document.getElementById('toast-root')?.textContent).toContain('提示音音量为 0%');
    app.state.lang = 'en';
    app.state.engine.audioCuesVolume = 85;
    previewSpy.mockRestore();
    app.closeModal();

    // Localized aria-label in zh-CN
    app.state.lang = 'zh-CN';
    app.renderAll();
    expect(audioBtn.getAttribute('aria-label')).toContain('大厅提示音');
    app.state.lang = 'en';
    app.renderAll();

    // 4. Live lobby event triggers (unfocused -> invokes requestWindowAttention)
    app.state.engine.audioCuesEnabled = true;
    app.state.engine.audioCuesOnlyWhenUnfocused = false;
    app.state.engine.desktopAlertsEnabled = true;
    app.state.engine.audioCueEvents = { ...mocks.DEFAULT_AUDIO_CUE_EVENTS };
    app.state.engine.running = null;
    app.audioCueManager.resetCooldowns();
    window.dispatchEvent(new Event('blur'));
    mocks.requestWindowAttention.mockClear();

    const triggerSpy = vi.spyOn(app.audioCueManager, 'trigger');
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.online.room.inRoom = true;
    app.state.online.room.channelName = 'TestRoom';
    app.state.online.room.isHost = true;
    app.state.online.room.members = [{ player_id: 'p1', name: 'Halvor', flags: 1 }];
    app.state.activeRoom.seats = [
      {
        id: 'human-Halvor',
        name: 'Halvor',
        isHost: true,
        isMe: true,
        isAi: false,
        os: 20,
        badge: 'Major',
        team: 0,
        country: 'America',
        colorIdx: 0,
        start: 0,
        ready: false,
      },
    ];

    // Opponent joins -> playerJoined cue + informational attention
    app.applyLobbyEvents({
      cursor: 5001,
      events: [
        {
          sequence: 5001,
          kind: 'member_joined',
          payload: { member: { player_id: 'p2', name: 'Tanya', flags: 0 } },
        },
      ],
    });
    expect(triggerSpy).toHaveBeenCalledWith(
      'playerJoined',
      expect.any(Object),
      expect.objectContaining({ isUnfocused: true })
    );

    // Duplicate (case-insensitive), visit-lobby, self, and matchbot member_joined must NOT trigger playerJoined
    triggerSpy.mockClear();
    app.applyLobbyEvents({
      cursor: 50011,
      events: [
        { sequence: 50011, kind: 'member_joined', payload: { member: { player_id: 'p2', name: 'tanya', flags: 0 } } },
        { sequence: 50012, kind: 'member_joined', payload: { visit: true, member: { player_id: 'p3', name: 'Boris', flags: 0 } } },
        { sequence: 50013, kind: 'member_joined', payload: { member: { player_id: 'p0', name: 'matchbot', flags: 0 } } },
        { sequence: 50014, kind: 'member_joined', payload: { member: { player_id: 'p1', name: 'Halvor', flags: 1 } } },
      ],
    });
    expect(triggerSpy).not.toHaveBeenCalled();

    // A spectator must finish their map check before the sound or chat announces readiness.
    vi.useFakeTimers();
    try {
      const room = app.state.online.room;
      room.hostName = 'Halvor';
      room.hostOptions = { map_metadata: { source_sha256: 'a'.repeat(64) } };
      room.members.push({ name: 'Observer', flags: 0, player_id: 'p4' });
      app.state.activeRoom.spectators = [{ name: 'Observer', id: 'spec', isMe: false, os: 12 }];
      const report = (from: string, status: number) => ({ kind: 'map_status', payload: { from, status } });
      const ready = (from: string, ready = true) => ({ kind: 'ready', payload: { from, ready } });
      const cues = () => triggerSpy.mock.calls.filter(([kind]) => kind === 'allReady');
      app.applyLobbyEvents({ cursor: 5002, events: [
        report('Halvor', 1), report('Tanya', 1), ready('Tanya'), report('Observer', 2), ready('Observer'),
      ] });
      vi.advanceTimersByTime(1000);
      expect(cues()).toHaveLength(0);
      app.applyLobbyEvents({ cursor: 5003, events: [report('Observer', 1)] });
      vi.advanceTimersByTime(1000);
      expect(cues()).toHaveLength(1);
      expect(triggerSpy).toHaveBeenCalledWith(
        'allReady', expect.any(Object), expect.objectContaining({ isUnfocused: true })
      );

      // Reconfirming unchanged settings stays quiet. An explicit unready/ready counts again.
      app.audioCueManager.resetCooldowns();
      app.applyLobbyEvents({ cursor: 5004, events: [ready('Tanya'), report('Tanya', 1)] });
      vi.advanceTimersByTime(1000);
      expect(cues()).toHaveLength(1);
      app.applyLobbyEvents({ cursor: 5005, events: [ready('Tanya', false), ready('Tanya')] });
      vi.advanceTimersByTime(1000);
      expect(cues()).toHaveLength(2);
    } finally {
      vi.useRealTimers();
    }

    // host_changed to another player does not fire & resets seat.ready; host_changed back to ME fires playerJoined
    triggerSpy.mockClear();
    app.applyLobbyEvents({
      cursor: 50025,
      events: [{ sequence: 50025, kind: 'host_changed', payload: { member: { name: 'Tanya' } } }],
    });
    expect(triggerSpy).not.toHaveBeenCalled();
    expect(app.state.activeRoom.seats.every((s) => !s.ready)).toBe(true);
    app.applyLobbyEvents({
      cursor: 50026,
      events: [{ sequence: 50026, kind: 'host_changed', payload: { member: { name: 'Halvor' } } }],
    });
    expect(triggerSpy).toHaveBeenCalledWith('playerJoined', expect.any(Object), expect.any(Object));

    // Incoming private whisper -> whisper cue; self or non-mention public chat -> ignored
    triggerSpy.mockClear();
    app.applyLobbyEvents({
      cursor: 5003,
      events: [
        { sequence: 50031, kind: 'chat', payload: { from: { name: 'Halvor' }, text: 'hello', private: true } },
        { sequence: 50032, kind: 'chat', payload: { from: { name: 'Tanya' }, text: 'anyone want 2v2?', private: false } },
        {
          sequence: 5003,
          kind: 'chat',
          payload: { from: { name: 'Tanya' }, text: 'gl hf!', private: true },
        },
      ],
    });
    expect(triggerSpy).toHaveBeenCalledTimes(1);
    expect(triggerSpy).toHaveBeenCalledWith(
      'whisper',
      expect.any(Object),
      expect.objectContaining({ isUnfocused: true })
    );

    // start_rejected and kicked trigger roomAlert; stale ready after kick (inRoom === false) does NOT fire allReady
    triggerSpy.mockClear();
    app.audioCueManager.resetCooldowns();
    app.applyLobbyEvents({
      cursor: 50035,
      events: [{ sequence: 50035, kind: 'start_rejected', payload: { message: 'Not everyone ready' } }],
    });
    expect(triggerSpy).toHaveBeenCalledWith('roomAlert', expect.any(Object), expect.any(Object));

    triggerSpy.mockClear();
    app.audioCueManager.resetCooldowns();
    app.applyLobbyEvents({
      cursor: 50036,
      events: [{ sequence: 50036, kind: 'kicked', payload: { by: { name: 'Tanya' } } }],
    });
    expect(triggerSpy).toHaveBeenCalledWith('roomAlert', expect.any(Object), expect.any(Object));

    triggerSpy.mockClear();
    app.state.activeRoom.seats.forEach((s) => {
      s.ready = false;
    });
    app.applyLobbyEvents({
      cursor: 50037,
      events: [{ sequence: 50037, kind: 'ready', payload: { from: 'Tanya', ready: true } }],
    });
    expect(triggerSpy).not.toHaveBeenCalled();

    // Queued running match reopening in snapshot triggers matchFound
    triggerSpy.mockClear();
    app.audioCueManager.resetCooldowns();
    app.state.queuedRunningIds.add('chan-reopened-1');
    app.applyLobbySnapshot({
      channels: [
        {
          id: 'chan-reopened-1',
          kind: 41,
          max_users: 4,
          users: 1,
          tournament: 0,
          flags: 0,
          game_flags: 0,
          ping: 30,
          name: 'Pro 2v2',
          ex_info: '',
        },
      ],
      matches: [],
      running: [],
      stats: null,
    });
    expect(triggerSpy).toHaveBeenCalledWith('matchFound', expect.any(Object), expect.any(Object));

    // handleGameStartedEvent triggers matchStarting + critical attention
    triggerSpy.mockClear();
    mocks.requestWindowAttention.mockClear();
    app.audioCueManager.resetCooldowns();
    app.state.engine.veraBin = '/usr/local/bin/vera20k';
    app.state.engine.ra2Dir = '/games/ra2';
    mocks.launchOnlineMatch.mockResolvedValueOnce({
      pid: 9999,
      runDir: '/tmp/run',
      spawnIniPath: '/tmp/run/spawn.ini',
      commandPreview: 'vera20k -SPAWN',
      usedBundleDir: false,
    });
    await app.handleGameStartedEvent({ match_id: 'match-99' });
    expect(triggerSpy).toHaveBeenCalledWith(
      'matchStarting',
      expect.any(Object),
      expect.objectContaining({ isUnfocused: true })
    );
    expect(mocks.requestWindowAttention).toHaveBeenCalledWith(true);

    // Quick Match paired -> matchFound cue + critical attention
    triggerSpy.mockClear();
    mocks.requestWindowAttention.mockClear();
    app.audioCueManager.resetCooldowns();
    await app.handleQuickMatchPairing({
      seed: 1234,
      host: { name: 'Halvor', country: 0, color: 0 },
      guest: { name: 'YuriPrime', country: 9, color: 4 },
    });
    expect(triggerSpy).toHaveBeenCalledWith(
      'matchFound',
      expect.any(Object),
      expect.objectContaining({ isUnfocused: true })
    );
    expect(mocks.requestWindowAttention).toHaveBeenCalledWith(true);

    // Replayed deep link after sign-in must NOT fire a duplicate roomAlert
    triggerSpy.mockClear();
    app.audioCueManager.resetCooldowns();
    await app.handleDeepLinkAction({ kind: 'seed', shareCode: 'VR1-4P-TMP-42', raw: 'vera20k://seed/VR1-4P-TMP-42' }, false);
    expect(triggerSpy).toHaveBeenCalledWith('roomAlert', expect.any(Object), expect.any(Object));
    triggerSpy.mockClear();
    await app.handleDeepLinkAction({ kind: 'seed', shareCode: 'VR1-4P-TMP-42', raw: 'vera20k://seed/VR1-4P-TMP-42' }, true);
    expect(triggerSpy).not.toHaveBeenCalled();

    triggerSpy.mockRestore();
    window.dispatchEvent(new Event('focus'));
  });

  it('supports full German (de) localization, language popover switcher, settings selector, command palette, and all views cleanly', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.loadConfig.mockResolvedValue({
      veraBin: '/usr/local/bin/vera20k',
      ra2Dir: '/Games/RA2',
      customMapsDir: null,
      playerName: 'Halvor',
      activeMod: null,
      uiLang: 'de-DE',
      translateLang: 'Off',
      lobbyUrl: 'https://lobby.vera20k.org',
      avatarId: 'vanguard',
    });
    mocks.saveConfig.mockClear();

    await app.boot();
    await flushAsync();

    // Normalized 'de-DE' -> 'de' on boot
    expect(app.state.lang).toBe('de');
    expect(document.documentElement.lang).toBe('de');
    const langBtn = document.getElementById('lang-toggle-btn') as HTMLButtonElement;
    expect(langBtn.textContent).toContain('DE');
    expect(langBtn.title).not.toContain('中文 / EN / DE');
    expect(langBtn.getAttribute('aria-label')).not.toContain('中文 / EN / DE');
    expect(langBtn.querySelector('[data-flag-icon="de"]')).not.toBeNull();
    expect(langBtn.getAttribute('aria-expanded')).toBe('false');

    // Top navigation renders authentic German labels
    const topNavText = document.getElementById('primary-nav')!.textContent || '';
    expect(topNavText).toContain('KAMPAGNE');
    expect(topNavText).toContain('GEFECHT');
    expect(topNavText).toContain('MEHRSPIELER');
    expect(topNavText).toContain('SAMMLUNG');
    expect(topNavText).toContain('REPLAYS');

    // Default startup language is auto-detected from navigator.language (jsdom defaults to en-US -> 'en')
    expect(initialModuleLang).toBe('en');

    const expectedAllLangs = [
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
    ];

    // Clicking top-bar language button opens scrollable popover with all 13 engine languages, moves focus inside, and supports ArrowDown/ArrowUp/Escape/Tab/outside-click/toggle
    langBtn.click();
    const popover = document.getElementById('lang-menu-popover');
    expect(popover).not.toBeNull();
    expect(popover!.className).toContain('overflow-y-auto');
    expect(langBtn.getAttribute('aria-expanded')).toBe('true');
    const menuItems = Array.from(popover!.querySelectorAll<HTMLButtonElement>('[data-lang-choice]'));
    expect(menuItems.map((b) => b.dataset.langChoice)).toEqual(expectedAllLangs);
    expect(popover!.querySelector('[data-lang-choice="en"] [data-flag-icon="us"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="zh-CN"] [data-flag-icon="cn"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="zh-TW"] [data-flag-icon="tw"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="de"] [data-flag-icon="de"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="es"] [data-flag-icon="es"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="pt-BR"] [data-flag-icon="br"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="ru"] [data-flag-icon="ru"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="ko"] [data-flag-icon="kr"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="ar"] [data-flag-icon="sa"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="th"] [data-flag-icon="th"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="vi"] [data-flag-icon="vn"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="tr"] [data-flag-icon="tr"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="sv"] [data-flag-icon="se"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="de"]')?.getAttribute('aria-checked')).toBe('true');
    expect(document.activeElement).toBe(menuItems[3]);

    // ArrowDown moves focus from 'de' -> 'es', ArrowUp moves back -> 'de'
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    expect(document.activeElement).toBe(menuItems[4]);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true }));
    expect(document.activeElement).toBe(menuItems[3]);

    // Escape closes popover and returns focus to button
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(document.getElementById('lang-menu-popover')).toBeNull();
    expect(langBtn.getAttribute('aria-expanded')).toBe('false');

    // Clicking the toggle button twice toggles open -> closed cleanly (no capture mousedown/click race)
    langBtn.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    langBtn.click();
    expect(document.getElementById('lang-menu-popover')).not.toBeNull();
    langBtn.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    langBtn.click();
    expect(document.getElementById('lang-menu-popover')).toBeNull();

    // Outside mousedown dismisses popover
    langBtn.click();
    expect(document.getElementById('lang-menu-popover')).not.toBeNull();
    document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    expect(document.getElementById('lang-menu-popover')).toBeNull();

    // Tab dismisses popover
    langBtn.click();
    expect(document.getElementById('lang-menu-popover')).not.toBeNull();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true }));
    expect(document.getElementById('lang-menu-popover')).toBeNull();

    // Opening a modal closes any open language popover
    langBtn.click();
    expect(document.getElementById('lang-menu-popover')).not.toBeNull();
    app.openAccountModal('install');
    expect(document.getElementById('lang-menu-popover')).toBeNull();
    expect(langBtn.getAttribute('aria-expanded')).toBe('false');
    expect(document.getElementById('modal-root')!.textContent).toContain('Spiel einrichten');
    app.closeModal();

    // Engine settings tab + Create Room + Online Auth modals render cleanly in German
    app.openAccountModal('engine');
    expect(document.getElementById('modal-root')!.textContent).toContain('Erweitert');
    app.closeModal();
    app.openOnlineAuthModal('signin');
    expect(document.getElementById('modal-root')!.textContent).toContain('Protokoll v4');
    expect(document.getElementById('auth-cover-art')).toBeNull();
    expect(document.getElementById('auth-cover-caption')).toBeNull();
    expect(document.querySelector('#modal-root img[src*="vera-online-cover"]')).toBeNull();
    expect(document.getElementById('auth-pass')).not.toBeNull();
    expect(document.getElementById('modal-root')?.textContent).not.toContain('VERA ONLINE');
    for (const [authTab, expectedFormId] of [
      ['register', 'auth-reg-form'],
      ['forgot', 'auth-forgot-form'],
      ['manage', 'auth-rename-form'],
    ] as const) {
      const tabBtn = document.querySelector<HTMLButtonElement>(`[data-auth-tab="${authTab}"]`);
      expect(tabBtn, `auth tab ${authTab} should exist`).not.toBeNull();
      tabBtn!.click();
      expect(document.getElementById(expectedFormId), `${expectedFormId} should render on ${authTab}`).not.toBeNull();
      expect(document.getElementById('auth-cover-art')).toBeNull();
      expect(document.querySelector('#modal-root img[src*="vera-online-cover"]')).toBeNull();
      expect(document.querySelector('#modal-root img[src*="vera-online-logo"]')).toBeNull();
    }
    app.state.online.connected = true;
    app.openOnlineAuthModal('signin');
    expect(document.getElementById('auth-cover-art')).toBeNull();
    expect(document.querySelector('#modal-root img[src*="vera-online-cover"]')).toBeNull();
    expect(document.querySelector('#modal-root img[src*="vera-online-logo"]')).toBeNull();
    app.state.online.connected = false;
    app.closeModal();

    // Re-open popover and pick English -> switches & persists uiLang: 'en'
    langBtn.click();
    document.querySelector<HTMLButtonElement>('#lang-menu-popover [data-lang-choice="en"]')!.click();
    expect(app.state.lang).toBe('en');
    expect(document.documentElement.lang).toBe('en');
    expect(document.getElementById('lang-menu-popover')).toBeNull();
    expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ uiLang: 'en' }));

    // toggleUiLang() cycles across all 13 engine languages and wraps cleanly back to 'en'
    const expectedFlags: Record<string, string> = {
      en: 'us',
      'zh-CN': 'cn',
      'zh-TW': 'tw',
      de: 'de',
      es: 'es',
      'pt-BR': 'br',
      ru: 'ru',
      ko: 'kr',
      ar: 'sa',
      th: 'th',
      vi: 'vn',
      tr: 'tr',
      sv: 'se',
    };
    for (let i = 1; i <= expectedAllLangs.length; i++) {
      const nextCode = expectedAllLangs[i % expectedAllLangs.length];
      app.toggleUiLang();
      expect(app.state.lang).toBe(nextCode);
      expect(document.documentElement.lang).toBe(nextCode);
      expect(langBtn.querySelector(`[data-flag-icon="${expectedFlags[nextCode]}"]`)).not.toBeNull();
      if (nextCode === 'th') {
        expect(document.getElementById('primary-nav')!.textContent).toContain('ศึกประลอง');
      } else if (nextCode === 'vi') {
        expect(document.getElementById('primary-nav')!.textContent).toContain('GIAO TRANH');
      } else if (nextCode === 'zh-TW') {
        expect(document.getElementById('primary-nav')!.textContent).toContain('遭遇戰');
      } else if (nextCode === 'ko') {
        expect(document.getElementById('primary-nav')!.textContent).toContain('캠페인');
      }
    }
    expect(app.state.lang).toBe('en');

    // Settings -> Launcher tab displays all 13 language buttons in engine order and switches cleanly
    mocks.saveConfig.mockClear();
    app.openAccountModal('launcher');
    const settingsLangBtns = Array.from(document.querySelectorAll<HTMLButtonElement>('[data-ui-lang]'));
    expect(settingsLangBtns.map((b) => b.dataset.uiLang)).toEqual(expectedAllLangs);
    for (const code of expectedAllLangs) {
      expect(document.querySelector(`[data-ui-lang="${code}"] [data-flag-icon="${expectedFlags[code]}"]`)).not.toBeNull();
    }
    document.querySelector<HTMLButtonElement>('[data-ui-lang="th"]')!.click();
    expect(app.state.lang).toBe('th');
    expect(document.documentElement.lang).toBe('th');
    expect(document.getElementById('modal-root')!.textContent).toContain('ภาษาที่แสดง');
    document.querySelector<HTMLButtonElement>('[data-ui-lang="vi"]')!.click();
    expect(app.state.lang).toBe('vi');
    expect(document.documentElement.lang).toBe('vi');
    expect(document.getElementById('modal-root')!.textContent).toContain('Ngôn ngữ hiển thị');
    document.querySelector<HTMLButtonElement>('[data-ui-lang="pt-BR"]')!.click();
    expect(app.state.lang).toBe('pt-BR');
    expect(document.documentElement.lang).toBe('pt-BR');
    expect(document.getElementById('modal-root')!.textContent).toContain('Português (Brasil)');
    document.querySelector<HTMLButtonElement>('[data-ui-lang="de"]')!.click();
    expect(app.state.lang).toBe('de');
    expect(document.documentElement.lang).toBe('de');
    expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ uiLang: 'de' }));
    expect(document.getElementById('modal-root')!.textContent).toContain('Anzeigesprache');
    app.closeModal();

    // Static chrome tooltips & aria-labels are localized in German
    expect(document.getElementById('chat-translate-sel')?.getAttribute('title')).toBe('Übers.: Aus');
    expect(document.getElementById('chat-close-btn')?.getAttribute('aria-label')).toBe('Chat schließen');
    expect(document.getElementById('chat-resize-handle')?.getAttribute('title')).toBe('Ziehen zum Ändern der Größe');

    // Command Palette renders German commands & direct language choices for all 13 languages in engine order
    app.openCommandPalette();
    const cmdText = document.getElementById('modal-root')!.textContent || '';
    expect(cmdText).toContain('Mehrspieler-Lobby erstellen');
    expect(cmdText).toContain('Kommandantenprofil & Rangabzeichen');
    expect(cmdText).toContain('Anzeigesprache durchschalten');
    const cmdLabels = Array.from(document.querySelectorAll('#modal-root [data-cmd-pos]')).map(
      (el) => el.textContent || ''
    );
    const enIdx = cmdLabels.findIndex((t) => t.includes('Language: English (EN)'));
    const zhCnIdx = cmdLabels.findIndex((t) => t.includes('简体中文'));
    const zhTwIdx = cmdLabels.findIndex((t) => t.includes('繁體中文'));
    const deIdx = cmdLabels.findIndex((t) => t.includes('Deutsch'));
    const ptBrIdx = cmdLabels.findIndex((t) => t.includes('Português (Brasil)'));
    const arIdx = cmdLabels.findIndex((t) => t.includes('العربية'));
    const svIdx = cmdLabels.findIndex((t) => t.includes('Svenska'));
    expect(enIdx).toBeGreaterThan(-1);
    expect(zhCnIdx).toBeGreaterThan(enIdx);
    expect(zhTwIdx).toBeGreaterThan(zhCnIdx);
    expect(deIdx).toBeGreaterThan(zhTwIdx);
    expect(ptBrIdx).toBeGreaterThan(deIdx);
    expect(arIdx).toBeGreaterThan(ptBrIdx);
    expect(svIdx).toBeGreaterThan(arIdx);
    app.closeModal();

    // Unrecognized language falls back to DEFAULT_UI_LANG ('en')
    app.setUiLang('xx-INVALID' as never);
    expect(app.state.lang).toBe('en');
    expect(document.documentElement.lang).toBe('en');
    app.setUiLang('de');

    // Updates Center renders German headings
    app.openUpdatesCenter();
    expect(document.getElementById('modal-root')!.textContent).toContain('Updates & Versionshinweise');
    app.closeModal();

    // Extended 30-color German tooltip localization & Skirmish/Room/QuickMatch country flags
    app.state.skirmish.seats[0].colorIndex = 9;
    app.setTopSection('skirmish', 'skirmish');
    expect(document.querySelector<HTMLButtonElement>('[data-sk-color-btn]')?.getAttribute('title')).toBe('Burgunderrot');
    app.state.skirmish.seats[0].colorIndex = 4;
    app.renderAll();
    expect(document.querySelector<HTMLButtonElement>('[data-sk-color-btn]')?.getAttribute('title')).toBe('Orange');

    // Changing country in Skirmish updates its adjacent inline flag icon and renders flags inside custom select menu
    const skCountrySel = document.querySelector<HTMLSelectElement>('[data-sk-country]')!;
    expect(skCountrySel.parentElement?.querySelector('[data-flag-icon]')).not.toBeNull();
    skCountrySel.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true }));
    expect(document.querySelector('#vera-select-menu [data-flag-icon="us"]')).not.toBeNull();
    expect(document.querySelector('#vera-select-menu [data-flag-icon="de"]')).not.toBeNull();
    expect(document.querySelector('#vera-select-menu [data-flag-icon="soviet"]')).not.toBeNull();
    expect(document.querySelector('#vera-select-menu [data-flag-icon="yuri"]')).not.toBeNull();
    document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    const germanyOpt = Array.from(skCountrySel.options).find((o) => o.dataset.flag === 'de')!;
    skCountrySel.value = germanyOpt.value;
    skCountrySel.dispatchEvent(new Event('change'));
    expect(skCountrySel.parentElement?.querySelector('[data-flag-icon="de"]')).not.toBeNull();

    // Chat translation customSelect menu aligns flagless "Off" option with an 18px spacer beside 3:2 flagged languages
    const cTransSel = document.getElementById('chat-translate-sel') as HTMLSelectElement;
    cTransSel.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true }));
    const cTransOpts = Array.from(document.querySelectorAll('#vera-select-menu [role="option"]'));
    expect(cTransOpts[0]?.querySelector('span.w-\\[18px\\]')).not.toBeNull();
    expect(document.querySelector('#vera-select-menu [data-flag-icon="us"]')).not.toBeNull();
    expect(document.querySelector('#vera-select-menu [data-flag-icon="de"]')).not.toBeNull();
    document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));

    // Room Studio and Quick Match render country flags beside selectors and update on change
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.activeRoom.joined = true;
    app.setTopSection('multiplayer', 'room');
    // Toolbar <select> triggers use w-auto + min-w so boosted zh-CN / th / vi labels never clip
    expect(document.getElementById('room-teams-sel')?.classList.contains('w-auto')).toBe(true);
    expect(document.getElementById('room-max-sel')?.classList.contains('w-auto')).toBe(true);
    const roomCountrySel = document.querySelector<HTMLSelectElement>('[data-seat-country]')!;
    expect(roomCountrySel.parentElement?.querySelector('[data-flag-icon]')).not.toBeNull();
    roomCountrySel.value = 'Germany';
    roomCountrySel.dispatchEvent(new Event('change'));
    expect(document.querySelector<HTMLSelectElement>('[data-seat-country]')!.parentElement?.querySelector('[data-flag-icon="de"]')).not.toBeNull();

    // Verify Thai (th) & Vietnamese (vi) full view localization across primary views & modals (zero leaked English toolbar strings)
    app.setUiLang('th');
    app.setTopSection('multiplayer', 'lobbies');
    expect(document.getElementById('lobby-cat-select')?.classList.contains('w-auto')).toBe(true);
    app.state.online.liveMatches = [
      {
        match_id: 'th-watch-1',
        name: 'Thai Live Match',
        map: 'Heck Freezes Over',
        mode: 'Battle',
        players: 2,
        names: ['Halvor', 'Kironix'],
        room_summary: { map: 'Heck Freezes Over', teams: [0, 1] },
      },
    ];
    app.setTopSection('multiplayer', 'watch');
    expect(document.getElementById('main-stage')!.textContent).toContain('แชร์');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Team 1');
    const prevUserBadge = app.state.user.badge;
    app.state.user.badge = '';
    app.setTopSection('multiplayer', 'leaderboard');
    expect(document.getElementById('main-stage')!.textContent).toContain('ตารางอันดับ');
    expect(document.getElementById('main-stage')!.textContent).toContain('ไม่จัดอันดับ');
    app.state.user.badge = prevUserBadge;
    app.setTopSection('library', 'library');
    expect(document.getElementById('main-stage')!.textContent).toContain('นำเข้าแผนที่…');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Import Maps…');
    app.setTopSection('replays', 'replays');
    expect(document.getElementById('main-stage')!.textContent).toContain('เฉพาะที่เล่นได้');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Playable Only');
    app.setTopSection('campaign', 'campaign');
    expect(document.getElementById('main-stage')!.textContent).toContain('ซานฟรานซิสโก');
    app.openRandomMapModal('skirmish');
    expect(document.getElementById('modal-root')!.textContent).toContain('พื้นฐาน');
    expect(document.getElementById('modal-root')!.textContent).toContain('ขั้นสูง');
    app.closeModal();

    app.setUiLang('vi');
    app.setTopSection('skirmish', 'skirmish');
    expect(document.getElementById('sk-teams-sel')?.classList.contains('w-auto')).toBe(true);
    app.setTopSection('library', 'library');
    expect(document.getElementById('main-stage')!.textContent).toContain('Nhập bản đồ…');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Import Maps…');
    app.setTopSection('replays', 'replays');
    expect(document.getElementById('main-stage')!.textContent).toContain('Chỉ bản phát được');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Playable Only');
    app.openRandomMapModal('skirmish');
    expect(document.getElementById('modal-root')!.textContent).toContain('Cơ bản');
    expect(document.getElementById('modal-root')!.textContent).toContain('Nâng cao');
    app.closeModal();

    app.setUiLang('de');
    app.state.activeRoom.joined = false;
    app.state.online.room.inRoom = false;
    app.state.online.connected = false;

    app.setTopSection('multiplayer', 'quickmatch');
    const qmCountrySel = document.getElementById('qm-country-sel') as HTMLSelectElement;
    expect(qmCountrySel.parentElement?.querySelector('[data-flag-icon]')).not.toBeNull();
    qmCountrySel.value = 'Germany';
    qmCountrySel.dispatchEvent(new Event('change'));
    expect(document.getElementById('qm-country-sel')!.parentElement?.querySelector('[data-flag-icon="de"]')).not.toBeNull();

    // Signing in via online auth passes uiLang: 'de' to backend (vera-language header)
    mocks.signInLobby.mockClear();
    mocks.signInLobby.mockResolvedValueOnce({
      connected: true,
      nickname: 'Halvor',
      streamMode: 'ws',
      isGuest: true,
      lobbyUrl: 'https://lobby.vera20k.org',
      features: [],
      motd: '',
    });
    app.openOnlineAuthModal('signin');
    document.getElementById('auth-guest-btn')!.click();
    await flushAsync();
    expect(mocks.signInLobby).toHaveBeenCalledWith(expect.objectContaining({ uiLang: 'de' }));

    // Create Room modal renders cleanly in German while connected
    app.openCreateRoomModal();
    expect(document.getElementById('modal-root')!.textContent).toContain('Mehrspieler-Lobby erstellen');
    app.closeModal();
    app.state.online.connected = false;

    // Cycle through every main view in German and verify German headings + zero undefined/duplicate IDs
    app.state.activeRoom.joined = true;
    const views: Array<{ top: 'campaign' | 'skirmish' | 'multiplayer' | 'library' | 'replays'; sub: string; expectText: string }> = [
      { top: 'multiplayer', sub: 'lobbies', expectText: 'OFFENE LOBBYS' },
      { top: 'multiplayer', sub: 'room', expectText: 'MATCH STARTEN' },
      { top: 'multiplayer', sub: 'quickmatch', expectText: 'RANGLISTEN-SCHNELLSPIEL' },
      { top: 'multiplayer', sub: 'watch', expectText: 'LIVE-MATCHES ANSEHEN' },
      { top: 'multiplayer', sub: 'leaderboard', expectText: 'RANGLISTE' },
      { top: 'multiplayer', sub: 'profile', expectText: 'Porträt:' },
      { top: 'library', sub: 'maps', expectText: 'Lokale Karten' },
      { top: 'library', sub: 'mods', expectText: 'MODS & REGELPRÜFUNG' },
      { top: 'replays', sub: 'replays', expectText: 'LETZTE REPLAYS' },
      { top: 'campaign', sub: 'campaign', expectText: 'KAMPAGNE' },
      { top: 'skirmish', sub: 'skirmish', expectText: 'OFFLINE-GEFECHT' },
    ];
    for (const v of views) {
      if (v.sub === 'room') {
        app.state.online.connected = true;
        app.state.online.room.inRoom = true;
        app.state.online.room.isHost = true;
      }
      app.setTopSection(v.top, v.sub);
      const stageText = document.getElementById('main-stage')!.textContent || '';
      expect(stageText, `View ${v.sub} should render German heading`).toContain(v.expectText);
      expect(stageText, `View ${v.sub} must not render literal undefined`).not.toContain('undefined');
      if (v.sub === 'lobbies') {
        expect(stageText).not.toContain('1 seated');
      }
      const ids = Array.from(document.querySelectorAll('[id]')).map((el) => el.id);
      const dupes = ids.filter((id, i) => ids.indexOf(id) !== i);
      expect(dupes, `View ${v.sub} must have no duplicate DOM IDs`).toEqual([]);
      if (v.sub === 'room') {
        app.state.online.room.isHost = false;
        app.state.online.room.inRoom = false;
        app.state.online.connected = false;
      }
    }
    app.state.activeRoom.joined = false;

    // ?lang=de URL query parameter takes precedence over persisted cfg.uiLang: 'en'
    const origHref = window.location.href;
    window.history.replaceState({}, '', '/?lang=de');
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: '/usr/local/bin/vera20k',
      ra2Dir: '/Games/RA2',
      customMapsDir: null,
      playerName: 'Halvor',
      activeMod: null,
      uiLang: 'en',
      translateLang: 'Off',
      lobbyUrl: 'https://lobby.vera20k.org',
      avatarId: 'vanguard',
    });
    await app.boot();
    await flushAsync();
    expect(app.state.lang).toBe('de');
    expect(document.documentElement.lang).toBe('de');
    window.history.replaceState({}, '', origHref);

    // Restore clean English default state
    app.setUiLang('en');
    app.closeLangMenu();
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('auto-detects OS/WebView locale on first run, falls back to English, and preserves saved uiLang preferences', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);

    const origLangDesc = Object.getOwnPropertyDescriptor(navigator, 'language');
    const origLangsDesc = Object.getOwnPropertyDescriptor(navigator, 'languages');
    const setSystemLocales = (languages: string[], language = languages[0] ?? 'en-US') => {
      Object.defineProperty(navigator, 'languages', { value: languages, configurable: true });
      Object.defineProperty(navigator, 'language', { value: language, configurable: true });
    };

    const coldBoot = async (
      cfg: Parameters<typeof mocks.loadConfig.mockResolvedValueOnce>[0],
      sysLocales: string[]
    ) => {
      setSystemLocales(sysLocales);
      mountFreshDom();
      app.state.lang = 'en';
      document.documentElement.lang = 'en';
      mocks.loadConfig.mockResolvedValueOnce(cfg);
      await app.boot();
      await flushAsync();
    };

    try {
      // Cold boot without persisted config auto-detects OS locale (German, Traditional Chinese, Korean, Portuguese)
      // and leaves savedUiLang null so unrelated settings edits do not freeze the auto-detected locale
      await coldBoot(null, ['de-DE', 'en-US']);
      expect(app.state.lang).toBe('de');
      expect(app.state.savedUiLang).toBeNull();
      expect(document.documentElement.lang).toBe('de');
      expect(document.querySelector('#lang-toggle-btn [data-flag-icon="de"]')).not.toBeNull();
      expect(document.getElementById('primary-nav')!.textContent).toContain('GEFECHT');
      mocks.saveConfig.mockClear();
      await app.persistConfig();
      expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ uiLang: null }));

      await coldBoot(null, ['zh-Hant-TW', 'en-US']);
      expect(app.state.lang).toBe('zh-TW');
      expect(document.documentElement.lang).toBe('zh-TW');
      expect(document.querySelector('#lang-toggle-btn [data-flag-icon="tw"]')).not.toBeNull();
      expect(document.getElementById('primary-nav')!.textContent).toContain('遭遇戰');

      await coldBoot(null, ['ko-KR']);
      expect(app.state.lang).toBe('ko');
      expect(document.documentElement.lang).toBe('ko');
      expect(document.querySelector('#lang-toggle-btn [data-flag-icon="kr"]')).not.toBeNull();

      await coldBoot(null, ['pt-BR']);
      expect(app.state.lang).toBe('pt-BR');
      expect(document.documentElement.lang).toBe('pt-BR');
      expect(document.querySelector('#lang-toggle-btn [data-flag-icon="br"]')).not.toBeNull();

      // Unsupported OS locales fall back cleanly to English
      await coldBoot(null, ['fr-FR', 'ja-JP']);
      expect(app.state.lang).toBe('en');
      expect(document.documentElement.lang).toBe('en');
      expect(document.querySelector('#lang-toggle-btn [data-flag-icon="us"]')).not.toBeNull();
      expect(document.getElementById('primary-nav')!.textContent).toContain('CAMPAIGN');
      expect(document.getElementById('primary-nav')!.textContent).toContain('SKIRMISH');

      // Empty or null uiLang in persisted config auto-detects from OS locale
      await coldBoot(
        {
          veraBin: '/usr/local/bin/vera20k',
          ra2Dir: '/Games/RA2',
          customMapsDir: null,
          playerName: 'Commander',
          activeMod: null,
          uiLang: '',
          translateLang: 'Off',
          lobbyUrl: 'https://lobby.vera20k.org',
          avatarId: 'vanguard',
        },
        ['sv-SE', 'en-US']
      );
      expect(app.state.lang).toBe('sv');
      expect(document.documentElement.lang).toBe('sv');

      // Unsupported uiLang in persisted config falls back to OS locale (and 'en' when OS is unsupported)
      await coldBoot(
        {
          veraBin: '/usr/local/bin/vera20k',
          ra2Dir: '/Games/RA2',
          customMapsDir: null,
          playerName: 'Commander',
          activeMod: null,
          uiLang: 'fr',
          translateLang: 'Off',
          lobbyUrl: 'https://lobby.vera20k.org',
          avatarId: 'vanguard',
        },
        ['fr-FR']
      );
      expect(app.state.lang).toBe('en');
      expect(document.documentElement.lang).toBe('en');

      // Explicit saved uiLang preference (including zh-CN and ar) overrides the OS locale on boot
      await coldBoot(
        {
          veraBin: '/usr/local/bin/vera20k',
          ra2Dir: '/Games/RA2',
          customMapsDir: null,
          playerName: 'Commander',
          activeMod: null,
          uiLang: 'zh-CN',
          translateLang: 'Off',
          lobbyUrl: 'https://lobby.vera20k.org',
          avatarId: 'vanguard',
        },
        ['en-US']
      );
      expect(app.state.lang).toBe('zh-CN');
      expect(document.documentElement.lang).toBe('zh-CN');
      expect(document.querySelector('#lang-toggle-btn [data-flag-icon="cn"]')).not.toBeNull();
      expect(document.getElementById('primary-nav')!.textContent).toContain('战役');

      await coldBoot(
        {
          veraBin: '/usr/local/bin/vera20k',
          ra2Dir: '/Games/RA2',
          customMapsDir: null,
          playerName: 'Commander',
          activeMod: null,
          uiLang: 'ar',
          translateLang: 'Off',
          lobbyUrl: 'https://lobby.vera20k.org',
          avatarId: 'vanguard',
        },
        ['en-US']
      );
      expect(app.state.lang).toBe('ar');
      expect(app.state.savedUiLang).toBe('ar');
      expect(document.documentElement.lang).toBe('ar');
      expect(document.querySelector('#lang-toggle-btn [data-flag-icon="sa"]')).not.toBeNull();

      // ?lang=de URL override over saved uiLang: 'en' renders German without overwriting saved 'en' on persistConfig()
      const origHref = window.location.href;
      window.history.replaceState({}, '', `${window.location.pathname}?lang=de`);
      try {
        await coldBoot(
          {
            veraBin: '/usr/local/bin/vera20k',
            ra2Dir: '/Games/RA2',
            customMapsDir: null,
            playerName: 'Commander',
            activeMod: null,
            uiLang: 'en',
            translateLang: 'Off',
            lobbyUrl: 'https://lobby.vera20k.org',
            avatarId: 'vanguard',
          },
          ['en-US']
        );
        expect(app.state.lang).toBe('de');
        expect(app.state.savedUiLang).toBe('en');
        mocks.saveConfig.mockClear();
        await app.persistConfig();
        expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ uiLang: 'en' }));
      } finally {
        window.history.replaceState({}, '', origHref);
      }
    } finally {
      if (origLangDesc) {
        Object.defineProperty(navigator, 'language', origLangDesc);
      } else {
        delete (navigator as unknown as Record<string, unknown>).language;
      }
      if (origLangsDesc) {
        Object.defineProperty(navigator, 'languages', origLangsDesc);
      } else {
        delete (navigator as unknown as Record<string, unknown>).languages;
      }
      app.setUiLang('en');
      mocks.isTauriRuntime.mockReturnValue(false);
    }
  });

  it('controls Claimed by the Void menu music via boot hydration, top bar toggle, Settings slider, German i18n, and auto-pause while VERA20k runs', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: null,
      ra2Dir: null,
      playerName: 'Halvor',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      customMapsDir: null,
      hideOnLaunch: false,
      menuMusicEnabled: true,
      menuMusicVolume: 45,
    });
    await app.boot();
    expect(app.isStartupChooserOpen()).toBe(true);
    expect(app.menuMusicController.shouldPlay()).toBe(false);
    await app.enterFullLauncherFromChooser();
    mocks.saveConfig.mockClear();
    expect(app.state.engine.menuMusicEnabled).toBe(true);
    expect(app.state.engine.menuMusicVolume).toBe(45);

    const musicBtn = document.getElementById('menu-music-btn') as HTMLButtonElement;
    expect(musicBtn).not.toBeNull();
    expect(musicBtn.getAttribute('aria-pressed')).toBe('true');
    expect(musicBtn.title).toContain('Claimed by the Void');
    expect(app.menuMusicController.shouldPlay()).toBe(true);

    // All 5 locales localize menu music controls cleanly without stale 2-track wording
    const staleTwoTrackPattern = /Loops both launcher themes|两首主题|beide Launcher-Themen|ทั้งสองเพลง|hai bản nhạc/i;
    for (const loc of ['de', 'zh-CN', 'th', 'vi'] as const) {
      app.setUiLang(loc);
      app.openAccountModal('launcher');
      assertNoDuplicateIds(`settings/launcher-menu-music-${loc}`);
      const modalText = document.getElementById('modal-root')!.textContent || '';
      expect(modalText, `${loc} should not keep stale 2-track wording`).not.toMatch(staleTwoTrackPattern);
      if (loc === 'de') {
        expect(musicBtn.title).toContain('Menümusik: Claimed by the Void');
        expect(modalText).toContain('Hauptmenü-Musik');
      } else if (loc === 'zh-CN') {
        expect(musicBtn.title).toContain('主菜单音乐：Claimed by the Void');
      }
      app.closeModal();
    }
    app.setUiLang('en');

    // Clicking top bar toggle mutes music and persists config
    musicBtn.click();
    expect(app.state.engine.menuMusicEnabled).toBe(false);
    expect(musicBtn.getAttribute('aria-pressed')).toBe('false');
    expect(app.menuMusicController.shouldPlay()).toBe(false);
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({ menuMusicEnabled: false, menuMusicVolume: 45 })
    );

    // Command palette exposes Main Menu Music toggle and re-enables music
    app.openCommandPalette();
    const paletteBtns = Array.from(document.querySelectorAll<HTMLButtonElement>('#modal-root button'));
    const musicCmdBtn = paletteBtns.find((b) => b.textContent?.includes('Toggle Main Menu Music'));
    expect(musicCmdBtn).toBeDefined();
    musicCmdBtn!.click();
    expect(app.state.engine.menuMusicEnabled).toBe(true);
    expect(app.menuMusicController.shouldPlay()).toBe(true);

    // Settings -> Launcher tab defaults to the 2-track playlist, with an optional toggle for bonus rock/metal tracks
    app.openAccountModal('launcher');
    assertNoDuplicateIds('settings/launcher-menu-music');
    const modal = document.getElementById('modal-root')!;
    expect(modal.textContent).toContain('Claimed by the Void');
    expect(modal.textContent).toContain('Target Position');
    expect(modal.querySelector('[data-music-track-idx="2"]')).toBeNull();
    expect(modal.querySelector('[data-music-track-idx="3"]')).toBeNull();
    expect(document.getElementById('ln-music-track-badge')!.textContent).toContain('1/2 · Claimed by the Void');

    const extraTracksCb = document.getElementById('ln-music-extra-tracks') as HTMLInputElement;
    expect(extraTracksCb).not.toBeNull();
    expect(extraTracksCb.checked).toBe(false);

    // Toggling bonus tracks updates pills in-place without destroying unsaved Discord App ID input or checkbox node
    const discordAppInput = document.getElementById('ln-discord-app-id') as HTMLInputElement;
    discordAppInput.value = '123456789012345678';

    // Enabling the optional bonus tracks toggle adds Circuits (#3) and Anemo (#4) and persists config
    extraTracksCb.checked = true;
    extraTracksCb.dispatchEvent(new Event('change'));
    assertNoDuplicateIds('settings/launcher-menu-music-extra-on');
    expect(document.getElementById('ln-music-extra-tracks')).toBe(extraTracksCb);
    expect((document.getElementById('ln-discord-app-id') as HTMLInputElement).value).toBe('123456789012345678');
    expect(app.state.engine.menuMusicExtraTracks).toBe(true);
    expect(mocks.saveConfig).toHaveBeenLastCalledWith(
      expect.objectContaining({ menuMusicExtraTracks: true })
    );

    const trackBadge = document.getElementById('ln-music-track-badge')!;
    expect(trackBadge.textContent).toContain('1/4 · Claimed by the Void');
    const track1Btn = modal.querySelector('[data-music-track-idx="0"]') as HTMLButtonElement;
    const track2Btn = modal.querySelector('[data-music-track-idx="1"]') as HTMLButtonElement;
    const track3Btn = modal.querySelector('[data-music-track-idx="2"]') as HTMLButtonElement;
    const track4Btn = modal.querySelector('[data-music-track-idx="3"]') as HTMLButtonElement;
    const nextTrackBtn = document.getElementById('ln-music-next') as HTMLButtonElement;
    expect(track1Btn.getAttribute('aria-pressed')).toBe('true');
    expect(track2Btn.getAttribute('aria-pressed')).toBe('false');
    expect(track3Btn.getAttribute('aria-pressed')).toBe('false');
    expect(track4Btn.getAttribute('aria-pressed')).toBe('false');
    expect(nextTrackBtn).not.toBeNull();

    // Selecting Track #3 switches to Circuits and updates badge, pills (including hover classes), credit & header tooltip
    const trackCredit = document.getElementById('ln-music-track-credit')!;
    const trackLicenseBtn = document.getElementById('ln-music-track-license') as HTMLButtonElement;
    const trackSourceBtn = document.getElementById('ln-music-track-source') as HTMLButtonElement;
    expect(trackCredit.textContent).toContain('vitalezzz');
    expect(trackLicenseBtn.textContent).toBe('CC0 1.0');
    expect(trackLicenseBtn.dataset.url).toBe('https://creativecommons.org/publicdomain/zero/1.0/');

    track3Btn.click();
    expect(app.menuMusicController.getTrackIndex()).toBe(2);
    expect(app.menuMusicController.getTrack().title).toBe('Circuits');
    expect(trackBadge.textContent).toContain('3/4 · Circuits');
    expect(trackCredit.textContent).toContain('Alexander Nakarada');
    expect(trackLicenseBtn.textContent).toBe('CC BY 4.0');
    expect(trackLicenseBtn.dataset.url).toBe('https://creativecommons.org/licenses/by/4.0/');
    expect(trackSourceBtn.textContent).toBe('creatorchords.com');
    expect(trackSourceBtn.dataset.url).toBe('https://creatorchords.com/music/circuits/');
    mocks.openExternalUrl.mockClear();
    trackLicenseBtn.click();
    expect(mocks.openExternalUrl).toHaveBeenLastCalledWith('https://creativecommons.org/licenses/by/4.0/');
    trackSourceBtn.click();
    expect(mocks.openExternalUrl).toHaveBeenLastCalledWith('https://creatorchords.com/music/circuits/');
    expect(track1Btn.getAttribute('aria-pressed')).toBe('false');
    expect(track3Btn.getAttribute('aria-pressed')).toBe('true');
    expect(track1Btn.classList.contains('hover:border-[#58adff]/60')).toBe(true);
    expect(track1Btn.classList.contains('hover:text-white')).toBe(true);
    expect(track3Btn.classList.contains('hover:border-[#58adff]/60')).toBe(false);
    expect(track3Btn.classList.contains('hover:text-white')).toBe(false);
    expect(musicBtn.title).toContain('Circuits [3/4]');

    // Selecting Track #4 switches to Anemo and updates credit source & license URLs
    track4Btn.click();
    expect(app.menuMusicController.getTrackIndex()).toBe(3);
    expect(app.menuMusicController.getTrack().title).toBe('Anemo');
    expect(trackBadge.textContent).toContain('4/4 · Anemo');
    expect(trackCredit.textContent).toContain('Alexander Nakarada');
    expect(trackLicenseBtn.textContent).toBe('CC BY 4.0');
    expect(trackLicenseBtn.dataset.url).toBe('https://creativecommons.org/licenses/by/4.0/');
    expect(trackSourceBtn.dataset.url).toBe('https://creatorchords.com/music/anemo/');
    trackSourceBtn.click();
    expect(mocks.openExternalUrl).toHaveBeenLastCalledWith('https://creatorchords.com/music/anemo/');
    expect(musicBtn.title).toContain('Anemo [4/4]');

    // Disabling the optional toggle while on Anemo cleanly returns to Track #1 (1/2) and hides extra pills
    extraTracksCb.checked = false;
    extraTracksCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.menuMusicExtraTracks).toBe(false);
    expect(app.menuMusicController.getTrack().title).toBe('Claimed by the Void');
    expect(document.getElementById('ln-music-track-badge')!.textContent).toContain('1/2 · Claimed by the Void');
    expect(modal.querySelector('[data-music-track-idx="2"]')).toBeNull();
    expect(mocks.saveConfig).toHaveBeenLastCalledWith(
      expect.objectContaining({ menuMusicExtraTracks: false })
    );

    // External toggle while Settings is open also updates pills, checkbox, and badge in-place
    app.setMenuMusicExtraTracks(true);
    expect(extraTracksCb.checked).toBe(true);
    expect(modal.querySelector('[data-music-track-idx="2"]')).not.toBeNull();
    expect(modal.querySelector('[data-music-track-idx="3"]')).not.toBeNull();
    const trackBadge4 = document.getElementById('ln-music-track-badge')!;
    const trackCredit4 = document.getElementById('ln-music-track-credit')!;
    const track1Btn4 = modal.querySelector('[data-music-track-idx="0"]') as HTMLButtonElement;
    const track2Btn4 = modal.querySelector('[data-music-track-idx="1"]') as HTMLButtonElement;
    const track4Btn4 = modal.querySelector('[data-music-track-idx="3"]') as HTMLButtonElement;
    const nextTrackBtn4 = document.getElementById('ln-music-next') as HTMLButtonElement;

    // Live Settings sync when controller advances automatically via onStateChange while Settings is open
    app.menuMusicController.selectTrack(3, false);
    expect(trackBadge4.textContent).toContain('4/4 · Anemo');
    expect(trackCredit4.textContent).toContain('Alexander Nakarada');
    app.menuMusicController.selectTrack(0, false);
    expect(trackBadge4.textContent).toContain('1/4 · Claimed by the Void');
    expect(trackCredit4.textContent).toContain('vitalezzz');
    expect(track1Btn4.getAttribute('aria-pressed')).toBe('true');
    expect(track4Btn4.getAttribute('aria-pressed')).toBe('false');
    expect(track1Btn4.classList.contains('hover:border-[#58adff]/60')).toBe(false);
    expect(track4Btn4.classList.contains('hover:border-[#58adff]/60')).toBe(true);

    // Clicking Next advances Track #1 -> #2 -> #3 -> #4 and loops back to #1
    nextTrackBtn4.click();
    expect(app.menuMusicController.getTrackIndex()).toBe(1);
    expect(trackBadge4.textContent).toContain('2/4 · Target Position');
    nextTrackBtn4.click();
    expect(app.menuMusicController.getTrackIndex()).toBe(2);
    expect(trackBadge4.textContent).toContain('3/4 · Circuits');
    nextTrackBtn4.click();
    expect(app.menuMusicController.getTrackIndex()).toBe(3);
    expect(trackBadge4.textContent).toContain('4/4 · Anemo');
    nextTrackBtn4.click();
    expect(app.menuMusicController.getTrackIndex()).toBe(0);
    expect(trackBadge4.textContent).toContain('1/4 · Claimed by the Void');
    expect(musicBtn.title).toContain('Claimed by the Void [1/4]');

    const volSlider = document.getElementById('ln-music-vol') as HTMLInputElement;
    const musicCb = document.getElementById('ln-music-enabled') as HTMLInputElement;
    expect(volSlider).not.toBeNull();
    expect(musicCb).not.toBeNull();
    expect(musicCb.getAttribute('aria-label')).toBe('Main Menu Music');

    // Dragging slider to 0% reflects Off in Settings; clicking Track #2 at 0% restores default 35% & syncs slider/checkbox
    volSlider.value = '0';
    volSlider.dispatchEvent(new Event('input'));
    expect(musicCb.checked).toBe(false);
    expect(app.menuMusicController.shouldPlay()).toBe(false);

    track2Btn4.click();
    expect(app.state.engine.menuMusicEnabled).toBe(true);
    expect(app.state.engine.menuMusicVolume).toBe(35);
    expect(volSlider.value).toBe('35');
    expect(document.getElementById('ln-music-vol-val')!.textContent).toBe('35%');
    expect(volSlider.style.getPropertyValue('--pos')).toBe('35%');
    expect(musicCb.checked).toBe(true);
    expect(mocks.saveConfig).toHaveBeenLastCalledWith(
      expect.objectContaining({ menuMusicEnabled: true, menuMusicVolume: 35, menuMusicExtraTracks: true })
    );

    // Dragging slider back to 0% and checking enable restores default 35%
    volSlider.value = '0';
    volSlider.dispatchEvent(new Event('input'));
    expect(musicCb.checked).toBe(false);
    musicCb.checked = true;
    musicCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.menuMusicEnabled).toBe(true);
    expect(app.state.engine.menuMusicVolume).toBe(35);
    expect(volSlider.value).toBe('35');

    // Unchecking then selecting Track #2 re-enables music on Target Position and persists config
    musicCb.checked = false;
    musicCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.menuMusicEnabled).toBe(false);
    track2Btn4.click();
    expect(app.state.engine.menuMusicEnabled).toBe(true);
    expect(musicCb.checked).toBe(true);
    expect(app.menuMusicController.getTrack().title).toBe('Target Position');
    expect(mocks.saveConfig).toHaveBeenLastCalledWith(
      expect.objectContaining({ menuMusicEnabled: true, menuMusicVolume: 35, menuMusicExtraTracks: true })
    );

    // Unchecking then dragging slider above 0% immediately enables music & updates header tooltip on input
    musicCb.checked = false;
    musicCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.menuMusicEnabled).toBe(false);
    volSlider.value = '65';
    volSlider.dispatchEvent(new Event('input'));
    expect(app.state.engine.menuMusicEnabled).toBe(true);
    expect(musicCb.checked).toBe(true);
    expect(musicBtn.title).toContain('(65%)');

    volSlider.dispatchEvent(new Event('change'));
    expect(app.state.engine.menuMusicVolume).toBe(65);
    expect(mocks.saveConfig).toHaveBeenLastCalledWith(
      expect.objectContaining({ menuMusicEnabled: true, menuMusicVolume: 65 })
    );
    app.closeModal();

    // Command Palette exposes Next Main Menu Music Track and advances Track #2 -> #3 (Circuits) -> #4 (Anemo) -> #1
    app.openCommandPalette();
    const nextCmdBtn = Array.from(document.querySelectorAll<HTMLButtonElement>('#modal-root button')).find((b) =>
      b.textContent?.includes('Next Main Menu Music Track')
    );
    expect(nextCmdBtn).toBeDefined();
    expect(nextCmdBtn!.textContent).toContain('Circuits');
    nextCmdBtn!.click();
    expect(app.menuMusicController.getTrack().title).toBe('Circuits');
    expect(musicBtn.title).toContain('Circuits [3/4]');

    app.openCommandPalette();
    const nextCmdBtn2 = Array.from(document.querySelectorAll<HTMLButtonElement>('#modal-root button')).find((b) =>
      b.textContent?.includes('Next Main Menu Music Track')
    );
    expect(nextCmdBtn2!.textContent).toContain('Anemo');
    nextCmdBtn2!.click();
    expect(app.menuMusicController.getTrack().title).toBe('Anemo');
    expect(musicBtn.title).toContain('Anemo [4/4]');

    app.openCommandPalette();
    const nextCmdBtn3 = Array.from(document.querySelectorAll<HTMLButtonElement>('#modal-root button')).find((b) =>
      b.textContent?.includes('Next Main Menu Music Track')
    );
    expect(nextCmdBtn3!.textContent).toContain('Claimed by the Void');
    nextCmdBtn3!.click();
    expect(app.menuMusicController.getTrack().title).toBe('Claimed by the Void');
    expect(musicBtn.title).toContain('Claimed by the Void [1/4]');

    // Auto-pauses when VERA20k is running and resumes on exit
    app.state.engine.running = {
      pid: 4242,
      mode: 'skirmish',
      label: 'Skirmish',
      runDir: '/tmp/run',
      startedEpochMs: Date.now(),
    };
    app.syncMenuMusicState();
    expect(app.menuMusicController.isPausedBy('engine-running')).toBe(true);
    expect(app.menuMusicController.shouldPlay()).toBe(false);

    app.handleEngineExit({
      pid: 4242,
      mode: 'skirmish',
      label: 'Skirmish',
      exitCode: 0,
      result: 'quit',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 30,
      frames: 450,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    expect(app.menuMusicController.isPausedBy('engine-running')).toBe(false);
    expect(app.menuMusicController.shouldPlay()).toBe(true);

    // Boot hydration with menuMusicExtraTracks: true directly restores the 4-track playlist
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: null,
      ra2Dir: null,
      playerName: 'Commander',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      customMapsDir: null,
      hideOnLaunch: false,
      menuMusicEnabled: true,
      menuMusicVolume: 40,
      menuMusicExtraTracks: true,
    });
    await app.boot();
    expect(app.state.engine.menuMusicExtraTracks).toBe(true);
    expect(app.menuMusicController.getTracks()).toHaveLength(4);
    expect(musicBtn.title).toContain('[1/4]');
    app.openAccountModal('launcher');
    expect((document.getElementById('ln-music-extra-tracks') as HTMLInputElement).checked).toBe(true);
    expect(document.querySelectorAll('#ln-music-track-pills [data-music-track-idx]').length).toBe(4);
    app.closeModal();

    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('keeps top navigation, segmented tabs, and filter toggle button metrics stable on click', async () => {
    // 1. Button variants (.btn-amber, .btn-cobalt, .btn-steel) share identical computed letter-spacing
    const rawCss = fs.readFileSync(path.join(repoRoot, 'src/styles.css'), 'utf8');
    const inlineCss = rawCss
      .replace(/^@import\b[^;]*;\s*/gm, '')
      .replace(/@theme\s*\{[\s\S]*?\n\}/g, '');
    const styleEl = document.createElement('style');
    styleEl.textContent = inlineCss;
    document.head.appendChild(styleEl);
    const probeWrap = document.createElement('div');
    probeWrap.innerHTML =
      '<button class="btn-amber">A</button><button class="btn-cobalt">B</button><button class="btn-steel">C</button>';
    document.body.appendChild(probeWrap);
    try {
      const amberLs = window.getComputedStyle(probeWrap.querySelector('.btn-amber')!).letterSpacing;
      const cobaltLs = window.getComputedStyle(probeWrap.querySelector('.btn-cobalt')!).letterSpacing;
      const steelLs = window.getComputedStyle(probeWrap.querySelector('.btn-steel')!).letterSpacing;
      expect(amberLs).toBeTruthy();
      expect(amberLs).not.toBe('normal');
      expect(amberLs).not.toBe('0px');
      expect(cobaltLs).toBe(amberLs);
      expect(steelLs).toBe(amberLs);
    } finally {
      probeWrap.remove();
      styleEl.remove();
    }

    // 2. Primary nav MULTIPLAYER tab stays shrink-0 with no live-dot shifting its width
    app.state.activeRoom.joined = true;
    app.setTopSection('campaign', 'campaign');
    const mpTabInactive = document.querySelector<HTMLButtonElement>('#primary-nav [data-top="multiplayer"]')!;
    expect(mpTabInactive.querySelector('[data-top-live-dot], .live-dot')).toBeNull();
    expect(mpTabInactive.classList.contains('shrink-0')).toBe(true);

    // 3. Online Maps category, player, and Hide Installed buttons preserve font-semibold and label on toggle
    app.state.online.catalog = {
      revision: 1,
      total: 2,
      maps: [
        {
          sha256: '1'.repeat(64),
          name: 'Alpha Map',
          fileName: 'alpha.map',
          players: 2,
          byteLength: 100_000,
          categories: ['standard'],
          installed: true,
        },
        {
          sha256: '2'.repeat(64),
          name: 'Beta Map',
          fileName: 'beta.map',
          players: 4,
          byteLength: 120_000,
          categories: ['standard'],
          installed: false,
        },
      ],
    };
    app.state.mapLibView = 'online';
    app.setTopSection('library', 'maps');

    const hideBtnBefore = document.getElementById('ml-online-hide-installed') as HTMLButtonElement;
    const hideLabelBefore = hideBtnBefore.textContent;
    expect(hideBtnBefore.classList.contains('font-semibold')).toBe(true);
    expect(hideBtnBefore.getAttribute('aria-pressed')).toBe('false');
    hideBtnBefore.click();
    const hideBtnAfter = document.getElementById('ml-online-hide-installed') as HTMLButtonElement;
    expect(hideBtnAfter.textContent).toBe(hideLabelBefore);
    expect(hideBtnAfter.classList.contains('font-semibold')).toBe(true);
    expect(hideBtnAfter.getAttribute('aria-pressed')).toBe('true');

    document.querySelectorAll<HTMLButtonElement>('[data-ml-online-cat], [data-ml-online-players]').forEach((btn) => {
      expect(btn.classList.contains('font-semibold')).toBe(true);
    });

    // 4. Local Maps favorites toggle keeps constant font-semibold
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.mapLibView = 'local';
    app.renderAll();
    const favBefore = document.getElementById('ml-fav-toggle') as HTMLButtonElement;
    expect(favBefore.classList.contains('font-semibold')).toBe(true);
    expect(favBefore.classList.contains('font-bold')).toBe(false);
    favBefore.click();
    const favAfter = document.getElementById('ml-fav-toggle') as HTMLButtonElement;
    expect(favAfter.classList.contains('font-semibold')).toBe(true);
    expect(favAfter.classList.contains('font-bold')).toBe(false);

    // 5. Replays Playable Only toggle keeps stable label & constant font-semibold on click
    app.state.localReplays = [
      {
        filename: 'match1.json.gz',
        path: '/replays/match1.json.gz',
        sizeBytes: 12_000,
        modifiedEpochMs: 1_700_000_000_000,
        playable: true,
        mapName: 'Heck Frozen',
        tickHz: 60,
        version: 4,
        ticksHint: 3600,
        compressed: true,
      },
      {
        filename: 'diag_dump.json.gz',
        path: '/replays/diag_dump.json.gz',
        sizeBytes: 4_000,
        modifiedEpochMs: 1_700_000_000_001,
        playable: false,
        mapName: '',
        tickHz: 0,
        version: 0,
        ticksHint: null,
        compressed: true,
      },
    ];
    app.setTopSection('replays', 'replays');
    const rpBefore = document.getElementById('rp-playable-toggle') as HTMLButtonElement;
    const rpLabelBefore = rpBefore.textContent;
    expect(rpBefore.classList.contains('font-semibold')).toBe(true);
    rpBefore.click();
    const rpAfter = document.getElementById('rp-playable-toggle') as HTMLButtonElement;
    expect(rpAfter.textContent).toBe(rpLabelBefore);
    expect(rpAfter.classList.contains('font-semibold')).toBe(true);

    // 6. Critic invariants: lang button is a fixed rem-scaled 3:2 full-bleed flag tile, top-auth/rerun-probe/batch-hd/prof-refresh use stable-label-btn,
    //    and Chat unread dot & RMG Advanced dot use absolute positioning
    const langBtnStable = document.getElementById('lang-toggle-btn') as HTMLButtonElement;
    expect(langBtnStable.classList.contains('lang-flag-btn')).toBe(true);
    expect(langBtnStable.classList.contains('w-[3.375rem]')).toBe(true);
    expect(langBtnStable.classList.contains('xl:w-[3.75rem]')).toBe(true);
    expect(langBtnStable.classList.contains('overflow-hidden')).toBe(true);
    expect(langBtnStable.getAttribute('aria-label')).toContain('EN');
    expect(langBtnStable.title).toContain('EN');
    expect(langBtnStable.querySelector('.lang-flag-gloss')).not.toBeNull();
    const langCoverSvg = langBtnStable.querySelector<SVGSVGElement>('[data-flag-icon="us"]')!;
    expect(langCoverSvg).not.toBeNull();
    expect(langCoverSvg.getAttribute('preserveAspectRatio')).toBe('xMidYMid slice');
    const langLabel = langBtnStable.querySelector<HTMLElement>('[data-lang-label]')!;
    expect(langLabel).not.toBeNull();
    expect(langLabel.classList.contains('sr-only')).toBe(true);

    // 7. Map preview anti-flicker invariants:
    //    (a) setHtmlPreservingImages recycles already-decoded <img> DOM nodes across innerHTML updates and strips map-fade
    const box = document.createElement('div');
    box.innerHTML = '<div><img src="data:image/png;base64,AAA" alt="Old" class="map-fade foo" /></div>';
    const origImg = box.querySelector('img')!;
    Object.defineProperty(origImg, 'complete', { value: true, configurable: true });
    Object.defineProperty(origImg, 'naturalWidth', { value: 800, configurable: true });
    app.setHtmlPreservingImages(
      box,
      '<section><img src="data:image/png;base64,AAA" alt="Updated" data-extra="1" class="map-fade bar" /></section>'
    );
    const recycledImg = box.querySelector('img')!;
    expect(recycledImg).toBe(origImg);
    expect(recycledImg.getAttribute('alt')).toBe('Updated');
    expect(recycledImg.getAttribute('data-extra')).toBe('1');
    expect(recycledImg.classList.contains('bar')).toBe(true);
    expect(recycledImg.classList.contains('map-fade')).toBe(false);

    //    (b) Open Lobbies & Quick Match only apply .map-fade when preview src changes, never on repeat background renders
    mocks.isTauriRuntime.mockReturnValue(false);
    app.resetPreviewStabilityState();
    app.setTopSection('multiplayer', 'lobbies');
    const lobbyInspectorImg1 = document.querySelector<HTMLImageElement>('#main-stage .map-art-frame img')!;
    expect(lobbyInspectorImg1.classList.contains('map-fade')).toBe(true);
    app.renderAll();
    const lobbyInspectorImg2 = document.querySelector<HTMLImageElement>('#main-stage .map-art-frame img')!;
    expect(lobbyInspectorImg2.classList.contains('map-fade')).toBe(false);

    app.setTopSection('multiplayer', 'quickmatch');
    const qmImg1 = document.querySelector<HTMLImageElement>('#qm-pool-preview-btn img')!;
    expect(qmImg1.classList.contains('map-fade')).toBe(true);
    Object.defineProperty(qmImg1, 'complete', { value: true, configurable: true });
    Object.defineProperty(qmImg1, 'naturalWidth', { value: 640, configurable: true });
    app.renderAll();
    const qmImg2 = document.querySelector<HTMLImageElement>('#qm-pool-preview-btn img')!;
    expect(qmImg2).toBe(qmImg1);
    expect(qmImg2.classList.contains('map-fade')).toBe(false);

    //    (c) Online Map Library remembers loaded preview URLs so re-renders stay opacity-100 with hidden skeleton
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.catalog = {
      revision: 1,
      total: 1,
      maps: [
        {
          sha256: 'a'.repeat(64),
          name: 'Flicker Test Arena',
          fileName: 'flicker.map',
          players: 2,
          byteLength: 120_000,
          categories: ['standard'],
          installed: false,
        },
      ],
    };
    app.state.mapLibView = 'online';
    app.setTopSection('library', 'maps');
    const onlineImg1 = document.querySelector<HTMLImageElement>('[data-online-preview-img]')!;
    expect(onlineImg1.classList.contains('opacity-0')).toBe(true);
    onlineImg1.dispatchEvent(new Event('load'));
    expect(onlineImg1.classList.contains('opacity-100')).toBe(true);
    // Re-render stage (e.g. background snapshot or filter toggle): stays opacity-100 with skeleton hidden immediately
    app.renderAll();
    const onlineImg2 = document.querySelector<HTMLImageElement>('[data-online-preview-img]')!;
    const onlineSkel2 = document.querySelector<HTMLElement>('[data-online-preview-skeleton]')!;
    expect(onlineImg2.classList.contains('opacity-100')).toBe(true);
    expect(onlineImg2.classList.contains('opacity-0')).toBe(false);
    expect(onlineSkel2.classList.contains('hidden')).toBe(true);

    //    (d) HD preview completion while an HD-listening modal is open defers stage re-render until closeModal()
    const deferredSkMap: LocalMapEntry = {
      path: '/maps/deferred_hd_duel.map',
      filename: 'deferred_hd_duel.map',
      name: 'Deferred HD Duel',
      maxPlayers: 2,
      theater: 'Snow',
      sizeBytes: 98_000,
      source: 'vera-maps',
      modifiedEpochMs: 1_700_000_000_000,
    };
    let resolveDeferredHd: ((val: HdMapPreview) => void) | null = null;
    app.resetPreviewStabilityState();
    mocks.renderMapPreview.mockReset();
    mocks.renderMapPreview.mockImplementation(
      (_bin?: string, _ra2?: string, mapPath?: string) =>
        mapPath === deferredSkMap.path
          ? new Promise<HdMapPreview>((resolve) => {
              resolveDeferredHd = resolve;
            })
          : Promise.resolve(null as unknown as HdMapPreview)
    );
    app.state.online.room.inRoom = false;
    app.state.online.room.localMapPath = null;
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.localMaps = [deferredSkMap];
    app.state.hdPreviews = {};
    app.state.hdPreviewFailed.clear();
    app.state.hdPreviewLoading.clear();
    app.state.skirmish.mapPath = deferredSkMap.path;
    app.setTopSection('skirmish', 'skirmish');
    expect(mocks.renderMapPreview.mock.calls.map((c) => c[2])).toContain(deferredSkMap.path);
    expect(document.querySelector<HTMLImageElement>('#main-stage .map-art-frame img')).toBeNull();

    app.openSkirmishMapPickerModal();
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(false);
    resolveDeferredHd!({
      sha256: 'c'.repeat(64),
      dataUrl: 'data:image/png;base64,DEFERRED_HD',
      thumbDataUrl: 'data:image/png;base64,DEFERRED_THUMB',
      markers: [{ n: 1, x: 25, y: 75 }],
      cached: false,
    });
    await flushAsync();
    // Stage was suppressed while modal remained open, then refreshes cleanly on closeModal()
    expect(document.querySelector<HTMLImageElement>('#main-stage .map-art-frame img')).toBeNull();
    app.closeModal();
    expect(
      document.querySelector<HTMLImageElement>('#main-stage .map-art-frame img')!.getAttribute('src')
    ).toBe('data:image/png;base64,DEFERRED_HD');
    mocks.renderMapPreview.mockImplementation(async () => null);

    app.state.online.connected = false;
    app.renderAll();
    const topAuth = document.getElementById('top-auth-btn') as HTMLButtonElement;
    expect(topAuth.classList.contains('stable-label-btn')).toBe(true);
    expect(topAuth.dataset.sizeLabel).toBe('Connecting…');
    expect(topAuth.textContent).toBe('Sign In');

    app.setTopSection('library', 'mods');
    const probeBtn = document.getElementById('rerun-probe-btn') as HTMLButtonElement;
    expect(probeBtn.classList.contains('stable-label-btn')).toBe(true);
    expect(probeBtn.dataset.sizeLabel).toBe('Check rules');

    app.state.chatUnread.lobby = true;
    app.renderAll();
    const chatUnreadDot = document.querySelector<HTMLElement>('#ctab-lobby [data-chat-unread-dot]');
    expect(chatUnreadDot).not.toBeNull();
    expect(chatUnreadDot!.classList.contains('absolute')).toBe(true);

    app.openRandomMapModal();
    document.getElementById('rm-tab-adv')!.click();
    const useAdvChk = document.getElementById('rm-use-adv') as HTMLInputElement | null;
    if (useAdvChk) {
      useAdvChk.checked = true;
      useAdvChk.dispatchEvent(new Event('change'));
      const advTab = document.getElementById('rm-tab-adv')!;
      expect(advTab.textContent).toBe('Advanced');
      expect(advTab.querySelector('[data-rm-adv-dot]')?.classList.contains('absolute')).toBe(true);
    }
    app.closeModal();

    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('uses VERA20K Launcher across window config, HTML title, document.title, and Updates Center while preserving bundle identifier and OS upgrade paths', () => {
    const tauriConf = JSON.parse(
      fs.readFileSync(path.join(repoRoot, 'src-tauri/tauri.conf.json'), 'utf8')
    ) as {
      productName: string;
      identifier: string;
      app: { windows: Array<{ title: string }> };
      bundle?: {
        linux?: { deb?: { conflicts?: string[]; replaces?: string[] } };
        windows?: { nsis?: { installerHooks?: string } };
      };
      plugins?: { 'deep-link'?: { desktop?: { schemes?: string[] } } };
    };
    expect(tauriConf.productName).toBe('VERA20K Launcher');
    expect(tauriConf.app.windows[0]?.title).toBe('VERA20K Launcher');
    expect(tauriConf.identifier).toBe('org.yuriplanet.vera20k.desktop-launcher');
    expect(tauriConf.bundle?.linux?.deb?.conflicts).toEqual(
      expect.arrayContaining(['vera-20000-launcher', 'vera-20-000-launcher'])
    );
    expect(tauriConf.bundle?.linux?.deb?.replaces).toEqual(
      expect.arrayContaining(['vera-20000-launcher', 'vera-20-000-launcher'])
    );
    expect(tauriConf.bundle?.windows?.nsis?.installerHooks).toBe('nsis/hooks.nsh');
    const nsisHooks = fs.readFileSync(
      path.join(repoRoot, 'src-tauri', tauriConf.bundle!.windows!.nsis!.installerHooks!),
      'utf8'
    );
    expect(nsisHooks).toContain('!macro NSIS_HOOK_PREINSTALL');
    expect(nsisHooks).toContain('!macro NSIS_HOOK_POSTINSTALL');
    expect(nsisHooks).toContain('VERA 20000 LAUNCHER');
    expect(tauriConf.plugins?.['deep-link']?.desktop?.schemes).toEqual(['vera20k']);

    const parsedDoc = new DOMParser().parseFromString(indexHtml, 'text/html');
    expect(parsedDoc.title).toBe('VERA20K Launcher');

    for (const lang of ['en', 'de'] as const) {
      app.setUiLang(lang);
      expect(document.title).toBe('VERA20K Launcher');
      app.openUpdatesCenter();
      const modalText = document.getElementById('modal-root')?.textContent ?? '';
      expect(modalText).toContain('VERA20K Launcher');
      app.closeModal();
    }
    app.setUiLang('en');
  });

  it('hides Orbital Credits Roll UI entry points by default while keeping all wiring intact when enabled', async () => {
    const prevTauri = mocks.isTauriRuntime();
    const prevMatches = app.state.online.liveMatches;
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.online.connected = true;
      app.state.online.liveMatches = [];
      app.setUiLang('en');
      app.setTopSection('multiplayer', 'watch');

      // 0. Default hidden state (CREDITS_UI_ENABLED = false): every visible credits entry point is hidden
      expect(document.getElementById('watch-empty-panel')).not.toBeNull();
      expect(document.getElementById('watch-credits-showcase')).toBeNull();
      expect(document.getElementById('watch-header-credits-btn')).toBeNull();
      const hiddenOrbitBtn = document.getElementById('orbit-credits-btn') as HTMLButtonElement | null;
      expect(hiddenOrbitBtn).not.toBeNull();
      expect(hiddenOrbitBtn!.classList.contains('hidden')).toBe(true);
      expect(hiddenOrbitBtn!.classList.contains('inline-flex')).toBe(false);
      expect(hiddenOrbitBtn!.innerHTML).toBe('');
      expect(hiddenOrbitBtn!.onclick).toBeNull();
      app.togglePlanetView();
      expect(document.getElementById('orbit-view-actions')!.getAttribute('aria-hidden')).toBe('false');
      (document.getElementById('orbit-show-ui-btn') as HTMLButtonElement).click();
      expect(app.state.planetView).toBe(false);
      app.openAccountModal('launcher');
      expect(document.getElementById('ln-open-credits-btn')).toBeNull();
      expect(document.getElementById('modal-root')?.textContent).not.toContain('VERA20K Credits & Contributors');
      app.closeModal();
      app.openCommandPalette();
      const hiddenCmdBtns = [...document.querySelectorAll<HTMLButtonElement>('#cmd-list [data-cmd-pos]')];
      expect(hiddenCmdBtns.some((b) => b.textContent?.includes('Orbital Credits Roll'))).toBe(false);
      app.closeModal();

      // Enable Credits UI to verify all wiring remains intact in code
      app.setCreditsUiEnabled(true);
      app.setTopSection('multiplayer', 'watch');

      // 1. Empty Watch Live state embeds the Orbital Credits showcase & Replays shortcut inside the single empty panel box
      const emptyPanel = document.getElementById('watch-empty-panel');
      const creditsShowcase = document.getElementById('watch-credits-showcase');
      expect(emptyPanel).not.toBeNull();
      expect(emptyPanel!.classList.contains('floating-glass')).toBe(true);
      expect(creditsShowcase).not.toBeNull();
      expect(emptyPanel!.contains(creditsShowcase)).toBe(true);
      expect(creditsShowcase!.classList.contains('floating-glass')).toBe(false);
      expect(document.querySelectorAll('#main-stage .floating-glass').length).toBe(1);
      expect(document.getElementById('watch-open-credits-btn')).not.toBeNull();
      expect(document.getElementById('watch-open-replays-btn')).not.toBeNull();
      expect(document.getElementById('watch-header-credits-btn')).not.toBeNull();
      assertNoDuplicateIds('empty watch live unified panel (connected)');

      // Background renderAll() while staying on Watch Live keeps the current 6 spotlight cards steady,
      // while clicking Refresh or leaving & returning to Watch Live draws a fresh random spotlight.
      const readWatchSpotlight = () =>
        Array.from(document.querySelectorAll('#watch-credits-showcase .grid > div > div:first-child')).map(
          (el) => el.textContent?.trim() || ''
        );
      const spotlightBeforePoll = readWatchSpotlight();
      expect(spotlightBeforePoll.length).toBe(6);
      app.renderAll();
      expect(readWatchSpotlight()).toEqual(spotlightBeforePoll);

      let randSeed = 12345;
      const randomSpy = vi.spyOn(Math, 'random').mockImplementation(() => {
        randSeed = (Math.imul(1664525, randSeed) + 1013904223) >>> 0;
        return randSeed / 0x100000000;
      });
      try {
        document.getElementById('watch-empty-refresh')!.click();
        const spotlightAfterRefresh = readWatchSpotlight();
        expect(spotlightAfterRefresh.length).toBe(6);
        expect(spotlightAfterRefresh).not.toEqual(spotlightBeforePoll);
        // Controls stay wired after Refresh re-render
        expect(document.getElementById('watch-open-credits-btn')).not.toBeNull();

        app.setTopSection('replays', 'replays');
        app.setTopSection('multiplayer', 'watch');
        const spotlightAfterRevisit = readWatchSpotlight();
        expect(spotlightAfterRevisit.length).toBe(6);
        expect(spotlightAfterRevisit).not.toEqual(spotlightAfterRefresh);
      } finally {
        randomSpy.mockRestore();
      }

      // Signed-out empty Watch Live also keeps sign-in/guest actions and credits inside the single panel
      app.state.online.connected = false;
      app.setTopSection('multiplayer', 'watch');
      const signedOutPanel = document.getElementById('watch-empty-panel');
      expect(signedOutPanel).not.toBeNull();
      expect(signedOutPanel!.contains(document.getElementById('watch-empty-signin'))).toBe(true);
      expect(signedOutPanel!.contains(document.getElementById('watch-empty-guest'))).toBe(true);
      expect(signedOutPanel!.contains(document.getElementById('watch-credits-showcase'))).toBe(true);
      expect(document.querySelectorAll('#main-stage .floating-glass').length).toBe(1);
      assertNoDuplicateIds('empty watch live unified panel (signed out)');
      app.state.online.connected = true;
      app.setTopSection('multiplayer', 'watch');

      document.getElementById('watch-open-credits-btn')!.click();
      expect(app.creditsRollController.isOpen()).toBe(true);
      expect(document.body.classList.contains('credits-roll-active')).toBe(true);
      expect(document.getElementById('credits-roll-overlay')?.textContent).toContain('hrusten');
      expect(document.getElementById('credits-roll-overlay')?.textContent).toContain('Ares Contributors');
      app.closeCreditsRoll();
      expect(app.creditsRollController.isOpen()).toBe(false);

      // Replays shortcut jumps cleanly to Replays
      document.getElementById('watch-open-replays-btn')!.click();
      expect(app.state.topSection).toBe('replays');
      expect(app.state.subTab).toBe('replays');

      // 2. Orbit View exposes #orbit-credits-btn with proper aria-hidden toggling and #orbit-show-ui-btn exit
      const orbitActions = document.getElementById('orbit-view-actions')!;
      expect(orbitActions.getAttribute('aria-hidden')).toBe('true');
      app.togglePlanetView();
      expect(app.state.planetView).toBe(true);
      expect(orbitActions.getAttribute('aria-hidden')).toBe('false');
      const orbitCreditsBtn = document.getElementById('orbit-credits-btn') as HTMLButtonElement | null;
      expect(orbitCreditsBtn).not.toBeNull();
      orbitCreditsBtn!.click();
      expect(app.creditsRollController.isOpen()).toBe(true);
      expect(orbitActions.getAttribute('aria-hidden')).toBe('true');

      // Opening a modal (e.g. Command Palette) while credits are open closes credits cleanly first
      app.openCommandPalette();
      expect(app.creditsRollController.isOpen()).toBe(false);
      app.closeModal();

      expect(orbitActions.getAttribute('aria-hidden')).toBe('false');
      (document.getElementById('orbit-show-ui-btn') as HTMLButtonElement).click();
      expect(app.state.planetView).toBe(false);
      expect(orbitActions.getAttribute('aria-hidden')).toBe('true');

      // 3. Settings -> Launcher tab exposes #ln-open-credits-btn
      app.openAccountModal('launcher');
      const settingsCreditsBtn = document.getElementById('ln-open-credits-btn') as HTMLButtonElement | null;
      expect(settingsCreditsBtn).not.toBeNull();
      settingsCreditsBtn!.click();
      expect(document.getElementById('modal-root')?.classList.contains('hidden')).toBe(true);
      expect(app.creditsRollController.isOpen()).toBe(true);

      // syncMenuMusicState propagates music mute changes to open credits HUD
      app.state.engine.menuMusicEnabled = false;
      app.syncMenuMusicState();
      expect(document.getElementById('credits-music-toggle')?.textContent).toContain('Play Score');
      app.state.engine.menuMusicEnabled = true;
      app.syncMenuMusicState();
      app.closeCreditsRoll();

      // 4. Command Palette includes the Orbital Credits Roll action
      app.openCommandPalette();
      const cmdBtns = [...document.querySelectorAll<HTMLButtonElement>('#cmd-list [data-cmd-pos]')];
      const creditsCmd = cmdBtns.find((b) => b.textContent?.includes('Orbital Credits Roll'));
      expect(creditsCmd).toBeTruthy();
      creditsCmd!.click();
      expect(app.creditsRollController.isOpen()).toBe(true);
      app.closeCreditsRoll();

      // 5. Non-empty Watch Live still offers #watch-header-credits-btn
      app.state.online.liveMatches = [
        {
          match_id: 'live-1',
          name: 'Pro 1v1',
          map_name: 'Heck Freeze Over',
          players: ['Alpha', 'Beta'],
          watchers: 2,
          max_watchers: 16,
          delay_seconds: 120,
        } as any,
      ];
      app.setTopSection('multiplayer', 'watch');
      expect(document.getElementById('watch-empty-panel')).toBeNull();
      expect(document.getElementById('watch-credits-showcase')).toBeNull();
      const headerCreditsBtn = document.getElementById('watch-header-credits-btn') as HTMLButtonElement | null;
      expect(headerCreditsBtn).not.toBeNull();
      headerCreditsBtn!.click();
      expect(app.creditsRollController.isOpen()).toBe(true);
      app.closeCreditsRoll();
    } finally {
      app.setCreditsUiEnabled(false);
      app.closeCreditsRoll();
      app.closeModal();
      if (app.state.planetView) app.togglePlanetView();
      app.state.online.liveMatches = prevMatches;
      app.state.online.connected = false;
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
    }
  });
});

describe('Startup reveal', () => {
  beforeAll(async () => {
    // Boot creates the globe controller (the mock here) that the reveal waits for. It boots as an
    // already revealed launcher, so no reveal of its own runs on into the tests.
    app.setAppRevealState('revealed');
    mocks.isTauriRuntime.mockReturnValue(false);
    await app.boot();
  });

  /** Puts the page back in its startup state, once any reveal an earlier boot started has ended. */
  async function startCovered(): Promise<HTMLElement> {
    await vi.waitFor(() => expect(app.appRevealState()).not.toBe('revealing'), { timeout: 2000 });
    app.setAppRevealState('booting');
    const root = document.documentElement;
    root.classList.remove('app-revealing');
    root.classList.add('app-booting');
    return root;
  }

  it('shows the window and lifts the cover only once the globe and the pictures in view are ready', async () => {
    const root = await startCovered();
    const art = document.createElement('img');
    art.setAttribute('src', '/assets/art/lobby.webp');
    art.getBoundingClientRect = () => ({ top: 10, left: 10, bottom: 210, right: 310, width: 300, height: 200 }) as DOMRect;
    let artDecoded!: () => void;
    art.decode = () => new Promise<void>((resolve) => (artDecoded = resolve));
    document.body.appendChild(art);
    let globeDrawn!: () => void;
    mockEarthCtrl.whenFirstFrame.mockReturnValueOnce(new Promise<void>((resolve) => (globeDrawn = resolve)));
    vi.useFakeTimers();
    try {
      const reveal = app.revealWhenReady();
      await vi.advanceTimersByTimeAsync(200);
      globeDrawn();
      await vi.advanceTimersByTimeAsync(150);
      expect(mocks.revealMainWindow, 'still waiting for the picture').not.toHaveBeenCalled();
      expect(root.classList.contains('app-booting')).toBe(true);

      artDecoded();
      await vi.advanceTimersByTimeAsync(200);
      await reveal;
      expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
      expect(root.classList.contains('app-booting')).toBe(false);
      expect(root.classList.contains('app-revealing')).toBe(true);

      await vi.advanceTimersByTimeAsync(400);
      expect(root.classList.contains('app-revealing')).toBe(false);
      expect(app.appRevealState()).toBe('revealed');
    } finally {
      vi.useRealTimers();
    }
  });

  it('shows the launcher after a short cap when the globe never finishes', async () => {
    const root = await startCovered();
    mockEarthCtrl.whenFirstFrame.mockReturnValueOnce(new Promise<void>(() => {}));
    vi.useFakeTimers();
    try {
      void app.revealWhenReady();
      await vi.advanceTimersByTimeAsync(1400);
      expect(mocks.revealMainWindow).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(800);
      expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
      expect(root.classList.contains('app-booting')).toBe(false);
      expect(app.appRevealState()).toBe('revealed');

      // Only the first reveal does anything.
      await app.revealApp();
      await app.revealWhenReady();
      expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('reveals the launcher once, after the saved settings have rendered', async () => {
    const root = await startCovered();
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.lang = 'zh-CN';
    let langAtReveal = '';
    mocks.revealMainWindow.mockImplementationOnce(async () => {
      langAtReveal = document.documentElement.lang;
    });
    mocks.loadConfig.mockResolvedValue({
      veraBin: '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      ra2Dir: '/games/ra2',
      playerName: 'Halvor',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      customMapsDir: null,
      hideOnLaunch: false,
    });
    mocks.detectInstall.mockResolvedValue({
      veraBin: '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      ra2Dir: '/games/ra2',
      ra2Valid: true,
      platform: 'macos',
      isAppBundle: true,
      veraDataDir: '/opt/vera20k',
    });

    await app.boot();
    await vi.waitFor(() => expect(app.appRevealState()).toBe('revealed'), { timeout: 2000 });
    expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
    expect(langAtReveal).toBe('en');
    expect(root.classList.contains('app-booting')).toBe(false);
  });

  it('waits only briefly for a picture whose decode never finishes', async () => {
    const root = await startCovered();
    const art = document.createElement('img');
    art.setAttribute('src', '/assets/art/lobby.webp');
    art.getBoundingClientRect = () => ({ top: 10, left: 10, bottom: 210, right: 310, width: 300, height: 200 }) as DOMRect;
    art.decode = () => new Promise<void>(() => {});
    document.body.appendChild(art);
    vi.useFakeTimers();
    try {
      void app.revealWhenReady();
      await vi.advanceTimersByTimeAsync(300);
      expect(mocks.revealMainWindow).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(200);
      expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(500);
      expect(root.classList.contains('app-booting')).toBe(false);
      expect(app.appRevealState()).toBe('revealed');
    } finally {
      vi.useRealTimers();
    }
  });

  it('lifts the cover even if the window call never answers', async () => {
    const root = await startCovered();
    mocks.revealMainWindow.mockReturnValueOnce(new Promise<void>(() => {}));
    vi.useFakeTimers();
    try {
      void app.revealApp();
      await vi.advanceTimersByTimeAsync(400);
      expect(root.classList.contains('app-booting')).toBe(true);
      await vi.advanceTimersByTimeAsync(1000);
      expect(root.classList.contains('app-booting')).toBe(false);
      expect(app.appRevealState()).toBe('revealed');
      expect(app.menuMusicController.shouldPlay() || !app.state.engine.menuMusicEnabled).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });

  it('shows the launcher with the saved settings while a slow game folder search runs', async () => {
    const root = await startCovered();
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.lang = 'zh-CN';
    app.state.engine.ra2Valid = false;
    let langAtReveal = '';
    mocks.revealMainWindow.mockImplementationOnce(async () => {
      langAtReveal = document.documentElement.lang;
    });
    mocks.loadConfig.mockResolvedValue({
      veraBin: null,
      ra2Dir: null,
      playerName: 'Halvor',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      customMapsDir: null,
      hideOnLaunch: false,
    });
    let finishSearch!: (found: unknown) => void;
    mocks.detectInstall.mockReturnValueOnce(new Promise((resolve) => (finishSearch = resolve)));
    vi.useFakeTimers();
    try {
      const booting = app.boot();
      await vi.advanceTimersByTimeAsync(700);
      expect(mocks.revealMainWindow, 'still within the short wait for the search').not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(600);
      expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
      expect(langAtReveal).toBe('en');
      expect(app.state.engine.ra2Valid).toBe(false);

      finishSearch({
        veraBin: '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
        ra2Dir: '/games/ra2',
        ra2Valid: true,
        platform: 'macos',
        isAppBundle: true,
        veraDataDir: '/opt/vera20k',
      });
      await vi.advanceTimersByTimeAsync(500);
      await booting;
      expect(app.state.engine.ra2Dir).toBe('/games/ra2');
      expect(app.state.engine.ra2Valid).toBe(true);
      expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
      expect(root.classList.contains('app-booting')).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it('still shows the launcher when boot fails or stalls', async () => {
    const quiet = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      let root = await startCovered();
      mocks.isTauriRuntime.mockReturnValue(true);
      mocks.onEngineStarted.mockRejectedValueOnce(new Error('bridge down'));
      vi.useFakeTimers();
      try {
        app.startLauncher();
        await vi.advanceTimersByTimeAsync(600);
        expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
        expect(root.classList.contains('app-booting')).toBe(false);
        expect(app.appRevealState()).toBe('revealed');
      } finally {
        vi.useRealTimers();
      }

      root = await startCovered();
      mocks.revealMainWindow.mockClear();
      mocks.onEngineStarted.mockReturnValueOnce(new Promise<() => void>(() => {}));
      vi.useFakeTimers();
      try {
        app.startLauncher();
        await vi.advanceTimersByTimeAsync(9000);
        expect(mocks.revealMainWindow).not.toHaveBeenCalled();
        await vi.advanceTimersByTimeAsync(1600);
        expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
        expect(root.classList.contains('app-booting')).toBe(false);
        expect(app.appRevealState()).toBe('revealed');
      } finally {
        vi.useRealTimers();
      }
    } finally {
      quiet.mockRestore();
    }
  });
});

describe('Docked chat and online players', () => {
  const el = (id: string) => document.getElementById(id)!;
  const key = (target: HTMLElement, key: string) =>
    target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));

  it('opens a third column in multiplayer and remembers its visibility independently of Skirmish', async () => {
    await app.boot();
    app.setTopSection('multiplayer', 'lobbies');
    expect(el('chat-drawer').classList.contains('hidden')).toBe(false);
    expect(el('main-stage').querySelectorAll('.match-columns > .floating-glass')).toHaveLength(2);
    app.setTopSection('skirmish');
    expect(el('chat-drawer').classList.contains('hidden')).toBe(true);
    expect(el('main-stage').querySelector('.match-columns')).toBeNull();
    app.setTopSection('multiplayer', 'room');
    expect(el('main-stage').querySelectorAll('.match-columns > .floating-glass')).toHaveLength(2);
    expect(el('ctab-room').getAttribute('aria-pressed')).toBe('true');
    el('chat-close-btn').click();
    app.renderAll();
    app.setTopSection('skirmish');
    el('players-toggle-btn').click();
    app.setTopSection('multiplayer', 'lobbies');
    expect(el('chat-drawer').classList.contains('hidden')).toBe(true);
    expect(el('players-drawer').classList.contains('hidden')).toBe(true);
    app.setTopSection('skirmish');
    expect(el('players-drawer').classList.contains('hidden')).toBe(false);
  });

  it('adds chat after connecting without duplicating the sign-in prompt or discarding a collapsed column', () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.isSimulatedLobby.mockReturnValue(false);
    app.state.online.connected = false;
    app.setTopSection('multiplayer', 'lobbies');
    expect(el('chat-drawer').classList.contains('hidden')).toBe(true);
    app.state.online.connected = true;
    app.renderAll();
    expect(el('chat-drawer').classList.contains('hidden')).toBe(false);
    app.toggleChatDrawer(false);
    app.state.online.connected = false;
    app.renderAll();
    app.state.online.connected = true;
    app.renderAll();
    expect(el('chat-drawer').classList.contains('hidden')).toBe(true);
  });

  it('shares space with the current page and preserves a draft through switching, rerenders and Escape', async () => {
    await app.boot();
    app.setTopSection('multiplayer', 'lobbies');
    const stage = el('main-stage');
    const layout = el('play-layout');
    const input = el('bottom-chat-input') as HTMLInputElement;
    const search = el('lobby-filter-input');
    for (const id of ['main-stage', 'players-drawer', 'chat-drawer', 'social-bar']) {
      expect(el(id).parentElement).toBe(layout);
    }
    input.focus();
    input.value = 'Next map?';
    expect(el('chat-drawer').classList.contains('hidden')).toBe(false);
    expect(el('chat-toggle-btn').getAttribute('aria-expanded')).toBe('true');
    el('players-toggle-btn').click();
    expect(el('players-drawer').classList.contains('hidden')).toBe(false);
    expect(el('chat-drawer').classList.contains('hidden')).toBe(true);
    expect(el('chat-channel-prefix').getAttribute('aria-expanded')).toBe('false');
    el('chat-toggle-btn').click();
    expect(el('players-toggle-btn').getAttribute('aria-expanded')).toBe('false');
    expect(el('lobby-filter-input')).toBe(search);

    app.setTopSection('skirmish');
    expect(el('main-stage')).toBe(stage);
    expect(el('bottom-chat-input')).toBe(input);
    expect(input.value).toBe('Next map?');
    expect(el('chat-drawer').classList.contains('hidden')).toBe(true);
    el('chat-toggle-btn').click();
    el('sk-change-map').click();
    expect(el('modal-root').classList.contains('hidden')).toBe(false);
    key(window.document.body, 'Escape');
    expect(el('modal-root').classList.contains('hidden')).toBe(true);
    expect(el('chat-drawer').classList.contains('hidden')).toBe(false);
    input.focus();
    key(input, 'Escape');
    expect(el('chat-drawer').classList.contains('hidden')).toBe(true);
    expect(document.activeElement).toBe(el('chat-toggle-btn'));
    input.focus();
    expect(el('chat-drawer').classList.contains('hidden')).toBe(false);
    expect(input.value).toBe('Next map?');
    app.toggleChatDrawer(false);
  });

  it('resizes on the current axis and restores automatic sizing independently', async () => {
    await app.boot();
    app.toggleChatDrawer(true);
    const layout = el('play-layout');
    const panel = el('chat-drawer');
    const grip = el('chat-resize-handle');
    Object.defineProperties(panel, { offsetWidth: { value: 440 }, offsetHeight: { value: 200 } });
    Object.defineProperties(grip, { offsetWidth: { value: 440, configurable: true }, offsetHeight: { value: 12 } });
    grip.focus();
    key(grip, 'ArrowUp');
    expect(layout.style.getPropertyValue('--dock-height')).toBe('224px');
    Object.defineProperty(grip, 'offsetWidth', { value: 8 });
    key(grip, 'ArrowRight');
    expect(layout.style.getPropertyValue('--dock-width')).toBe('416px');
    key(grip, 'Home');
    expect(layout.style.getPropertyValue('--dock-width')).toBe('');
    expect(layout.style.getPropertyValue('--dock-height')).toBe('224px');
    el('players-toggle-btn').click();
    el('players-resize-handle').dispatchEvent(new MouseEvent('dblclick'));
    expect(layout.style.getPropertyValue('--dock-height')).toBe('');
    app.togglePlayersDrawer(false);
  });
});
