import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { gameOptions, type GameOptions } from '../backend/gameOptions';
import {
  acceptMatchDefaults, currentDefaults, forgetMatchDefaults, loadMatchDefaults, skirmishSpeed,
} from '../state/matchDefaults';
import { hydratePreferences, playPreferences, roomPreferences } from '../state/playPreferences';
import { buildSavedSkirmishSetup, hydrateSkirmishSetup } from '../state/persistence';
import { speedCodeToLabel, speedLabelToCode } from '../ui/rosterAndLobbyFormat';
import {
  flushAsync, mocks, mountFreshDom, resetLauncherState, sampleProbe, type LauncherTestApp,
} from './helpers/launcherHarness';

vi.mock('../backend/tauriBridge', async () => (await import('./helpers/launcherHarness')).mocks);
vi.mock('../backend/gameOptions', () => ({ gameOptions: vi.fn() }));
vi.mock('../earth/spinningEarth', async () => {
  const { mockEarthCtrl } = await import('./helpers/launcherHarness');
  return { initSpinningEarth: vi.fn(() => mockEarthCtrl) };
});

const target = { veraBin: '/bin/vera20k', ra2Dir: '/game', modFolder: null, lang: 'en' as const };
function profile(gameSpeed: number, difficulty: number): GameOptions {
  return {
    version: 1, revision: 'one', installed: true, rulesChanged: false,
    matchDefaults: { gameSpeed, difficulty, offlineCheats: false }, rows: [], keyboard: null, screens: [],
  };
}

let app: LauncherTestApp;
beforeAll(async () => {
  Object.assign(window, { __VERA_DISABLE_AUTOBOOT__: true });
  mountFreshDom();
  app = (await import('../main')).__test;
});
beforeEach(() => {
  resetLauncherState(app);
  forgetMatchDefaults();
  hydratePreferences();
  mocks.isTauriRuntime.mockReturnValue(true);
  mocks.launchCampaign.mockResolvedValue({ pid: 42 });
  mocks.launchSkirmish.mockResolvedValue({ pid: 43 });
  vi.mocked(gameOptions).mockReset().mockResolvedValue(profile(8, 2));
  Object.assign(app.state.engine, { veraBin: target.veraBin, ra2Dir: target.ra2Dir, liveProbeJson: sampleProbe() });
  app.state.skirmish.mapPath = '/maps/fury.map';
});
afterEach(() => app.stopTelemetryPoll());

const select = (id: string) => document.getElementById(id) as HTMLSelectElement;
function choose(id: string, value: string) {
  const el = select(id);
  el.value = value;
  el.dispatchEvent(new Event('change', { bubbles: true }));
}

async function launchMission() {
  document.getElementById('launch-camp-mission-btn')!.click();
  await flushAsync();
}

