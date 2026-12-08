import { describe, expect, it, vi } from 'vitest';
import {
  UI_CLICK_COOLDOWN_MS,
  UI_CLICK_MAX_GAIN,
  UI_CLICK_MAX_LOAD_RETRIES,
  UI_CLICK_PLAYBACK_RATE,
  UI_CLICK_SOUND_URL,
  UiClickSoundPlayer,
  findUiClickTarget,
  uiClickGainForVolume,
  type UiClickAudioContextLike,
} from '../features/uiClickSound';

interface FakeSampleAudioRig {
  ctx: UiClickAudioContextLike;
  sources: Array<{
    buffer: AudioBuffer | null;
    playbackRateSets: Array<[number, number]>;
    startedArgs: Array<number[]>;
    disconnected: boolean;
    onended: (() => void) | null;
  }>;
  gains: Array<{
    setValues: Array<[number, number]>;
    disconnected: boolean;
  }>;
  decodeCalls: number;
  decodedInputBuffers: ArrayBuffer[];
  resumeCalls: number;
  resolveResume: () => void;
}

function createFakeSampleAudioContext(initialState: string = 'running'): FakeSampleAudioRig {
  const sources: FakeSampleAudioRig['sources'] = [];
  const gains: FakeSampleAudioRig['gains'] = [];
  const decodedInputBuffers: ArrayBuffer[] = [];
  let resolveResumeFn: (() => void) | null = null;

  const rig: FakeSampleAudioRig = {
    ctx: null as unknown as UiClickAudioContextLike,
    sources,
    gains,
    decodeCalls: 0,
    decodedInputBuffers,
    resumeCalls: 0,
    resolveResume: () => {
      rig.ctx.state = 'running';
      resolveResumeFn?.();
      resolveResumeFn = null;
    },
  };

  rig.ctx = {
    state: initialState,
    currentTime: 1.0,
    destination: {} as AudioDestinationNode,
    resume: vi.fn(
      () =>
        new Promise<void>((resolve) => {
          rig.resumeCalls += 1;
          if (rig.ctx.state === 'running') {
            resolve();
          } else {
            resolveResumeFn = resolve;
          }
        })
    ),
    decodeAudioData: vi.fn(async (buf: ArrayBuffer) => {
      rig.decodeCalls += 1;
      rig.decodedInputBuffers.push(buf);
      return { byteLength: buf.byteLength, duration: 0.016 } as unknown as AudioBuffer;
    }),
    createBufferSource: vi.fn(() => {
      const rec = {
        buffer: null as AudioBuffer | null,
        playbackRateSets: [] as Array<[number, number]>,
        startedArgs: [] as Array<number[]>,
        disconnected: false,
        onended: null as (() => void) | null,
      };
      sources.push(rec);
      return {
        get buffer() {
          return rec.buffer;
        },
        set buffer(b: AudioBuffer | null) {
          rec.buffer = b;
        },
        playbackRate: {
          setValueAtTime: vi.fn((val: number, time: number) => {
            rec.playbackRateSets.push([val, time]);
          }),
        },
        get onended() {
          return rec.onended;
        },
        set onended(fn: (() => void) | null) {
          rec.onended = fn;
        },
        connect: vi.fn(),
        disconnect: vi.fn(() => {
          rec.disconnected = true;
        }),
        start: vi.fn((...args: number[]) => {
          rec.startedArgs.push(args);
        }),
      } as unknown as AudioBufferSourceNode;
    }),
    createGain: vi.fn(() => {
      const rec = {
        setValues: [] as Array<[number, number]>,
        disconnected: false,
      };
      gains.push(rec);
      return {
        gain: {
          setValueAtTime: vi.fn((val: number, time: number) => {
            rec.setValues.push([val, time]);
          }),
        },
        connect: vi.fn(),
        disconnect: vi.fn(() => {
          rec.disconnected = true;
        }),
      } as unknown as GainNode;
    }),
  };

  return rig;
}

async function flushMicrotasks(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0));
}

