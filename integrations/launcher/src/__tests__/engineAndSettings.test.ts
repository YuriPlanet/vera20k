import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineExitEvent, ProbeResult } from '../backend/tauriBridge';
import { buildDiscordRoomInviteText, buildDiscordSeedInviteText, buildDiscordWatchInviteText, computeDiscordPresence, parseDeepLinkUrl } from '../features/invites';
import {
  assertNoDuplicateIds, flushAsync, mocks, mountFreshDom, resetLauncherState,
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

describe('Engine lifecycle, Settings, Updates, Deep Links & Discord RPC', () => {
  it('handles cancelled engine exits cleanly without popping crash diagnostics, while failed exits open diagnostics', () => {
    const baseExit: EngineExitEvent = {
      pid: 1234,
      mode: 'skirmish',
      label: 'Skirmish Test',
      exitCode: 143,
      result: 'cancelled',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 12,
      frames: 180,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    };

    app.state.engine.running = {
      pid: 1234,
      mode: 'skirmish',
      label: 'Skirmish Test',
      runDir: '/tmp/run',
      startedEpochMs: Date.now(),
    };
    app.state.engine.handoffPhase = 'starting';

    app.handleEngineExit(baseExit);

    expect(app.state.engine.running).toBeNull();
    expect(app.state.engine.handoffPhase).toBeNull();
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(true);
    expect(document.getElementById('diag-close')).toBeNull();
    expect(document.getElementById('toast-root')!.textContent?.toLowerCase()).toContain('stopped');

    app.handleEngineExit({
      ...baseExit,
      exitCode: 1,
      result: 'failed',
      reason: 'Missing MIX archive',
    });

    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(false);
    expect(document.getElementById('diag-close')).not.toBeNull();
    expect(document.getElementById('modal-root')!.textContent).toContain('Missing MIX archive');
  });

  it('sets handoffPhase to dismissed during boot when VERA20k is already running', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.getEngineStatus.mockResolvedValue({
      pid: 4242,
      mode: 'skirmish',
      label: 'Already Running Match',
      runDir: '/tmp/run',
      startedEpochMs: 1700000000000,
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

    expect(app.state.engine.running?.pid).toBe(4242);
    expect(app.state.engine.handoffPhase).toBe('dismissed');
    expect(
      document.getElementById('launch-transition-overlay')!.classList.contains('hidden')
    ).toBe(true);
  });

  it('awaits saveConfig() before calling launchVeraDirect() from Settings direct launch', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
    app.state.engine.ra2Dir = '/games/ra2';
    app.state.engine.ra2Valid = true;

    let resolveSave!: () => void;
    const savePromise = new Promise<void>((resolve) => {
      resolveSave = resolve;
    });
    mocks.saveConfig.mockReturnValue(savePromise);

    app.openAccountModal();
    const hideCb = document.querySelector<HTMLInputElement>('#modal-root #acc-hide-on-launch')!;
    hideCb.checked = true;

    const directBtn = document.querySelector<HTMLButtonElement>('#modal-root #acc-launch-direct')!;
    directBtn.click();

    await Promise.resolve();
    expect(mocks.saveConfig).toHaveBeenCalledTimes(1);
    expect(mocks.launchVeraDirect).not.toHaveBeenCalled();

    resolveSave();
    await new Promise((r) => setTimeout(r, 0));

    expect(mocks.launchVeraDirect).toHaveBeenCalledTimes(1);
  });

  it('resets hdPreviewFailed on Settings save and refreshLocalCatalogs()', async () => {
    app.state.hdPreviewFailed.add('/maps/broken.map');
    app.openAccountModal();
    document.querySelector<HTMLButtonElement>('#modal-root #acc-save-close')!.click();
    await flushAsync();
    expect(app.state.hdPreviewFailed.size).toBe(0);

    app.state.hdPreviewFailed.add('/maps/broken2.map');
    mocks.isTauriRuntime.mockReturnValue(true);
    await app.refreshLocalCatalogs();
    expect(app.state.hdPreviewFailed.size).toBe(0);
  });

  it('switches Control Center tabs cleanly without duplicate IDs and applies EngineSettings & Launcher presets', async () => {
    app.openAccountModal('install');
    assertNoDuplicateIds('settings/install');

    // Switch to Engine & Graphics tab and apply Modern Enhanced / Authentic Original presets
    document.querySelector<HTMLButtonElement>('[data-settings-tab="engine"]')!.click();
    assertNoDuplicateIds('settings/engine');
    document.querySelector<HTMLButtonElement>('#es-preset-modern')!.click();
    expect(app.state.engine.engineSettings.translucentFog).toBe(true);
    expect(app.state.engine.engineSettings.highTerrainBuildingLift).toBe(true);

    document.querySelector<HTMLButtonElement>('#es-preset-authentic')!.click();
    expect(app.state.engine.engineSettings.translucentFog).toBe(false);
    expect(app.state.engine.engineSettings.highTerrainBuildingLift).toBe(false);
    expect(app.state.engine.engineSettings.inputDelayTicks).toBe(15);

    // Switch to Launcher & Performance tab and change backdrop mode & UI scale
    document.querySelector<HTMLButtonElement>('[data-settings-tab="launcher"]')!.click();
    assertNoDuplicateIds('settings/launcher');
    document.querySelector<HTMLButtonElement>('[data-backdrop-mode="low-power"]')!.click();
    expect(app.state.engine.backdropMode).toBe('low-power');

    document.querySelector<HTMLButtonElement>('[data-ui-scale="110"]')!.click();
    expect(app.state.engine.uiScale).toBe(110);
    expect(document.documentElement.style.fontSize).toBe('22.88px');

    // Restore 100% scale so other tests stay clean; 100% is 1.3 × the 16px browser default
    document.querySelector<HTMLButtonElement>('[data-ui-scale="100"]')!.click();
    expect(app.state.engine.uiScale).toBe(100);
    expect(document.documentElement.style.fontSize).toBe('20.8px');
  });

  it('omits top-bar engine version pill clutter and tracks preflight status cleanly via stage banners and running bar', () => {
    mocks.isTauriRuntime.mockReturnValue(true);

    // Top-bar preflight version pill is removed to keep the header uncluttered
    app.renderAll();
    expect(document.getElementById('preflight-health-pill')).toBeNull();

    // Missing engine & RA2 shows in-stage preflight setup banner in Skirmish
    app.setTopSection('skirmish', 'skirmish');
    expect(document.getElementById('preflight-setup-banner')).not.toBeNull();
    expect(document.getElementById('preflight-setup-banner')!.textContent).toContain('Missing vera20k');

    // Ready clears the setup banner
    app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
    app.state.engine.ra2Dir = '/games/ra2';
    app.state.engine.ra2Valid = true;
    app.renderAll();
    expect(document.getElementById('preflight-setup-banner')).toBeNull();

    // Running shows the persistent bottom running pill with PID
    app.state.engine.running = {
      pid: 9999,
      mode: 'skirmish',
      label: 'Running Match',
      runDir: '/tmp/run',
      startedEpochMs: Date.now(),
    };
    app.renderAll();
    expect(document.getElementById('engine-running-label')!.textContent).toContain('9999');
  });

  it('supports ArrowDown + Enter keyboard navigation in the Command Palette', () => {
    app.openCommandPalette();
    const inp = document.querySelector<HTMLInputElement>('#modal-root #cmd-inp')!;
    expect(inp).not.toBeNull();

    // Filter down to Engine & Graphics settings command and trigger with Enter
    inp.value = 'Engine & Graphics';
    inp.dispatchEvent(new Event('input'));

    const rows = document.querySelectorAll<HTMLButtonElement>('#modal-root [data-cmd-pos]');
    expect(rows.length).toBeGreaterThanOrEqual(1);

    // ArrowDown wraps cleanly on single item and Enter executes it -> opens Engine settings tab
    inp.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    inp.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    expect(document.querySelector('#modal-root #es-preset-modern')).not.toBeNull();
  });

  it('revalidates Preflight state when clearing #acc-ra2-dir in Settings and ignores unrelated auto-detected fallback on native drop', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
    app.state.engine.ra2Dir = '/games/ra2';
    app.state.engine.ra2Valid = true;
    app.setTopSection('skirmish', 'skirmish');
    expect(document.getElementById('preflight-setup-banner')).toBeNull();

    // Clearing #acc-ra2-dir and saving must clear ra2Valid and restore preflight setup banner
    app.openAccountModal('install');
    const ra2Inp = document.querySelector<HTMLInputElement>('#modal-root #acc-ra2-dir')!;
    ra2Inp.value = '';
    document.querySelector<HTMLButtonElement>('#modal-root #acc-save-close')!.click();
    await flushAsync();
    expect(app.state.engine.ra2Dir).toBeNull();
    expect(app.state.engine.ra2Valid).toBe(false);
    expect(document.getElementById('preflight-setup-banner')).not.toBeNull();

    // Dropping a random non-map file must NOT adopt an unrelated auto-detected ra2Dir fallback
    app.state.engine.ra2Dir = '/custom/user-ra2';
    app.state.engine.ra2Valid = false;
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: app.state.engine.veraBin,
      ra2Dir: '/some/other/steam-ra2',
      ra2Valid: true,
      platform: 'macos',
      isAppBundle: true,
      veraDataDir: '/opt/vera20k',
      retailArchives: [],
    });
    await app.handleNativeFileDrop(['/tmp/notes.txt']);
    expect(app.state.engine.ra2Dir).toBe('/custom/user-ra2');
    expect(app.state.engine.ra2Valid).toBe(false);
  });

  it('displays update badge for verified engine releases, renders changelog in Updates modal, and hides badge on skip', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.checkUpdates.mockResolvedValue({
      checkedEpochMs: Date.now(),
      platform: 'macos',
      engine: {
        currentVersion: '0.4.6',
        latestVersion: '0.4.7',
        latestTag: 'v0.4.7',
        updateAvailable: true,
        verified: true,
        verificationStatus: 'verified',
        notes: ['Improved harvester pathfinding.', 'Faster map loading.'],
        installerName: 'vera20k-0.4.7-macos-arm64.dmg',
        installerUrl: 'https://downloads.vera20k.org/releases/v0.4.7/vera20k-0.4.7-macos-arm64.dmg',
        installerSha256: 'a'.repeat(64),
        installerSize: 52000000,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases/latest',
        error: null,
      },
      launcher: {
        currentVersion: '0.1.0',
        latestVersion: null,
        latestTag: null,
        updateAvailable: false,
        notes: [],
        assetName: null,
        assetUrl: null,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases',
        publishedAt: null,
        error: null,
      },
    });

    await app.refreshUpdates(true);
    const badge = document.getElementById('update-badge-btn')!;
    expect(badge.classList.contains('hidden')).toBe(false);
    expect(badge.textContent).toContain('v0.4.7');

    // Open Updates modal and verify Ed25519 badge + notes + zero duplicate IDs
    app.openUpdatesCenter();
    const modal = document.getElementById('modal-root')!;
    expect(modal.textContent).toContain('Ed25519 ✓');
    expect(modal.textContent).toContain('Improved harvester pathfinding.');
    assertNoDuplicateIds('updates modal');

    // Skip v0.4.7 -> persists skippedEngineVersion and hides top-bar badge
    document.querySelector<HTMLButtonElement>('#modal-root #upd-skip-engine')!.click();
    expect(app.state.engine.skippedEngineVersion).toBe('0.4.7');
    expect(badge.classList.contains('hidden')).toBe(true);
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({ skippedEngineVersion: '0.4.7' })
    );
  });

  it('refreshes open Updates modal asynchronously, prevents reopening closed modals, reports single-sided errors, and wires preflight Download VERA20k', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);

    // 1. Preflight banner offers Download VERA20k when veraBin is missing and opens Updates modal
    app.state.engine.veraBin = null;
    app.state.engine.ra2Valid = false;
    app.setTopSection('skirmish', 'skirmish');
    const dlBtn = document.querySelector<HTMLButtonElement>('#main-stage #pf-download-vera-btn');
    expect(dlBtn).not.toBeNull();
    mocks.checkUpdates.mockResolvedValueOnce({
      checkedEpochMs: Date.now(),
      platform: 'macos',
      engine: {
        currentVersion: null,
        latestVersion: '0.4.7',
        latestTag: 'v0.4.7',
        updateAvailable: false,
        verified: true,
        verificationStatus: 'verified',
        notes: ['Official signed installer'],
        installerName: 'vera20k-0.4.7-macos-arm64.dmg',
        installerUrl: 'https://downloads.vera20k.org/releases/v0.4.7/vera20k-0.4.7-macos-arm64.dmg',
        installerSha256: 'a'.repeat(64),
        installerSize: 52000000,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases/latest',
        error: null,
      },
      launcher: {
        currentVersion: '0.1.0',
        latestVersion: null,
        latestTag: null,
        updateAvailable: false,
        notes: [],
        assetName: null,
        assetUrl: null,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases',
        publishedAt: null,
        error: null,
      },
    });
    dlBtn!.click();
    await flushAsync();
    // Async refreshUpdates() dynamically populates #upd-download-engine inside the open Updates modal
    expect(document.querySelector('#modal-root #upd-download-engine')).not.toBeNull();

    // 2. Closing Updates modal during an in-flight Check Now must NOT reopen it on resolution
    let resolveCheck!: (val: unknown) => void;
    mocks.checkUpdates.mockReturnValueOnce(
      new Promise((resolve) => {
        resolveCheck = resolve;
      })
    );
    const checkBtn = document.querySelector<HTMLButtonElement>('#modal-root #upd-check-now')!;
    checkBtn.click();
    expect(document.querySelector<HTMLButtonElement>('#modal-root #upd-check-now')!.disabled).toBe(true);
    app.closeModal();
    resolveCheck({
      checkedEpochMs: Date.now(),
      platform: 'macos',
      engine: {
        currentVersion: '0.4.6',
        latestVersion: null,
        latestTag: null,
        updateAvailable: false,
        verified: false,
        verificationStatus: 'unavailable',
        notes: [],
        installerName: null,
        installerUrl: null,
        installerSha256: null,
        installerSize: null,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases/latest',
        error: 'Network timeout fetching latest.json',
      },
      launcher: {
        currentVersion: '0.1.0',
        latestVersion: null,
        latestTag: null,
        updateAvailable: false,
        notes: [],
        assetName: null,
        assetUrl: null,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases',
        publishedAt: null,
        error: null,
      },
    });
    await flushAsync();
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(true);
    // Single-sided engine error must show the error toast, NOT "latest version ✓"
    expect(document.getElementById('toast-root')!.textContent).toContain('Network timeout');
    expect(document.getElementById('toast-root')!.textContent).not.toContain('latest version');

    // 3. Reopening Updates modal mid-download refreshes automatically to Open Installer on completion
    let resolveDl!: (val: unknown) => void;
    mocks.downloadEngineInstaller.mockReturnValueOnce(
      new Promise((resolve) => {
        resolveDl = resolve;
      })
    );
    app.state.updates.result = {
      checkedEpochMs: Date.now(),
      platform: 'macos',
      engine: {
        currentVersion: '0.4.6',
        latestVersion: '0.4.7',
        latestTag: 'v0.4.7',
        updateAvailable: true,
        verified: true,
        verificationStatus: 'verified',
        notes: [],
        installerName: 'vera20k-0.4.7-macos-arm64.dmg',
        installerUrl: 'https://downloads.vera20k.org/releases/v0.4.7/vera20k-0.4.7-macos-arm64.dmg',
        installerSha256: 'a'.repeat(64),
        installerSize: 52000000,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases/latest',
        error: null,
      },
      launcher: {
        currentVersion: '0.1.0',
        latestVersion: null,
        latestTag: null,
        updateAvailable: false,
        notes: [],
        assetName: null,
        assetUrl: null,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases',
        publishedAt: null,
        error: null,
      },
    };
    app.openUpdatesCenter();
    document.querySelector<HTMLButtonElement>('#modal-root #upd-download-engine')!.click();
    app.closeModal();
    app.openUpdatesCenter();
    expect(document.querySelector('#modal-root #upd-cancel-dl')).not.toBeNull();
    resolveDl({
      path: '/opt/vera20k/downloads/vera20k-0.4.7-macos-arm64.dmg',
      filename: 'vera20k-0.4.7-macos-arm64.dmg',
      sha256: 'a'.repeat(64),
      sizeBytes: 52000000,
      reusedCached: false,
    });
    await flushAsync();
    expect(document.querySelector('#modal-root #upd-open-installer')).not.toBeNull();
  });

  it('parses and executes vera20k:// deep links, copies Discord room invites, and supports pasting vera20k:// in Command Palette', async () => {
    // 1. Invite builders & strict deep-link parser roundtrips
    const roomInvite = buildDiscordRoomInviteText({
      roomName: 'Friday Night 4v4',
      mapName: 'Heck Freezes Over',
      playersCount: 6,
      maxPlayers: 8,
      format: '4v4',
      lang: 'en',
    });
    expect(roomInvite).toContain('vera20k://join/Friday%20Night%204v4');
    expect(parseDeepLinkUrl('vera20k://join/Friday%20Night%204v4?key=pass123')).toEqual({
      kind: 'join',
      roomName: 'Friday Night 4v4',
      password: 'pass123',
      raw: 'vera20k://join/Friday%20Night%204v4?key=pass123',
    });

    const watchInvite = buildDiscordWatchInviteText({
      matchName: 'Grand Final',
      mapName: 'Tourney B',
      matchId: 'match-9001',
      lang: 'en',
    });
    expect(watchInvite).toContain('vera20k://watch/match-9001');
    expect(parseDeepLinkUrl('vera20k://watch/match-9001')).toEqual({
      kind: 'watch',
      matchId: 'match-9001',
      raw: 'vera20k://watch/match-9001',
    });

    const seedInvite = buildDiscordSeedInviteText({
      label: 'Snow Arena',
      shareCode: 'VR1-8P-SNW-4242',
      players: 8,
      lang: 'en',
    });
    expect(seedInvite).toContain('vera20k://seed/VR1-8P-SNW-4242');
    expect(parseDeepLinkUrl('vera20k://seed/vr1-8p-snw-4242')).toEqual({
      kind: 'seed',
      shareCode: 'VR1-8P-SNW-4242',
      raw: 'vera20k://seed/vr1-8p-snw-4242',
    });
    expect(parseDeepLinkUrl('https://evil.example/join/room')).toBeNull();
    expect(parseDeepLinkUrl('vera20k://seed/INVALID')).toBeNull();

    // 2. Seed deep link opens Random Map modal pre-filled with VR1 code
    await app.handleDeepLinkAction({
      kind: 'seed',
      shareCode: 'VR1-8P-SNW-4242',
      raw: 'vera20k://seed/VR1-8P-SNW-4242',
    });
    const codeInp = document.querySelector<HTMLInputElement>('#modal-root #rm-code');
    expect(codeInp).not.toBeNull();
    expect(codeInp!.value).toBe('VR1-8P-SNW-4242');
    app.closeModal();

    // 3. Join deep link while offline in Tauri runtime queues pendingDeepLink & opens auth modal
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = false;
    await app.handleDeepLinkAction({
      kind: 'join',
      roomName: 'Friday Night 4v4',
      password: null,
      raw: 'vera20k://join/Friday%20Night%204v4',
    });
    expect(app.state.pendingDeepLink?.kind).toBe('join');
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(false);
    app.closeModal();

    // 4. Pasting vera20k://seed/... into Command Palette executes immediately on Enter
    app.openCommandPalette();
    const cmdInp = document.querySelector<HTMLInputElement>('#modal-root #cmd-inp')!;
    cmdInp.value = 'vera20k://seed/VR1-4P-TMP-7777';
    cmdInp.dispatchEvent(new Event('input'));
    cmdInp.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    expect(document.querySelector<HTMLInputElement>('#modal-root #rm-code')?.value).toBe('VR1-4P-TMP-7777');
    app.closeModal();

    // 5. Room Studio Copy Discord Invite button copies formatted invite link
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    });
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.online.room.channelName = 'Friday Night 4v4';
    app.openActiveRoom();
    const copyBtn = document.getElementById('room-copy-invite-btn') as HTMLButtonElement | null;
    expect(copyBtn).not.toBeNull();
    copyBtn!.click();
    await flushAsync();
    expect(writeText).toHaveBeenCalledTimes(1);
    expect(String((writeText.mock.calls[0] as unknown[])[0])).toContain('vera20k://join/');
  });

  it('computes Discord Rich Presence states and configures opt-in RPC cleanly from Settings', async () => {
    const lobbyPresence = computeDiscordPresence({
      running: null,
      inQuickMatchQueue: false,
      qmStartedEpochSec: null,
      inRoom: true,
      roomName: 'Friday Night 4v4',
      roomMapName: 'Heck Freezes Over',
      roomPartyId: 'room-1',
      roomPlayers: 6,
      roomMaxPlayers: 8,
      onlineConnected: true,
      activeMod: null,
    });
    expect(lobbyPresence.details).toContain('Heck Freezes Over');
    expect(lobbyPresence.partySize).toBe(6);
    expect(lobbyPresence.partyMax).toBe(8);

    const qmPresence = computeDiscordPresence({
      running: null,
      inQuickMatchQueue: true,
      qmStartedEpochSec: 1700000100,
      inRoom: false,
      roomName: '',
      roomMapName: '',
      roomPartyId: '',
      roomPlayers: 0,
      roomMaxPlayers: 0,
      onlineConnected: true,
      activeMod: null,
    });
    expect(qmPresence.details).toContain('Quick Match');
    expect(qmPresence.startTimestamp).toBe(1700000100);

    const watchPresence = computeDiscordPresence({
      running: {
        pid: 444,
        mode: 'watch',
        label: 'Grand Final',
        runDir: '/tmp/r',
        startedEpochMs: 1700000200000,
      },
      inQuickMatchQueue: false,
      qmStartedEpochSec: null,
      inRoom: false,
      roomName: '',
      roomMapName: '',
      roomPartyId: '',
      roomPlayers: 0,
      roomMaxPlayers: 0,
      onlineConnected: true,
      activeMod: null,
    });
    expect(watchPresence.details).toBe('Watching Live Match');
    expect(watchPresence.startTimestamp).toBe(1700000200);

    // Settings -> Launcher & Performance Discord RPC opt-in toggle & App ID
    mocks.isTauriRuntime.mockReturnValue(true);
    app.openAccountModal('launcher');
    assertNoDuplicateIds('settings/launcher-discord');
    const appIdInp = document.querySelector<HTMLInputElement>('#modal-root #ln-discord-app-id')!;
    const rpcCb = document.querySelector<HTMLInputElement>('#modal-root #ln-discord-rpc')!;
    appIdInp.value = '123456789012345678';
    rpcCb.checked = true;
    rpcCb.dispatchEvent(new Event('change'));
    await flushAsync();

    expect(app.state.engine.discordRpcEnabled).toBe(true);
    expect(app.state.engine.discordAppId).toBe('123456789012345678');
    expect(mocks.configureDiscordRpc).toHaveBeenCalledWith(true, '123456789012345678');
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({ discordRpcEnabled: true, discordAppId: '123456789012345678' })
    );

    // Editing App ID and clicking footer Save & Close (without inline Apply) must persist it
    const appIdInp2 = document.querySelector<HTMLInputElement>('#modal-root #ln-discord-app-id')!;
    appIdInp2.value = '987654321098765432';
    document.querySelector<HTMLButtonElement>('#modal-root #acc-save-close')!.click();
    await flushAsync();
    expect(app.state.engine.discordAppId).toBe('987654321098765432');
    expect(mocks.configureDiscordRpc).toHaveBeenCalledWith(true, '987654321098765432');
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(true);

    // Completing a queued watch deep link after sign-in must NOT have its watch modal clobbered by auth closeModal()
    mocks.signInLobby.mockResolvedValueOnce({
      connected: true,
      nickname: 'GuestWatch',
      streamMode: 'ws',
      features: [],
      motd: null,
      error: null,
      account: false,
      playerId: 'p-1',
    });
    app.state.online.connected = false;
    const liveWatchMatch = {
      match_id: 'match-live-1',
      name: 'Pro Finals',
      map: 'Heck Freezes Over',
      players: 2,
      observers: 0,
      watchers: 1,
      delay_seconds: 120,
    };
    app.state.online.liveMatches = [liveWatchMatch];
    mocks.refreshLobbySnapshot.mockResolvedValueOnce({
      channels: [],
      matches: [liveWatchMatch],
      running: [],
    });
    await app.handleDeepLinkAction({
      kind: 'watch',
      matchId: 'match-live-1',
      raw: 'vera20k://watch/match-live-1',
    });
    expect(app.state.pendingDeepLink?.kind).toBe('watch');
    // Sign in as guest via auth modal -> auth modal closes, then deferred watch action opens Watch modal
    const guestBtn = document.querySelector<HTMLButtonElement>('#modal-root #auth-guest-btn')!;
    guestBtn.click();
    await flushAsync();
    await flushAsync();
    expect(app.state.pendingDeepLink).toBeNull();
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(false);
    expect(document.querySelector('#modal-root #wm-close')).not.toBeNull();
  });
});
