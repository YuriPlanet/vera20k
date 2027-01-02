import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineExitEvent, ProbeResult } from '../backend/tauriBridge';
import { launcherViewportScale, syncLauncherViewport } from '../ui/dom';
import { buildDiscordRoomInviteText, buildDiscordSeedInviteText, buildDiscordWatchInviteText, computeDiscordPresence, findDeepLinkInText, parseDeepLinkUrl } from '../features/invites';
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

describe('Engine lifecycle, Settings, Updates, Deep Links & Discord RPC', () => {
  it('saves opt-in launcher reporting independently of automatic checks', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.openAccountModal('launcher');
    const toggle = document.querySelector<HTMLInputElement>('#ln-launcher-counts')!;
    expect(toggle.checked).toBe(false);
    for (const enabled of [true, false]) {
      toggle.click();
      await flushAsync();
      expect(app.state.engine.shareLauncherCounts).toBe(enabled);
      expect(mocks.saveConfig).toHaveBeenLastCalledWith(
        expect.objectContaining({ shareLauncherCounts: enabled, autoCheckUpdates: true })
      );
    }
  });

  it('scales smoothly from a maximized window into fullscreen and through 4K', () => {
    expect(launcherViewportScale(1024, 680)).toBe(1);
    expect(launcherViewportScale(3440, 720)).toBe(1);
    expect(launcherViewportScale(1680, 2160)).toBe(1);
    const maximized = launcherViewportScale(3355, 1378);
    const fullscreen = launcherViewportScale(3440, 1440);
    expect(maximized).toBeGreaterThan(launcherViewportScale(1920, 1080));
    expect(fullscreen).toBeGreaterThan(maximized);
    expect(launcherViewportScale(3440, 1441)).toBeCloseTo(fullscreen + 0.001, 5);
    expect(launcherViewportScale(3840, 2160)).toBeGreaterThan(fullscreen);
  });

  it('returns to compact size without overwriting the player’s interface size', () => {
    const root = document.documentElement.style;
    const preference = app.state.engine.uiScale;
    const savedFont = root.fontSize;
    const previous = root.getPropertyValue('--viewport-scale');
    try {
      vi.stubGlobal('innerWidth', 3440);
      vi.stubGlobal('innerHeight', 1440);
      syncLauncherViewport();
      expect(Number(root.getPropertyValue('--viewport-scale'))).toBeGreaterThan(1);
      vi.stubGlobal('innerWidth', 1024);
      vi.stubGlobal('innerHeight', 680);
      syncLauncherViewport();
      expect(root.getPropertyValue('--viewport-scale')).toBe('1');
      expect(root.fontSize).toBe(savedFont);
      expect(app.state.engine.uiScale).toBe(preference);
    } finally {
      vi.unstubAllGlobals();
      root.setProperty('--viewport-scale', previous);
    }
  });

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

  it('uses the paths that passed discovery when an old installation has moved', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: '/old/vera20k', ra2Dir: '/old/ra2', playerName: 'Player', uiLang: 'en',
      translateLang: 'EN', activeMod: null, customMapsDir: null, hideOnLaunch: false,
    });
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: '/new/vera20k', ra2Dir: '/new/ra2', ra2Valid: true, platform: 'macos',
      isAppBundle: false, veraDataDir: '/new',
    });
    await app.boot();
    expect(app.state.engine).toMatchObject({ veraBin: '/new/vera20k', ra2Dir: '/new/ra2', ra2Valid: true });
  });

  it('keeps a saved Windows launcher path out of the game even when the original files are ready', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const veraBin = 'C:\\Games\\vera20k-desktop-launcher.exe';
    const ra2Dir = 'C:\\Games\\YR';
    mocks.loadConfig.mockResolvedValueOnce({ veraBin, ra2Dir, uiLang: 'zh-CN', playerName: 'Player' });
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin, ra2Dir, ra2Valid: true, platform: 'windows', isAppBundle: false, veraDataDir: 'C:\\Games',
    });
    await app.boot();
    app.setTopSection('home');
    expect(app.state.engine.veraBin).toBeNull();
    expect(app.state.engine.ra2Valid).toBe(true);
    expect(document.querySelector('.home-ready')).toBeNull();
    expect(document.querySelector('#preflight-setup-banner')?.textContent).toContain('安装目录里的 vera20k.exe');
    expect(mocks.queryVeraVersion).not.toHaveBeenCalled();
    expect(mocks.runVeraProbe).not.toHaveBeenCalled();
    await app.triggerRealSkirmishLaunch();
    expect(mocks.launchSkirmish).not.toHaveBeenCalled();
    expect(document.querySelector('#acc-program-hint')?.textContent).toContain('vera20k.exe');
  });

  it('lets the player correct a wrong program from the setup banner without replacing the retail folder', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const ra2Dir = 'D:\\Red Alert 2';
    Object.assign(app.state.engine, { ra2Dir, ra2Valid: true, liveProbeJson: sampleProbe(), versionStr: 'old' });
    app.setTopSection('home');
    const choose = async (path: string) => {
      mocks.pickVeraBinaryDialog.mockResolvedValueOnce(path);
      document.querySelector<HTMLButtonElement>('#pf-pick-bin-btn')!.click();
      await flushAsync();
    };
    await choose('D:\\Red Alert 2\\gamemd.exe');
    expect(mocks.queryVeraVersion).not.toHaveBeenCalled();
    expect(mocks.runVeraProbe).not.toHaveBeenCalled();
    expect(app.state.engine).toMatchObject({ veraBin: null, liveProbeJson: null, versionStr: null, ra2Dir });
    expect(document.getElementById('preflight-setup-banner')?.textContent).toContain('vera20k.exe');
    expect(document.getElementById('pf-download-vera-btn')).not.toBeNull();

    const veraBin = 'C:\\Program Files\\VERA20K\\VERA20K.EXE';
    mocks.detectInstall.mockResolvedValueOnce({ veraBin, ra2Dir, ra2Valid: true, platform: 'windows' });
    await choose(veraBin);
    expect(mocks.queryVeraVersion).toHaveBeenCalledWith(veraBin);
    expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ veraBin, ra2Dir }));
    expect(document.querySelector('.home-ready')).not.toBeNull();
    expect(document.getElementById('preflight-setup-banner')).toBeNull();
  });

  it('rejects a non-game named vera20k.exe and keeps the picker visible until the player fixes it', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const wrong = 'C:\\Downloads\\vera20k.exe';
    const valid = 'D:\\VERA20K\\vera20k.exe';
    Object.assign(app.state.engine, { ra2Dir: 'D:\\Original', ra2Valid: true });
    app.openAccountModal('install');
    mocks.pickVeraBinaryDialog.mockResolvedValueOnce(wrong);
    mocks.queryVeraVersion.mockRejectedValueOnce(new Error('Invalid version response'));
    document.getElementById('acc-pick-bin')!.click();
    await flushAsync();
    expect(mocks.queryVeraVersion).toHaveBeenCalledWith(wrong);
    expect(mocks.runVeraProbe).not.toHaveBeenCalled();
    expect(mocks.saveConfig).not.toHaveBeenCalled();
    const input = () => document.querySelector<HTMLInputElement>('#acc-vera-bin')!;
    expect(input().value).toBe(wrong);
    expect(input().getAttribute('aria-invalid')).toBe('true');
    expect(input().closest('details')).toBeNull();
    expect(document.getElementById('acc-program-hint')?.hidden).toBe(false);
    expect(document.getElementById('modal-root')?.textContent).not.toContain('Ready to play');
    input().value = valid;
    input().dispatchEvent(new Event('input'));
    document.getElementById('acc-launch-direct')!.click();
    await flushAsync();
    expect(mocks.launchVeraDirect).toHaveBeenCalledWith(valid, 'D:\\Original', null);
    expect(app.state.engine.rejectedVeraBin).toBeNull();
  });

  it.each(['acc-save-close', 'acc-reprobe', 'acc-launch-direct'])('blocks a typed installer before %s', async id => {
    mocks.isTauriRuntime.mockReturnValue(true);
    Object.assign(app.state.engine, { veraBin: 'C:\\Games\\vera20k.exe', ra2Dir: 'D:\\YR', ra2Valid: true });
    app.openAccountModal('install');
    const input = document.querySelector<HTMLInputElement>('#acc-vera-bin')!;
    input.value = 'C:\\Downloads\\VERA20K-Setup.exe';
    input.dispatchEvent(new Event('input'));
    expect(document.getElementById('acc-program-hint')?.hidden).toBe(false);
    document.getElementById(id)!.click();
    await flushAsync();
    expect(app.state.engine.veraBin).toBeNull();
    expect(mocks.queryVeraVersion).not.toHaveBeenCalled();
    expect(mocks.launchVeraDirect).not.toHaveBeenCalled();
    expect(mocks.saveConfig).not.toHaveBeenCalled();
    expect(document.querySelector('#acc-program-hint')?.textContent).toContain('vera20k.exe');
    expect(document.getElementById('modal-root')?.classList.contains('hidden')).toBe(false);
  });

  it('ignores a slow Windows version result after another executable is chosen', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    let finish!: (report: unknown) => void;
    mocks.queryVeraVersion.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    app.setTopSection('home');
    mocks.pickVeraBinaryDialog.mockResolvedValueOnce('D:\\Old\\vera20k.exe');
    document.getElementById('pf-pick-bin-btn')!.click();
    await flushAsync();
    expect(app.state.engine.veraBin).toBeNull();
    mocks.pickVeraBinaryDialog.mockResolvedValueOnce('D:\\YR\\RA2.exe');
    document.getElementById('pf-pick-bin-btn')!.click();
    await flushAsync();
    finish({ version: '0.5.3:abc123' });
    await flushAsync();
    expect(app.state.engine.veraBin).toBeNull();
    expect(app.state.engine.rejectedVeraBin).toBe('D:\\YR\\RA2.exe');
    expect(mocks.runVeraProbe).not.toHaveBeenCalled();
  });

  it('shows setup for an unverified Windows program and recovers with Auto-Detect', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const veraBin = 'C:\\VERA20K\\vera20k.exe';
    const ra2Dir = 'D:\\Original';
    Object.assign(app.state.engine, { veraBin, ra2Dir, ra2Valid: true, versionStr: null });
    app.setTopSection('home');
    expect(document.querySelector('.home-ready')).toBeNull();
    expect(document.querySelector('#preflight-setup-banner')?.textContent).toContain('vera20k.exe');

    mocks.detectInstall.mockResolvedValue({ veraBin, ra2Dir, ra2Valid: true, platform: 'windows' });
    mocks.queryVeraVersion.mockRejectedValueOnce(new Error('Not a game'));
    document.getElementById('pf-autodetect-btn')!.click();
    await flushAsync();
    expect(app.state.engine.veraBin).toBeNull();
    expect(mocks.runVeraProbe).not.toHaveBeenCalled();
    app.openAccountModal('install');
    document.getElementById('acc-autodetect')!.click();
    await flushAsync();
    expect(mocks.detectInstall).toHaveBeenLastCalledWith(null, ra2Dir);
    expect(app.state.engine.veraBin).toBe(veraBin);
    expect(document.getElementById('acc-install-status')?.textContent).toContain('Ready to play');
    expect(document.getElementById('acc-program-hint')?.hidden).toBe(true);
  });

  it('keeps a saved custom program when the player chooses the original folder during startup', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const veraBin = 'E:\\Custom\\vera20k.exe';
    const ra2Dir = 'D:\\Original';
    mocks.loadConfig.mockResolvedValueOnce({ veraBin, ra2Dir: null, uiLang: 'en', playerName: 'Player' });
    mocks.detectInstall
      .mockResolvedValueOnce({ veraBin, ra2Dir: null, ra2Valid: false, platform: 'windows' })
      .mockResolvedValueOnce({ veraBin: null, ra2Dir, ra2Valid: true, platform: 'windows' });
    let finish!: (report: unknown) => void;
    mocks.queryVeraVersion.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    const booting = app.boot();
    await flushAsync();
    expect(mocks.queryVeraVersion).toHaveBeenCalledWith(veraBin);
    app.setTopSection('home');
    mocks.pickRa2FolderDialog.mockResolvedValueOnce(ra2Dir);
    document.getElementById('pf-pick-ra2-btn')!.click();
    await flushAsync();
    expect(app.state.engine.veraBin).toBeNull();
    expect(mocks.runVeraProbe).not.toHaveBeenCalled();
    finish({ version: '0.5.3:abc123' });
    await booting;
    await app.enterFullLauncherFromChooser();
    expect(app.state.engine).toMatchObject({ veraBin, ra2Dir, ra2Valid: true });
    expect(mocks.saveConfig).toHaveBeenLastCalledWith(expect.objectContaining({ veraBin, ra2Dir }));
    expect(document.querySelector('.home-ready')).not.toBeNull();
  });

  it('does not reopen Settings when a program check finishes after the player closed it', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const veraBin = 'D:\\Games\\vera20k.exe';
    let finish!: (report: unknown) => void;
    mocks.pickVeraBinaryDialog.mockResolvedValueOnce(veraBin);
    mocks.queryVeraVersion.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    app.openAccountModal('install');
    document.getElementById('acc-pick-bin')!.click();
    await flushAsync();
    expect(mocks.queryVeraVersion).toHaveBeenCalledWith(veraBin);
    document.getElementById('acc-close')!.click();
    finish({ version: '0.5.3:abc123' });
    await flushAsync();
    expect(document.getElementById('modal-root')?.classList.contains('hidden')).toBe(true);
    expect(document.getElementById('acc-vera-bin')).toBeNull();
  });

  it('rechecks the typed game folder and keeps valid paths when detecting remaining files', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    Object.assign(app.state.engine, { veraBin: '/custom/vera20k', ra2Dir: null, ra2Valid: false });
    const install = {
      veraBin: '/custom/vera20k', ra2Dir: '/game', ra2Valid: true, platform: 'macos',
      isAppBundle: false, veraDataDir: '/custom',
    };
    mocks.detectInstall.mockResolvedValue(install);
    app.openAccountModal('install');
    const field = () => document.querySelector<HTMLInputElement>('#acc-ra2-dir')!;
    field().value = '/wrong';
    document.getElementById('acc-reprobe')!.click();
    await flushAsync();
    expect(app.state.engine.ra2Valid).toBe(false);
    expect(field().value).toBe('/wrong');
    field().value = '/game';
    document.getElementById('acc-reprobe')!.click();
    await flushAsync();
    expect(app.state.engine.ra2Valid).toBe(true);
    expect(document.getElementById('modal-root')!.textContent).toContain('Ready to play');
    document.getElementById('acc-autodetect')!.click();
    await flushAsync();
    expect(mocks.detectInstall).toHaveBeenLastCalledWith('/custom/vera20k', '/game');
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
    expect(document.documentElement.style.getPropertyValue('--ui-scale')).toBe('1.1');

    // Restore 100% scale so other tests stay clean; 100% is 1.3 × the 16px browser default
    document.querySelector<HTMLButtonElement>('[data-ui-scale="100"]')!.click();
    expect(app.state.engine.uiScale).toBe(100);
    expect(document.documentElement.style.fontSize).toBe('20.8px');
    expect(document.documentElement.style.getPropertyValue('--ui-scale')).toBe('1');
  });

  it('omits top-bar engine version pill clutter and tracks preflight status cleanly via stage banners and running bar', () => {
    mocks.isTauriRuntime.mockReturnValue(true);

    // Top-bar preflight version pill is removed to keep the header uncluttered
    app.renderAll();
    expect(document.getElementById('preflight-health-pill')).toBeNull();

    // Missing engine & RA2 shows in-stage preflight setup banner in Skirmish
    app.setTopSection('skirmish', 'skirmish');
    expect(document.getElementById('preflight-setup-banner')).not.toBeNull();
    expect(document.getElementById('preflight-setup-banner')!.textContent).toContain('VERA20k application');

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
    // Discord does not linkify vera20k://, so the invite says how to open it, before the link.
    expect(roomInvite).toMatch(/paste it into the VERA20k launcher \(Ctrl\+K\):\n🔗 vera20k:\/\/join\//);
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
    expect(watchInvite).toMatch(/paste it into the VERA20k launcher \(Ctrl\+K\):\n🔗 vera20k:\/\/watch\//);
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
    expect(seedInvite).toMatch(/paste it into the VERA20k launcher \(Ctrl\+K\):\n🔗 vera20k:\/\/seed\//);
    expect(parseDeepLinkUrl('vera20k://seed/vr1-8p-snw-4242')).toEqual({
      kind: 'seed',
      shareCode: 'VR1-8P-SNW-4242',
      raw: 'vera20k://seed/vr1-8p-snw-4242',
    });
    expect(parseDeepLinkUrl('https://evil.example/join/room')).toBeNull();
    expect(parseDeepLinkUrl('vera20k://seed/INVALID')).toBeNull();

    // 1b. A whole invite message pasted from Discord still yields its link,
    // also when a single-line input drops the newlines or the link is in backticks.
    const quoteInvite = buildDiscordRoomInviteText({
      roomName: "POCTlK's_game",
      mapName: '4_heck_freezes_over_ore_in_mid.map',
      playersCount: 1,
      maxPlayers: 30,
      format: '15v15',
      lang: 'en',
    });
    const expectedJoin = { kind: 'join', roomName: "POCTlK's_game", password: null };
    expect(findDeepLinkInText(quoteInvite)).toMatchObject(expectedJoin);
    expect(findDeepLinkInText(quoteInvite.replace(/\n/g, ''))).toMatchObject(expectedJoin);
    expect(findDeepLinkInText("Join: `vera20k://join/POCTlK's_game` please")).toMatchObject(expectedJoin);
    // Leading URL followed by trailing chat text or delimiters must not corrupt roomName/password
    expect(findDeepLinkInText("vera20k://join/POCTlK's_game please join")).toMatchObject(expectedJoin);
    expect(findDeepLinkInText("vera20k://join/POCTlK's_game`")).toMatchObject(expectedJoin);
    expect(findDeepLinkInText('vera20k://join/Alpha?key=secret\nsee you in lobby')).toMatchObject({
      kind: 'join',
      roomName: 'Alpha',
      password: 'secret',
    });
    // When multiple links are pasted, the last valid link wins
    expect(
      findDeepLinkInText('old vera20k://join/OldRoom new vera20k://join/NewRoom?key=pw9')
    ).toMatchObject({ kind: 'join', roomName: 'NewRoom', password: 'pw9' });
    expect(findDeepLinkInText(watchInvite)).toMatchObject({ kind: 'watch', matchId: 'match-9001' });
    expect(findDeepLinkInText(seedInvite)).toMatchObject({ kind: 'seed', shareCode: 'VR1-8P-SNW-4242' });
    expect(findDeepLinkInText('no link here')).toBeNull();
    expect(findDeepLinkInText('vera20k://exec/calc.exe')).toBeNull();

    // Extra locales localize both heading and paste hint consistently (no mixed-language invites)
    for (const lang of ['zh-TW', 'es', 'pt-BR', 'ru', 'ko', 'ar', 'tr', 'sv'] as const) {
      const locRoom = buildDiscordRoomInviteText({
        roomName: 'Lobby',
        mapName: 'Tourney B',
        playersCount: 1,
        maxPlayers: 2,
        lang,
      });
      const locWatch = buildDiscordWatchInviteText({
        matchName: 'Final',
        mapName: 'Tourney B',
        matchId: 'match-1',
        lang,
      });
      const locSeed = buildDiscordSeedInviteText({
        label: 'Arena',
        shareCode: 'VR1-2P-TMP-1111',
        lang,
      });
      expect(locRoom, `${lang} room heading should localize`).not.toContain('Join my VERA20k lobby:');
      expect(locRoom, `${lang} room hint should localize`).not.toContain('Copy the link and paste it');
      expect(locWatch, `${lang} watch heading should localize`).not.toContain('Watch live VERA20k match:');
      expect(locSeed, `${lang} seed heading should localize`).not.toContain('VERA20k Random Map Seed:');
    }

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

    // 3b. An invite to the room the player is in opens it, and leaves its settings alone
    app.state.pendingDeepLink = null;
    app.state.online.connected = true;
    Object.assign(app.state.online.room, { inRoom: true, channelName: 'Friday Night 4v4' });
    mocks.joinLobbyRoom.mockClear();
    app.state.subTab = 'lobbies';
    await app.handleDeepLinkAction({
      kind: 'join',
      roomName: 'friday night 4V4',
      password: null,
      raw: 'vera20k://join/friday%20night%204V4',
    });
    expect(app.state.subTab).toBe('room');
    expect(mocks.joinLobbyRoom).not.toHaveBeenCalled();
    app.state.online.room.inRoom = false;
    app.state.online.connected = false;

    // 4. Pasting vera20k://seed/... into Command Palette executes immediately on Enter
    app.openCommandPalette();
    const cmdInp = document.querySelector<HTMLInputElement>('#modal-root #cmd-inp')!;
    cmdInp.value = 'vera20k://seed/VR1-4P-TMP-7777';
    cmdInp.dispatchEvent(new Event('input'));
    cmdInp.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    expect(document.querySelector<HTMLInputElement>('#modal-root #rm-code')?.value).toBe('VR1-4P-TMP-7777');
    app.closeModal();

    // 4b. Pasting a whole seed invite message into Command Palette works the same way
    app.openCommandPalette();
    const cmdInp2 = document.querySelector<HTMLInputElement>('#modal-root #cmd-inp')!;
    cmdInp2.value = buildDiscordSeedInviteText({ label: 'Tmp', shareCode: 'VR1-4P-TMP-8888', lang: 'en' }).replace(/\n/g, '');
    cmdInp2.dispatchEvent(new Event('input'));
    cmdInp2.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    expect(document.querySelector<HTMLInputElement>('#modal-root #rm-code')?.value).toBe('VR1-4P-TMP-8888');
    app.closeModal();

    // 4c. "Open Invite Link" prompt accepts full pasted invites longer than 512 chars
    app.openCommandPalette();
    const cmdInp3 = document.querySelector<HTMLInputElement>('#modal-root #cmd-inp')!;
    cmdInp3.value = 'Open Invite Link';
    cmdInp3.dispatchEvent(new Event('input'));
    cmdInp3.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    const promptInp = document.querySelector<HTMLInputElement>('#modal-root #tp-input')!;
    expect(promptInp).not.toBeNull();
    expect(promptInp.maxLength).toBeGreaterThanOrEqual(2048);
    const longInvite = buildDiscordSeedInviteText({
      label: 'Long Label '.repeat(45),
      shareCode: 'VR1-4P-TMP-9999',
      lang: 'en',
    }).replace(/\n/g, ' ');
    expect(longInvite.length).toBeGreaterThan(512);
    promptInp.value = longInvite;
    document
      .querySelector<HTMLFormElement>('#modal-root #tp-form')!
      .dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    expect(document.querySelector<HTMLInputElement>('#modal-root #rm-code')?.value).toBe('VR1-4P-TMP-9999');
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

  it('defaults to Discord activity, waits for preferences and yields to the running game', async () => {
    const { createInitialLauncherState } = await import('../state/store');
    expect(createInitialLauncherState().engine.discordRpcEnabled).toBe(true);
    mocks.isTauriRuntime.mockReturnValue(true);
    const { engine, discord, user } = app.state;
    engine.discordRpcEnabled = true;
    app.syncDiscordPresence(true);
    expect(mocks.setDiscordPresence).not.toHaveBeenCalled();
    discord.preferencesLoaded = true;
    engine.discordRpcEnabled = false;
    app.syncDiscordPresence(true);
    expect(mocks.setDiscordPresence).not.toHaveBeenCalled();
    engine.discordRpcEnabled = true;
    user.activeMod = 'Private folder';
    app.syncDiscordPresence(true);
    expect(mocks.setDiscordPresence).toHaveBeenCalledWith(expect.objectContaining({
      details: 'In Launcher', state: 'Mod selected', largeImage: 'vera20k', largeText: 'VERA20K',
    }));
    engine.running = { pid: 24, mode: 'skirmish', label: 'Hidden', runDir: '/local', startedEpochMs: 1000 };
    app.syncDiscordPresence();
    expect(mocks.setDiscordPresence).toHaveBeenLastCalledWith(null);
    engine.running = null;
    app.syncDiscordPresence();
    expect(mocks.setDiscordPresence).toHaveBeenLastCalledWith(expect.objectContaining({ details: 'In Launcher' }));
    expect(JSON.stringify(mocks.setDiscordPresence.mock.calls)).not.toContain('Private folder');
  });

  it('refreshes a background Discord reconnect when opening the page without losing a draft', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.discordRpcEnabled = true;
    app.state.discord.status = { enabled: true, connected: false, hasAppId: true, appIdSource: 'default', lastError: 'Offline' };
    mocks.getDiscordRpcStatus.mockResolvedValueOnce({
      enabled: true, connected: true, hasAppId: true, appIdSource: 'default', lastError: null,
    });
    app.openAccountModal('launcher');
    document.querySelector<HTMLButtonElement>('[data-launcher-page="discord"]')!.click();
    const input = document.querySelector<HTMLInputElement>('#ln-discord-app-id')!;
    input.value = '123456789012345678';
    await flushAsync();
    expect(document.querySelector('[data-discord-status]')?.textContent).toContain('Connected');
    expect(document.querySelector('[data-discord-error]')?.textContent).toBe('');
    expect(input.isConnected && input.value).toBe('123456789012345678');
  });

  it('computes Discord Rich Presence states and configures RPC overrides from Settings', async () => {
    const lobby = {
      running: null,
      inQuickMatchQueue: false,
      qmStartedEpochSec: null,
      inRoom: true,
      roomMapName: 'Heck Freezes Over',
      roomPlayers: 6,
      roomMaxPlayers: 8,
      onlineConnected: true,
      activeMod: null,
    };
    const lobbyPresence = computeDiscordPresence(lobby);
    expect(lobbyPresence.details).toContain('Heck Freezes Over');
    expect(lobbyPresence.partySize).toBe(6);
    expect(lobbyPresence.partyMax).toBe(8);
    expect(lobbyPresence.partyId).toBeUndefined();
    expect(lobbyPresence.state).toBe('Multiplayer Room');
    for (const roomMapName of ['/private/map', 'personal.map', 'C:\\Maps\\local']) {
      expect(computeDiscordPresence({ ...lobby, roomMapName }).details).toBe('In Lobby — Custom Map');
    }

    const qmPresence = computeDiscordPresence({
      running: null,
      inQuickMatchQueue: true,
      qmStartedEpochSec: 1700000100,
      inRoom: false,
      roomMapName: '',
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
      roomMapName: '',
      roomPlayers: 0,
      roomMaxPlayers: 0,
      onlineConnected: true,
      activeMod: null,
    });
    expect(watchPresence.details).toBe('Watching Live Match');
    expect(watchPresence.startTimestamp).toBe(1700000200);

    // Settings -> Launcher & Performance Discord RPC toggle & App ID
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

  it('hides prototype demo maps, hardcoded Season 4 labels, 7 searching, YR 1.001 PIN, fake probe JSON, and 20ms ping fallbacks in live Tauri mode', async () => {
    const prevMapLibView = app.state.mapLibView;
    const prevConnected = app.state.online.connected;
    const prevLeaderboard = app.state.online.leaderboard;
    const prevSelectedSeason = app.state.online.selectedSeason;
    const prevStats = app.state.online.stats;
    const prevLiveChannels = app.state.online.liveChannels;
    const prevLiveMatches = app.state.online.liveMatches;
    const prevLiveRunning = app.state.online.liveRunning;
    const prevCatalog = app.state.online.catalog;
    const prevCatalogLoading = app.state.online.catalogLoading;
    const prevAchRecord = app.state.achievements.record;
    mocks.isTauriRuntime.mockReturnValue(true);
    try {
      // 1. Map Library hides Featured tab & fake Download button in Tauri; Room Map Picker shows empty local state instead of demo maps
      app.state.localMaps = [];
      app.state.mapLibView = 'featured';
      app.setTopSection('library', 'maps');
      expect(document.getElementById('ml-tab-feat')).toBeNull();
      expect(document.querySelector('[data-dl-map]')).toBeNull();
      expect(document.getElementById('main-stage')!.textContent).not.toContain('v0.4.6');

      app.openMapPickerModal();
      expect(document.getElementById('mp-empty-local')).not.toBeNull();
      expect(document.querySelector('#modal-root [data-pick-map]')).toBeNull();
      app.closeModal();

      // Clicking a non-local mastered map from Profile opens Online Map Library and fetches catalog when unloaded
      app.state.online.catalog = null;
      app.state.online.catalogLoading = false;
      app.state.achievements.record = {
        ...prevAchRecord,
        mapMastery: {
          ...prevAchRecord.mapMastery,
          heck: {
            key: 'heck',
            displayName: 'Heck Freezes Over',
            aliases: ['heck'],
            wins: 1,
            brutalWins: 0,
            fastWins: 0,
            bestWinSec: 300,
            lastWonAt: Date.now(),
          },
        },
      };
      mocks.fetchOnlineMapCatalog.mockClear();
      app.setTopSection('library', 'badges');
      const playMasteredBtn = document.querySelector<HTMLButtonElement>('[data-ach-play-map="heck"]');
      expect(playMasteredBtn).not.toBeNull();
      playMasteredBtn!.click();
      expect(app.state.topSection).toBe('library');
      expect(app.state.subTab).toBe('maps');
      expect(app.state.mapLibView).toBe('online');
      expect(mocks.fetchOnlineMapCatalog).toHaveBeenCalledTimes(1);
      await flushAsync();

      // 2 & 3. Quick Match shows '—' queue count (not '7 searching') and amber unconfigured install status (not green 'YR 1.001 PIN ✓')
      app.state.engine.veraBin = null;
      app.state.engine.ra2Dir = null;
      app.state.engine.ra2Valid = false;
      app.state.qm.pool = null;
      app.setTopSection('multiplayer', 'quickmatch');
      expect(document.getElementById('qm-in-queue-count')!.textContent).toBe('—');
      const installEl = document.getElementById('qm-install-check')!;
      expect(installEl.textContent).toContain('Engine not configured');
      expect(installEl.textContent).not.toContain('YR 1.001 PIN');
      expect(installEl.className).toContain('text-[#fbbf24]');

      // Configured binary with missing RA2 dir still warns; both configured shows green version
      app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
      app.renderAll();
      expect(document.getElementById('qm-install-check')!.textContent).toContain('RA2 folder needed');
      app.state.engine.ra2Dir = '/Games/RA2';
      app.state.engine.ra2Valid = true;
      app.renderAll();
      expect(document.getElementById('qm-install-check')!.className).toContain('text-[#5ef0a2]');

      // 4. No hardcoded 'Season 4' on Leaderboard, Quick Match searching banner, or Create Room modal; uses live season when present
      app.state.online.connected = true;
      app.state.online.selectedSeason = null;
      app.state.online.leaderboard = null;
      app.setTopSection('multiplayer', 'leaderboard');
      expect(document.getElementById('main-stage')!.textContent).not.toMatch(/Season 4/i);
      expect(document.querySelector('#main-stage h1')!.textContent).toBe('RANKED LEADERBOARD');

      app.state.online.leaderboard = {
        season: 7,
        started_at: null,
        ends_at: null,
        updated_at: null,
        total: 12,
        players: [],
        seasons: [],
        running: 0,
      };
      app.renderAll();
      expect(document.querySelector('#main-stage h1')!.textContent).toBe('SEASON 7 LEADERBOARD');

      app.state.qm.searching = true;
      app.setTopSection('multiplayer', 'quickmatch');
      expect(document.getElementById('qm-searching-heading')!.textContent).toBe('Searching Season 7 Pool…');
      app.state.qm.pool = 3;
      app.patchQuickMatchLiveDom();
      expect(document.getElementById('qm-searching-heading')!.textContent).toBe('Searching Season 7 Pool (3 waiting)…');
      expect(document.getElementById('qm-in-queue-count')!.textContent).toBe('3 searching');
      app.stopQuickMatchSearchTimer();
      expect(app.state.qm.pool).toBeNull();

      app.openCreateRoomModal();
      expect(document.getElementById('modal-root')!.textContent).not.toMatch(/Season 4/i);
      app.closeModal();

      // 5. Mods page never displays fake '0.4.6' / 'aaae22037c9e41ec' sample probe JSON in Tauri when unprobed
      app.state.engine.liveProbeJson = null;
      app.state.engine.probing = false;
      app.state.engine.veraBin = null;
      app.setTopSection('library', 'mods');
      const modsText = document.getElementById('main-stage')!.textContent || '';
      expect(modsText).not.toContain('0.4.6');
      expect(modsText).not.toContain('aaae22037c9e41ec');
      expect(document.getElementById('mods-probe-tag')!.textContent?.trim()).toBe('NOT CONFIGURED');
      expect(document.getElementById('mods-probe-empty')).not.toBeNull();
      expect(document.getElementById('toggle-raw-probe')).toBeNull();

      app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
      app.state.engine.probing = true;
      app.renderAll();
      expect(document.getElementById('mods-probe-tag')!.textContent?.trim()).toBe('Checking…');

      app.state.engine.probing = false;
      app.renderAll();
      expect(document.getElementById('mods-probe-tag')!.textContent?.trim()).toBe('Not checked');

      app.state.engine.liveProbeJson = sampleProbe();
      app.renderAll();
      expect(document.getElementById('toggle-raw-probe')).not.toBeNull();

      // 6. Only a gameplay ping can replace the dash, even when the lobby HTTP request is slow.
      app.state.online.stats = {
        ok: true,
        lobbyUrl: 'https://lobby.vera20k.org',
        protocol: 4,
        workerVersion: '1',
        rttMs: 0,
        online: 2,
        inGame: 0,
        openGames: 1,
        games24h: 0,
        gamesTotal: 0,
      };
      app.state.online.liveChannels = [
        {
          id: 'ch-live-no-ping',
          kind: 1,
          name: 'Test Room',
          users: 1,
          max_users: 4,
          flags: 0,
          game_flags: 0,
          tournament: 0,
          ping: 0,
          ex_info: '',
          room_summary: { map: 'Heck', teams: [2, 2] },
        },
      ];
      app.state.online.liveMatches = [];
      app.state.online.liveRunning = [];
      app.setTopSection('multiplayer', 'lobbies');
      const pingEl = document.querySelector<HTMLElement>('[data-lobby-ping="ch-live-no-ping"]')!;
      expect(pingEl).not.toBeNull();
      expect(pingEl.textContent).toBe('—');
      expect(pingEl.classList.contains('text-[#6c8bb0]')).toBe(true);
      expect(pingEl.textContent).not.toContain('20ms');

      app.state.online.stats = { ...app.state.online.stats, rttMs: 1365 };
      const stage = document.getElementById('main-stage')!;
      app.patchOpenLobbiesTelemetryDom(stage);
      expect(pingEl.textContent).toBe('—');

      app.state.online.liveChannels[0].ping = 34;
      app.patchOpenLobbiesTelemetryDom(stage);
      expect(pingEl.textContent).toBe('34ms');
      expect(pingEl.classList.contains('text-[#f6c453]')).toBe(true);
      expect(pingEl.classList.contains('text-[#6c8bb0]')).toBe(false);

      app.state.online.liveChannels[0].ping = -1;
      app.patchOpenLobbiesTelemetryDom(stage);
      expect(pingEl.textContent).toBe('—');
      expect(pingEl.classList.contains('text-[#6c8bb0]')).toBe(true);
    } finally {
      app.state.mapLibView = prevMapLibView;
      app.state.online.connected = prevConnected;
      app.state.online.leaderboard = prevLeaderboard;
      app.state.online.selectedSeason = prevSelectedSeason;
      app.state.online.stats = prevStats;
      app.state.online.liveChannels = prevLiveChannels;
      app.state.online.liveMatches = prevLiveMatches;
      app.state.online.liveRunning = prevLiveRunning;
      app.state.online.catalog = prevCatalog;
      app.state.online.catalogLoading = prevCatalogLoading;
      app.state.achievements.record = prevAchRecord;
      mocks.isTauriRuntime.mockReturnValue(false);
    }
  });
});