describe('uiClickSound', () => {
  it('computes perceptual gain cleanly across volume boundaries', () => {
    expect(UI_CLICK_MAX_GAIN).toBeCloseTo(0.22, 5);
    expect(UI_CLICK_PLAYBACK_RATE).toBeCloseTo(0.68, 5);
    expect(uiClickGainForVolume(0)).toBe(0);
    expect(uiClickGainForVolume(-10)).toBe(0);
    expect(uiClickGainForVolume(70)).toBeCloseTo(Math.pow(0.7, 1.35) * UI_CLICK_MAX_GAIN, 5);
    expect(uiClickGainForVolume(100)).toBeCloseTo(UI_CLICK_MAX_GAIN, 5);
    expect(uiClickGainForVolume(140)).toBeCloseTo(UI_CLICK_MAX_GAIN, 5);
    expect(uiClickGainForVolume(Number.NaN)).toBeCloseTo(Math.pow(0.7, 1.35) * UI_CLICK_MAX_GAIN, 5);
    expect(UI_CLICK_SOUND_URL).toBe('/assets/audio/ui/tick-feather.wav');
  });

  it('classifies clickable controls accurately and skips disabled, silent, and non-interactive nodes', () => {
    document.body.innerHTML = `
      <div id="stage">
        <button id="btn-ok" class="btn-steel"><span>Save</span></button>
        <button id="btn-disabled" disabled>Disabled</button>
        <button id="btn-aria-disabled" aria-disabled="true">Aria Disabled</button>
        <button id="btn-class-disabled" class="is-disabled">Class Disabled</button>
        <button id="btn-not-allowed" class="cursor-not-allowed">Locked</button>
        <fieldset disabled><button id="btn-fieldset">Inside Disabled Fieldset</button></fieldset>
        <button id="audio-cues-btn">Mute</button>
        <button id="cue-test" data-audio-test="matchFound">Test</button>
        <button id="silent-btn" data-ui-click-silent="1"><span>Silent</span></button>
        <select id="sel-map"><option value="a">A</option></select>
        <select id="sel-disabled" disabled><option value="a">A</option></select>
        <input id="cb-opt" type="checkbox" />
        <input id="cb-silent" type="checkbox" data-ui-click-silent="1" />
        <input id="txt-chat" type="text" />
        <input id="rng-vol" type="range" />
        <a id="link-ok" href="https://example.com">Docs</a>
        <a id="link-bare">Not a link</a>
        <div id="row-lobby" data-lobby-row="room-1" class="lobby-row">
          <span id="row-title">Room A</span>
          <button id="row-disabled-btn" disabled>Full</button>
        </div>
        <div id="row-player" data-player-card="Halvor" class="lobby-row"><span>Halvor</span></div>
        <div id="row-map" data-pick-map="heck" class="lobby-row"><span>Heck</span></div>
        <div id="row-local-map" data-pick-local-map="/maps/a.yrm" class="lobby-row"><span>Local</span></div>
        <div id="row-replay-static" class="lobby-row">
          <span id="replay-meta">Replay Metadata</span>
          <button id="replay-play-btn">Play</button>
        </div>
        <div id="row-skirmish-hover" data-sk-hover-map="/maps/a.yrm" class="lobby-row">
          <span id="skirmish-badge">HD</span>
        </div>
        <div id="switch-opt" data-opt-toggle="shortGame"><span id="switch-label">Short Game</span></div>
        <div id="social-user" data-social-player="Halvor">Halvor</div>
        <p id="plain-text">Background text</p>
      </div>
    `;

    const btnOk = document.getElementById('btn-ok')!;
    expect(findUiClickTarget(btnOk)).toBe(btnOk);
    expect(findUiClickTarget(btnOk.querySelector('span'))).toBe(btnOk);
    expect(findUiClickTarget(btnOk.querySelector('span')!.firstChild)).toBe(btnOk);
    expect(findUiClickTarget(document.getElementById('sel-map'))?.id).toBe('sel-map');
    expect(findUiClickTarget(document.getElementById('cb-opt'))).toBe(document.getElementById('cb-opt'));
    expect(findUiClickTarget(document.getElementById('link-ok'))).toBe(document.getElementById('link-ok'));
    expect(findUiClickTarget(document.getElementById('row-title'))).toBe(document.getElementById('row-lobby'));
    expect(findUiClickTarget(document.getElementById('row-player')!.firstElementChild)).toBe(
      document.getElementById('row-player')
    );
    expect(findUiClickTarget(document.getElementById('row-map')!.firstElementChild)).toBe(
      document.getElementById('row-map')
    );
    expect(findUiClickTarget(document.getElementById('row-local-map')!.firstElementChild)).toBe(
      document.getElementById('row-local-map')
    );
    expect(findUiClickTarget(document.getElementById('replay-play-btn'))).toBe(
      document.getElementById('replay-play-btn')
    );
    expect(findUiClickTarget(document.getElementById('switch-label'))).toBe(document.getElementById('switch-opt'));
    expect(findUiClickTarget(document.getElementById('social-user'))).toBe(document.getElementById('social-user'));

    // Non-interactive .lobby-row containers (replays metadata, skirmish hover badges) stay silent
    expect(findUiClickTarget(document.getElementById('row-replay-static'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('replay-meta'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('row-skirmish-hover'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('skirmish-badge'))).toBeNull();

    // Disabled controls never click
    expect(findUiClickTarget(document.getElementById('btn-disabled'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('btn-aria-disabled'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('btn-class-disabled'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('btn-not-allowed'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('btn-fieldset'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('sel-disabled'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('row-disabled-btn'))).toBeNull();

    // Silent opt-outs never click
    expect(findUiClickTarget(document.getElementById('audio-cues-btn'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('cue-test'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('silent-btn')!.querySelector('span'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('cb-silent'))).toBeNull();

    // Non-interactive targets stay silent
    expect(findUiClickTarget(document.getElementById('txt-chat'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('rng-vol'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('link-bare'))).toBeNull();
    expect(findUiClickTarget(document.getElementById('plain-text'))).toBeNull();
    expect(findUiClickTarget(null)).toBeNull();
  });

  it('preloads the Feather Tick WAV, caches decoded AudioBuffer, respects cooldown, and disconnects cleanly', async () => {
    const rig = createFakeSampleAudioContext('running');
    const fetchedUrls: string[] = [];
    const fetchBuffer = vi.fn(async (url: string) => {
      fetchedUrls.push(url);
      return new ArrayBuffer(1458);
    });
    let nowMs = 1000;
    const player = new UiClickSoundPlayer({
      createAudioContext: () => rig.ctx,
      fetchBuffer,
      now: () => nowMs,
    });

    // Disabled or zero volume does nothing
    expect(player.play({ enabled: false, volume: 70 })).toBe(false);
    expect(player.play({ enabled: true, volume: 0 })).toBe(false);
    expect(rig.sources.length).toBe(0);

    // unlock() pre-fetches & pre-decodes tick-feather.wav
    player.unlock();
    await flushMicrotasks();
    expect(fetchedUrls).toEqual(['/assets/audio/ui/tick-feather.wav']);
    expect(rig.decodeCalls).toBe(1);

    // Synchronous zero-latency playback once pre-decoded
    expect(player.play({ enabled: true, volume: 70 })).toBe(true);
    expect(rig.sources.length).toBe(1);
    expect(rig.sources[0].playbackRateSets).toEqual([[UI_CLICK_PLAYBACK_RATE, rig.ctx.currentTime]]);
    expect(rig.sources[0].startedArgs[0]).toEqual([0]);
    expect(rig.gains[0].setValues[0][0]).toBeCloseTo(uiClickGainForVolume(70), 5);

    // Cooldown suppresses rapid double-fire; force bypasses cooldown & enabled=false
    nowMs += UI_CLICK_COOLDOWN_MS - 5;
    expect(player.play({ enabled: true, volume: 70 })).toBe(false);
    expect(player.play({ enabled: false, volume: 70 }, { force: true })).toBe(true);
    expect(rig.sources.length).toBe(2);
    expect(fetchBuffer).toHaveBeenCalledTimes(1);
    expect(rig.decodeCalls).toBe(1);

    // Voice completion disconnects both source and gain cleanly
    rig.sources[0].onended?.();
    expect(rig.sources[0].disconnected).toBe(true);
    expect(rig.gains[0].disconnected).toBe(true);

    // After cooldown expires, normal clicks play again
    nowMs += UI_CLICK_COOLDOWN_MS;
    expect(player.play({ enabled: true, volume: 70 })).toBe(true);
    expect(rig.sources.length).toBe(3);
  });

  it('defers safely on suspended contexts, drops stale resumes, and re-decodes from cached raw bytes after context close', async () => {
    const suspendedRig = createFakeSampleAudioContext('suspended');
    const freshRig = createFakeSampleAudioContext('running');
    let nextRig = suspendedRig;
    const fetchBuffer = vi.fn(async () => new ArrayBuffer(256));
    let nowMs = 5000;
    const player = new UiClickSoundPlayer({
      createAudioContext: () => nextRig.ctx,
      fetchBuffer,
      now: () => nowMs,
    });

    // Suspended context resumes + decodes and plays promptly when fresh
    expect(player.play({ enabled: true, volume: 70 })).toBe(false);
    expect(suspendedRig.resumeCalls).toBe(1);
    nowMs += 40;
    suspendedRig.resolveResume();
    await flushMicrotasks();
    expect(suspendedRig.sources.length).toBe(1);
    expect(fetchBuffer).toHaveBeenCalledTimes(1);

    // Stale resume (>= 220ms) is dropped cleanly
    suspendedRig.ctx.state = 'suspended';
    nowMs += 500;
    expect(player.play({ enabled: true, volume: 70 })).toBe(false);
    nowMs += 260;
    suspendedRig.resolveResume();
    await flushMicrotasks();
    expect(suspendedRig.sources.length).toBe(1);

    // Closed context is replaced and re-decoded from a copied ArrayBuffer without re-fetching
    const originalRaw = new ArrayBuffer(256);
    const copyRigA = createFakeSampleAudioContext('running');
    const copyRigB = createFakeSampleAudioContext('running');
    let activeCopyRig = copyRigA;
    const copyFetch = vi.fn(async () => originalRaw);
    const copyPlayer = new UiClickSoundPlayer({
      createAudioContext: () => activeCopyRig.ctx,
      fetchBuffer: copyFetch,
      now: () => nowMs,
    });
    // preload() fetches raw bytes without constructing an AudioContext yet
    const lazyCtor = vi.fn(() => activeCopyRig.ctx);
    const lazyPlayer = new UiClickSoundPlayer({
      createAudioContext: lazyCtor,
      fetchBuffer: copyFetch,
      now: () => nowMs,
    });
    lazyPlayer.preload();
    await flushMicrotasks();
    expect(lazyCtor).not.toHaveBeenCalled();
    expect(copyFetch).toHaveBeenCalledTimes(1);

    copyPlayer.unlock();
    await flushMicrotasks();
    expect(copyRigA.decodedInputBuffers[0]).not.toBe(originalRaw); // proves .slice(0) copy
    copyRigA.ctx.state = 'closed';
    activeCopyRig = copyRigB;
    copyPlayer.unlock();
    await flushMicrotasks();
    expect(copyRigB.decodedInputBuffers[0]).not.toBe(originalRaw);
    expect(copyRigB.decodedInputBuffers[0]).not.toBe(copyRigA.decodedInputBuffers[0]);

    suspendedRig.ctx.state = 'closed';
    nextRig = freshRig;
    nowMs += 100;
    expect(player.play({ enabled: true, volume: 70 })).toBe(false);
    await flushMicrotasks();
    expect(fetchBuffer).toHaveBeenCalledTimes(1);
    expect(freshRig.decodeCalls).toBe(1);
    expect(freshRig.sources.length).toBe(1);
  });

  it('bounds retries on persistent fetch/decode failures and supports legacy callback-only decodeAudioData', async () => {
    // 1. Persistent fetch failures stop retrying after UI_CLICK_MAX_LOAD_RETRIES
    const failFetchRig = createFakeSampleAudioContext('running');
    const failingFetch = vi.fn(async () => null);
    const failFetchPlayer = new UiClickSoundPlayer({
      createAudioContext: () => failFetchRig.ctx,
      fetchBuffer: failingFetch,
      now: () => 1000,
    });
    for (let i = 0; i < UI_CLICK_MAX_LOAD_RETRIES + 5; i++) {
      failFetchPlayer.unlock();
      await flushMicrotasks();
    }
    expect(failingFetch).toHaveBeenCalledTimes(UI_CLICK_MAX_LOAD_RETRIES);

    // 2. Persistent decode failures stop retrying per AudioContext, but recover on a fresh AudioContext
    const badDecodeRig = createFakeSampleAudioContext('running');
    const goodDecodeRig = createFakeSampleAudioContext('running');
    badDecodeRig.ctx.decodeAudioData = vi.fn(async () => {
      badDecodeRig.decodeCalls += 1;
      throw new Error('corrupt');
    });
    let currentRig = badDecodeRig;
    const decodeRetryPlayer = new UiClickSoundPlayer({
      createAudioContext: () => currentRig.ctx,
      fetchBuffer: async () => new ArrayBuffer(64),
      now: () => 2000,
    });
    for (let i = 0; i < UI_CLICK_MAX_LOAD_RETRIES + 4; i++) {
      decodeRetryPlayer.unlock();
      await flushMicrotasks();
    }
    expect(badDecodeRig.decodeCalls).toBe(UI_CLICK_MAX_LOAD_RETRIES);

    badDecodeRig.ctx.state = 'closed';
    currentRig = goodDecodeRig;
    decodeRetryPlayer.unlock();
    await flushMicrotasks();
    expect(goodDecodeRig.decodeCalls).toBe(1);
    expect(decodeRetryPlayer.play({ enabled: true, volume: 70 })).toBe(true);

    // 3. Legacy callback-only decodeAudioData (returning undefined) works cleanly
    const legacyRig = createFakeSampleAudioContext('running');
    legacyRig.ctx.decodeAudioData = vi.fn((_buf: ArrayBuffer, onSuccess?: (b: AudioBuffer) => void) => {
      legacyRig.decodeCalls += 1;
      onSuccess?.({ byteLength: 64, duration: 0.016 } as unknown as AudioBuffer);
    });
    const legacyPlayer = new UiClickSoundPlayer({
      createAudioContext: () => legacyRig.ctx,
      fetchBuffer: async () => new ArrayBuffer(64),
      now: () => 3000,
    });
    legacyPlayer.unlock();
    await flushMicrotasks();
    expect(legacyRig.decodeCalls).toBe(1);
    expect(legacyPlayer.play({ enabled: true, volume: 70 })).toBe(true);
    expect(legacyRig.sources.length).toBe(1);
  });
});
