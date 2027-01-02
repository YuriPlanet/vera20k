import {
  cancelEngineDownload,
  checkUpdates,
  downloadEngineInstaller,
  downloadLauncherInstaller,
  installEngineInstaller,
  installLauncherInstaller,
  isTauriRuntime,
  openDownloadedInstaller,
  openExternalUrl,
  openInFileManager,
  type UpdateCheckResult,
} from '../backend/tauriBridge';
import { openUpdateModal } from '../features/updateModal';
import { playText } from '../features/playText';
import { selectGameProgram } from '../state/gameProgram';
import { persistConfig } from '../state/persistence';
import { L, state } from '../state/store';
import { showToast } from '../ui/dom';
import type { PendingUpdateSummary } from '../views/chrome';
import { closeModal, createModalSession, refreshActiveModal } from '../views/modals/modalHost';

export interface UpdatesControllerDeps {
  renderChrome: () => void;
  refreshEngineProbe: (silent?: boolean) => Promise<void>;
}

export function createUpdatesController(deps: UpdatesControllerDeps) {
  const { renderChrome, refreshEngineProbe } = deps;

  function getInstalledEngineVersionString(): string | null {
    return state.engine.liveProbeJson?.version || state.engine.versionStr || null;
  }

  function getPendingUpdateSummary(): PendingUpdateSummary {
    const res = state.updates.result;
    const eng = res?.engine ?? null;
    const ln = res?.launcher ?? null;
    const hasEngine = Boolean(
      eng?.updateAvailable &&
        eng.latestVersion &&
        eng.latestVersion !== state.engine.skippedEngineVersion
    );
    const hasLauncher = Boolean(
      ln?.updateAvailable &&
        ln.latestVersion &&
        ln.latestVersion !== state.engine.skippedLauncherVersion
    );
    const hasAny = hasEngine || hasLauncher;
    const badgeLabel = hasEngine
      ? `↑ ${eng?.latestTag || `v${eng?.latestVersion}`}`
      : hasLauncher
        ? `↑ ${ln?.latestTag || `v${ln?.latestVersion}`}`
        : '';
    const hasError = Boolean(res && (res.engine.error || res.launcher.error));
    const summaryText = hasEngine
      ? L(
          `VERA20k Engine ${eng?.latestTag || ''} available`,
          `发现 VERA20k 引擎新版本 ${eng?.latestTag || ''}`,
          `VERA20k-Engine ${eng?.latestTag || ''} verfügbar`,
          `มีอัปเดตเอนจิน VERA20k ${eng?.latestTag || ''}`,
          `Đã có VERA20k Engine ${eng?.latestTag || ''}`
        )
      : hasLauncher
        ? L(
            `Launcher ${ln?.latestTag || ''} available`,
            `发现启动器新版本 ${ln?.latestTag || ''}`,
            `Launcher ${ln?.latestTag || ''} verfügbar`,
            `มีอัปเดตลอนเชอร์ ${ln?.latestTag || ''}`,
            `Đã có Trình khởi chạy ${ln?.latestTag || ''}`
          )
        : hasError
          ? L(
              'Update check encountered an error — click to retry',
              '部分更新检查失败 — 点击查看详情并重试',
              'Fehler bei der Update-Prüfung — klicken zum Wiederholen',
              'ตรวจสอบอัปเดตขัดข้อง — คลิกเพื่อลองใหม่',
              'Lỗi kiểm tra cập nhật — nhấp để thử lại'
            )
          : res && !eng?.currentVersion && eng?.latestTag
            ? L(
                `Official signed ${eng.latestTag} ready to download`,
                `官方签名版 ${eng.latestTag} 可供下载`,
                `Offiziell signierte ${eng.latestTag} zum Download bereit`,
                `เวอร์ชันทางการ ${eng.latestTag} พร้อมดาวน์โหลด`,
                `Bản chính thức ${eng.latestTag} sẵn sàng tải về`
              )
            : res
              ? L(
                  'Engine & launcher are up to date ✓',
                  '引擎与启动器均已是最新版本 ✓',
                  'Engine & Launcher sind aktuell ✓',
                  'เอนจินและลอนเชอร์เป็นเวอร์ชันล่าสุดแล้ว ✓',
                  'Engine & trình khởi chạy đã ở bản mới nhất ✓'
                )
              : L(
                  'Check official signed VERA20k & launcher releases',
                  '点击检查官方签名发布版本',
                  'Nach offiziell signierten VERA20k- & Launcher-Releases suchen',
                  'ตรวจสอบรุ่นอัปเดตทางการของ VERA20k และลอนเชอร์',
                  'Kiểm tra bản phát hành VERA20k & trình khởi chạy chính thức'
                );
    return { hasEngine, hasLauncher, hasAny, badgeLabel, summaryText };
  }

  let updateCheckSeq = 0;

  async function refreshUpdates(silent = true): Promise<UpdateCheckResult | null> {
    if (!isTauriRuntime()) {
      if (!silent) {
        showToast(
          L(
            'Update check requires the native Tauri desktop app',
            '更新检查仅在桌面客户端中可用',
            'Die Update-Prüfung ist nur in der Desktop-App verfügbar',
            'การตรวจสอบอัปเดตต้องใช้แอปเดสก์ท็อป',
            'Kiểm tra cập nhật yêu cầu ứng dụng máy tính'
          ),
          'info'
        );
      }
      return null;
    }
    const reqSeq = ++updateCheckSeq;
    state.updates.checking = true;
    renderChrome();
    refreshActiveModal();
    try {
      const res = await checkUpdates(getInstalledEngineVersionString());
      if (reqSeq !== updateCheckSeq) return res;
      if (res) {
        state.updates.result = res;
        if (!silent) {
          const pending = getPendingUpdateSummary();
          if (pending.hasAny) {
            showToast(pending.summaryText, 'info');
          } else if (res.engine.error || res.launcher.error) {
            showToast(
              res.engine.error ||
                res.launcher.error ||
                L('Update check failed', '检查更新失败', 'Update-Prüfung fehlgeschlagen', 'ตรวจสอบอัปเดตล้มเหลว', 'Kiểm tra cập nhật thất bại'),
              'warning'
            );
          } else if (res.engine.currentVersion) {
            showToast(
              L('You are on the latest version ✓', '当前已是最新版本 ✓', 'Du nutzt bereits die neueste Version ✓', 'คุณใช้เวอร์ชันล่าสุดอยู่แล้ว ✓', 'Bạn đang dùng phiên bản mới nhất ✓'),
              'success'
            );
          } else if (res.engine.latestTag) {
            showToast(
              L(
                `Official signed ${res.engine.latestTag} ready to download`,
                `已获取官方签名版本 ${res.engine.latestTag}`,
                `Offiziell signierte ${res.engine.latestTag} zum Download bereit`,
                `เวอร์ชันทางการ ${res.engine.latestTag} พร้อมดาวน์โหลด`,
                `Bản chính thức ${res.engine.latestTag} sẵn sàng tải về`
              ),
              'info'
            );
          }
        }
      }
      return res;
    } catch (err) {
      if (reqSeq === updateCheckSeq && !silent) showToast(String(err), 'warning');
      return null;
    } finally {
      if (reqSeq === updateCheckSeq) {
        state.updates.checking = false;
        renderChrome();
        refreshActiveModal();
      }
    }
  }

  async function applyDownloadedEngineInstaller(path: string): Promise<void> {
    if (state.updates.downloading || state.updates.installing) return;
    state.updates.installing = 'engine';
    renderChrome();
    refreshActiveModal();
    try {
      const outcome = await installEngineInstaller(path, state.engine.veraBin, state.engine.ra2Dir);
      if (outcome.mode === 'installed') {
        if (outcome.installedBin) {
          if (!await selectGameProgram(outcome.installedBin)) {
            showToast(playText('chooseGameExe'), 'warning');
            return;
          }
          void persistConfig();
        }
        await refreshEngineProbe(true);
        await refreshUpdates(true);
        showToast(
          L(
            'VERA20k engine installed & verified ✓',
            'VERA20k 引擎已自动安装并就绪 ✓',
            'VERA20k-Engine installiert & geprüft ✓',
            'ติดตั้งเอนจิน VERA20k สำเร็จ ✓',
            'Đã cài đặt VERA20k Engine thành công ✓'
          ),
          'success'
        );
      } else {
        showToast(
          L(
            'Opened verified VERA20k installer — complete setup to finish updating',
            '已启动官方校验安装包 — 请按向导完成安装',
            'Verifizierter VERA20k-Installer geöffnet — Setup abschließen',
            'เปิดตัวติดตั้ง VERA20k ที่ตรวจสอบแล้ว — ทำตามขั้นตอนให้เสร็จ',
            'Đã mở bộ cài VERA20k chính thức — hoàn tất cài đặt'
          ),
          'info'
        );
      }
    } finally {
      state.updates.installing = null;
      renderChrome();
      refreshActiveModal();
    }
  }

  async function applyDownloadedLauncherInstaller(path: string): Promise<void> {
    if (state.updates.downloading || state.updates.installing) return;
    state.updates.installing = 'launcher';
    renderChrome();
    refreshActiveModal();
    try {
      const outcome = await installLauncherInstaller(path);
      if (outcome.mode === 'restarting') {
        showToast(
          L(
            'Applying launcher update & restarting…',
            '正在应用启动器更新并自动重启…',
            'Launcher-Update wird installiert & neu gestartet…',
            'กำลังติดตั้งอัปเดตลอนเชอร์และรีสตาร์ท…',
            'Đang áp dụng bản cập nhật & khởi động lại Launcher…'
          ),
          'success'
        );
      } else if (outcome.mode === 'installed') {
        showToast(
          L(
            'Launcher updated — restart the launcher to use the new version ✓',
            '启动器已更新完成 — 请重启启动器以使用新版本 ✓',
            'Launcher aktualisiert — zum Nutzen neu starten ✓',
            'อัปเดตลอนเชอร์แล้ว — เปิดโปรแกรมใหม่เพื่อใช้งาน ✓',
            'Đã cập nhật Launcher — khởi động lại để dùng bản mới ✓'
          ),
          'success'
        );
      } else {
        showToast(
          L(
            'Opened verified launcher package — complete installation and restart',
            '已打开校验通过的启动器安装包 — 安装后重启即可',
            'Verifiziertes Launcher-Paket geöffnet — installieren & neu starten',
            'เปิดแพ็กเกจลอนเชอร์แล้ว — ติดตั้งและเปิดใหม่อีกครั้ง',
            'Đã mở gói cài đặt Launcher — cài đặt rồi khởi động lại'
          ),
          'info'
        );
      }
    } finally {
      state.updates.installing = null;
      refreshActiveModal();
    }
  }

  async function startEngineInstallerDownload(): Promise<void> {
    if (!isTauriRuntime() || state.updates.downloading || state.updates.installing) return;
    state.updates.downloading = true;
    state.updates.downloadTarget = 'engine';
    state.updates.downloadError = null;
    state.updates.downloadProgress = {
      target: 'engine',
      downloadedBytes: 0,
      totalBytes: state.updates.result?.engine.installerSize ?? 0,
      percent: 0,
      filename: state.updates.result?.engine.installerName ?? 'VERA20k',
      phase: 'downloading',
    };
    refreshActiveModal();
    renderChrome();
    let downloadedPath: string | null = null;
    try {
      const res = await downloadEngineInstaller();
      state.updates.downloadedInstaller = res;
      downloadedPath = res.path;
    } catch (err) {
      state.updates.downloadError = String(err);
      showToast(String(err), 'warning');
    } finally {
      state.updates.downloading = false;
      state.updates.downloadTarget = null;
      state.updates.downloadProgress = null;
      renderChrome();
      refreshActiveModal();
    }
    if (downloadedPath) {
      try {
        await applyDownloadedEngineInstaller(downloadedPath);
      } catch (err) {
        showToast(String(err), 'warning');
      }
      refreshActiveModal();
    }
  }

  async function startLauncherInstallerDownload(): Promise<void> {
    if (!isTauriRuntime() || state.updates.downloading || state.updates.installing) return;
    state.updates.downloading = true;
    state.updates.downloadTarget = 'launcher';
    state.updates.launcherDownloadError = null;
    state.updates.downloadProgress = {
      target: 'launcher',
      downloadedBytes: 0,
      totalBytes: state.updates.result?.launcher.installerSize ?? 0,
      percent: 0,
      filename: state.updates.result?.launcher.assetName ?? 'VERA20k-Launcher',
      phase: 'downloading',
    };
    refreshActiveModal();
    let downloadedPath: string | null = null;
    try {
      const res = await downloadLauncherInstaller();
      state.updates.downloadedLauncherInstaller = res;
      downloadedPath = res.path;
    } catch (err) {
      state.updates.launcherDownloadError = String(err);
      showToast(String(err), 'warning');
    } finally {
      state.updates.downloading = false;
      state.updates.downloadTarget = null;
      state.updates.downloadProgress = null;
      refreshActiveModal();
    }
    if (downloadedPath) {
      try {
        await applyDownloadedLauncherInstaller(downloadedPath);
      } catch (err) {
        showToast(String(err), 'warning');
      }
      refreshActiveModal();
    }
  }

  function openUpdatesCenter(): void {
    const session = createModalSession();
    openUpdateModal({
      get lang() {
        return state.lang;
      },
      isTauri: isTauriRuntime(),
      updates: state.updates,
      get autoCheckUpdates() {
        return state.engine.autoCheckUpdates;
      },
      get skippedEngineVersion() {
        return state.engine.skippedEngineVersion;
      },
      get skippedLauncherVersion() {
        return state.engine.skippedLauncherVersion;
      },
      openModal: session.open,
      isModalActive: session.isActive,
      closeModal,
      onCheckNow: async () => {
        await refreshUpdates(false);
      },
      onDownloadEngine: async () => {
        await startEngineInstallerDownload();
      },
      onDownloadLauncher: async () => {
        await startLauncherInstallerDownload();
      },
      onCancelDownload: async () => {
        await cancelEngineDownload().catch(() => {});
      },
      onOpenInstaller: async (path: string) => {
        try {
          await applyDownloadedEngineInstaller(path);
        } catch (err) {
          try {
            await openDownloadedInstaller(path);
          } catch (fallbackErr) {
            showToast(String(fallbackErr || err), 'warning');
          }
        }
      },
      onOpenLauncherInstaller: async (path: string) => {
        try {
          await applyDownloadedLauncherInstaller(path);
        } catch (err) {
          showToast(String(err), 'warning');
        }
      },
      onRevealInstaller: async (path: string) => {
        try {
          await openInFileManager(path, false);
        } catch (err) {
          showToast(String(err), 'warning');
        }
      },
      onOpenExternalUrl: async (url: string) => {
        try {
          await openExternalUrl(url);
        } catch (err) {
          showToast(String(err), 'warning');
        }
      },
      onToggleAutoCheck: (enabled: boolean) => {
        state.engine.autoCheckUpdates = enabled;
        void persistConfig();
      },
      onSkipEngineVersion: (version: string | null) => {
        state.engine.skippedEngineVersion = version;
        void persistConfig();
        renderChrome();
      },
      onSkipLauncherVersion: (version: string | null) => {
        state.engine.skippedLauncherVersion = version;
        void persistConfig();
        renderChrome();
      },
    });
  }

  return {
    getInstalledEngineVersionString,
    getPendingUpdateSummary,
    refreshUpdates,
    applyDownloadedEngineInstaller,
    applyDownloadedLauncherInstaller,
    startEngineInstallerDownload,
    startLauncherInstallerDownload,
    openUpdatesCenter,
  };
}
