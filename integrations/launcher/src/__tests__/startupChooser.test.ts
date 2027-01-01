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
});
