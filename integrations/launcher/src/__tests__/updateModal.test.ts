import { describe, expect, it, vi } from 'vitest';
import {
  openUpdateModal,
  updateLiveDownloadProgressDom,
  type UpdatesUiState,
} from '../features/updateModal';

function makeHost() {
  document.body.innerHTML = '<div id="modal-host"></div>';
  const host = document.getElementById('modal-host') as HTMLElement;
  return {
    host,
    openModal: (html: string) => {
      host.innerHTML = html;
      return host;
    },
  };
}

describe('updateModal', () => {
  it('shows Current build instead of contradictory Up to date when no launcher release exists yet', () => {
    const { host, openModal } = makeHost();
    const updates: UpdatesUiState = {
      checking: false,
      downloading: false,
      downloadProgress: null,
      downloadedInstaller: null,
      downloadError: null,
      result: {
        checkedEpochMs: 1_733_875_200_000,
        platform: 'macos',
        engine: {
          currentVersion: '0.4.8',
          latestVersion: '0.4.8',
          latestTag: 'v0.4.8',
          updateAvailable: false,
          verified: true,
          verificationStatus: 'verified',
          notes: [],
          installerName: 'vera20k-0.4.8-macos-arm64.dmg',
          installerUrl: 'https://downloads.vera20k.org/releases/v0.4.8/vera20k-0.4.8-macos-arm64.dmg',
          installerSha256: 'a'.repeat(64),
          installerSize: 52_428_800,
          releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases/latest',
          error: null,
        },
        launcher: {
          currentVersion: '0.4.9',
          latestVersion: null,
          latestTag: null,
          updateAvailable: false,
          verified: false,
          verificationStatus: 'none',
          notes: [],
          assetName: null,
          assetUrl: null,
          releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases',
          publishedAt: null,
          error: null,
        },
      },
    };

    openUpdateModal({
      lang: 'en',
      isTauri: true,
      updates,
      autoCheckUpdates: true,
      skippedEngineVersion: null,
      skippedLauncherVersion: null,
      openModal,
      isModalActive: () => true,
      closeModal: () => {},
      onCheckNow: async () => {},
      onDownloadEngine: async () => {},
      onDownloadLauncher: async () => {},
      onCancelDownload: async () => {},
      onOpenInstaller: async () => {},
      onRevealInstaller: async () => {},
      onOpenExternalUrl: async () => {},
      onToggleAutoCheck: () => {},
      onSkipEngineVersion: () => {},
      onSkipLauncherVersion: () => {},
    });

    expect(host.textContent).toContain('Current build');
    expect(host.textContent).toContain('Ships with next stable release');
  });

  it('triggers verified in-app launcher download & restart when Ed25519 R2 update is available', async () => {
    const { host, openModal } = makeHost();
    const onDownloadLauncher = vi.fn(async () => {});
    const onOpenExternalUrl = vi.fn(async () => {});

    const updates: UpdatesUiState = {
      checking: false,
      downloading: false,
      downloadProgress: null,
      downloadedInstaller: null,
      downloadError: null,
      result: {
        checkedEpochMs: 1_733_875_200_000,
        platform: 'macos',
        engine: {
          currentVersion: null,
          latestVersion: '0.5.0',
          latestTag: 'v0.5.0',
          updateAvailable: false,
          verified: true,
          verificationStatus: 'verified',
          notes: ['Added unified R2 updates.'],
          installerName: 'vera20k-0.5.0-macos-arm64.dmg',
          installerUrl: 'https://downloads.vera20k.org/releases/v0.5.0/vera20k-0.5.0-macos-arm64.dmg',
          installerSha256: 'a'.repeat(64),
          installerSize: 52_428_800,
          releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases/latest',
          error: null,
        },
        launcher: {
          currentVersion: '0.4.9',
          latestVersion: '0.5.0',
          latestTag: 'v0.5.0',
          updateAvailable: true,
          verified: true,
          verificationStatus: 'verified',
          notes: ['Added unified R2 updates.'],
          assetName: 'vera20k-launcher-0.5.0-macos-universal.dmg',
          assetUrl:
            'https://downloads.vera20k.org/releases/v0.5.0/vera20k-launcher-0.5.0-macos-universal.dmg',
          installerSha256: 'b'.repeat(64),
          installerSize: 25_165_824,
          releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases/latest',
          publishedAt: null,
          error: null,
        },
      },
    };

    openUpdateModal({
      lang: 'en',
      isTauri: true,
      updates,
      autoCheckUpdates: true,
      skippedEngineVersion: null,
      skippedLauncherVersion: null,
      openModal,
      isModalActive: () => true,
      closeModal: () => {},
      onCheckNow: async () => {},
      onDownloadEngine: async () => {},
      onDownloadLauncher,
      onCancelDownload: async () => {},
      onOpenInstaller: async () => {},
      onRevealInstaller: async () => {},
      onOpenExternalUrl,
      onToggleAutoCheck: () => {},
      onSkipEngineVersion: () => {},
      onSkipLauncherVersion: () => {},
    });

    expect(host.textContent).toContain('Download & Install v0.5.0');
    expect(host.textContent).toContain('Update & Restart Launcher (v0.5.0)');
    expect(host.textContent).toContain('24.0 MB');

    const btn = host.querySelector('#upd-download-launcher') as HTMLButtonElement;
    expect(btn).toBeTruthy();
    btn.click();
    await Promise.resolve();
    expect(onDownloadLauncher).toHaveBeenCalledTimes(1);
    expect(onOpenExternalUrl).not.toHaveBeenCalled();
  });

  it('updates live progress DOM for launcher target separately from engine target', () => {
    document.body.innerHTML = `
      <span id="upd-ln-dl-label"></span>
      <div id="upd-ln-dl-bar" style="width:0%"></div>
    `;
    updateLiveDownloadProgressDom(
      {
        target: 'launcher',
        downloadedBytes: 12 * 1024 * 1024,
        totalBytes: 24 * 1024 * 1024,
        percent: 50,
        filename: 'vera20k-launcher-0.5.0-macos-universal.dmg',
        phase: 'downloading',
      },
      'en'
    );
    expect((document.getElementById('upd-ln-dl-bar') as HTMLElement).style.width).toBe('50%');
    expect(document.getElementById('upd-ln-dl-label')?.textContent).toBe('12.0 MB / 24.0 MB (50%)');
  });

  it('hides duplicate download/install buttons while a blocking install is in progress', () => {
    const { host, openModal } = makeHost();
    openUpdateModal({
      lang: 'en',
      isTauri: true,
      updates: {
        checking: false,
        downloading: false,
        installing: 'launcher',
        downloadProgress: null,
        downloadedInstaller: {
          path: '/tmp/downloads/vera20k-0.5.0-macos-arm64.dmg',
          filename: 'vera20k-0.5.0-macos-arm64.dmg',
          sha256: 'a'.repeat(64),
          sizeBytes: 52_428_800,
          reusedCached: true,
        },
        downloadedLauncherInstaller: {
          path: '/tmp/downloads/vera20k-launcher-0.5.0-macos-universal.dmg',
          filename: 'vera20k-launcher-0.5.0-macos-universal.dmg',
          sha256: 'b'.repeat(64),
          sizeBytes: 25_165_824,
          reusedCached: true,
        },
        downloadError: null,
        result: {
          checkedEpochMs: 1_733_875_200_000,
          platform: 'macos',
          engine: {
            currentVersion: '0.4.9',
            latestVersion: '0.5.0',
            latestTag: 'v0.5.0',
            updateAvailable: true,
            verified: true,
            verificationStatus: 'verified',
            notes: [],
            installerName: 'vera20k-0.5.0-macos-arm64.dmg',
            installerUrl: 'https://downloads.vera20k.org/releases/v0.5.0/vera20k-0.5.0-macos-arm64.dmg',
            installerSha256: 'a'.repeat(64),
            installerSize: 52_428_800,
            releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases/latest',
            error: null,
          },
          launcher: {
            currentVersion: '0.4.9',
            latestVersion: '0.5.0',
            latestTag: 'v0.5.0',
            updateAvailable: true,
            verified: true,
            verificationStatus: 'verified',
            notes: [],
            assetName: 'vera20k-launcher-0.5.0-macos-universal.dmg',
            assetUrl:
              'https://downloads.vera20k.org/releases/v0.5.0/vera20k-launcher-0.5.0-macos-universal.dmg',
            installerSha256: 'b'.repeat(64),
            installerSize: 25_165_824,
            releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases/latest',
            publishedAt: null,
            error: null,
          },
        },
      },
      autoCheckUpdates: true,
      skippedEngineVersion: null,
      skippedLauncherVersion: null,
      openModal,
      isModalActive: () => true,
      closeModal: () => {},
      onCheckNow: async () => {},
      onDownloadEngine: async () => {},
      onDownloadLauncher: async () => {},
      onCancelDownload: async () => {},
      onOpenInstaller: async () => {},
      onRevealInstaller: async () => {},
      onOpenExternalUrl: async () => {},
      onToggleAutoCheck: () => {},
      onSkipEngineVersion: () => {},
      onSkipLauncherVersion: () => {},
    });

    expect(host.textContent).toContain('Applying verified launcher update…');
    expect(host.querySelector('#upd-download-engine')).toBeNull();
    expect(host.querySelector('#upd-open-installer')).toBeNull();
    expect(host.querySelector('#upd-download-launcher')).toBeNull();
    expect(host.querySelector('#upd-open-launcher-installer')).toBeNull();
  });
});
