import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { HdMapPreview, LocalMapEntry, MapCardPreview, ProbeResult } from '../backend/tauriBridge';
import { I18N } from '../i18n/translations';
import {
  assertNoDuplicateIds, flushAsync, mocks, mountFreshDom, resetLauncherState, sampleProbe,
  type LauncherTestApp,
} from './helpers/launcherHarness';

vi.mock('../backend/tauriBridge', async () => (await import('./helpers/launcherHarness')).mocks);
vi.mock('../earth/spinningEarth', async () => {
  const { mockEarthCtrl } = await import('./helpers/launcherHarness');
  return { initSpinningEarth: vi.fn(() => mockEarthCtrl) };
});

let app: LauncherTestApp;

beforeAll(async () => {
  (window as unknown as { __VERA_DISABLE_AUTOBOOT__?: boolean }).__VERA_DISABLE_AUTOBOOT__ = true;
  mountFreshDom();
  const mod = await import('../main');
  app = mod.__test;
});

beforeEach(() => {
  resetLauncherState(app);
});

afterEach(() => {
  app.stopTelemetryPoll();
});

describe('Skirmish, RMG, Maps, Mods, Replays & Drag-and-Drop', () => {
  it('draws each side from selectable countries on launch and keeps the saved choices', async () => {
    const { buildSavedSkirmishSetup, hydrateSkirmishSetup } = await import('../state/persistence');
    const sk = app.state.skirmish;
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.launchSkirmish.mockResolvedValueOnce({ pid: 44 });
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    sk.mapPath = '/maps/four.yrm';
    app.state.engine.liveProbeJson = {
      ...sampleProbe(),
      countries: [
        { index: 8, name: 'West', label: 'West', side: 0, selectable: true },
        { index: 2, name: 'East', label: 'East', side: 1, selectable: true },
        { index: 3, name: 'Hidden', label: 'Hidden', side: 0, selectable: false },
        { index: 6, name: 'Other', label: 'Other', side: 2, selectable: true },
        { index: 7, name: 'Unknown', label: 'Unknown', side: null, selectable: true },
      ],
    };
    sk.seats.push({ ...sk.seats[1], id: 'random', sideIndex: -1 }, { ...sk.seats[1], id: 'fixed', sideIndex: 6 });
    app.setTopSection('skirmish', 'skirmish');
    const menus = () => Array.from(document.querySelectorAll<HTMLSelectElement>('[data-sk-country]'));
    const [human, ai] = menus();
    expect(Array.from(human.options, o => o.textContent).slice(0, 3)).toEqual([
      'Random', 'Random Allies', 'Random Soviets',
    ]);
    human.value = '-2';
    human.dispatchEvent(new Event('change'));
    ai.value = '-3';
    ai.dispatchEvent(new Event('change'));
    expect([human.value, ai.value]).toEqual(['-2', '-3']);
    const saved = buildSavedSkirmishSetup();
    sk.seats[0].sideIndex = 0;
    hydrateSkirmishSetup(saved);
    app.renderAll();
    // Inspect the selected attributes written on reload, as in the speed menu tests.
    expect(menus().map(m => m.querySelector<HTMLOptionElement>('option[selected]')?.value))
      .toEqual(['-2', '-3', '-1', '6']);
    await app.triggerRealSkirmishLaunch();
    expect(mocks.launchSkirmish).toHaveBeenCalledWith(expect.objectContaining({
      selectableCountryIndices: [8, 2, 6, 7],
      seats: [8, 2, -1, 6].map(sideIndex => expect.objectContaining({ sideIndex })),
    }));
    expect(sk.seats.map(s => s.sideIndex)).toEqual([-2, -3, -1, 6]);
  });

  it.each(['folder', 'executable', 'mod'] as const)(
    'drops the previous country list when a silent probe fails after changing the %s',
    async (change) => {
      mocks.isTauriRuntime.mockReturnValue(true);
      const { engine, skirmish, user } = app.state;
      engine.veraBin = '/bin/vera20k';
      engine.ra2Dir = '/ra2';
      skirmish.mapPath = '/maps/four.yrm';
      skirmish.seats[0].sideIndex = -2;
      mocks.runVeraProbe.mockResolvedValueOnce({
        ...sampleProbe(),
        countries: [{ index: 8, name: 'West', label: 'West', side: 0, selectable: true }],
      });
      // Changing the UI language also refreshes the current installation silently.
      app.setUiLang('de');
      await flushAsync();
      expect(engine.liveProbeJson?.countries?.[0].index).toBe(8);
      if (change === 'folder') engine.ra2Dir = '/other';
      if (change === 'executable') engine.veraBin = '/other/vera20k';
      if (change === 'mod') user.activeMod = 'other';
      // A modded launch retries the failed background check before spawning.
      mocks.runVeraProbe.mockRejectedValue('probe unavailable');
      app.setUiLang('en');
      await flushAsync();
      expect(mocks.runVeraProbe).toHaveBeenCalledTimes(2);
      app.setTopSection('skirmish', 'skirmish');
      await app.triggerRealSkirmishLaunch();
      expect(mocks.launchSkirmish).not.toHaveBeenCalled();
      if (change === 'mod') expect(mocks.runVeraProbe).toHaveBeenCalledTimes(3);
      expect(engine.liveProbeJson).toBeNull();
      const saved = document.querySelector<HTMLOptionElement>('[data-sk-country] option[value="-2"]');
      expect(saved?.disabled).toBe(true);
    }
  );

  it('ignores a country list returned after the selected game folder has changed', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const { engine } = app.state;
    engine.veraBin = '/bin/vera20k';
    engine.ra2Dir = '/ra2';
    let finish!: (value: ProbeResult) => void;
    mocks.runVeraProbe.mockReturnValueOnce(new Promise<ProbeResult>(resolve => { finish = resolve; }));
    app.setUiLang('de');
    await flushAsync();
    expect(mocks.runVeraProbe).toHaveBeenCalledTimes(1);
    engine.ra2Dir = '/other';
    finish(sampleProbe());
    await flushAsync();
    expect(engine.liveProbeJson).toBeNull();
    expect(engine.probing).toBe(false);
  });

  it('prevents a saved random side from silently picking another faction after a mod change', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.skirmish.mapPath = '/maps/four.yrm';
    app.state.skirmish.seats[0].sideIndex = -3;
    app.state.engine.liveProbeJson = {
      ...sampleProbe(),
      countries: [
        { index: 8, name: 'West', label: 'West', side: 0, selectable: true },
        { index: 2, name: 'East', label: 'East', side: 1, selectable: false },
      ],
    };
    app.setTopSection('skirmish', 'skirmish');
    const [human, ai] = document.querySelectorAll<HTMLSelectElement>('[data-sk-country]');
    const selected = human.querySelector<HTMLOptionElement>('option[selected]')!;
    expect(selected.value).toBe('-3');
    expect(selected.disabled).toBe(true);
    expect(ai.querySelector('option[value="-3"]')).toBeNull();
    await app.triggerRealSkirmishLaunch();
    expect(mocks.launchSkirmish).not.toHaveBeenCalled();
    expect(document.getElementById('toast-root')?.textContent).toContain(
      `${app.state.user.name} · ${I18N.en.countries.RandomSideUnavailable}`
    );
  });

  it.each([
    ['current engine', '5'.repeat(64)],
    ['network-only probe', undefined],
  ] as const)('uses only the selected mode’s offline rules for launch and diagnostics (%s)', async (_, offline) => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.launchSkirmish.mockResolvedValueOnce({ pid: 42 });
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    const probe = {
      ...sampleProbe(),
      game_modes: [
        { id: 1, rules_digest: '1'.repeat(64), offline_rules_digest: '2'.repeat(64) },
        { id: 2, rules_digest: '3'.repeat(64), offline_rules_digest: offline },
      ],
    };
    app.state.engine.liveProbeJson = probe;
    app.state.skirmish.mapPath = '/maps/all_the_fury.map';
    app.state.skirmish.gameMode = 2;
    await app.triggerRealSkirmishLaunch();
    expect(mocks.launchSkirmish).toHaveBeenCalledWith(
      expect.objectContaining({ gameMode: 2, expectedVersion: probe.version, expectedRulesDigest: offline ?? null })
    );

    // A later probe must not replace the agreement sent at launch.
    app.state.engine.liveProbeJson = sampleProbe();
    app.handleEngineExit({
      pid: 42, mode: 'skirmish', label: 'All The Fury', runDir: '/tmp/run', exitCode: 1,
      result: 'failed', reason: 'Failed to start', failure: null, rulesParts: null,
      durationSeconds: 0, frames: 0, watch: false, logTail: null,
    });
    const copy = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue(undefined);
    try {
      document.getElementById('diag-copy')!.click();
      expect(copy).toHaveBeenCalledWith(expect.stringContaining(`Rules Digest: ${offline ?? 'unknown'}\n`));
    } finally {
      copy.mockRestore();
    }
  });

  it.each([
    ['direct', null],
    ['skirmish', 'rules_mismatch'],
  ] as const)('waits for updated rules after a %s exit', async (mode, failure) => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.launchSkirmish.mockResolvedValueOnce({ pid: 43 });
    const probe = (digest: string) => ({
      ...sampleProbe(),
      game_modes: [{ id: 1, rules_digest: '1'.repeat(64), offline_rules_digest: digest }],
    });
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.engine.liveProbeJson = probe('2'.repeat(64));
    app.state.engine.versionStr = app.state.engine.liveProbeJson.version;
    app.state.skirmish.mapPath = '/maps/all_the_fury.map';
    let finishProbe!: (result: ProbeResult) => void;
    mocks.runVeraProbe.mockReturnValueOnce(new Promise<ProbeResult>((resolve) => { finishProbe = resolve; }));

    app.handleEngineExit({
      pid: 42, mode, label: 'VERA20k', runDir: '/tmp/run', exitCode: failure ? 1 : 0,
      result: failure ? 'failed' : 'quit', reason: failure ? 'ExpectedRulesDigest mismatch' : null,
      failure, rulesParts: null,
      durationSeconds: 0, frames: 0, watch: false, logTail: null,
    });
    const status = document.getElementById('diag-rules-status');
    if (failure) {
      expect(status?.textContent).toBe(I18N.en.engineUi.skirmishRulesRefreshing);
      expect(document.querySelector('#modal-root h2')?.textContent).toBe(I18N.en.engineUi.skirmishRulesMismatch);
      expect(document.querySelector('#modal-root details:not([open])')?.textContent).toContain('ExpectedRulesDigest');
      expect(document.getElementById('toast-root')?.textContent).not.toContain('ExpectedRulesDigest');
    }
    const launch = app.triggerRealSkirmishLaunch();
    expect(mocks.runVeraProbe).toHaveBeenCalledTimes(1);
    expect(mocks.launchSkirmish).not.toHaveBeenCalled();
    finishProbe(probe('3'.repeat(64)));
    await launch;
    if (failure) expect(status?.textContent).toBe(I18N.en.engineUi.skirmishRulesRefreshed);
    expect(mocks.launchSkirmish).toHaveBeenCalledWith(
      expect.objectContaining({ expectedRulesDigest: '3'.repeat(64) })
    );
  });

  it('explains a failed refresh and retries the probe without reusing rejected rules', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.lang = 'zh-CN';
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.engine.liveProbeJson = {
      ...sampleProbe(),
      game_modes: [{ id: 1, rules_digest: '1'.repeat(64), offline_rules_digest: '2'.repeat(64) }],
    };
    app.state.skirmish.mapPath = '/maps/all_the_fury.map';
    mocks.runVeraProbe.mockRejectedValueOnce('probe failed').mockRejectedValueOnce('probe failed');
    app.handleEngineExit({
      pid: 44, mode: 'skirmish', label: 'All The Fury', runDir: '/tmp/run', exitCode: 1,
      result: 'failed', reason: 'ExpectedRulesDigest mismatch', failure: 'rules_mismatch',
      rulesParts: null, durationSeconds: 0, frames: 0, watch: false, logTail: null,
    });
    await flushAsync();
    expect(document.getElementById('diag-rules-status')?.textContent)
      .toBe(I18N['zh-CN'].engineUi.skirmishRulesRefreshFailed);
    document.getElementById('diag-ok')!.click();
    await app.triggerRealSkirmishLaunch();
    expect(mocks.runVeraProbe).toHaveBeenCalledTimes(2);
    expect(mocks.launchSkirmish).not.toHaveBeenCalled();

    mocks.runVeraProbe.mockResolvedValueOnce({
      ...sampleProbe(),
      game_modes: [{ id: 1, rules_digest: '1'.repeat(64), offline_rules_digest: '3'.repeat(64) }],
    });
    mocks.launchSkirmish.mockResolvedValueOnce({ pid: 45 });
    await app.triggerRealSkirmishLaunch();
    expect(mocks.launchSkirmish).toHaveBeenCalledWith(
      expect.objectContaining({ expectedRulesDigest: '3'.repeat(64) })
    );
  });

  it('leaves online rules mismatches to the room agreement', () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/bin/vera20k';
    app.handleEngineExit({
      pid: 46, mode: 'online', label: 'Room', runDir: '/tmp/run', exitCode: 1, result: 'failed',
      reason: 'ExpectedRulesDigest mismatch', failure: 'rules_mismatch', rulesParts: null,
      durationSeconds: 0, frames: 0, watch: false, logTail: null,
    });
    expect(document.getElementById('diag-rules-status')).toBeNull();
    expect(document.getElementById('modal-root')?.textContent).toContain('ExpectedRulesDigest mismatch');
    expect(mocks.runVeraProbe).not.toHaveBeenCalled();
  });

  it('renders Mods rules breakdown without leaked #acc-hide-on-launch and has zero duplicate DOM IDs across views', async () => {
    app.state.engine.liveProbeJson = sampleProbe();
    app.setTopSection('library', 'mods');

    expect(document.querySelector('#main-stage #acc-hide-on-launch')).toBeNull();
    expect(document.querySelectorAll('#main-stage .recessed-panel').length).toBeGreaterThanOrEqual(3);
    assertNoDuplicateIds('mods view');

    // Open Settings modal while Mods view is rendered behind it
    app.openAccountModal();
    const hideInputs = document.querySelectorAll<HTMLInputElement>('#acc-hide-on-launch');
    expect(hideInputs.length).toBe(1);
    expect(document.querySelector('#modal-root #acc-hide-on-launch')).not.toBeNull();
    assertNoDuplicateIds('mods + settings modal');

    hideInputs[0].checked = true;
    document.querySelector<HTMLButtonElement>('#modal-root #acc-save-close')!.click();
    await flushAsync();

    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(true);
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({ hideOnLaunch: true })
    );

    // Audit every major view for duplicate DOM IDs
    const views: Array<[string, string]> = [
      ['custom', 'lobbies'],
      ['skirmish', 'skirmish'],
      ['campaign', 'campaign'],
      ['library', 'maps'],
      ['library', 'mods'],
      ['replays', 'replays'],
    ];
    for (const [sec, sub] of views) {
      app.setTopSection(sec, sub);
      assertNoDuplicateIds(`${sec}/${sub}`);
    }
    app.openActiveRoom();
    assertNoDuplicateIds('active room');
  });

  it('commits the new mod and rules together only after the engine accepts the choice', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
    app.state.engine.liveProbeJson = sampleProbe();
    app.state.localMods = {
      modsDir: '/mods',
      available: true,
      mods: [
        {
          folder: 'mo336',
          title: 'Mental Omega',
          version: '3.3.6',
          description: 'Tactical mod',
          requiresAres: true,
          path: '/mods/mo336',
        },
      ],
    };

    let resolveProbe!: (val: ProbeResult) => void;
    mocks.runVeraProbe.mockReturnValue(
      new Promise<ProbeResult>((resolve) => {
        resolveProbe = resolve;
      })
    );

    app.setTopSection('library', 'mods');
    const modBtn = document.querySelector<HTMLButtonElement>('[data-select-mod="mo336"]');
    expect(modBtn).not.toBeNull();
    modBtn!.click();

    expect(app.state.user.activeMod).toBeNull();
    expect(app.state.engine.checkingMod).toBe('mo336');
    expect(app.state.engine.liveProbeJson).toEqual(sampleProbe());
    expect(mocks.saveConfig).not.toHaveBeenCalledWith(
      expect.objectContaining({ activeMod: 'mo336' })
    );

    await flushAsync();
    expect(mocks.runVeraProbe).toHaveBeenCalledWith(
      '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      null,
      'mo336',
      null,
      'en'
    );
    resolveProbe({ ...sampleProbe(), mod: 'mo336' });
    await flushAsync();
    expect(app.state.engine.probing).toBe(false);
    expect(app.state.user.activeMod).toBe('mo336');
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({ activeMod: 'mo336', originalGame: false })
    );
    expect(app.state.engine.liveProbeJson?.mod).toBe('mo336');
  });

  it('keeps working rules on a failed import, rejects empty country lists, and rechecks before spawning', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const { state } = app;
    state.engine.veraBin = '/bin/vera20k';
    state.engine.ra2Dir = '/ra2';
    state.skirmish.mapPath = '/maps/Oceania.map';
    state.user.activeMod = 'Working';
    state.engine.liveProbeJson = sampleProbe();
    mocks.importMod.mockResolvedValueOnce('Broken');
    mocks.runVeraProbe.mockResolvedValueOnce({ ...sampleProbe(), countries: [] });
    app.setTopSection('library', 'mods');
    document.querySelector<HTMLButtonElement>('#mods-add-zip')!.click();
    await flushAsync();
    expect(mocks.importMod).toHaveBeenCalledWith('/bin/vera20k', false);
    expect(mocks.runVeraProbe).toHaveBeenCalledWith('/bin/vera20k', '/ra2', 'Broken', null, 'en');
    expect(state.user.activeMod).toBe('Working');
    expect(state.engine.liveProbeJson).toEqual(sampleProbe());
    expect(mocks.saveConfig).not.toHaveBeenCalledWith(expect.objectContaining({ activeMod: 'Broken' }));
    mocks.importMod.mockResolvedValueOnce('Ignored');
    mocks.runVeraProbe.mockResolvedValueOnce({
      ...sampleProbe(), rules_parts: { ...sampleProbe().rules_parts!, settings: { mod: null } },
    });
    document.querySelector<HTMLButtonElement>('#mods-add-folder')!.click();
    await flushAsync();
    expect(mocks.importMod).toHaveBeenCalledWith('/bin/vera20k', true);
    expect(state.user.activeMod).toBe('Working');
    expect(mocks.saveConfig).not.toHaveBeenCalledWith(expect.objectContaining({ activeMod: 'Ignored' }));
    mocks.runVeraProbe.mockRejectedValueOnce(new Error('Mod was removed'));
    await app.triggerRealSkirmishLaunch();
    expect(state.engine.liveProbeJson).toBeNull();
    expect(mocks.launchSkirmish).not.toHaveBeenCalled();
  });

  it('does not launch a mod with stock countries when all its factions are hidden', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/game';
    app.state.skirmish.mapPath = '/maps/Oceania.map';
    app.state.user.activeMod = 'Campaign';
    mocks.runVeraProbe.mockResolvedValueOnce({ ...sampleProbe(), countries: [
      { index: 0, name: 'Neutral', label: 'Neutral', side: null, selectable: false },
    ] });
    await app.triggerRealSkirmishLaunch();
    expect(mocks.launchSkirmish).not.toHaveBeenCalled();
    expect(document.getElementById('toast-root')?.textContent).toContain('no playable countries');
  });

  it('uses the play screen choice for the match and remembers an explicit return to stock', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const { state } = app;
    state.engine.veraBin = '/bin/vera20k';
    state.engine.ra2Dir = '/ra2';
    state.skirmish.mapPath = '/maps/Oceania.map';
    state.localMods = { modsDir: '/mods', available: true, mods: [{
      folder: 'Winter Ops', title: 'Winter', version: '2', description: '', requiresAres: false, path: '/mods/Winter Ops',
    }] };
    app.setTopSection('skirmish');
    const pick = async (folder: string) => {
      const selector = document.querySelector<HTMLSelectElement>('#play-mod')!;
      selector.value = folder;
      selector.dispatchEvent(new Event('change', { bubbles: true }));
      await flushAsync();
    };
    await pick('Winter Ops');
    expect(state.user.activeMod).toBe('Winter Ops');
    state.skirmish.seats[0].sideIndex = 8;
    mocks.runVeraProbe.mockResolvedValueOnce({ ...sampleProbe(), countries: [
      { index: 1, name: 'Winter', label: 'Winter', side: 0, selectable: true },
    ] });
    mocks.launchSkirmish.mockResolvedValueOnce({ pid: 44 });
    await app.triggerRealSkirmishLaunch();
    expect(mocks.launchSkirmish).toHaveBeenCalledWith(expect.objectContaining({ modFolder: 'Winter Ops' }));
    expect(mocks.launchSkirmish).toHaveBeenCalledWith(expect.objectContaining({
      seats: expect.arrayContaining([expect.objectContaining({ isAi: false, sideIndex: -1 })]),
    }));
    expect(state.skirmish.seats[0].sideIndex).toBe(8);
    app.setTopSection('campaign');
    expect(document.querySelector<HTMLSelectElement>('#play-mod')!.value).toBe('Winter Ops');
    await pick('');
    expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ activeMod: null, originalGame: true }));
  });

  it('keeps the featured eight-player preview separate from a 120-player variant until explicitly chosen', () => {
    const variant: LocalMapEntry = {
      name: '[120] Heck Freezes Over 4x5', filename: '120_Heck_Freezes_Over_4x5.map',
      path: '/maps/variant.map', theater: 'Snow', maxPlayers: 120, source: 'custom',
      sizeBytes: 120, modifiedEpochMs: 1,
    };
    app.state.localMaps = [variant];
    app.state.hdPreviews[variant.path] = {
      sha256: 'c'.repeat(64), dataUrl: 'data:image/png;base64,iVBORw0KGgo=', cached: true,
      markers: Array.from({ length: 120 }, (_, i) => ({ n: i + 1, x: (i % 12) * 8 + 4, y: Math.floor(i / 12) * 10 + 5 })),
    };
    app.state.activeRoom.mapId = 'heck';
    app.openActiveRoom();
    expect(document.querySelectorAll('[data-pick-start]')).toHaveLength(8);
    expect(document.querySelector('#room-show-starts')).toBeNull();
    app.state.online.room.localMapPath = variant.path;
    app.renderAll();
    expect(document.querySelector('[data-scroll-key=room-options-scroll]')!.textContent).toContain(variant.name);
    document.getElementById('room-show-starts')!.click();
    expect(document.querySelectorAll('[data-pick-start]')).toHaveLength(120);
    document.getElementById('room-show-starts')!.click();
  });

  it('resizes map artwork in layout pixels and releases the observer when the panel closes', () => {
    const stage = document.getElementById('main-stage')!;
    const disconnect = vi.fn();
    const observe = vi.fn();
    let resize!: (entries: { contentRect: { width: number; height: number } }[]) => void;
    vi.stubGlobal('ResizeObserver', class {
      constructor(callback: typeof resize) { resize = callback; }
      observe = observe;
      disconnect = disconnect;
    });
    try {
      app.setHtmlPreservingImages(stage, '<div class="map-art-frame"><img alt=""></div>');
      const frame = stage.querySelector<HTMLElement>('.map-art-frame')!;
      expect(observe).toHaveBeenCalledWith(frame);
      for (const [width, height] of [[250, 156], [410, 256.25]]) {
        resize([{ contentRect: { width, height } }]);
        expect(frame.style.getPropertyValue('--map-width')).toBe(width + 'px');
        expect(frame.style.getPropertyValue('--map-height')).toBe(height + 'px');
      }
      frame.remove();
      resize([{ contentRect: { width: 0, height: 0 } }]);
      expect(disconnect).toHaveBeenCalledOnce();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('keeps start-spot marker pins inside shrink-to-fit image wrappers across all 5 map preview surfaces', () => {
    // 1. Open Lobbies inspector
    app.setTopSection('custom', 'lobbies');
    const lobbyFrame = document.querySelector('#main-stage .map-art-frame');
    expect(lobbyFrame).not.toBeNull();
    expect(lobbyFrame!.className).toContain('[container-type:size]');
    const lobbyWrap = lobbyFrame!.querySelector('.relative.inline-flex');
    expect(lobbyWrap).not.toBeNull();
    const lobbyImg = lobbyWrap!.querySelector('img');
    expect(lobbyImg).not.toBeNull();
    expect(lobbyImg!.className).not.toContain('object-contain');
    expect(lobbyWrap!.querySelectorAll('div[style*="left:"]').length).toBeGreaterThan(0);

    // 2. Active Room Studio
    app.openActiveRoom();
    const roomFrame = document.querySelector('#main-stage .map-art-frame');
    expect(roomFrame).not.toBeNull();
    expect(roomFrame!.className).toContain('[container-type:size]');
    const roomWrap = roomFrame!.querySelector('.relative.inline-flex');
    expect(roomWrap).not.toBeNull();
    expect(roomWrap!.querySelector('img')?.className).not.toContain('object-contain');
    expect(roomWrap!.querySelectorAll('[data-pick-start]').length).toBeGreaterThan(0);

    // 3. Skirmish Studio with cached HD preview & markers
    const mapEntry: LocalMapEntry = {
      name: 'All The Fury',
      filename: 'all_the_fury.map',
      path: '/maps/all_the_fury.map',
      theater: 'Snow',
      maxPlayers: 6,
      sizeBytes: 42000,
      modifiedEpochMs: 1700000000000,
      source: 'vera-maps',
    };
    const hdPreview: HdMapPreview = {
      sha256: 'c'.repeat(64),
      dataUrl: 'data:image/png;base64,iVBORw0KGgo=',
      markers: [
        { n: 1, x: 22.5, y: 31.0 },
        { n: 2, x: 78.0, y: 69.5 },
      ],
      cached: true,
    };
    app.state.localMaps = [mapEntry];
    app.state.skirmish.mapPath = mapEntry.path;
    app.state.hdPreviews[mapEntry.path] = hdPreview;
    app.setTopSection('skirmish', 'skirmish');

    const skFrame = document.querySelector('#main-stage .map-art-frame');
    expect(skFrame).not.toBeNull();
    expect(skFrame!.className).toContain('[container-type:size]');
    const skWrap = skFrame!.querySelector('.relative.inline-flex');
    expect(skWrap).not.toBeNull();
    expect(skWrap!.querySelector('img')?.className).not.toContain('object-contain');
    expect(skWrap!.querySelectorAll('button[data-sk-pick-start][style*="left:"]').length).toBe(2);

    // 4. Featured map lightbox
    app.openMapLightbox('heck', true);
    const lbWrap = document.querySelector('#modal-root .relative.inline-flex');
    expect(lbWrap).not.toBeNull();
    const lbImg = lbWrap!.querySelector('img');
    expect(lbImg).not.toBeNull();
    expect(lbImg!.className).toContain('max-h-[82vh]');
    expect(lbImg!.className).not.toContain('object-contain');
    expect(lbWrap!.querySelectorAll('[data-lb-spawn]').length).toBeGreaterThan(0);

    // 5. Local map HD lightbox
    app.openLocalMapLightbox(mapEntry, mapEntry.path, hdPreview);
    const localLbWrap = document.querySelector('#modal-root .relative.inline-flex');
    expect(localLbWrap).not.toBeNull();
    const localLbImg = localLbWrap!.querySelector('img');
    expect(localLbImg).not.toBeNull();
    expect(localLbImg!.className).toContain('max-h-[82vh]');
    expect(localLbImg!.className).not.toContain('object-contain');
    expect(localLbWrap!.querySelectorAll('div[style*="left:"]').length).toBe(2);
  });

  it('keeps Skirmish Match Options uncluttered without preset chips and filters local Maps and Replays by favorites and search', () => {
    // 1. Skirmish Match Options omits preset button clutter
    app.setTopSection('skirmish', 'skirmish');
    expect(document.querySelector('[data-sk-preset]')).toBeNull();
    expect(document.getElementById('sk-save-preset')).toBeNull();

    // 2. Local Map search & favorites filter
    app.state.localMaps = [
      {
        name: 'Arctic Circle',
        filename: 'arctic.map',
        path: '/maps/arctic.map',
        theater: 'Snow',
        maxPlayers: 2,
        sizeBytes: 12000,
        modifiedEpochMs: 1700000000000,
        source: 'vera-maps',
      },
      {
        name: 'Desert Storm',
        filename: 'desert.map',
        path: '/maps/desert.map',
        theater: 'Desert',
        maxPlayers: 4,
        sizeBytes: 15000,
        modifiedEpochMs: 1700000001000,
        source: 'vera-maps',
      },
    ];
    app.state.favoriteMaps = ['/maps/arctic.map'];
    app.state.mapFilter.onlyFavorites = true;
    app.setTopSection('library', 'maps');
    expect(document.getElementById('main-stage')!.textContent).toContain('Arctic Circle');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Desert Storm');

    // 3. Replays playable-only and favorites filter
    app.state.localReplays = [
      {
        filename: 'good.vrp',
        path: '/replays/good.vrp',
        sizeBytes: 5000,
        modifiedEpochMs: 1700000000000,
        mapName: 'Heck Freezes Over',
        tickHz: 15,
        version: 4,
        ticksHint: 4500,
        playable: true,
        compressed: true,
      },
      {
        filename: 'old.vrp',
        path: '/replays/old.vrp',
        sizeBytes: 4000,
        modifiedEpochMs: 1600000000000,
        mapName: 'Legacy Arena',
        tickHz: 15,
        version: 1,
        ticksHint: 1800,
        playable: false,
        compressed: false,
      },
    ];
    app.state.replayFilter.playableOnly = true;
    app.setTopSection('replays', 'replays');
    expect(document.getElementById('main-stage')!.textContent).toContain('Heck Freezes Over');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Legacy Arena');
  });

  it('passes sparse preview waypoint IDs through a side split to the Skirmish launch', async () => {
    const sk = app.state.skirmish;
    const map: LocalMapEntry = {
      name: 'Two Banks', filename: 'banks.yrm', path: '/maps/banks.yrm',
      theater: 'Snow', maxPlayers: 2, sizeBytes: 120000, modifiedEpochMs: 1, source: 'vera-maps',
    };
    app.state.localMaps = [map];
    sk.mapPath = map.path;
    sk.seats[0].start = 4;
    sk.seats[1].start = 0;
    app.state.hdPreviews[map.path] = {
      sha256: 'a'.repeat(64), dataUrl: 'data:image/png;base64,iVBORw0KGgo=', cached: true,
      markers: [{ n: 1, x: 10, y: 50 }, { n: 4, x: 90, y: 50 }],
    };
    app.setTopSection('skirmish', 'skirmish');
    const menu = document.querySelector<HTMLSelectElement>('#sk-team-menu')!;
    menu.value = 'west-east';
    menu.dispatchEvent(new Event('change'));
    expect(sk.seats.map(s => s.start)).toEqual([4, 1]);

    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.launchSkirmish.mockResolvedValueOnce({ pid: 42 });
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.engine.liveProbeJson = sampleProbe();
    await app.triggerRealSkirmishLaunch();
    expect(mocks.launchSkirmish).toHaveBeenCalledWith(expect.objectContaining({
      seats: [expect.objectContaining({ start: 4, team: 1 }), expect.objectContaining({ start: 1, team: 0 })],
    }));
  });

  it('sorts Solo teams by map side and passes explicit teams and starts to the game', async () => {
    const sk = app.state.skirmish;
    const map: LocalMapEntry = {
      name: 'Four Corners', filename: 'corners.yrm', path: '/maps/corners.yrm',
      theater: 'Snow', maxPlayers: 4, sizeBytes: 120000, modifiedEpochMs: 1, source: 'vera-maps',
    };
    app.state.localMaps = [map];
    sk.mapPath = map.path;
    sk.teamsCount = 4;
    sk.seats[0].start = 1;
    sk.seats.push({ ...sk.seats[1], id: 'ai2', colorIndex: 3 }, { ...sk.seats[1], id: 'ai3', colorIndex: 4 });
    app.setTopSection('skirmish', 'skirmish');
    const option = (tool: string) => document.querySelector<HTMLOptionElement>(`#sk-team-menu option[value="${tool}"]`)!;
    const apply = (tool: string) => {
      const menu = document.querySelector<HTMLSelectElement>('#sk-team-menu')!;
      menu.value = tool;
      menu.dispatchEvent(new Event('change'));
    };
    expect(option('west-east').disabled).toBe(true);
    expect(option('west-east').textContent).toContain(I18N.en.teamTools.refusals.mapStartsNeeded);
    // A forced event on a disabled menu item must also leave every seat alone.
    const before = structuredClone(sk.seats);
    apply('west-east');
    expect(sk.seats).toEqual(before);
    app.state.hdPreviews[map.path] = {
      sha256: 'b'.repeat(64), dataUrl: 'data:image/png;base64,iVBORw0KGgo=', cached: true,
      markers: [
        { n: 1, x: 80, y: 10 }, { n: 2, x: 10, y: 90 },
        { n: 3, x: 10, y: 10 }, { n: 4, x: 80, y: 90 },
      ],
    };
    sk.gameMode = 2;
    app.renderAll();
    expect(option('north-south').disabled).toBe(true);
    sk.gameMode = 1;
    app.renderAll();
    expect(option('west-east').disabled).toBe(false);
    expect(option('west-east').textContent).toBe('West vs East');
    expect(option('north-south').textContent).toBe('North vs South');
    apply('west-east');
    expect(sk.teamsCount).toBe(2);
    expect(sk.seats.map(s => s.start)).toEqual([1, 3, 2, 4]);
    expect(sk.seats.map(s => s.team)).toEqual([1, 0, 0, 1]);
    apply('north-south');
    expect(sk.seats.map(s => s.start)).toEqual([1, 3, 2, 4]);
    expect(sk.seats.map(s => s.team)).toEqual([0, 0, 1, 1]);
    const identity = ({ id, colorIndex, aiDifficulty }: typeof sk.seats[number]) => ({ id, colorIndex, aiDifficulty });
    expect(sk.seats.map(identity)).toEqual(before.map(identity));

    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.launchSkirmish.mockResolvedValueOnce({ pid: 42 });
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.engine.liveProbeJson = sampleProbe();
    await app.triggerRealSkirmishLaunch();
    expect(mocks.launchSkirmish).toHaveBeenCalledWith(expect.objectContaining({
      seats: sk.seats.map(({ start, team }) => expect.objectContaining({ start, team })),
    }));
  });

  it('supports Skirmish Bulk Seat Actions, Quick Team Setup, >8P map capacity, clickable HD spawn pins, favorites, and full options', async () => {
    const map12: LocalMapEntry = {
      name: 'Arctic Twelve',
      filename: 'arctic12.yrm',
      path: '/maps/arctic12.yrm',
      theater: 'Snow',
      maxPlayers: 12,
      sizeBytes: 220000,
      modifiedEpochMs: 1700000000000,
      source: 'vera-maps',
    };
    const map4: LocalMapEntry = {
      name: 'Country Swing',
      filename: 'cswing.yrm',
      path: '/maps/cswing.yrm',
      theater: 'Temperate',
      maxPlayers: 4,
      sizeBytes: 90000,
      modifiedEpochMs: 1700000000000,
      source: 'retail-loose',
    };
    const hd12: HdMapPreview = {
      sha256: 'b'.repeat(64),
      dataUrl: 'data:image/png;base64,iVBORw0KGgo=',
      markers: Array.from({ length: 12 }, (_, i) => ({
        n: i + 1,
        x: 10 + (i % 4) * 25,
        y: 15 + Math.floor(i / 4) * 30,
      })),
      cached: true,
    };

    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.engine.liveProbeJson = {
      ...sampleProbe(),
      max_offline_houses: 30,
      colors: Array.from({ length: 16 }, (_, i) => ({
        index: i < 8 ? i : i + 1,
        name: i === 0 ? 'Gold' : i === 1 ? 'DarkRed' : `Color${i}`,
      })),
    };
    app.state.localMaps = [map12, map4];
    app.state.skirmish.mapPath = map12.path;
    app.state.hdPreviews[map12.path] = hd12;
    app.setTopSection('skirmish', 'skirmish');
    assertNoDuplicateIds('skirmish-team-tools');

    // Bulk Seat Actions: Fill with Brutal AI fills up to the map's 12-player capacity
    const seatMenu = document.querySelector<HTMLSelectElement>('#sk-seat-menu')!;
    expect(seatMenu).not.toBeNull();
    // Both lists show their full names, as VERA's own Skirmish page does
    expect(seatMenu.options[0].textContent).toBe('Bulk Seat Actions');
    expect(document.querySelector<HTMLSelectElement>('#sk-team-menu')!.options[0].textContent).toBe('Quick Team Setup');
    // and the bar wraps onto a second row rather than hide them past its right edge
    const skBar = document.getElementById('sk-team-bar')!;
    expect(skBar.contains(seatMenu)).toBe(true);
    expect(skBar.classList.contains('flex-wrap')).toBe(true);
    expect(skBar.classList.contains('overflow-x-auto')).toBe(false);
    // Each list is as wide as its name, not its longest action, so the bar keeps its size as seats change
    for (const [id, name] of [['sk-team-menu', 'Quick Team Setup'], ['sk-seat-menu', 'Bulk Seat Actions']]) {
      const sizer = document.getElementById(id)!.parentElement!;
      expect(sizer.classList.contains('name-sized-select')).toBe(true);
      expect(sizer.querySelector('.name-sized-select-name')!.textContent).toBe(name);
    }
    seatMenu.value = 'fill-hard';
    seatMenu.dispatchEvent(new Event('change'));
    expect(app.state.skirmish.seats.length).toBe(12);
    expect(app.state.skirmish.seats.slice(2).every((s) => s.isAi && s.aiDifficulty === 0)).toBe(true);
    const first = document.querySelector<HTMLSelectElement>(`[data-sk-diff="${app.state.skirmish.seats[1].id}"]`)!;
    expect(first.querySelector('option[value="3"]')?.textContent).toBe('VERA AI');
    first.value = '3';
    first.dispatchEvent(new Event('change'));
    expect(app.state.skirmish.seats[1].aiDifficulty).toBe(3);
    expect(app.state.skirmish.seats[2].aiDifficulty).toBe(0);
    // All 12 seats get distinct colors from the extended palette
    expect(new Set(app.state.skirmish.seats.map((s) => s.colorIndex)).size).toBe(12);

    // Quick Team Setup: 3 AI Teams, then Team Starts, then Team Colors, then Balance Teams
    const runTeamTool = (tool: string) => {
      const sel = document.querySelector<HTMLSelectElement>('#sk-team-menu')!;
      sel.value = tool;
      sel.dispatchEvent(new Event('change'));
    };
    runTeamTool('ai-teams-3');
    const aiTeamSet = new Set(app.state.skirmish.seats.filter((s) => s.isAi).map((s) => s.team));
    expect([...aiTeamSet].sort()).toEqual([0, 1, 2]);

    runTeamTool('starts');
    expect(new Set(app.state.skirmish.seats.map((s) => s.start)).size).toBe(12);
    expect(app.state.skirmish.seats.every((s) => s.start >= 1 && s.start <= 12)).toBe(true);

    runTeamTool('colors');
    expect(new Set(app.state.skirmish.seats.map((s) => s.colorIndex)).size).toBe(12);

    runTeamTool('free-for-all');
    expect(app.state.skirmish.seats.every((s) => s.team === -1)).toBe(true);

    runTeamTool('players-vs-ai');
    expect(app.state.skirmish.seats[0].team).toBe(0);
    expect(app.state.skirmish.seats.slice(1).every((s) => s.team === 1)).toBe(true);

    // Clickable HD preview spawn pin assigns human start position #5
    document.querySelector<HTMLButtonElement>('[data-sk-pick-start="5"]')!.click();
    expect(app.state.skirmish.seats[0].start).toBe(5);
    expect(app.state.skirmish.seats.slice(1).every((s) => s.start !== 5)).toBe(true);

    // Room-style team cards: switch human to Team B via Join Team button, and pick color from dropdown list
    const joinTeamB = document.querySelector<HTMLButtonElement>('[data-sk-join-team="1"]')!;
    expect(joinTeamB).not.toBeNull();
    joinTeamB.click();
    expect(app.state.skirmish.seats[0].team).toBe(1);
    const prevColor = app.state.skirmish.seats[0].colorIndex;
    const targetColor = prevColor === 4 ? 5 : 4;
    document.querySelector<HTMLButtonElement>(`[data-sk-color-btn="${app.state.skirmish.seats[0].id}"]`)!.click();
    const colorMenu = document.getElementById('vera-color-menu')!;
    expect(colorMenu).not.toBeNull();
    expect(colorMenu.classList.contains('hidden')).toBe(false);
    const pickOpt = colorMenu.querySelector<HTMLButtonElement>(`[data-color-pick="${targetColor}"]`)!;
    expect(pickOpt).not.toBeNull();
    pickOpt.click();
    expect(app.state.skirmish.seats[0].colorIndex).toBe(targetColor);
    expect(colorMenu.classList.contains('hidden')).toBe(true);
    expect(new Set(app.state.skirmish.seats.map((s) => s.colorIndex)).size).toBe(12);

    // Start Skirmish and Change Map live cleanly in the bottom action bar outside the glass panels;
    // Keep More Options in the map panel and outside its scrolling content.
    const skFooter = document.getElementById('skirmish-footer-actions')!;
    const skStartBtn = document.getElementById('skirmish-spawn-btn')!;
    const skChangeMapBtn = document.getElementById('sk-change-map')!;
    const skMoreOptsBtn = document.getElementById('sk-more-options-btn')!;
    expect(skFooter).not.toBeNull();
    expect(skFooter.closest('.floating-glass')).toBeNull();
    expect(skFooter.contains(skStartBtn)).toBe(true);
    expect(skFooter.contains(skChangeMapBtn)).toBe(true);
    expect(skFooter.contains(skMoreOptsBtn)).toBe(false);
    expect(skMoreOptsBtn.closest('.rule-strip')?.closest('.floating-glass')).not.toBeNull();
    expect(skMoreOptsBtn.closest('[data-scroll-key="sk-options-scroll"]')).toBeNull();

    // Open Skirmish Change Map picker modal, star favorite, filter favorites, and switch to 4P map
    document.querySelector<HTMLButtonElement>('#sk-change-map')!.click();
    assertNoDuplicateIds('skirmish-map-picker-modal');
    document.querySelector<HTMLButtonElement>(`#modal-root [data-sk-fav-map="${map4.path}"]`)!.click();
    expect(app.state.favoriteMaps).toContain(map4.path);
    document.querySelector<HTMLButtonElement>('#modal-root #sk-fav-only')!.click();
    expect(document.querySelectorAll('#modal-root [data-sk-map]').length).toBe(1);
    document.querySelector<HTMLButtonElement>(`#modal-root [data-sk-map="${map4.path}"]`)!.click();
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(true);
    // Uncapped Skirmish preserves all 12 seats even on a 4P map, only resetting out-of-range start #5 -> Auto
    expect(app.state.skirmish.seats.length).toBe(12);
    expect(app.state.skirmish.seats[0].start).toBe(0); // #5 out of range for 4P map -> reset to Auto

    // Bulk +4 AI and +8 AI push past map waypoint count up to 120 houses
    const seatMenuMore = document.querySelector<HTMLSelectElement>('#sk-seat-menu')!;
    seatMenuMore.value = 'add-4-ai';
    seatMenuMore.dispatchEvent(new Event('change'));
    expect(app.state.skirmish.seats.length).toBe(16);

    // Remove All AI leaves only human and disables launch; Fill with Easy AI fills 4P map to 4 seats
    const seatMenu2 = document.querySelector<HTMLSelectElement>('#sk-seat-menu')!;
    seatMenu2.value = 'remove-ai';
    seatMenu2.dispatchEvent(new Event('change'));
    expect(app.state.skirmish.seats.length).toBe(1);
    expect(document.querySelector<HTMLButtonElement>('#skirmish-spawn-btn')!.disabled).toBe(true);

    // Per-team + AI button adds an AI directly onto Team A
    document.querySelector<HTMLButtonElement>('[data-sk-add-ai-team="0"]')!.click();
    expect(app.state.skirmish.seats.length).toBe(2);
    expect(app.state.skirmish.seats[1].team).toBe(0);

    const seatMenu3 = document.querySelector<HTMLSelectElement>('#sk-seat-menu')!;
    seatMenu3.value = 'fill-easy';
    seatMenu3.dispatchEvent(new Event('change'));
    expect(app.state.skirmish.seats.length).toBe(4);
    expect(app.state.skirmish.seats.slice(2).every((s) => s.aiDifficulty === 2)).toBe(true);

    // Duplicate top-bar + Add AI / counter and Balance / Starts / Colors buttons are removed (available via team headers & Quick Team Setup)
    expect(document.getElementById('sk-add-ai')).toBeNull();
    expect(document.getElementById('sk-balance-btn')).toBeNull();
    expect(document.getElementById('sk-starts-btn')).toBeNull();
    expect(document.getElementById('sk-colors-btn')).toBeNull();
    runTeamTool('balance');
    runTeamTool('starts');
    runTeamTool('colors');
    expect(new Set(app.state.skirmish.seats.map((s) => s.colorIndex)).size).toBe(4);

    // Core match options stay inline while mode and additional rules live in More Options.
    for (const hiddenInlineId of [
      'sk-mode-sel',
      'sk-tech',
      'sk-opt-bases',
      'sk-opt-bridges',
      'sk-opt-fog',
      'sk-opt-multi-eng',
      'sk-opt-harv-truce',
      'sk-opt-allies',
    ]) {
      expect(document.getElementById(hiddenInlineId)).toBeNull();
    }

    // Preserves scroll position inside scrollable Skirmish panes across same-view re-renders
    const rosterScroll = document.querySelector<HTMLElement>('[data-scroll-key="sk-roster-scroll"]')!;
    const optionsScroll = document.querySelector<HTMLElement>('[data-scroll-key="sk-options-scroll"]')!;
    rosterScroll.scrollTop = 185;
    optionsScroll.scrollTop = 92;
    app.renderAll();
    expect(document.querySelector<HTMLElement>('[data-scroll-key="sk-roster-scroll"]')!.scrollTop).toBe(185);
    expect(document.querySelector<HTMLElement>('[data-scroll-key="sk-options-scroll"]')!.scrollTop).toBe(92);

    // An older preset can still supply a tech level without exposing an editor.
    app.state.skirmish.techLevel = 8;
    document.getElementById('sk-more-options-btn')!.click();
    assertNoDuplicateIds('skirmish-more-options-inline');
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(true);
    expect(document.querySelector('.map-art-frame')).toBeNull();
    expect(document.getElementById('sk-tech')).toBeNull();
    expect(document.getElementById('sk-mode-sel')).not.toBeNull();
    const fogCb = document.querySelector<HTMLInputElement>('.recessed-panel #sk-opt-fog')!;
    fogCb.checked = true;
    fogCb.dispatchEvent(new Event('change'));
    expect(app.state.skirmish.fogOfWar).toBe(true);
    document.getElementById('sk-more-options-back')!.click();
    expect(document.getElementById('sk-mode-sel')).toBeNull();
    expect(document.querySelector('.map-art-frame')).not.toBeNull();
    // The first active rule remains visible alongside the count of other changes.
    const pillTexts = Array.from(document.querySelectorAll<HTMLElement>('[data-sk-open-more]')).map((el) =>
      el.textContent?.trim()
    );
    expect(pillTexts).toContain('TL 8');
    const summary = document.getElementById('sk-more-options-btn')!;
    expect(summary.querySelector('.rule-count')?.textContent).toBe('+1');
    expect(summary.title).toContain('Fog of War');

    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.launchSkirmish.mockResolvedValueOnce({
      pid: 4242,
      runDir: '/tmp/run',
      spawnIniPath: '/tmp/run/spawn.ini',
      commandPreview: 'vera20k -SPAWN',
      usedBundleDir: false,
    });
    const setCheck = (id: string, val: boolean) => {
      const cb = document.querySelector<HTMLInputElement>(`#${id}`)!;
      cb.checked = val;
      cb.dispatchEvent(new Event('change'));
    };
    setCheck('sk-opt-build-ally', true);
    setCheck('sk-opt-crates', true);
    setCheck('sk-opt-sw', true);

    document.querySelector<HTMLButtonElement>('#skirmish-spawn-btn')!.click();
    await flushAsync();
    expect(mocks.launchSkirmish).toHaveBeenCalledWith(
      expect.objectContaining({
        buildOffAlly: true,
        crates: true,
        superweapons: true,
        techLevel: 8,
      })
    );
  });

  it('hydrates Collection Maps with cached HD thumbnails, PreviewPack fallback, in-place HD upgrades, and full-res Lightbox', async () => {
    const mapCached: LocalMapEntry = {
      name: 'Cached Arena',
      filename: 'cached_arena.map',
      path: '/maps/cached_arena.map',
      theater: 'Snow',
      maxPlayers: 4,
      sizeBytes: 150000,
      modifiedEpochMs: 1700000000000,
      source: 'vera-maps',
    };
    const mapPack: LocalMapEntry = {
      name: 'Pack Desert',
      filename: 'pack_desert.yrm',
      path: '/maps/pack_desert.yrm',
      theater: 'Desert',
      maxPlayers: 8,
      sizeBytes: 220000,
      modifiedEpochMs: 1700000000000,
      source: 'vera-maps',
    };

    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.isSimulatedLobby.mockReturnValue(false);
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.localMaps = [mapCached, mapPack];
    app.state.hdPreviews = {};
    app.state.mapCardPreviews = {};
    app.state.mapCardInspected.clear();
    app.state.cachedHdMapPaths.clear();
    app.state.hdPreviewFailed.clear();
    app.state.hdPreviewLoading.clear();
    app.state.collectionBatchRendering = false;
    app.state.mapLibView = 'local';

    mocks.getCachedMapPreviewPaths.mockResolvedValueOnce([mapCached.path]);
    mocks.inspectMapCardPreviews.mockResolvedValueOnce([
      {
        path: mapCached.path,
        sha256: 'c'.repeat(64),
        kind: 'hd',
        dataUrl: 'data:image/png;base64,HDTHUMB_CACHED=',
        markers: [{ n: 1, x: 20, y: 20 }],
      },
      {
        path: mapPack.path,
        sha256: 'd'.repeat(64),
        kind: 'preview-pack',
        dataUrl: 'data:image/png;base64,PACK_FALLBACK=',
        markers: [],
      },
    ]);

    let resolveThumbRender!: (val: HdMapPreview) => void;
    let resolveFullRender!: (val: HdMapPreview) => void;
    mocks.renderMapPreview.mockImplementation(
      (_bin?: string, _ra2?: string, mapPath?: string, _w?: number, _h?: number, thumbOnly?: boolean) =>
        new Promise<HdMapPreview>((resolve) => {
          if (mapPath === mapPack.path && thumbOnly) resolveThumbRender = resolve;
          else if (mapPath === mapCached.path && !thumbOnly) resolveFullRender = resolve;
        })
    );

    app.setTopSection('library', 'maps');

    // 0. Before previews hydrate, cards stay cleanly dark/hidden (no fake stock theater image flash)
    const cachedCardBefore = Array.from(document.querySelectorAll<HTMLElement>('[data-map-card-path]')).find(
      (el) => el.dataset.mapCardPath === mapCached.path
    )!;
    const packCardBefore = Array.from(document.querySelectorAll<HTMLElement>('[data-map-card-path]')).find(
      (el) => el.dataset.mapCardPath === mapPack.path
    )!;
    expect(cachedCardBefore.querySelector<HTMLImageElement>('[data-map-card-img]')!.getAttribute('src')).toBeNull();
    expect(cachedCardBefore.querySelector<HTMLImageElement>('[data-map-card-img]')!.classList.contains('opacity-0')).toBe(true);
    expect(packCardBefore.querySelector<HTMLImageElement>('[data-map-card-img]')!.getAttribute('src')).toBeNull();

    await flushAsync();
    await flushAsync();

    // 1. Cached card renders its HD thumbnail immediately without spawning vera20k
    const cachedCard = Array.from(document.querySelectorAll<HTMLElement>('[data-map-card-path]')).find(
      (el) => el.dataset.mapCardPath === mapCached.path
    )!;
    const packCard = Array.from(document.querySelectorAll<HTMLElement>('[data-map-card-path]')).find(
      (el) => el.dataset.mapCardPath === mapPack.path
    )!;
    expect(cachedCard.querySelector<HTMLImageElement>('[data-map-card-img]')!.src).toBe(
      'data:image/png;base64,HDTHUMB_CACHED='
    );
    expect(cachedCard.querySelector<HTMLImageElement>('[data-map-card-img]')!.classList.contains('opacity-100')).toBe(true);
    expect(cachedCard.dataset.previewKind).toBe('hd');

    // 2. Uncached card immediately shows built-in [PreviewPack] while queuing thumbnailOnly HD render
    expect(packCard.querySelector<HTMLImageElement>('[data-map-card-img]')!.src).toBe(
      'data:image/png;base64,PACK_FALLBACK='
    );
    expect(mocks.renderMapPreview).toHaveBeenCalledTimes(1);
    expect(mocks.renderMapPreview).toHaveBeenCalledWith(
      '/bin/vera20k',
      '/ra2',
      mapPack.path,
      1600,
      1200,
      true
    );
    expect(document.getElementById('ml-hd-progress')!.textContent).toContain('1 / 2 HD');

    // 3. Finishing thumbnailOnly HD render updates packCard in-place (same DOM node, no scroll reset)
    resolveThumbRender({
      sha256: 'd'.repeat(64),
      dataUrl: 'data:image/png;base64,HDTHUMB_PACK=',
      thumbDataUrl: 'data:image/png;base64,HDTHUMB_PACK=',
      markers: [{ n: 1, x: 15, y: 85 }],
      cached: false,
    });
    await flushAsync();
    await flushAsync();
    expect(document.contains(packCard)).toBe(true);
    expect(packCard.querySelector<HTMLImageElement>('[data-map-card-img]')!.src).toBe(
      'data:image/png;base64,HDTHUMB_PACK='
    );
    expect(document.getElementById('ml-hd-progress')!.textContent).toContain('2 / 2 HD');
    expect(document.getElementById('ml-batch-hd-btn')!.textContent).toContain('All HD Ready');

    // 4. Clicking cached card thumbnail opens Lightbox with instant thumb and upgrades live to full 1600px HD
    cachedCard.querySelector<HTMLButtonElement>('[data-lightbox-local-map]')!.click();
    expect(document.querySelector<HTMLImageElement>('#modal-root img')!.src).toBe(
      'data:image/png;base64,HDTHUMB_CACHED='
    );
    expect(mocks.renderMapPreview).toHaveBeenLastCalledWith(
      '/bin/vera20k',
      '/ra2',
      mapCached.path,
      1600,
      1200
    );
    resolveFullRender({
      sha256: 'c'.repeat(64),
      dataUrl: 'data:image/png;base64,FULL_1600_CACHED=',
      thumbDataUrl: 'data:image/png;base64,HDTHUMB_CACHED=',
      markers: [
        { n: 1, x: 20, y: 20 },
        { n: 2, x: 80, y: 80 },
      ],
      cached: true,
    });
    await flushAsync();
    await flushAsync();
    expect(document.querySelector<HTMLImageElement>('#modal-root img')!.src).toBe(
      'data:image/png;base64,FULL_1600_CACHED='
    );
    app.closeModal();
    mocks.renderMapPreview.mockImplementation(async () => null);
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('renders RA2-style fixed spawn pins without Tailwind double-translate conflicts', () => {
    app.openActiveRoom();
    const pins = Array.from(document.querySelectorAll<HTMLButtonElement>('#main-stage .spawn-pin'));
    expect(pins.length).toBeGreaterThan(0);
    for (const pin of pins) {
      expect(pin.classList.contains('-translate-x-1/2')).toBe(false);
      expect(pin.classList.contains('-translate-y-1/2')).toBe(false);
      expect(
        pin.classList.contains('spawn-pin-open') ||
          pin.classList.contains('spawn-pin-taken') ||
          pin.classList.contains('spawn-pin-self')
      ).toBe(true);
    }
  });

  it('delivers Phase C parity: Full RMG (5 presets, 12 sliders, History, Room target), 8 Online Gallery folders, 14 translation languages, chat commands, and online lifecycle polish', async () => {
    // Wire static chrome listeners (#chat-translate-sel, #bottom-chat-form) on the fresh DOM
    mocks.isTauriRuntime.mockReturnValue(false);
    await app.boot();

    // 1. RMG modal: 5 presets, 8 sizes, Time/Resources, 12 Advanced sliders, room-target generation, History tab
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.activeRoom.joined = true;
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    app.state.online.room.channelId = 'room-rmg';
    app.state.online.room.channelName = 'RMG Test Room';

    mocks.runVeraGenerateMap.mockResolvedValueOnce({
      outputPath: '/maps/vera_brawl_4242.map',
      code: 'VR1-30P-TMP-4242',
      sha256: 'deadbeef12345678',
      players: 30,
      seed: 4242,
    });

    app.openRandomMapModal('', 'room');
    assertNoDuplicateIds('rmg-modal-basic');
    expect(document.querySelectorAll('[data-rm-preset]').length).toBe(5);
    expect((document.getElementById('rm-size') as HTMLSelectElement).options.length).toBe(8);
    expect((document.getElementById('rm-time') as HTMLSelectElement).options.length).toBe(4);
    expect((document.getElementById('rm-resources') as HTMLSelectElement).options.length).toBe(4);

    // Click 30-Player Brawl preset -> sets 30P, Colossal (7), High resources (2), enables advanced sliders
    document.querySelector<HTMLButtonElement>('[data-rm-preset="brawl"]')!.click();
    expect((document.getElementById('rm-players') as HTMLSelectElement).value).toBe('30');
    expect((document.getElementById('rm-size') as HTMLSelectElement).value).toBe('7');
    expect((document.getElementById('rm-resources') as HTMLSelectElement).value).toBe('2');

    // Switch to Advanced tab -> all 12 sliders render and update cleanly
    document.getElementById('rm-tab-adv')!.click();
    assertNoDuplicateIds('rmg-modal-adv');
    const sliders = document.querySelectorAll<HTMLInputElement>('[data-rm-adv]');
    expect(sliders.length).toBe(12);
    const techSlider = document.querySelector<HTMLInputElement>('[data-rm-adv="techBuildings"]')!;
    const generatorBody = techSlider.closest('.overflow-y-auto')!;
    expect(generatorBody).not.toBeNull();
    expect(generatorBody.contains(document.getElementById('rm-run'))).toBe(false);
    expect(generatorBody.contains(document.getElementById('rm-cancel'))).toBe(false);
    expect(techSlider.style.getPropertyValue('--pos')).toBe('0%');
    techSlider.value = '65';
    techSlider.dispatchEvent(new Event('input'));
    expect(techSlider.style.getPropertyValue('--pos')).toBe('65%');
    expect(document.querySelector('[data-rm-adv-val="techBuildings"]')?.textContent).toBe('65%');

    // Click Generate for room target -> sends all 12 advanced fields + time/resources, records History, applies to room
    document.getElementById('rm-run')!.click();
    await flushAsync();
    expect(mocks.runVeraGenerateMap).toHaveBeenCalledWith(
      expect.objectContaining({
        options: expect.objectContaining({
          players: 30,
          size: 7,
          resources: 2,
          waterAmount: 5,
          accessibility: 90,
          techBuildings: 65,
        }),
      })
    );
    expect(app.state.rmgHistory.length).toBeGreaterThanOrEqual(1);
    expect(app.state.rmgHistory[0].code).toBe('VR1-30P-TMP-4242');
    expect(app.state.online.room.localMapPath).toBe('/maps/vera_brawl_4242.map');

    // Re-open RMG History tab and verify entry renders + Restore works
    app.openRandomMapModal('', 'skirmish');
    document.getElementById('rm-tab-hist')!.click();
    assertNoDuplicateIds('rmg-modal-history');
    expect(document.querySelector('[data-rm-hist-restore="0"]')).not.toBeNull();
    document.querySelector<HTMLButtonElement>('[data-rm-hist-restore="0"]')!.click();
    expect((document.getElementById('rm-players') as HTMLSelectElement).value).toBe('30');
    app.closeModal();

    // Online collections and independent battlefield size and capacity filters
    app.state.online.catalog = {
      revision: 12,
      total: 3,
      maps: [
        {
          sha256: '8a6c888c5035377291c0adc873a8677a59d222a3b6bff150fc7b5266bd769903',
          dimensions: [64, 64],
          name: 'Red Alert Duel',
          fileName: 'duel_map.map',
          byteLength: 12000,
          players: 2,
          categories: ['duels', 'small'],
          installed: false,
        },
        {
          sha256: 'cccc3333dddd4444',
          name: 'Pacific Armada',
          dimensions: [200, 200],
          fileName: 'pacific.map',
          byteLength: 48000,
          players: 8,
          categories: ['navalwar', 'large'],
          installed: false,
        },
        {
          sha256: 'eeee5555ffff6666',
          name: 'Oil Baron Survival',
          fileName: 'oil_surv.map',
          byteLength: 36000,
          players: 4,
          categories: ['survival', 'oil', 'megawealth'],
          installed: false,
        },
      ],
    };
    app.state.mapLibView = 'online';
    app.setTopSection('library', 'maps');
    assertNoDuplicateIds('map-library-online-categories');
    const catBtns = document.querySelectorAll<HTMLButtonElement>('[data-ml-online-cat]');
    expect(catBtns.length).toBe(8);
    expect(catBtns[0].textContent).toContain('Commander’s Choice');
    catBtns[0].click();
    expect(document.querySelectorAll('[data-online-card-sha]').length).toBe(1);
    const size = document.querySelector<HTMLSelectElement>('#ml-online-size')!;
    size.value = 'huge';
    size.dispatchEvent(new Event('change'));
    expect(app.state.onlineMapCategory).toBe('all');
    expect(document.getElementById('main-stage')!.textContent).toContain('Pacific Armada');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Red Alert Duel');
    const resetSize = document.querySelector<HTMLSelectElement>('#ml-online-size')!;
    resetSize.value = 'all';
    resetSize.dispatchEvent(new Event('change'));
    expect(document.querySelector('[data-ml-online-cat="navalwar"]')?.textContent).toContain('1');
    document.querySelector<HTMLButtonElement>('[data-ml-online-cat="navalwar"]')!.click();
    const { createInitialLauncherState } = await import('../state/store');
    expect(createInitialLauncherState().onlineMapCategory).toBe('navalwar');
    expect(document.getElementById('main-stage')!.textContent).toContain('Pacific Armada');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Red Alert Duel');
    // Reset category and test player filter
    document.querySelector<HTMLButtonElement>('[data-ml-online-cat="all"]')!.click();
    const capacity = document.querySelector<HTMLSelectElement>('#ml-online-players')!;
    capacity.value = '2';
    capacity.dispatchEvent(new Event('change'));
    expect(document.getElementById('main-stage')!.textContent).toContain('Red Alert Duel');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Pacific Armada');

    // 3. 14-language chat translation selector + full slash commands (/r, /locate, /emote, /help)
    const transSel = document.getElementById('chat-translate-sel') as HTMLSelectElement;
    expect(transSel).not.toBeNull();
    expect(transSel.options.length).toBe(15); // Off + 14 VERA languages
    transSel.value = 'ja';
    transSel.dispatchEvent(new Event('change'));
    expect(app.state.translateLang).toBe('ja');

    // Incoming private chat records lastPagerName -> /r replies to Kironix
    app.state.chatChannel = 'lobby';
    app.applyLobbyEvents({
      cursor: 10,
      events: [
        {
          kind: 'chat',
          payload: {
            from: { name: 'Kironix' },
            text: 'Want a rematch?',
            private: true,
            action: false,
            visit: true,
          },
        },
      ],
    });
    expect(app.state.lastPagerName).toBe('Kironix');

    const chatInput = document.getElementById('bottom-chat-input') as HTMLInputElement;
    const chatForm = document.getElementById('bottom-chat-form') as HTMLFormElement;
    chatInput.value = '/r On my way!';
    chatForm.dispatchEvent(new Event('submit', { cancelable: true }));
    expect(mocks.sendLobbyChat).toHaveBeenCalledWith('On my way!', ['Kironix'], false, true);

    // /locate dispatches locate command and `located` event displays status in chat
    chatInput.value = '/locate Kironix';
    chatForm.dispatchEvent(new Event('submit', { cancelable: true }));
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('locate', { name: 'Kironix' });
    app.applyLobbyEvents({
      cursor: 11,
      events: [{ kind: 'located', payload: { channel: { name: 'Friday 4v4' } } }],
    });
    expect(app.state.online.chatLines.some((l) => l.text.includes('Kironix') && l.text.includes('Friday 4v4'))).toBe(true);

    // /emote sends action=true
    chatInput.value = '/emote salutes the commander';
    chatForm.dispatchEvent(new Event('submit', { cancelable: true }));
    expect(mocks.sendLobbyChat).toHaveBeenCalledWith('salutes the commander', [], true, true);

    // /help prints command reference notice
    chatInput.value = '/help';
    chatForm.dispatchEvent(new Event('submit', { cancelable: true }));
    expect(app.state.online.chatLines.some((l) => l.system && l.text.includes('/locate'))).toBe(true);

    // 4. Online lifecycle: room_reopened preserves seats, host_changed clears startPending, relay_renewed + Resume Match, queued running room auto-join
    app.openActiveRoom();
    app.state.activeRoom.seats = [
      {
        id: 'seat-halvor',
        name: app.state.user.name,
        isHost: true,
        isMe: true,
        isAi: false,
        os: 24.8,
        badge: 'Major',
        team: 1,
        country: 'Korea',
        colorIdx: 4,
        start: 3,
        ready: true,
      },
      {
        id: 'seat-kironix',
        name: 'Kironix',
        isHost: false,
        isMe: false,
        isAi: false,
        os: 38.2,
        badge: 'General',
        team: 0,
        country: 'Iraq',
        colorIdx: 2,
        start: 1,
        ready: true,
      },
    ];
    app.applyLobbyEvents({
      cursor: 12,
      events: [
        {
          kind: 'room_reopened',
          payload: {
            channel: {
              id: 'room-rmg',
              name: 'RMG Test Room',
              kind: 41,
              max_users: 8,
            },
            members: [
              { player_id: 'p-host', name: app.state.user.name, flags: 1 },
              { player_id: 'p-guest', name: 'Kironix', flags: 0 },
            ],
          },
        },
      ],
    });
    const reopenedKironix = app.state.activeRoom.seats.find((s) => s.name === 'Kironix')!;
    expect(reopenedKironix.country).toBe('Iraq');
    expect(reopenedKironix.colorIdx).toBe(2);
    expect(reopenedKironix.start).toBe(1);
    expect(app.state.online.room.roomChatLines.some((l) => l.text.includes('reopened'))).toBe(true);

    // host_changed transfers host and clears startPending
    app.state.online.room.startPending = true;
    app.applyLobbyEvents({
      cursor: 13,
      events: [{ kind: 'host_changed', payload: { member: { name: 'Kironix' }, channel: { name: 'RMG Test Room' } } }],
    });
    expect(app.state.online.room.isHost).toBe(false);
    expect(app.state.online.room.startPending).toBe(false);

    // relay_renewed tracks activeMatchId and exposes Resume Match button in Active Room
    app.applyLobbyEvents({
      cursor: 14,
      events: [{ kind: 'relay_renewed', payload: { match_id: 'match-777', relay: { url: 'wss://relay.example' } } }],
    });
    expect(app.state.online.room.activeMatchId).toBe('match-777');
    app.renderAll();
    const resumeBtn = document.getElementById('room-resume-match-btn') as HTMLButtonElement | null;
    expect(resumeBtn).not.toBeNull();
    mocks.resumeLobbyMatch.mockResolvedValueOnce({
      match_id: 'match-777',
      cursor: 55,
      relay: { url: 'wss://relay.example' },
    });
    resumeBtn!.click();
    await flushAsync();
    expect(mocks.resumeLobbyMatch).toHaveBeenCalledWith('match-777');

    // Queued running match auto-joins by room_id when room reopens in snapshot
    app.state.online.room.inRoom = false;
    app.state.queuedRunningIds.clear();
    app.state.queuedRunningIds.add('room-42');
    app.applyLobbySnapshot({
      channels: [
        {
          id: 'room-42',
          kind: 41,
          name: 'Friday Rematch',
          users: 3,
          max_users: 8,
          tournament: 1,
          flags: 0,
          game_flags: 0,
          ping: 18,
          ex_info: '',
        },
      ],
      matches: [],
      running: [],
      stats: null,
    });
    expect(mocks.joinLobbyRoom).toHaveBeenCalledWith('Friday Rematch', '');
    expect(app.state.queuedRunningIds.has('room-42')).toBe(false);

    // Clean up live state flags
    app.state.online.connected = false;
    app.state.online.room.inRoom = false;
    app.state.online.room.activeMatchId = null;
    app.state.online.catalog = null;
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('renders ergonomic Online Map Library cards with web-fetched HD previews, stem-matched installed Play/Room actions, Hide Installed filter, pagination, and Download & Play lightbox', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const shaUninstalled = '26b8a3734c0c32ce14797168cac892f0b450493bfbbff48a5398b1bedacff1ac';
    const shaInstalledStem = '693a38911375d8b645f7cb5a9c02fc4b2ea4114ebb3503f3f5f04461ec384044';
    app.state.activeRoom.joined = true;
    app.state.online.room.inRoom = false;
    app.state.localMaps = [
      {
        path: '/Maps/WW5_Alpaca.map',
        filename: 'WW5_Alpaca.map',
        name: 'WW5 Alpaca Custom Name',
        maxPlayers: 8,
        theater: 'URBAN',
        sizeBytes: 331000,
        source: 'vera-maps',
        modifiedEpochMs: 1700000000000,
      },
    ];
    const extraMaps = Array.from({ length: 63 }, (_, i) => ({
      sha256: `${(i + 10).toString(16).padStart(64, '0')}`,
      name: `Online Arena #${i + 1}`,
      fileName: `arena_${i + 1}.yrm`,
      players: 4,
      byteLength: 200000 + i,
      categories: ['small'],
      installed: false,
    }));
    app.state.online.catalog = {
      revision: 224,
      total: 65,
      maps: [
        {
          sha256: shaUninstalled,
          name: '[120] Heck Freezes Over',
          fileName: 'heck120.yrm',
          players: 120,
          byteLength: 3800000,
          categories: ['large'],
          installed: false,
        },
        {
          sha256: shaInstalledStem,
          name: '-VS- WW5 - Alpaca.edit.v14.022',
          fileName: 'WW5_Alpaca.yrm',
          players: 8,
          byteLength: 331000,
          categories: ['large', 'oil'],
          installed: true,
          installedPath: '/Maps/WW5_Alpaca.map',
        },
        ...extraMaps,
      ],
    };
    app.state.mapLibView = 'online';
    app.state.onlineMapCategory = 'all';
    app.state.onlineMapPlayers = 'all';
    app.state.onlineMapHideInstalled = false;
    app.state.onlineMapVisibleLimit = 60;
    app.setTopSection('library', 'maps');
    assertNoDuplicateIds('online-library-ergonomic-grid');

    // 1. Uninstalled map renders web-fetched preview URL with no-referrer and NO raw SHA clutter on cards
    const heckImg = document.querySelector<HTMLImageElement>(`[data-online-preview-img="${shaUninstalled}"]`)!;
    expect(heckImg).not.toBeNull();
    expect(heckImg.getAttribute('src')).toBe(
      `https://lobby.vera20k.org/v1/library/previews/${shaUninstalled}.png`
    );
    expect(heckImg.getAttribute('referrerpolicy')).toBe('no-referrer');
    expect(document.getElementById('main-stage')!.textContent).not.toContain(shaUninstalled.slice(0, 8));

    // 2. Installed `.yrm` catalog entry matched to local `.map` gets compact Play button (no cluttered ROOM bar on card)
    const installedCard = document.querySelector<HTMLElement>(`[data-online-card-sha="${shaInstalledStem}"]`)!;
    expect(installedCard.querySelector('[data-play-local-map="/Maps/WW5_Alpaca.map"]')).not.toBeNull();
    expect(installedCard.querySelector('[data-room-local-map]')).toBeNull();

    // 3. Pagination: shows 60 initially and expands cleanly via Show More
    expect(document.querySelectorAll('[data-online-card-sha]').length).toBe(60);
    const showMoreBtn = document.getElementById('ml-online-show-more-btn') as HTMLButtonElement;
    expect(showMoreBtn).not.toBeNull();
    showMoreBtn.click();
    expect(document.querySelectorAll('[data-online-card-sha]').length).toBe(65);

    // 4. Hide Installed toggle hides WW5_Alpaca while keeping uninstalled maps
    const hideBtn = document.getElementById('ml-online-hide-installed') as HTMLButtonElement;
    hideBtn.click();
    expect(app.state.onlineMapHideInstalled).toBe(true);
    expect(document.querySelector(`[data-online-card-sha="${shaInstalledStem}"]`)).toBeNull();
    expect(document.querySelector(`[data-online-card-sha="${shaUninstalled}"]`)).not.toBeNull();

    // 5. Clicking preview opens Online Map Lightbox with full web preview + Download & Play
    //    First verify Download & Play failure unlocks the buttons instead of wedging them disabled
    document.querySelector<HTMLButtonElement>(`[data-lightbox-online-sha="${shaUninstalled}"]`)!.click();
    assertNoDuplicateIds('online-map-lightbox');
    const lbImg = document.getElementById('online-lb-img') as HTMLImageElement;
    expect(lbImg).not.toBeNull();
    expect(lbImg.getAttribute('src')).toBe(
      `https://lobby.vera20k.org/v1/library/previews/${shaUninstalled}.png`
    );
    mocks.downloadOnlineMap.mockRejectedValueOnce(new Error('network timeout'));
    document.getElementById('online-lb-dl-play')!.click();
    await flushAsync();
    const retryDlPlay = document.getElementById('online-lb-dl-play') as HTMLButtonElement;
    expect(retryDlPlay).not.toBeNull();
    expect(retryDlPlay.disabled).toBe(false);

    // 6. Plain Download inside lightbox transitions open lightbox to Installed + Play (+ Use in Room when hosting live room)
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    mocks.downloadOnlineMap.mockResolvedValueOnce('/Maps/heck120.map');
    document.getElementById('online-lb-dl')!.click();
    await flushAsync();
    expect(document.getElementById('online-lb-play')).not.toBeNull();
    expect(document.getElementById('online-lb-room')).not.toBeNull();
    app.state.online.connected = false;
    app.state.online.room.inRoom = false;
    app.state.online.room.isHost = false;
    app.closeModal();

    // 7. Card-initiated download + opening lightbox mid-download updates lightbox on completion,
    //    and closing/opening another modal mid-download never clobbers the unrelated modal
    const shaArena1 = `${(10).toString(16).padStart(64, '0')}`;
    const shaArena2 = `${(11).toString(16).padStart(64, '0')}`;
    let resolveArena1!: (path: string) => void;
    mocks.downloadOnlineMap.mockImplementationOnce(
      () =>
        new Promise<string>((res) => {
          resolveArena1 = res;
        })
    );
    app.state.onlineMapHideInstalled = false;
    app.setTopSection('library', 'maps');
    document.querySelector<HTMLButtonElement>(`[data-dl-online-sha="${shaArena1}"]`)!.click();
    // Open lightbox mid-download -> buttons disabled while downloading
    document.querySelector<HTMLButtonElement>(`[data-lightbox-online-sha="${shaArena1}"]`)!.click();
    expect((document.getElementById('online-lb-dl') as HTMLButtonElement).disabled).toBe(true);
    resolveArena1('/Maps/arena_1.map');
    await flushAsync();
    expect(document.getElementById('online-lb-play')).not.toBeNull();
    app.closeModal();

    // Download & Play started in Arena2 lightbox, then user switches to Settings modal -> unrelated modal stays open
    let resolveArena2!: (path: string) => void;
    mocks.downloadOnlineMap.mockImplementationOnce(
      () =>
        new Promise<string>((res) => {
          resolveArena2 = res;
        })
    );
    document.querySelector<HTMLButtonElement>(`[data-lightbox-online-sha="${shaArena2}"]`)!.click();
    document.getElementById('online-lb-dl-play')!.click();
    app.openAccountModal('launcher');
    resolveArena2('/Maps/arena_2.map');
    await flushAsync();
    expect(document.querySelector('#modal-root #ln-audio-enabled')).not.toBeNull();
    app.closeModal();

    // 8. Size-collision guard + `-<sha8>.map` precedence + full-size lightbox prefers web PNG over downscaled card thumb
    const shaCollide = 'aabbccdd11223344556677889900aabbccdd11223344556677889900aabbccdd';
    const shaMismatch = '11223344556677889900aabbccdd11223344556677889900aabbccdd11223344';
    app.state.localMaps = [
      {
        path: '/Maps/duel.map',
        filename: 'duel.map',
        name: 'Duel v1',
        maxPlayers: 2,
        theater: 'TEMPERATE',
        sizeBytes: 50000,
        source: 'vera-maps',
        modifiedEpochMs: 1700000000000,
      },
      {
        path: '/Maps/duel-aabbccdd.map',
        filename: 'duel-aabbccdd.map',
        name: 'Duel v2',
        maxPlayers: 2,
        theater: 'TEMPERATE',
        sizeBytes: 50000,
        source: 'vera-maps',
        modifiedEpochMs: 1700000000000,
      },
    ];
    const { findLocalMapForOnlineEntry } = await import('../views/mapLibrary');
    const copy = { ...app.state.localMaps[0], path: '/Maps/Pack A/duel.map' };
    const variant = { ...copy, path: '/Maps/Pack B/duel.map' };
    const entry = {
      sha256: shaMismatch, fileName: 'duel.map', name: 'Duel', byteLength: 50000,
      players: 2, categories: [], installed: false,
    };
    app.state.localMaps.push(copy, variant);
    expect(findLocalMapForOnlineEntry(entry)).toBeNull();
    app.state.mapCardPreviews[variant.path] = {
      path: variant.path, sha256: shaMismatch, kind: 'none', dataUrl: null, markers: [],
    };
    expect(findLocalMapForOnlineEntry(entry)?.path).toBe(variant.path);
    app.state.localMaps.splice(-2);
    app.state.mapCardPreviews['/Maps/duel-aabbccdd.map'] = {
      path: '/Maps/duel-aabbccdd.map',
      sha256: shaCollide,
      kind: 'hd',
      dataUrl: 'data:image/png;base64,CARDTHUMB',
      markers: [],
    };
    app.state.online.catalog = {
      revision: 225,
      total: 2,
      maps: [
        {
          sha256: shaCollide,
          name: 'Duel Collide',
          fileName: 'duel.yrm',
          players: 2,
          byteLength: 50000,
          categories: ['duels'],
          installed: true,
        },
        {
          sha256: shaMismatch,
          name: 'Duel Wrong Size',
          fileName: 'duel.map',
          players: 2,
          byteLength: 99999,
          categories: ['duels'],
          installed: false,
        },
      ],
    };
    app.setTopSection('library', 'maps');
    // Same-size collision prefers `-<sha8>.map`, while mismatched exact filename stays downloadable (not falsely installed)
    expect(
      document.querySelector(`[data-online-card-sha="${shaCollide}"] [data-play-local-map="/Maps/duel-aabbccdd.map"]`)
    ).not.toBeNull();
    expect(
      document.querySelector(`[data-online-card-sha="${shaMismatch}"] [data-dl-online-sha="${shaMismatch}"]`)
    ).not.toBeNull();
    // Opening lightbox for installed map with only downscaled card thumb uses full-res web PNG
    document.querySelector<HTMLButtonElement>(`[data-lightbox-online-sha="${shaCollide}"]`)!.click();
    expect(document.getElementById('online-lb-img')?.getAttribute('src')).toBe(
      `https://lobby.vera20k.org/v1/library/previews/${shaCollide}.png`
    );
    app.closeModal();

    // 9. Web preview error with fallback records `onlinePreviewFailed` before swapping, and filtered empty state offers Reset Filters
    const mismatchImg = document.querySelector<HTMLImageElement>(`[data-online-preview-img="${shaMismatch}"]`)!;
    mismatchImg.dispatchEvent(new Event('error'));
    expect(app.state.onlinePreviewFailed.has(shaMismatch)).toBe(true);
    document.getElementById('ml-online-refresh')!.click();
    expect(app.state.onlinePreviewFailed.has(shaMismatch)).toBe(false);

    // Filtered empty state when catalog is non-empty shows filter message + Reset Filters (not "catalog is empty")
    document.querySelector<HTMLButtonElement>('[data-ml-online-cat="navalwar"]')!.click();
    expect(document.getElementById('main-stage')!.textContent).toContain('No maps match the active filters.');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Online map catalog is empty.');
    document.getElementById('ml-online-reset-filters')!.click();
    expect(app.state.onlineMapCategory).toBe('all');
    expect(document.querySelectorAll('[data-online-card-sha]').length).toBe(2);

    // Clean up
    app.state.onlineMapHideInstalled = false;
    app.state.onlinePreviewFailed.clear();
    app.state.online.catalog = null;
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('shows glowing Drag-and-Drop File Overlay on native & HTML5 drags and routes dropped maps/replays', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/usr/local/bin/vera20k';
    app.state.engine.ra2Dir = '/Games/RA2';
    app.state.engine.ra2Valid = true;

    let capturedDragCb: ((ev: { type: string; paths?: string[] }) => void) | null = null;
    mocks.onNativeDragDropEvent.mockImplementationOnce(async (cb: (ev: { type: string; paths?: string[] }) => void) => {
      capturedDragCb = cb;
      return () => {};
    });

    await app.boot();
    await flushAsync();
    expect(capturedDragCb).not.toBeNull();

    const overlay = document.getElementById('file-drop-overlay')!;
    expect(overlay.classList.contains('hidden')).toBe(true);

    // 1. Native enter with .map / .yrm -> shows Orbital Drop overlay in maps tone
    capturedDragCb!({ type: 'enter', paths: ['/Downloads/Heck_Frozen.map', '/Downloads/Bay.yrm'] });
    expect(overlay.classList.contains('hidden')).toBe(false);
    expect(overlay.dataset.dropTone).toBe('maps');
    expect(document.getElementById('file-drop-title')!.textContent).toContain('Import 2 Maps');
    expect(document.getElementById('file-drop-detail')!.textContent).toContain('Heck_Frozen.map');
    expect(overlay.querySelector('[data-drop-chip="maps"]')?.classList.contains('is-active')).toBe(true);
    expect(overlay.querySelector('[data-drop-chip="replay"]')?.classList.contains('is-active')).toBe(false);

    // Language switch while visible updates overlay copy dynamically
    app.setUiLang('de');
    expect(document.getElementById('file-drop-title')!.textContent).toContain('Karten');
    app.setUiLang('en');

    // 2. Native enter with .json.gz replay -> switches to replay observer tone
    capturedDragCb!({ type: 'enter', paths: ['/Downloads/tournament_final.json.gz'] });
    expect(overlay.dataset.dropTone).toBe('replay');
    expect(document.getElementById('file-drop-title')!.textContent).toContain('Drop Replay to Watch');
    expect(overlay.querySelector('[data-drop-chip="replay"]')?.classList.contains('is-active')).toBe(true);

    // 3. Native leave hides overlay
    capturedDragCb!({ type: 'leave' });
    expect(overlay.classList.contains('hidden')).toBe(true);

    // 4. Native drop of a .json.gz replay launches Observer replay
    mocks.launchReplay.mockResolvedValueOnce({
      pid: 4242,
      runDir: '/tmp/replay',
      spawnIniPath: '',
      commandPreview: 'vera20k --replay',
      usedBundleDir: false,
    });
    capturedDragCb!({ type: 'drop', paths: ['/Downloads/tournament_final.json.gz'] });
    await flushAsync();
    expect(overlay.classList.contains('hidden')).toBe(true);
    expect(mocks.launchReplay).toHaveBeenCalledWith(
      '/usr/local/bin/vera20k',
      '/Games/RA2',
      '/Downloads/tournament_final.json.gz',
      undefined
    );

    // 5. Native drop of mixed .map + .json.gz imports maps AND launches replay
    mocks.importMapFiles.mockResolvedValueOnce([
      {
        name: 'Heck Frozen',
        filename: 'Heck_Frozen.map',
        path: '/VERA/Maps/Heck_Frozen.map',
        maxPlayers: 4,
        theater: 'SNOW',
        sizeBytes: 180_000,
        modifiedEpochMs: 1_700_000_000_000,
        source: 'vera-maps',
      },
    ]);
    mocks.launchReplay.mockResolvedValueOnce({
      pid: 4343,
      runDir: '/tmp/replay2',
      spawnIniPath: '',
      commandPreview: 'vera20k --replay',
      usedBundleDir: false,
    });
    capturedDragCb!({ type: 'drop', paths: ['/Downloads/Heck_Frozen.map', '/Downloads/match2.json'] });
    await flushAsync();
    expect(mocks.importMapFiles).toHaveBeenCalledWith('/usr/local/bin/vera20k', ['/Downloads/Heck_Frozen.map']);
    expect(mocks.launchReplay).toHaveBeenCalledWith('/usr/local/bin/vera20k', '/Games/RA2', '/Downloads/match2.json', undefined);

    // 6. HTML5 non-file drag (e.g. text/seat) is ignored; HTML5 external file drag shows overlay; Escape dismisses
    const textDrag = new Event('dragenter', { cancelable: true }) as Event & { dataTransfer?: unknown };
    Object.defineProperty(textDrag, 'dataTransfer', { value: { types: ['text/plain'], files: [] } });
    window.dispatchEvent(textDrag);
    expect(overlay.classList.contains('hidden')).toBe(true);

    const fileDrag = new Event('dragenter', { cancelable: true }) as Event & { dataTransfer?: unknown };
    Object.defineProperty(fileDrag, 'dataTransfer', { value: { types: ['Files'], files: [] } });
    window.dispatchEvent(fileDrag);
    expect(overlay.classList.contains('hidden')).toBe(false);
    expect(document.getElementById('file-drop-title')!.textContent).toBe(
      'Drop maps to import · Drop replay to watch'
    );

    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(overlay.classList.contains('hidden')).toBe(true);
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('supports Map Sort, Recently Played strip in Skirmish & Room pickers, and 1-click Host Room flows', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/usr/local/bin/vera20k';
    app.state.engine.ra2Dir = '/Games/RA2';
    app.state.engine.ra2Valid = true;

    const localMaps: LocalMapEntry[] = [
      {
        name: 'Zebra Canyon',
        filename: 'zebra.map',
        path: '/maps/zebra.map',
        maxPlayers: 2,
        theater: 'DESERT',
        sizeBytes: 900_000,
        modifiedEpochMs: 1_700_000_000_001,
        source: 'vera-maps',
      },
      {
        name: 'Arctic Basin',
        filename: 'arctic.map',
        path: '/maps/arctic.map',
        maxPlayers: 8,
        theater: 'SNOW',
        sizeBytes: 150_000,
        modifiedEpochMs: 1_700_000_000_002,
        source: 'vera-maps',
      },
      {
        name: 'Bay of Pigs',
        filename: 'bay.map',
        path: '/maps/bay.map',
        maxPlayers: 4,
        theater: 'TEMPERATE',
        sizeBytes: 420_000,
        modifiedEpochMs: 1_700_000_000_003,
        source: 'vera-maps',
      },
    ];
    mocks.listLocalMaps.mockResolvedValue({ maps: localMaps, dirsScanned: ['/maps'] });
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: '/usr/local/bin/vera20k',
      ra2Dir: '/Games/RA2',
      playerName: 'Halvor',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      hideOnLaunch: false,
      recentMaps: ['/maps/bay.map', '/maps/zebra.map'],
    });

    await app.boot();
    await app.enterFullLauncherFromChooser();
    await flushAsync();
    expect(app.state.recentMaps).toEqual(['/maps/bay.map', '/maps/zebra.map']);

    // 1. Collection -> Local Maps: Sort dropdown reorders cards (Name / Players / Size / Recently Played)
    app.state.mapLibView = 'local';
    app.setTopSection('library', 'maps');
    const getLocalCardPaths = () =>
      Array.from(document.querySelectorAll<HTMLElement>('[data-map-card-path]')).map((el) => el.dataset.mapCardPath);

    expect(getLocalCardPaths()).toEqual(['/maps/arctic.map', '/maps/bay.map', '/maps/zebra.map']);

    const localSortSel = document.getElementById('ml-local-sort') as HTMLSelectElement;
    localSortSel.value = 'size';
    localSortSel.dispatchEvent(new Event('change'));
    expect(getLocalCardPaths()).toEqual(['/maps/zebra.map', '/maps/bay.map', '/maps/arctic.map']);

    const localSortSel2 = document.getElementById('ml-local-sort') as HTMLSelectElement;
    localSortSel2.value = 'recent';
    localSortSel2.dispatchEvent(new Event('change'));
    expect(getLocalCardPaths()).toEqual(['/maps/bay.map', '/maps/zebra.map', '/maps/arctic.map']);

    // 2. Skirmish Map Picker: Recently Played strip & Sort dropdown
    app.openSkirmishMapPickerModal();
    const skRecentStrip = document.getElementById('skmp-recent-strip')!;
    expect(skRecentStrip.classList.contains('hidden')).toBe(false);
    const skRecentBtns = Array.from(skRecentStrip.querySelectorAll<HTMLButtonElement>('[data-skmp-recent-map]'));
    expect(skRecentBtns.map((b) => b.dataset.skmpRecentMap)).toEqual(['/maps/bay.map', '/maps/zebra.map']);

    const skSortSel = document.getElementById('skmp-sort') as HTMLSelectElement;
    skSortSel.value = 'size';
    skSortSel.dispatchEvent(new Event('change'));
    const skListPaths = Array.from(document.querySelectorAll<HTMLElement>('[data-sk-hover-map]')).map(
      (el) => el.dataset.skHoverMap
    );
    expect(skListPaths).toEqual(['/maps/zebra.map', '/maps/bay.map', '/maps/arctic.map']);

    // Click recent pill -> selects map and closes picker
    skRecentBtns[1].click();
    expect(app.state.skirmish.mapPath).toBe('/maps/zebra.map');
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(true);

    // Launching Skirmish updates recentMaps ordering (zebra becomes #1) and persists config
    mocks.launchSkirmish.mockResolvedValueOnce({
      pid: 5151,
      runDir: '/tmp/sk',
      spawnIniPath: '/tmp/sk/spawn.ini',
      commandPreview: 'vera20k -SPAWN',
      usedBundleDir: false,
    });
    app.setTopSection('skirmish', 'skirmish');
    document.getElementById('skirmish-spawn-btn')!.click();
    await flushAsync();
    expect(app.state.recentMaps[0]).toBe('/maps/zebra.map');
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({
        recentMaps: ['/maps/zebra.map', '/maps/bay.map'],
      })
    );

    // 3. Room Map Picker: Recently Played strip & Sort dropdown
    app.openMapPickerModal();
    const mpRecentStrip = document.getElementById('mp-recent-strip')!;
    expect(mpRecentStrip.classList.contains('hidden')).toBe(false);
    const mpRecentBtns = Array.from(mpRecentStrip.querySelectorAll<HTMLButtonElement>('[data-mp-recent-map]'));
    expect(mpRecentBtns.map((b) => b.dataset.mpRecentMap)).toEqual(['/maps/zebra.map', '/maps/bay.map']);

    const mpSortSel = document.getElementById('mp-sort') as HTMLSelectElement;
    mpSortSel.value = 'players';
    mpSortSel.dispatchEvent(new Event('change'));
    const mpListPaths = Array.from(document.querySelectorAll<HTMLElement>('[data-pick-local-map]')).map(
      (el) => el.dataset.pickLocalMap
    );
    expect(mpListPaths).toEqual(['/maps/arctic.map', '/maps/bay.map', '/maps/zebra.map']);

    mpRecentBtns[1].click();
    expect(app.state.online.room.localMapPath).toBe('/maps/bay.map');

    // 4. 1-click Host Room while signed out -> stashes pendingHostMap, opens Sign-In, resumes into Create Room after sign-in!
    app.state.online.connected = false;
    app.state.mapLibView = 'local';
    app.setTopSection('library', 'maps');
    const hostLocalBtn = document.querySelector<HTMLButtonElement>('[data-host-local-map="/maps/arctic.map"]')!;
    expect(hostLocalBtn).not.toBeNull();
    hostLocalBtn.click();
    expect(app.state.pendingHostMap?.path).toBe('/maps/arctic.map');
    expect(document.getElementById('auth-signin-form')).not.toBeNull();

    // Switching auth tabs preserves pendingHostMap; closing auth modal clears it
    document.querySelector<HTMLButtonElement>('[data-auth-tab="register"]')!.click();
    expect(app.state.pendingHostMap?.path).toBe('/maps/arctic.map');
    app.closeModal();
    expect(app.state.pendingHostMap).toBeNull();

    // Re-click Host from Local Lightbox -> sign in as guest -> Create Room opens automatically with preselected map!
    app.openLocalMapLightbox(localMaps[1], '/maps/arctic.map', null);
    document.getElementById('local-lb-host')!.click();
    expect(app.state.pendingHostMap?.path).toBe('/maps/arctic.map');

    mocks.signInLobby.mockResolvedValueOnce({
      connected: true,
      streamMode: 'ws',
      playerId: 'p1',
      nickname: 'Halvor',
      isGuest: true,
      lobbyUrl: 'https://lobby.vera20k.org',
      features: [],
      motd: '',
    });
    document.getElementById('auth-guest-btn')!.click();
    await flushAsync();
    await new Promise((r) => setTimeout(r, 15));

    const banner = document.getElementById('cr-map-banner');
    expect(banner).not.toBeNull();
    expect(banner!.textContent).toContain('Arctic Basin');

    // Submit Create Room -> binds localMapPath and calls createLobbyRoom
    mocks.createLobbyRoom.mockResolvedValueOnce({ events: [] });
    (document.getElementById('cr-form') as HTMLFormElement).dispatchEvent(new Event('submit', { cancelable: true }));
    await flushAsync();
    expect(app.state.online.room.localMapPath).toBe('/maps/arctic.map');
    expect(mocks.createLobbyRoom).toHaveBeenCalled();

    // 5. Online Map Library: Sort & 1-click Download & Host from Online card & Lightbox
    const onlineMaps = [
      {
        sha256: '1'.repeat(64),
        name: 'Zephyr Ridge',
        fileName: 'zephyr.map',
        players: 2,
        byteLength: 850_000,
        categories: ['standard'],
        installed: false,
      },
      {
        sha256: '2'.repeat(64),
        name: 'Bay of Pigs',
        fileName: 'bay.map',
        players: 4,
        byteLength: 420_000,
        categories: ['standard'],
        installed: true,
        installedPath: '/maps/bay.map',
      },
      {
        sha256: '3'.repeat(64),
        name: 'Mega Polar',
        fileName: 'mega_polar.map',
        players: 8,
        byteLength: 190_000,
        categories: ['standard'],
        installed: false,
      },
    ];
    app.state.online.catalog = { revision: 1, total: 3, maps: onlineMaps };
    app.state.mapLibView = 'online';
    app.setTopSection('library', 'maps');

    const getOnlineShas = () =>
      Array.from(document.querySelectorAll<HTMLElement>('[data-online-card-sha]')).map((el) => el.dataset.onlineCardSha);
    expect(getOnlineShas()).toEqual(['3'.repeat(64), '2'.repeat(64), '1'.repeat(64)]);

    const onlineSortSel = document.getElementById('ml-online-sort') as HTMLSelectElement;
    expect(onlineSortSel.value).toBe('players');
    onlineSortSel.value = 'name';
    onlineSortSel.dispatchEvent(new Event('change'));
    expect(getOnlineShas()).toEqual(['2'.repeat(64), '3'.repeat(64), '1'.repeat(64)]);

    const onlineSortSel2 = document.getElementById('ml-online-sort') as HTMLSelectElement;
    onlineSortSel2.value = 'recent';
    onlineSortSel2.dispatchEvent(new Event('change'));
    expect(getOnlineShas()[0]).toBe('2'.repeat(64));

    // Uninstalled online map card Host button -> downloads then opens Create Room pre-bound!
    mocks.downloadOnlineMap.mockResolvedValueOnce('/maps/mega_polar.map');
    const hostOnlineBtn = document.querySelector<HTMLButtonElement>(`[data-host-online-sha="${'3'.repeat(64)}"]`)!;
    expect(hostOnlineBtn).not.toBeNull();
    hostOnlineBtn.click();
    await flushAsync();
    await flushAsync();
    expect(mocks.downloadOnlineMap).toHaveBeenCalledWith(
      'https://lobby.vera20k.org',
      '/usr/local/bin/vera20k',
      '3'.repeat(64),
      'mega_polar.map'
    );
    const onlineHostBanner = document.getElementById('cr-map-banner');
    expect(onlineHostBanner).not.toBeNull();
    expect(onlineHostBanner!.textContent).toContain('Mega Polar');

    // Clear preselected map button removes banner
    document.getElementById('cr-clear-map')!.click();
    expect(document.getElementById('cr-map-banner')).toBeNull();
    app.closeModal();

    // Online Map Lightbox also renders Host Room button for installed map
    app.openOnlineMapLightbox(onlineMaps[1]);
    expect(document.getElementById('online-lb-host')).not.toBeNull();
    document.getElementById('online-lb-host')!.click();
    expect(document.getElementById('cr-map-banner')!.textContent).toContain('Bay of Pigs');
    app.closeModal();

    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('enforces critic invariants: in-room Host guard, Create Room rollback, drag-overlay safety, pendingDeepLink isolation, card Download & Host navigation guard, and running-engine replay guard', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/usr/local/bin/vera20k';
    app.state.engine.ra2Dir = '/Games/RA2';
    app.state.engine.ra2Valid = true;
    app.state.online.connected = true;

    // 1. Hosting while already in an active live room refuses cleanly without mutating room state
    app.state.online.room.inRoom = true;
    app.state.online.room.channelId = 'chan-active';
    app.state.online.room.localMapPath = '/maps/existing.map';
    app.state.activeRoom.mapId = 'heck';
    app.hostRoomWithMap({ path: '/maps/other.map', name: 'Other Map', maxPlayers: 4 });
    expect(app.state.online.room.localMapPath).toBe('/maps/existing.map');
    expect(document.getElementById('cr-form')).toBeNull();

    // 2. createLobbyRoom error rolls back ALL mutated online/active room fields atomically
    app.state.online.room.inRoom = false;
    app.state.online.room.channelId = 'chan-prev';
    app.state.online.room.localMapPath = '/maps/prev.map';
    app.state.activeRoom.modeId = 1;
    app.state.activeRoom.mode = 'Battle';
    app.state.activeRoom.mapId = 'heck';
    app.openCreateRoomModal({ preselectedMap: { path: '/maps/new.map', name: 'Arctic Circle', maxPlayers: 8 } });
    (document.getElementById('cr-mode') as HTMLSelectElement).value = '2';
    mocks.createLobbyRoom.mockRejectedValueOnce(new Error('Room creation rejected'));
    document.getElementById('cr-form')!.dispatchEvent(new Event('submit', { cancelable: true }));
    await flushAsync();
    expect(app.state.online.room.localMapPath).toBe('/maps/prev.map');
    expect(app.state.activeRoom.modeId).toBe(1);
    expect(app.state.activeRoom.mode).toBe('Battle');
    expect(app.state.activeRoom.mapId).toBe('heck');

    // 3. Stale pendingDeepLink does NOT hijack Host Room sign-in continuation; auth close clears both
    app.state.online.connected = false;
    app.state.pendingDeepLink = { kind: 'join', roomName: 'OldRoom', password: null, raw: 'vera20k://join/OldRoom' };
    app.hostRoomWithMap({ path: '/maps/target.map', name: 'Target Arena', maxPlayers: 4 });
    expect(app.state.pendingDeepLink).toBeNull();
    expect(app.state.pendingHostMap?.path).toBe('/maps/target.map');
    app.closeModal();
    expect(app.state.pendingHostMap).toBeNull();
    expect(app.state.pendingDeepLink).toBeNull();

    // 4. Card-initiated Download & Host does NOT hijack user if they switched views mid-download
    app.state.online.connected = true;
    let resolveDownload!: (p: string) => void;
    mocks.downloadOnlineMap.mockImplementationOnce(
      () => new Promise<string>((resolve) => {
        resolveDownload = resolve;
      })
    );
    app.state.online.catalog = {
      revision: 1,
      total: 1,
      maps: [
        {
          sha256: '9'.repeat(64),
          name: 'Slow Download Map',
          fileName: 'slow.map',
          players: 4,
          byteLength: 500_000,
          categories: ['standard'],
          installed: false,
        },
      ],
    };
    app.state.mapLibView = 'online';
    app.setTopSection('library', 'maps');
    document.querySelector<HTMLButtonElement>(`[data-host-online-sha="${'9'.repeat(64)}"]`)!.click();
    // User navigates away to Skirmish while download is still running
    app.setTopSection('skirmish', 'skirmish');
    resolveDownload('/maps/slow.map');
    await flushAsync();
    await flushAsync();
    expect(document.getElementById('cr-form')).toBeNull();

    // 5. Drag overlay safety: Escape -> dragover stays hidden; renderAll during HTML5 drag + dragleave hides cleanly;
    //    HTML5 stray events during active native drag never clobber native paths or hide overlay
    const overlay = document.getElementById('file-drop-overlay')!;
    const makeDragEvt = (type: string, types: string[] = ['Files']) => {
      const ev = new Event(type, { cancelable: true }) as Event & { dataTransfer?: unknown };
      Object.defineProperty(ev, 'dataTransfer', { value: { types, files: [] } });
      return ev;
    };
    window.dispatchEvent(makeDragEvt('dragenter'));
    expect(overlay.classList.contains('hidden')).toBe(false);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(overlay.classList.contains('hidden')).toBe(true);
    window.dispatchEvent(makeDragEvt('dragover'));
    expect(overlay.classList.contains('hidden')).toBe(true);

    // renderAll during HTML5 drag clamps nested depth so single dragleave dismisses overlay
    window.dispatchEvent(makeDragEvt('dragenter'));
    window.dispatchEvent(makeDragEvt('dragenter'));
    app.renderAll();
    window.dispatchEvent(makeDragEvt('dragleave'));
    expect(overlay.classList.contains('hidden')).toBe(true);

    // Active Tauri native drag is immune to stray HTML5 dragenter/dragleave
    app.handleNativeDragDropEvent({ type: 'enter', paths: ['/replays/final.json.gz'] });
    expect(overlay.dataset.dropTone).toBe('replay');
    window.dispatchEvent(makeDragEvt('dragenter'));
    expect(overlay.dataset.dropTone).toBe('replay');
    expect(document.getElementById('file-drop-detail')!.textContent).toBe('final.json.gz');
    window.dispatchEvent(makeDragEvt('dragleave'));
    expect(overlay.classList.contains('hidden')).toBe(false);
    app.handleNativeDragDropEvent({ type: 'leave' });
    expect(overlay.classList.contains('hidden')).toBe(true);

    // 6. Dropping a replay while engine is already running or when launchReplay rejects preserves lastLaunchMeta
    const campaignMeta = {
      mode: 'campaign' as const,
      scenario: 'ALL01UMD.MAP',
      campaignId: 'ALL1',
      mapName: 'Time Shift',
      modFolder: null,
      startedEpochMs: Date.now(),
    };
    app.state.engine.lastLaunchMeta = campaignMeta;
    app.state.engine.running = {
      pid: 9999,
      mode: 'campaign',
      label: 'Time Shift',
      runDir: '/tmp/campaign',
      startedEpochMs: Date.now(),
    };
    mocks.launchReplay.mockClear();
    await app.handleNativeFileDrop(['/Downloads/not_now.json.gz']);
    expect(mocks.launchReplay).not.toHaveBeenCalled();
    expect(app.state.engine.lastLaunchMeta).toEqual(campaignMeta);

    app.state.engine.running = null;
    mocks.launchReplay.mockRejectedValueOnce(new Error('Invalid replay JSON'));
    await app.handleNativeFileDrop(['/Downloads/settings.json']);
    expect(app.state.engine.lastLaunchMeta).toEqual(campaignMeta);

    // 7. Demo-mode (non-Tauri) 1-click Host Room enters room bound to chosen map
    mocks.isTauriRuntime.mockReturnValue(false);
    app.state.online.connected = false;
    app.state.online.room.inRoom = false;
    app.hostRoomWithMap({ path: '/maps/bay.map', name: 'Bay of Pigs', maxPlayers: 4, theater: 'TEMPERATE' });
    expect(document.getElementById('cr-map-banner')!.textContent).toContain('Bay of Pigs');
    document.getElementById('cr-form')!.dispatchEvent(new Event('submit', { cancelable: true }));
    await flushAsync();
    expect(app.state.online.room.localMapPath).toBe('/maps/bay.map');
    expect(app.state.subTab).toBe('room');
  });
});
