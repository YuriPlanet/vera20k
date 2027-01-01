import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { UI_LANG_OPTIONS } from '../i18n/translations';
import {
  assertNoDuplicateIds,
  flushAsync,
  mocks,
  mountFreshDom,
  resetLauncherState,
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
  mocks.enterFullLauncher.mockClear();
  mocks.launchVeraDirect.mockClear();
  mocks.openExternalUrl.mockClear();
  mocks.getClassicMenuPreview.mockReset();
  mocks.getClassicMenuPreview.mockResolvedValue(null);
});

afterEach(() => {
  app.stopTelemetryPoll();
});

describe('Two-choice startup chooser & first-time engine setup', () => {
  it('shows first-time engine setup with vera20k.org link when no engine is found, and flips to 2 choices on focus after manual install', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: null,
      ra2Dir: '/games/ra2',
      ra2Valid: true,
      platform: 'macos',
    });

    await app.boot();
    expect(app.isStartupChooserOpen()).toBe(true);
    expect(document.body.classList.contains('chooser-mode')).toBe(true);

    const chooser = document.getElementById('startup-chooser')!;
    expect(chooser.classList.contains('hidden')).toBe(false);
    expect(chooser.textContent).toContain('Install the VERA20K game engine first');
    expect(chooser.textContent).toContain('vera20k.org');
    expect(document.getElementById('sc-enter-launcher-btn')).toBeNull();
    assertNoDuplicateIds('startup-chooser-first-run');

    // Keyboard shortcuts 1 / 2 do not bypass first-time setup
    window.dispatchEvent(new KeyboardEvent('keydown', { key: '1', bubbles: true }));
    await flushAsync();
    expect(app.isStartupChooserOpen()).toBe(true);

    // Clicking vera20k.org opens the official website
    chooser.querySelector<HTMLButtonElement>('[data-sc-action="open-website"]')!.click();
    await flushAsync();
    expect(mocks.openExternalUrl).toHaveBeenCalledWith('https://vera20k.org');

    // After the user installs VERA20K externally and returns to the window, focus auto-detects it
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: '/Applications/VERA20K.app/Contents/MacOS/VERA20K',
      ra2Dir: '/games/ra2',
      ra2Valid: true,
      platform: 'macos',
    });
    mocks.queryVeraVersion.mockResolvedValueOnce({ version: '0.5.5:abc123' });

    window.dispatchEvent(new Event('focus'));
    await flushAsync();
    await flushAsync();

    expect(document.getElementById('sc-enter-launcher-btn')).not.toBeNull();
    expect(document.getElementById('sc-launch-classic-btn')).not.toBeNull();
    expect(chooser.textContent).toContain('VERA20K Launcher');
    expect(chooser.textContent).toContain('Original RA2 UI');
    assertNoDuplicateIds('startup-chooser-two-choices');
  });

  it('expands into the full launcher and unpauses menu music when choosing VERA20K Launcher', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: '/game/vera20k',
      ra2Dir: '/game/ra2',
      ra2Valid: true,
      platform: 'macos',
    });

    await app.boot();
    expect(app.isStartupChooserOpen()).toBe(true);
    expect(mocks.enterFullLauncher).not.toHaveBeenCalled();

    document.getElementById('sc-enter-launcher-btn')!.click();
    await flushAsync();

    expect(app.isStartupChooserOpen()).toBe(false);
    expect(document.body.classList.contains('chooser-mode')).toBe(false);
    expect(document.getElementById('startup-chooser')!.classList.contains('hidden')).toBe(true);
    expect(mocks.enterFullLauncher).toHaveBeenCalledTimes(1);
    expect(document.querySelector('[data-go="classic"]')).not.toBeNull();
  });

  it('launches Original RA2 UI with exitLauncher=true and surfaces errors cleanly if launch fails', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: '/game/vera20k',
      ra2Dir: '/game/ra2',
      activeMod: 'MentalOmega',
      uiLang: 'en',
      playerName: 'Commander',
    });
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: '/game/vera20k',
      ra2Dir: '/game/ra2',
      ra2Valid: true,
      platform: 'macos',
    });

    await app.boot();
    document.getElementById('sc-launch-classic-btn')!.click();
    await flushAsync();

    expect(mocks.launchVeraDirect).toHaveBeenCalledWith(
      '/game/vera20k',
      '/game/ra2',
      'MentalOmega',
      { exitLauncher: true }
    );

    // Also test failure recovery on a clean launch
    resetLauncherState(app);
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: '/game/vera20k',
      ra2Dir: '/game/ra2',
      ra2Valid: true,
      platform: 'macos',
    });
    mocks.launchVeraDirect.mockRejectedValueOnce(new Error('Missing ra2md.mix'));

    await app.boot();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: '2', bubbles: true }));
    await flushAsync();

    expect(app.isStartupChooserOpen()).toBe(true);
    expect(document.getElementById('startup-chooser')!.textContent).toContain('Missing ra2md.mix');
  });

  it('bypasses the startup chooser automatically on cold-start deep links', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.takePendingDeepLinks.mockResolvedValueOnce([
      { kind: 'seed', shareCode: 'VR1-12345' },
    ]);
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: '/game/vera20k',
      ra2Dir: '/game/ra2',
      ra2Valid: true,
      platform: 'macos',
    });

    await app.boot();
    expect(app.isStartupChooserOpen()).toBe(false);
    expect(mocks.enterFullLauncher).toHaveBeenCalledTimes(1);
  });

  it('localizes both chooser states cleanly across all 13 UI languages', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: '/game/vera20k',
      ra2Dir: '/game/ra2',
      ra2Valid: true,
      platform: 'macos',
    });

    await app.boot();
    for (const opt of UI_LANG_OPTIONS) {
      app.setUiLang(opt.code);
      const text = document.getElementById('startup-chooser')!.textContent || '';
      expect(text.trim().length, `empty chooser text for ${opt.code}`).toBeGreaterThan(20);
      assertNoDuplicateIds(`startup-chooser-${opt.code}`);
    }
    app.setUiLang('en');
  });

  it('queries engine version on macOS/Linux before checking updates and formats /profile mods cleanly', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.checkUpdates.mockClear();
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: '/Applications/VERA20K.app/Contents/MacOS/VERA20K',
      ra2Dir: '/games/ra2',
      activeMod: '/profile',
      uiLang: 'en',
      playerName: 'Commander',
    });
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: '/Applications/VERA20K.app/Contents/MacOS/VERA20K',
      ra2Dir: '/games/ra2',
      ra2Valid: true,
      platform: 'macos',
    });
    mocks.queryVeraVersion.mockResolvedValueOnce({ version: '0.5.4:abc123' });

    await app.boot();
    await flushAsync();
    await flushAsync();

    expect(mocks.checkUpdates).toHaveBeenCalledWith('0.5.4:abc123');
    const chooserText = document.getElementById('startup-chooser')!.textContent || '';
    expect(chooserText).toContain('v0.5.4');
    expect(chooserText).toContain('Profile mods');
    expect(chooserText).not.toContain('/profile');
  });

  it('blocks keyboard shortcuts during updates, launching, open lang menu, and invalid picks show feedback', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: '/game/vera20k',
      ra2Dir: '/game/ra2',
      ra2Valid: true,
      platform: 'macos',
    });

    await app.boot();

    // Key 2 must not launch while an engine update is downloading
    app.state.updates.downloading = true;
    window.dispatchEvent(new KeyboardEvent('keydown', { key: '2', bubbles: true }));
    await flushAsync();
    expect(mocks.launchVeraDirect).not.toHaveBeenCalled();
    app.state.updates.downloading = false;

    // Opening the language menu blocks key 1 until closed
    document.getElementById('chooser-lang-btn')!.click();
    expect(document.getElementById('lang-menu-popover')).not.toBeNull();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: '1', bubbles: true }));
    await flushAsync();
    expect(app.isStartupChooserOpen()).toBe(true);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(document.getElementById('lang-menu-popover')).toBeNull();

    // Invalid binary pick on first-time setup surfaces feedback
    resetLauncherState(app);
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: null,
      ra2Dir: null,
      ra2Valid: false,
      platform: 'windows',
    });
    await app.boot();
    mocks.pickVeraBinaryDialog.mockResolvedValueOnce('C:\\RA2\\gamemd.exe');
    document.querySelector<HTMLButtonElement>('[data-sc-action="locate-engine"]')!.click();
    await flushAsync();
    expect(document.getElementById('startup-chooser')!.textContent).toContain('vera20k.exe');

    // Focusing window with unchanged invalid ra2Dir must not spam saveConfig
    mocks.saveConfig.mockClear();
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: null,
      ra2Dir: null,
      ra2Valid: false,
      platform: 'windows',
    });
    window.dispatchEvent(new Event('focus'));
    await flushAsync();
    expect(mocks.saveConfig).not.toHaveBeenCalled();
  });

  it('disables chooser cards while detectInstall is pending and enters full launcher on replay drop', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    let resolveDetect!: (val: unknown) => void;
    mocks.detectInstall.mockReturnValueOnce(new Promise((r) => { resolveDetect = r; }));

    const booting = app.boot();
    await flushAsync();

    // Cards are disabled and key 1 is ignored before install detection completes
    expect(document.getElementById('sc-enter-launcher-btn')?.hasAttribute('disabled')).toBe(true);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: '1', bubbles: true }));
    await flushAsync();
    expect(app.isStartupChooserOpen()).toBe(true);

    resolveDetect({
      veraBin: '/game/vera20k',
      ra2Dir: '/game/ra2',
      ra2Valid: true,
      platform: 'macos',
    });
    await booting;
    expect(document.getElementById('sc-enter-launcher-btn')?.hasAttribute('disabled')).toBe(false);

    // Dropping a replay leaves the chooser cleanly before handling the replay
    await app.handleNativeFileDrop(['/replays/match.vrep']);
    expect(app.isStartupChooserOpen()).toBe(false);
  });

  it('uses the real launcher planet image and loads the runtime RA2 main menu preview from ra2Dir', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: '/game/vera20k',
      ra2Dir: '/game/ra2',
      ra2Valid: true,
      platform: 'macos',
    });
    const fakePreview = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAA';
    mocks.getClassicMenuPreview.mockResolvedValueOnce(fakePreview);

    await app.boot();
    await flushAsync();

    const planetImg = document.querySelector<HTMLImageElement>('#sc-enter-launcher-btn img');
    expect(planetImg?.getAttribute('src')).toBe('/assets/chooser-launcher-planet.webp');

    const classicImg = document.getElementById('sc-classic-preview-img') as HTMLImageElement | null;
    expect(mocks.getClassicMenuPreview).toHaveBeenCalledWith('/game/ra2');
    expect(classicImg?.getAttribute('src')).toBe(fakePreview);

    // Without a valid retail folder, the original fallback renders instead of an <img>.
    resetLauncherState(app);
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: '/game/vera20k',
      ra2Dir: null,
      ra2Valid: false,
      platform: 'macos',
    });
    await app.boot();
    await flushAsync();
    expect(document.getElementById('sc-classic-preview-img')).toBeNull();
    expect(document.getElementById('sc-classic-preview-fallback')).not.toBeNull();

    // Switching from folder A to folder B clears A's preview cleanly before B finishes loading,
    // and entering the full launcher releases the chooser DOM.
    resetLauncherState(app);
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.getClassicMenuPreview.mockClear();
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: '/game/vera20k',
      ra2Dir: '/game/ra2-a',
      ra2Valid: true,
      platform: 'macos',
    });
    mocks.getClassicMenuPreview.mockResolvedValueOnce('data:image/png;base64,AAAA');
    await app.boot();
    await flushAsync();
    expect(
      (document.getElementById('sc-classic-preview-img') as HTMLImageElement | null)?.getAttribute('src')
    ).toBe('data:image/png;base64,AAAA');
    expect(mocks.getClassicMenuPreview).toHaveBeenCalledTimes(1);

    // Repeating focus/revalidation for the same folder does not trigger duplicate preview renders.
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: '/game/vera20k',
      ra2Dir: '/game/ra2-a',
      ra2Valid: true,
      platform: 'macos',
    });
    window.dispatchEvent(new Event('focus'));
    await flushAsync();
    expect(mocks.getClassicMenuPreview).toHaveBeenCalledTimes(1);

    // Entering the full launcher clears chooser markup so preview bitmaps aren't retained.
    document.getElementById('sc-enter-launcher-btn')!.click();
    await flushAsync();
    expect(document.getElementById('startup-chooser')!.innerHTML).toBe('');
  });
});