describe('Independent mode preferences', () => {
  it('reads options and launches the selected mod campaign and game menu with its folder name', async () => {
    const folder = 'Ice Files';
    const scenario = 'ICE01.MAP';
    const { state } = app;
    state.engine.ra2Valid = true;
    state.localMods = { modsDir: '/mods', available: true, mods: [{
      folder, title: 'Winter', version: '1', description: '', path: '/mods/Ice Files', requiresAres: false,
    }] };
    mocks.runVeraProbe.mockResolvedValue({
      ...sampleProbe(),
      campaigns: [{ id: 'ICE', name: 'Winter', scenario, missions: [{ scenario, name: 'Ice', briefing: '' }] }],
    });
    app.setTopSection('campaign');
    choose('play-mod', folder);
    await flushAsync();
    expect(gameOptions).toHaveBeenLastCalledWith({ ...target, modFolder: folder }, { defaultsOnly: true });
    expect(state.campaign.selectedScenario).toBe(scenario);
    expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({
      activeMod: folder, playPreferences: expect.objectContaining({ campaignScenario: scenario }),
    }));
    await launchMission();
    expect(mocks.launchCampaign).toHaveBeenCalledWith(expect.objectContaining({ scenario, modFolder: folder }));
    app.setTopSection('library', 'mods');
    document.getElementById('mods-play')!.click();
    await flushAsync();
    expect(mocks.launchVeraDirect).toHaveBeenCalledWith(target.veraBin, target.ra2Dir, folder);
  });

  it('keeps an unset speed through setup and preserves Unlimited once chosen', async () => {
    app.state.skirmish.gameSpeed = null;
    const earlySave = JSON.stringify(buildSavedSkirmishSetup());
    expect(earlySave).not.toContain('gameSpeed');
    hydrateSkirmishSetup(JSON.parse(earlySave));
    await loadMatchDefaults();
    expect(skirmishSpeed()).toBe(8);
    app.state.skirmish.gameSpeed = 0;
    const unlimited = JSON.stringify(buildSavedSkirmishSetup());
    hydrateSkirmishSetup(JSON.parse(unlimited));
    acceptMatchDefaults(target, profile(2, 1));
    expect(skirmishSpeed()).toBe(0);
  });

  it('keeps existing skirmish speed, uses the profile once and remembers each mode through restart', async () => {
    hydrateSkirmishSetup({ ...buildSavedSkirmishSetup(), gameSpeed: 6 });
    expect(app.state.skirmish.gameSpeed).toBe(6);
    await loadMatchDefaults();
    expect(skirmishSpeed()).toBe(6);
    app.setTopSection('skirmish', 'skirmish');
    expect(app.state.skirmish.gameSpeed).toBe(6);
    // happy-dom indexes numeric option names as collection keys, so inspect
    // the emitted selection for the nonsequential speed codes.
    expect(select('sk-speed').querySelector('option[selected]')?.getAttribute('value')).toBe('6');
    choose('sk-speed', '1');
    const savedSkirmish = buildSavedSkirmishSetup();
    expect(savedSkirmish.gameSpeed).toBe(1);
    mocks.launchSkirmish.mockRejectedValueOnce('busy');
    await app.triggerRealSkirmishLaunch();
    expect(skirmishSpeed()).toBe(1);
    await app.triggerRealSkirmishLaunch();
    expect(mocks.launchSkirmish).toHaveBeenLastCalledWith(expect.objectContaining({ gameSpeed: 1, offlineCheats: false }));
    expect(app.state.engine.lastLaunchMeta?.gameSpeed).toBe(1);
    app.setTopSection('campaign', 'campaign');
    expect(select('camp-speed').querySelector('option[selected]')?.getAttribute('value')).toBe('8');
    expect(select('camp-difficulty').querySelector('option[selected]')?.getAttribute('value')).toBe('2');
    choose('camp-speed', '0');
    choose('camp-difficulty', '0');
    document.getElementById('camp-cheats')!.click();
    const saved = playPreferences();
    expect(saved).toMatchObject({ campaignSpeed: 0, campaignDifficulty: 0, campaignCheats: true, skirmishCheats: false });
    expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ playPreferences: saved }));
    await launchMission();
    expect(mocks.launchCampaign).toHaveBeenLastCalledWith(expect.objectContaining({ difficulty: 0, gameSpeed: 0, offlineCheats: true }));
    resetLauncherState(app);
    hydratePreferences(JSON.parse(JSON.stringify(saved)));
    hydrateSkirmishSetup(savedSkirmish);
    acceptMatchDefaults(target, profile(3, 1));
    expect(app.state.campaign).toMatchObject({ gameSpeed: 0, difficulty: 0, cheats: true });
    expect(app.state.skirmish).toMatchObject({ gameSpeed: 1, cheats: false });
  });

  it('keeps a saved mission while the campaign catalog is unavailable and restores it after a retry', async () => {
    const scenario = 'CUSTOM02.MAP';
    hydratePreferences({ campaignScenario: scenario, lastPage: 'campaign' });
    app.state.engine.liveProbeJson = null;
    app.setTopSection('campaign', 'campaign');
    expect(playPreferences().campaignScenario).toBe(scenario);
    expect(document.querySelector('#main-stage h2')?.textContent).toBe(scenario);
    expect(document.querySelector<HTMLButtonElement>('#launch-camp-mission-btn')!.disabled).toBe(true);

    const refresh = async () => {
      app.setTopSection('library', 'mods');
      document.getElementById('rerun-probe-btn')!.click();
      app.setTopSection('campaign', 'campaign');
      await flushAsync();
    };
    mocks.runVeraProbe.mockRejectedValueOnce('Game unavailable');
    await refresh();
    expect(playPreferences().campaignScenario).toBe(scenario);
    await launchMission();
    expect(mocks.launchCampaign).not.toHaveBeenCalled();

    mocks.runVeraProbe.mockResolvedValueOnce({
      ...sampleProbe(),
      campaigns: [{
        id: 'CUSTOM', name: 'Custom', scenario: 'CUSTOM01.MAP',
        missions: [
          { scenario: 'CUSTOM01.MAP', name: 'First mission', briefing: '' },
          { scenario, name: 'Second mission', briefing: '' },
        ],
      }],
    });
    await refresh();
    expect(document.querySelector('#main-stage h2')?.textContent).toContain('Second mission');
    await launchMission();
    expect(mocks.launchCampaign).toHaveBeenCalledWith(expect.objectContaining({ scenario }));
  });

  it('records the actual choices, rematches with them and leaves the next mission setup alone', async () => {
    await loadMatchDefaults();
    app.setTopSection('campaign', 'campaign');
    choose('camp-speed', '0');
    choose('camp-difficulty', '0');
    await launchMission();
    expect(app.state.engine.lastLaunchMeta).toMatchObject({ campaignDifficulty: 0, gameSpeed: 0 });
    vi.mocked(gameOptions).mockResolvedValue(profile(3, 1));
    app.handleEngineExit({
      pid: 42, mode: 'campaign', label: 'Mission', runDir: '/tmp/run', exitCode: 0,
      result: 'quit', reason: '', failure: null, rulesParts: null,
      durationSeconds: 30, frames: 600, watch: false, logTail: null,
    });
    await flushAsync();
    expect(select('camp-speed').value).toBe('0');
    expect(select('camp-difficulty').value).toBe('0');
    document.getElementById('camp-reset')!.click();
    document.getElementById('pm-rematch')!.click();
    await flushAsync();
    expect(mocks.launchCampaign).toHaveBeenCalledTimes(2);
    expect(mocks.launchCampaign).toHaveBeenLastCalledWith(expect.objectContaining({ difficulty: 0, gameSpeed: 0 }));
    await launchMission();
    expect(mocks.launchCampaign).toHaveBeenLastCalledWith(expect.objectContaining({ difficulty: 1, gameSpeed: 3 }));
  });

  it('finds controls across pages, keeps edits on search and protects a dirty draft on a mode shortcut', async () => {
    const initial = profile(8, 2);
    initial.rows = [
      { id: 'GameSpeed', label: 'Speed', kind: 'range', page: 'Gameplay', min: 0, max: 7, step: 1, value: 6 },
      { id: 'Score', label: 'Score', kind: 'range', page: 'Audio', min: 0, max: 100, step: 1, value: 80 },
    ];
    vi.mocked(gameOptions).mockResolvedValueOnce(initial).mockResolvedValueOnce({
      ...profile(0, 2), revision: 'two', rows: [{ ...initial.rows[0], value: 7 }, initial.rows[1]],
    });
    app.setTopSection('campaign', 'campaign');
    app.openAccountModal('game');
    await flushAsync();
    const search = document.querySelector<HTMLInputElement>('.go-find')!;
    search.value = 'speed';
    search.dispatchEvent(new Event('input'));
    const speed = document.getElementById('go-GameSpeed') as HTMLInputElement;
    expect(speed.parentElement?.parentElement?.textContent).toContain('In-game menu');
    speed.value = '7';
    speed.dispatchEvent(new Event('input'));
    search.value = 'music';
    search.dispatchEvent(new Event('input'));
    expect(document.getElementById('go-Score')).not.toBeNull();
    search.value = 'speed';
    search.dispatchEvent(new Event('input'));
    const link = () => document.querySelectorAll<HTMLButtonElement>('.go-play-links button')[1];
    link().click();
    expect(app.state.subTab).toBe('campaign');
    document.querySelector<HTMLButtonElement>('.go-apply')!.click();
    await flushAsync();
    expect(currentDefaults()?.gameSpeed).toBe(0);
    expect(app.state.campaign.gameSpeed).toBe(8);
    link().click();
    expect(app.state.subTab).toBe('skirmish');
    expect(skirmishSpeed()).toBe(8);
  });

  it('identifies missing required archives without asking to replace optional music files', () => {
    app.state.engine.ra2Valid = true;
    app.state.engine.retailArchives = [
      { filename: 'ra2md.mix', required: true, present: true },
      { filename: 'langmd.mix', required: true, present: false },
      { filename: 'theme.mix', required: false, present: false },
    ];
    app.setTopSection('home');
    const setup = document.querySelector('#preflight-setup-banner')!;
    expect(setup.textContent).toContain('langmd.mix');
    expect(setup.textContent).not.toContain('theme.mix');
    expect(document.querySelector('.home-ready')).toBeNull();
    app.state.engine.retailArchives[1].present = true;
    app.renderAll();
    expect(document.querySelector('.home-ready')).not.toBeNull();
    expect(document.querySelector('#preflight-setup-banner')).toBeNull();
  });

  it('shows practical first-run actions and opens play modes without losing the setup', () => {
    app.state.engine.veraBin = null;
    app.state.engine.ra2Valid = false;
    app.setTopSection('home');
    expect(document.querySelector('#pf-download-vera-btn')).not.toBeNull();
    expect(document.querySelector('#pf-pick-ra2-btn')).not.toBeNull();
    expect(document.querySelector('#preflight-setup-banner')?.textContent).toContain('ra2md.mix');
    app.openAccountModal('install');
    for (const id of ['acc-vera-bin', 'acc-ra2-dir']) {
      const field = document.getElementById(id) as HTMLInputElement;
      expect(field.closest('details')).toBeNull();
      expect(field.placeholder).not.toMatch(/[\\/]/);
    }
    app.closeModal();
    document.querySelector<HTMLButtonElement>('[data-go="skirmish"]')!.click();
    expect(app.state.subTab).toBe('skirmish');
    expect(playPreferences().lastPage).toBe('skirmish');
    expect(document.querySelector('#pf-pick-ra2-btn')).not.toBeNull();
  });

  it('applies, saves and restores rule presets without changing the map, roster or campaign', async () => {
    await loadMatchDefaults();
    app.setTopSection('skirmish');
    const sk = app.state.skirmish;
    const map = sk.mapPath;
    const roster = sk.seats;
    const open = () => document.getElementById('sk-presets')!.click();
    open();
    document.querySelector<HTMLButtonElement>('[data-choose="1"]')!.click();
    await flushAsync();
    expect(sk).toMatchObject({ credits: 30000, unitCount: 15, superweapons: true });
    open();
    const input = document.getElementById('preset-name') as HTMLInputElement;
    input.value = 'Weekend <b> match';
    input.form!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    expect(app.state.skirmishPresets[0].name).toBe(input.value);
    expect(document.querySelector('[data-choose="3"] b')).toBeNull();
    const sameName = document.getElementById('preset-name') as HTMLInputElement;
    sameName.value = input.value.toUpperCase();
    sameName.dispatchEvent(new Event('input', { bubbles: true }));
    expect(sameName.form!.querySelector('button')!.textContent).toBe('Replace');
    sameName.form!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    expect(app.state.skirmishPresets).toHaveLength(1);
    document.querySelector<HTMLButtonElement>('[data-defaults]')!.click();
    await flushAsync();
    expect(sk).toMatchObject({ credits: 10000, gameSpeed: 3, superweapons: false });
    open();
    document.querySelector<HTMLButtonElement>('[data-choose="3"]')!.click();
    await flushAsync();
    expect(sk.credits).toBe(30000);
    expect(sk.mapPath).toBe(map);
    expect(sk.seats).toEqual(roster);
    expect(app.state.campaign).toMatchObject({ gameSpeed: 8, difficulty: 2 });
  });

  it('ignores the retired AI override from an older engine and keeps offline cheats', async () => {
    const legacy = profile(8, 2);
    Object.assign(legacy.matchDefaults!, { originalAi: true });
    vi.mocked(gameOptions).mockResolvedValueOnce(legacy);
    await loadMatchDefaults();
    app.setTopSection('skirmish');
    document.getElementById('sk-more-options-btn')!.click();
    expect(document.getElementById('sk-original-ai')).toBeNull();
    expect(document.getElementById('sk-cheats')).not.toBeNull();
    expect(currentDefaults()).not.toHaveProperty('originalAi');
    app.state.skirmish.moreOptionsOpen = false;
  });

  it('shows why a replay needs another game format and keeps older games usable', () => {
    app.state.engine.liveProbeJson = { ...sampleProbe(), replay_version: 7 };
    app.state.localReplays = [{
      filename: 'match.json', path: '/replays/match.json', mapName: 'Dustbowl',
      tickHz: 30, ticksHint: null, version: 6, playable: true, compressed: false,
      sizeBytes: 123, modifiedEpochMs: 1,
    }];
    app.state.replayFilter.playableOnly = true;
    app.setTopSection('replays');
    const watch = () => document.querySelector<HTMLButtonElement>('[data-watch-replay]');
    expect(watch()).toBeNull();
    expect(document.getElementById('main-stage')!.textContent).toContain('needs format 6');
    document.getElementById('rp-reset-filters-btn')!.click();
    expect(watch()?.disabled).toBe(true);
    expect(document.getElementById('main-stage')!.textContent).toContain('reads format 7');
    app.state.engine.liveProbeJson.replay_version = 6;
    app.renderAll();
    expect(watch()?.disabled).toBe(false);
    delete app.state.engine.liveProbeJson.replay_version;
    app.renderAll();
    expect(watch()?.disabled).toBe(false);
  });

  it('opens sign-in from one ranked action and labels local maps separately', () => {
    app.state.online.connected = false;
    app.state.localMaps = [{
      name: 'Dustbowl', filename: 'Dustbowl.map', path: '/maps/Dustbowl.map', quickMatchEligible: true,
      maxPlayers: 2, theater: 'Temperate', sizeBytes: 120, modifiedEpochMs: 1, source: 'retail-loose',
    }];
    app.setTopSection('multiplayer', 'quickmatch');
    expect(document.getElementById('qm-pool-showcase')!.textContent).toContain('Local 1v1 maps');
    expect(document.getElementById('qm-signin-btn')).toBeNull();
    const start = document.getElementById('qm-start-btn')!;
    expect(start.textContent).toContain('Sign In');
    start.click();
    expect(document.querySelector('[data-auth-tab="signin"]')?.getAttribute('aria-current')).toBe('page');
    expect((document.querySelector('#auth-user') as HTMLInputElement).labels?.length).toBe(1);
    expect(app.state.online.qm.inQueue).toBe(false);
  });

  it('reuses the Quick Match color palette and restores choices without changing custom room settings', async () => {
    mocks.isTauriRuntime.mockReturnValue(false);
    app.setTopSection('multiplayer', 'quickmatch');
    const before = structuredClone(app.state.hostRules);
    choose('qm-country-sel', 'France');
    document.getElementById('qm-color-btn')!.click();
    document.querySelector<HTMLButtonElement>('[data-color-pick="3"]')!.click();
    const saved = playPreferences();
    expect(saved).toMatchObject({quickMatchCountry:'France', quickMatchColor:3});
    app.state.qm.country = 'America';
    app.state.qm.colorIdx = 2;
    hydratePreferences(saved);
    expect(app.state.qm.country).toBe('France');
    expect(app.state.qm.colorIdx).toBe(3);
    expect(app.state.hostRules).toEqual(before);
  });

  it('does not offer to join a hidden lobby and gives empty filters a way back', () => {
    mocks.isTauriRuntime.mockReturnValue(false);
    app.state.lobbyFilter.search = 'absent-room-name';
    app.setTopSection('multiplayer', 'lobbies');
    expect(document.getElementById('cta-primary-lobby')).toBeNull();
    expect(document.getElementById('cta-spectate-lobby')).toBeNull();
    document.getElementById('lobby-clear-filters')!.click();
    expect(document.getElementById('cta-primary-lobby')).not.toBeNull();
    app.state.localMaps = [{
      path:'/fury.map', filename:'fury.map', name:'All The Fury', theater:'Temperate',
      maxPlayers:6, source:'custom', sizeBytes:100, modifiedEpochMs:0,
    }];
    app.state.librarySearch = 'other-map';
    app.state.mapFilter.onlyFavorites = true;
    app.state.mapLibView = 'local';
    app.setTopSection('library', 'maps');
    expect(document.getElementById('ml-empty-gen')).toBeNull();
    document.getElementById('ml-reset-filters')!.click();
    expect(app.state.mapFilter.onlyFavorites).toBe(false);
    expect(document.querySelector('[data-map-card-path]')).not.toBeNull();
    app.state.leaderboardSearch = 'absent-player';
    app.setTopSection('multiplayer','leaderboard');
    document.getElementById('lb-clear-search')!.click();
    expect(app.state.leaderboardSearch).toBe('');
  });

  it('shows only one launcher category and keeps rarely used controls behind their labels', () => {
    app.openAccountModal('launcher');
    const active = () => [...document.querySelectorAll<HTMLElement>('[data-launcher-panel]')]
      .filter(panel => !panel.hidden).map(panel => panel.dataset.launcherPanel);
    expect(active()).toEqual(['appearance']);
    expect(document.querySelector<HTMLDetailsElement>('.launcher-locales')!.open).toBe(false);
    for (const page of ['alerts', 'updates', 'discord', 'music']) {
      document.querySelector<HTMLButtonElement>(`[data-launcher-page="${page}"]`)!.click();
      expect(active()).toEqual([page]);
    }
    expect(document.querySelector('#ln-music-vol')!.closest('[data-launcher-panel="music"]')).toBeTruthy();
    expect(document.getElementById('acc-launch-direct')).toBeNull();
    document.querySelector<HTMLButtonElement>('[data-settings-tab="install"]')!.click();
    expect(document.querySelector('#acc-custom-maps')!.closest('details')?.open).toBe(false);
    expect(document.getElementById('acc-launch-direct')).toBeTruthy();
    app.closeModal();
  });

  it('asks for a room password only while the host requires one and clears it on return to public', () => {
    mocks.isTauriRuntime.mockReturnValue(false);
    app.openCreateRoomModal();
    const password = document.querySelector<HTMLInputElement>('#cr-pass')!;
    const access = document.getElementById('cr-private')!;
    expect(password.disabled && password.hidden).toBe(true);
    expect(select('cr-max').value).toBe('30');
    expect(document.querySelector('#cr-allow-spec')).toBeNull();
    expect(document.querySelector<HTMLInputElement>('#cr-ranked')!.checked).toBe(true);
    access.click();
    expect(password.required).toBe(true);
    expect(password.hidden || password.disabled).toBe(false);
    // Only passwords that the game's own password box can also enter.
    const allowed = new RegExp(`^(?:${password.pattern})$`, 'v');
    expect(['a', 'Pa55-w_d', '~!@#$%^&'].every((entry) => allowed.test(entry))).toBe(true);
    expect(['', 'ninechars', 'a b', 'a,b', 'a;b', 'pässe', '密码'].some((entry) => allowed.test(entry))).toBe(false);
    expect(document.getElementById('cr-pass-hint')!.hidden).toBe(false);
    password.value = 'letmein';
    access.click();
    expect(document.getElementById('cr-pass-hint')!.hidden).toBe(true);
    expect(password.value).toBe('');
    expect(password.required).toBe(false);
    expect(password.disabled && password.hidden).toBe(true);
    app.closeModal();
  });

  it('opens on the current map until the player moves to another row and confirms the preview', () => {
    app.state.localMaps = ['One', 'Two'].map(name => ({
      name, path: name + '.map', filename: name + '.map', theater: 'Snow', maxPlayers: 2,
      sizeBytes: 120, modifiedEpochMs: 1, source: 'custom',
    }));
    for (const map of app.state.localMaps) {
      app.state.hdPreviews[map.path] = {
        sha256: 'a'.repeat(64), dataUrl: 'data:image/png;base64,iVBORw0KGgo=', cached: true, markers: [],
      };
    }
    app.state.skirmish.mapPath = 'One.map';
    app.setTopSection('skirmish');
    document.getElementById('sk-change-map')!.click();
    const highlighted = () => document.querySelector<HTMLElement>('[data-sk-hover-map].selected')?.dataset.skHoverMap;
    const other = document.querySelector<HTMLElement>('[data-sk-hover-map="Two.map"]')!;
    other.dispatchEvent(new Event('mouseenter'));
    expect(highlighted()).toBe('One.map');
    other.dispatchEvent(new Event('pointermove'));
    expect(highlighted()).toBe('Two.map');
    expect(document.getElementById('skmp-preview-pane')!.textContent).toContain('Two');
    expect(app.state.skirmish.mapPath).toBe('One.map');
    document.getElementById('picker-confirm-btn')!.click();
    expect(app.state.skirmish.mapPath).toBe('Two.map');
  });

  it.each(['skirmish search', 'favorites', 'room search'])('loads the uncached result of %s without hover', async filter => {
    app.state.localMaps = ['One', 'Two'].map(name => ({
      name, path: name + '.map', filename: name + '.map', theater: 'Snow', maxPlayers: 2,
      sizeBytes: 120, modifiedEpochMs: 1, source: 'custom',
    }));
    const preview = { sha256: 'a'.repeat(64), dataUrl: 'data:image/png;base64,iVBORw0KGgo=', cached: true, markers: [] };
    app.state.hdPreviews['One.map'] = preview;
    app.state.skirmish.mapPath = app.state.online.room.localMapPath = 'One.map';
    app.state.favoriteMaps = ['Two.map'];
    const room = filter === 'room search';
    if (room) app.openMapPickerModal();
    else app.openSkirmishMapPickerModal();
    mocks.renderMapPreview.mockResolvedValueOnce({ ...preview, markers: [{ n: 1, x: 25, y: 40 }] });
    if (filter === 'favorites') document.getElementById('sk-fav-only')!.click();
    else {
      const search = document.querySelector<HTMLInputElement>(room ? '#mp-local-search' : '#sk-map-search')!;
      search.value = 'Two';
      search.dispatchEvent(new Event('input'));
    }
    await flushAsync();
    const pane = document.querySelector(room ? '#mp-preview-pane' : '#skmp-preview-pane')!;
    expect(pane.querySelector('.spawn-pin')).not.toBeNull();
    expect(app.state.skirmish.mapPath).toBe('One.map');
    expect(app.state.online.room.localMapPath).toBe('One.map');
    app.closeModal();
  });

  it.each(['skirmish', 'room'])('browses curated, installed and generated maps in %s', context => {
    const file = '120_Heck_Freezes_Over_4x5.map';
    const base = { theater: 'Snow', sizeBytes: 120, modifiedEpochMs: 1, source: 'custom' as const };
    app.state.localMaps = [
      { ...base, name: 'Heck', path: file, filename: file, maxPlayers: 120, dimensions: [300, 180] },
      { ...base, name: 'Wide', path: 'Wide.map', filename: file, maxPlayers: 4, dimensions: [200, 160] },
      { ...base, name: 'My seed', path: 'seed.map', filename: 'seed.map', maxPlayers: 4, dimensions: [64, 64], source: 'generated' },
      ...Array.from({ length: 121 }, (_, i) => ({
        ...base, name: 'Pack ' + i, path: 'Imported/Pack/' + i + '.map', filename: i + '.map', maxPlayers: 8,
      })),
    ];
    app.state.skirmish.mapPath = app.state.online.room.localMapPath = file;
    const open = () => context === 'room' ? app.openMapPickerModal() : app.openSkirmishMapPickerModal();
    const rows = () => document.querySelectorAll('[data-sk-hover-map], [data-pick-local-map]');
    const tab = (view: string) => document.querySelector<HTMLButtonElement>('[data-map-view="' + view + '"]')!;
    open();
    expect(tab('choice').getAttribute('aria-pressed')).toBe('true');
    expect(rows()).toHaveLength(1);
    choose('picker-size', 'huge');
    expect(rows()).toHaveLength(2);
    choose('picker-players', '30+');
    expect(rows()).toHaveLength(1);
    expect(rows()[0].textContent).toContain('Heck');
    choose('picker-players', '4');
    expect(rows()[0].textContent).toContain('Wide');
    tab('all').click();
    app.closeModal();
    app.state.skirmish.mapPath = app.state.online.room.localMapPath = 'Wide.map';
    open();
    expect(rows()).toHaveLength(120);
    const selected = () => [...rows()].filter(row => row.classList.contains('selected')).map(row => row.textContent);
    expect(selected()).toEqual([expect.stringContaining('Wide')]);
    document.querySelector<HTMLButtonElement>('[data-more-maps]')!.click();
    expect(rows()).toHaveLength(124);
    expect(selected()).toEqual([expect.stringContaining('Wide')]);
    tab('random').click();
    expect(rows()).toHaveLength(1);
    expect(rows()[0].textContent).toContain('My seed');
    app.closeModal();
    open();
    expect(tab('random').getAttribute('aria-pressed')).toBe('true');
    expect(app.state.skirmish.mapPath).toBe('Wide.map');
    expect(app.state.online.room.localMapPath).toBe('Wide.map');
    app.closeModal();
  });

  it('lets players inspect a crowded map before showing all 120 starts', () => {
    const path = '/maps/large.map';
    app.state.localMaps = [{
      name: 'Large', path, filename: 'large.map', theater: 'Snow', maxPlayers: 120,
      sizeBytes: 200, modifiedEpochMs: 1, source: 'custom',
    }];
    app.state.hdPreviews[path] = {
      sha256: 'c'.repeat(64), dataUrl: 'data:image/png;base64,iVBORw0KGgo=', cached: true,
      markers: Array.from({ length: 120 }, (_, i) => ({ n: i + 1, x: i % 12, y: Math.floor(i / 12) })),
    };
    app.state.skirmish.mapPath = path;
    app.state.showLargeMapStarts = false;
    app.setTopSection('skirmish');
    document.getElementById('sk-change-map')!.click();
    choose('picker-players', '2');
    expect(document.getElementById('picker-confirm-btn')).toBeNull();
    document.querySelector<HTMLButtonElement>('[data-clear-map-search]')!.click();
    expect(select('picker-players').value).toBe('all');
    expect(document.querySelector('[data-sk-map]')?.textContent).not.toContain('KB');
    const pins = () => document.querySelectorAll('#skmp-preview-pane .spawn-pin');
    expect(pins()).toHaveLength(0);
    document.querySelector<HTMLButtonElement>('[data-picker-starts]')!.click();
    expect(pins()).toHaveLength(120);
    document.querySelector<HTMLButtonElement>('[data-picker-starts]')!.click();
    expect(pins()).toHaveLength(0);
    document.getElementById('picker-confirm-btn')!.click();
    expect(app.state.skirmish.mapPath).toBe(path);
  });

  it('starts on a two-player battle map instead of the first loose mission in the folder', async () => {
    const mission = {
      name: 'A mission', filename: 'SOV01UMD.MAP', path: '/maps/SOV01UMD.MAP',
      theater: 'Temperate', maxPlayers: 2, source: 'retail-loose', sizeBytes: 120, modifiedEpochMs: 1,
      quickMatchEligible: false,
    };
    const battle = {
      ...mission, name: 'Dustbowl', filename: 'Dustbowl.map', path: '/maps/Dustbowl.map', quickMatchEligible: true,
    };
    mocks.listLocalMaps.mockResolvedValue({ maps: [mission, battle], dirsScanned: [] });
    app.state.skirmish.mapPath = '';
    await app.refreshLocalCatalogs();
    expect(app.state.skirmish.mapPath).toBe(battle.path);
  });

  it('prefers a small starter map to a 120-player variant without switching an explicit selection', async () => {
    const fixture = (maxPlayers: number) => ({
      path: '/maps/' + maxPlayers + '.map', filename: maxPlayers + '.map',
      name: maxPlayers === 120 ? 'Heck Freezes Over' : 'Small map', theater:'Snow',
      maxPlayers, source:'custom', sizeBytes:100, modifiedEpochMs:0,
    });
    mocks.listLocalMaps.mockResolvedValue({ maps:[fixture(120),fixture(4)],dirsScanned:[] });
    app.state.skirmish.mapPath='';
    await app.refreshLocalCatalogs();
    expect(app.state.skirmish.mapPath).toBe('/maps/4.map');
    app.state.skirmish.mapPath='/maps/120.map';
    await app.refreshLocalCatalogs();
    expect(app.state.skirmish.mapPath).toBe('/maps/120.map');
  });

  it('shares a pending read and ignores replies superseded by Apply or an installation change', async () => {
    let finish!: (value: GameOptions) => void;
    vi.mocked(gameOptions).mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    const first = loadMatchDefaults();
    expect(loadMatchDefaults()).toBe(first);
    acceptMatchDefaults(target, profile(0, 0));
    finish(profile(1, 1));
    await first;
    expect(currentDefaults()).toMatchObject({ gameSpeed: 0, difficulty: 0 });
    app.state.engine.ra2Dir = '/other';
    expect(currentDefaults()).toBeNull();
    acceptMatchDefaults(target, profile(1, 2));
    expect(currentDefaults()).toBeNull();
  });

  it('refreshes capabilities without changing saved speeds', async () => {
    await loadMatchDefaults();
    vi.mocked(gameOptions).mockResolvedValue(profile(2, 1));
    await loadMatchDefaults(true);
    expect(currentDefaults()?.gameSpeed).toBe(2);
    expect(skirmishSpeed()).toBe(8);
    vi.mocked(gameOptions).mockRejectedValueOnce('Cannot read game options');
    await loadMatchDefaults(true);
    expect(skirmishSpeed()).toBe(8);
  });

  it('supports the first options API and preserves setup for engines without Game Options', async () => {
    hydrateSkirmishSetup({ ...buildSavedSkirmishSetup(), gameSpeed: 5 });
    vi.mocked(gameOptions).mockRejectedValueOnce('Error: Invalid options request').mockResolvedValueOnce({
      ...profile(0, 0), matchDefaults: undefined, rows: [
        { id: 'GameSpeed', label: 'Speed', page: 'Gameplay', kind: 'range', value: 6 },
        { id: 'Difficulty', label: 'Difficulty', page: 'Gameplay', kind: 'range', value: 0 },
      ],
    });
    await loadMatchDefaults();
    expect(currentDefaults()).toMatchObject({ gameSpeed: 8, difficulty: 0 });
    forgetMatchDefaults();
    vi.mocked(gameOptions).mockRejectedValueOnce('OPTIONS_UNSUPPORTED');
    await app.triggerRealSkirmishLaunch();
    expect(mocks.launchSkirmish).toHaveBeenCalledWith(expect.objectContaining({ gameSpeed: 5 }));
  });

  it('seeds only new custom rooms and remembers just local edits after a host handover', async () => {
    await loadMatchDefaults();
    app.state.online.nickname = 'Local';
    app.state.online.connected = true;
    mocks.probeRoomMap.mockResolvedValue({
      mapFileName: 'heck.map', displayName: 'Heck', sourceSha256: 'a'.repeat(64),
      effectiveDigest: 'b'.repeat(64), byteLength: 1024, maxStartWaypoints: 8,
      version: '0.5.0', rulesDigest: 'c'.repeat(64),
    });
    const enter = (sequence: number, kind: string, host: string, flags = 0) => {
      app.applyLobbyEvents({
        cursor: sequence, events: [{ sequence, kind, payload: {
          channel: { id: 'room1', name: 'Test', kind: 41, max_users: 4, game_flags: flags },
          members: [{ player_id: 'p1', name: host, flags: 1 }],
        } }],
      });
    };
    app.state.hostRules = roomPreferences({ speed: '90 FPS (VERA)' });
    enter(6101, 'created', 'Local');
    await flushAsync();
    expect(app.state.activeRoom.options.speed).toBe('90 FPS (VERA)');
    expect(app.state.online.room.hostOptions).toMatchObject({ launch: { options: { game_speed: 8 } } });
    choose('room-speed-sel', '12 FPS');
    await flushAsync();
    expect(app.state.activeRoom.options.speed).toBe('12 FPS');
    acceptMatchDefaults(target, profile(0, 0));
    enter(6102, 'room_reopened', 'Local');
    await flushAsync();
    expect(app.state.activeRoom.options.speed).toBe('12 FPS');
    expect(app.state.online.room.hostOptions).toMatchObject({ launch: { options: { game_speed: 5 } } });
    const hostOptions = structuredClone(app.state.online.room.hostOptions!);
    Object.assign((hostOptions.launch as { options: Record<string, unknown> }).options, {
      game_speed: 8, tech_level: 7, bans: { france: true }, fog_of_war: true,
    });
    mocks.sendLobbyCommand.mockClear();
    enter(6103, 'joined', 'Host');
    app.state.activeRoom.options.speed = '20 FPS';
    app.applyLobbyEvents({
      cursor: 6104, events: [{ sequence: 6104, kind: 'options', payload: { revision: 1, options: hostOptions } }],
    });
    await flushAsync();
    expect(app.state.activeRoom.options.speed).toBe('90 FPS (VERA)');
    expect(select('room-speed-sel').disabled).toBe(true);
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('options', expect.anything());
    expect(app.state.hostRules.speed).toBe('12 FPS');
    app.applyLobbyEvents({
      cursor: 6105, events: [{ sequence: 6105, kind: 'host_changed', payload: { member: { name: 'Local' } } }],
    });
    await flushAsync();
    choose('room-credits-sel', '20000');
    document.getElementById('room-more-options-btn')!.click();
    document.querySelector<HTMLElement>('[data-ban-toggle="spy"]')!.click();
    document.getElementById('room-more-options-back')!.click();
    await flushAsync();
    expect(app.state.activeRoom.options).toMatchObject({
      credits: 20000, speed: '90 FPS (VERA)', techLevel: 7, fogOfWar: true, bans: { france: true, spy: true },
    });
    const expected = roomPreferences({ credits: 20000, speed: '12 FPS', bans: { spy: true } });
    expect(playPreferences().hostRules).toEqual(expected);
    enter(6106, 'created', 'Local');
    expect(app.state.activeRoom.options).toEqual(expected);
    app.state.activeRoom.options.speed = '60 FPS (Fast)';
    acceptMatchDefaults(target, profile(6, 2));
    enter(6107, 'created', 'Local', 0x1800);
    expect(app.state.activeRoom.options.speed).toBe('60 FPS (Fast)');
    expect(app.state.hostRules.speed).toBe('12 FPS');
  });

  it('round-trips every host speed including the slowest two', () => {
    for (const speed of [0, 1, 2, 3, 4, 5, 6, 8]) {
      expect(speedLabelToCode(speedCodeToLabel(speed))).toBe(speed);
    }
  });
});
