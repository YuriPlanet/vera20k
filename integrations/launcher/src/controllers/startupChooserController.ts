import {
  cancelEngineDownload,
  configureDiscordRpc,
  detectInstall,
  enterFullLauncher,
  fetchLobbyStatus,
  getClassicMenuPreview,
  getDiscordRpcStatus,
  isTauriRuntime,
  launchVeraDirect,
  loadConfig,
  openExternalUrl,
  pickRa2FolderDialog,
  pickVeraBinaryDialog,
  queryVeraVersion,
  type EngineExitEvent,
  type InstallerDownloadProgress,
} from '../backend/tauriBridge';
import type { EarthController } from '../earth/spinningEarth';
import type { MenuMusicController } from '../features/menuMusic';
import { playText } from '../features/playText';
import type { SettingsTab } from '../features/settingsModal';
import {
  chooserText,
  patchClassicMenuPreviewDom,
  renderStartupChooser,
  updateChooserDownloadProgressDom,
} from '../features/startupChooser';
import { applyManualInstallDetection, programSelection, selectGameProgram } from '../state/gameProgram';
import { persistConfig } from '../state/persistence';
import { L, isLiveOnline, state } from '../state/store';
import { showToast, syncLauncherViewport } from '../ui/dom';
import type { PendingUpdateSummary } from '../views/chrome';

export interface StartupChooserControllerDeps {
  renderAll: () => void;
  setTopSection: (section: string, preferredSub?: string) => void;
  closeLangMenu: () => void;
  toggleLangMenu: (anchor: HTMLElement) => void;
  openAccountModal: (tab?: SettingsTab) => void;
  openUpdatesCenter: () => void;
  startEngineInstallerDownload: () => Promise<void>;
  refreshUpdates: (silent?: boolean) => Promise<unknown>;
  getPendingUpdateSummary: () => PendingUpdateSummary;
  getInstalledEngineVersionString: () => string | null;
  refreshEngineProbe: (silent?: boolean) => Promise<void>;
  refreshLocalCatalogs: () => Promise<void>;
  applyLobbyStatus: (status: NonNullable<Awaited<ReturnType<typeof fetchLobbyStatus>>>) => void;
  refreshRejoinOffer: () => Promise<boolean>;
  refreshOnlinePublicData: () => Promise<void>;
  syncDiscordPresence: (force?: boolean) => void;
  syncMenuMusicState: (fromUserGesture?: boolean) => void;
  menuMusicController: MenuMusicController;
  ensureEarthInitialized: () => EarthController | null;
  syncEarthBackdropState: () => void;
  hideFileDropOverlay: () => void;
  startTelemetryPoll: () => void;
}

export function createStartupChooserController(deps: StartupChooserControllerDeps) {
  let open = false;
  let installKnown = false;
  let launchingClassic = false;
  let launchError: string | null = null;
  let fullLauncherStarted = false;
  let probedFullVeraBin: string | null = null;
  let bootUrlView: string | null = null;
  let pickerBusy = false;
  let revalidateInFlight: Promise<void> | null = null;
  let revalidateQueued = false;
  let classicPreviewDir: string | null = null;
  let classicPreviewUrl: string | null = null;
  let classicPreviewResolvedDir: string | null = null;
  let classicPreviewInFlightDir: string | null = null;
  let classicPreviewPromise: Promise<void> | null = null;
  let classicPreviewReqId = 0;

  function getEl(): HTMLElement | null {
    return document.getElementById('startup-chooser');
  }

  function clearClassicPreviewState(): void {
    classicPreviewDir = null;
    classicPreviewUrl = null;
    classicPreviewResolvedDir = null;
    classicPreviewInFlightDir = null;
    classicPreviewPromise = null;
    classicPreviewReqId += 1;
  }

  function releaseChooserDom(): void {
    clearClassicPreviewState();
    const el = getEl();
    if (el) {
      el.classList.add('hidden');
      el.innerHTML = '';
    }
  }

  function reset(): void {
    open = false;
    installKnown = false;
    launchingClassic = false;
    launchError = null;
    fullLauncherStarted = false;
    probedFullVeraBin = null;
    bootUrlView = null;
    pickerBusy = false;
    revalidateInFlight = null;
    revalidateQueued = false;
    document.body.classList.remove('chooser-mode');
    releaseChooserDom();
    deps.menuMusicController.setPaused('chooser', false);
  }

  async function refreshClassicMenuPreview(): Promise<void> {
    const dir =
      state.engine.veraBin && state.engine.ra2Dir && state.engine.ra2Valid
        ? state.engine.ra2Dir.trim()
        : '';
    if (!dir || !isTauriRuntime()) {
      const hadPreview = classicPreviewUrl !== null;
      clearClassicPreviewState();
      if (hadPreview && open) {
        const el = getEl();
        if (el) patchClassicMenuPreviewDom(el, null);
      }
      return;
    }
    if (classicPreviewResolvedDir === dir) {
      return;
    }
    if (classicPreviewInFlightDir === dir && classicPreviewPromise) {
      await classicPreviewPromise;
      return;
    }
    if (classicPreviewDir !== dir && classicPreviewUrl !== null) {
      classicPreviewUrl = null;
      if (open) {
        const el = getEl();
        if (el) patchClassicMenuPreviewDom(el, null);
      }
    }
    classicPreviewDir = dir;
    classicPreviewResolvedDir = null;
    classicPreviewInFlightDir = dir;
    const reqId = ++classicPreviewReqId;
    const task = (async () => {
      const url = await getClassicMenuPreview(dir).catch(() => null);
      if (reqId !== classicPreviewReqId) return;
      classicPreviewUrl = url;
      classicPreviewResolvedDir = dir;
      classicPreviewInFlightDir = null;
      classicPreviewPromise = null;
      if (open) {
        const el = getEl();
        if (el) patchClassicMenuPreviewDom(el, url);
      }
    })();
    classicPreviewPromise = task;
    await task;
  }

  async function preloadClassicMenuPreview(timeoutMs = 180): Promise<void> {
    if (!state.engine.veraBin || !state.engine.ra2Dir || !state.engine.ra2Valid) {
      return;
    }
    const task = refreshClassicMenuPreview();
    if (timeoutMs <= 0) {
      await task;
      return;
    }
    let timerId: number | null = null;
    try {
      await Promise.race([
        task,
        new Promise<void>((resolve) => {
          timerId = window.setTimeout(resolve, timeoutMs);
        }),
      ]);
    } finally {
      if (timerId !== null) {
        window.clearTimeout(timerId);
      }
    }
  }

  function setBootUrlView(view: string | null): void {
    bootUrlView = view;
  }

  function setInstallKnown(known: boolean): void {
    installKnown = known;
  }

  function isOpen(): boolean {
    return open;
  }

  async function ensureEngineVersionKnown(): Promise<void> {
    if (!isTauriRuntime()) return;
    const bin = state.engine.veraBin;
    if (!bin || state.engine.versionStr || state.engine.liveProbeJson?.version) return;
    const report = await queryVeraVersion(bin).catch(() => null);
    if (report?.version?.trim() && state.engine.veraBin === bin && !state.engine.versionStr) {
      state.engine.versionStr = report.version.trim();
      renderIfOpen();
    }
  }

  async function hydrateProfileModIfNewlyFound(hadBinBefore: boolean): Promise<void> {
    if (hadBinBefore || !state.engine.veraBin || state.user.originalGame || state.user.activeMod) {
      return;
    }
    const freshCfg = await loadConfig().catch(() => null);
    if (!freshCfg || !state.engine.veraBin) return;
    if (!state.user.originalGame && !state.user.activeMod && freshCfg.activeMod) {
      state.user.activeMod = freshCfg.activeMod;
      renderIfOpen();
    }
  }

  async function runRevalidateOnce(): Promise<void> {
    const hadBinBefore = Boolean(state.engine.veraBin);
    const { veraBin, ra2Dir } = state.engine;
    const selection = programSelection();
    const det = await detectInstall(veraBin, ra2Dir).catch(() => null);
    if (!det || selection !== programSelection() || ra2Dir !== state.engine.ra2Dir) return;
    let changed = false;
    if (det.veraBin && det.veraBin !== state.engine.veraBin) {
      if (await selectGameProgram(det.veraBin, () => ra2Dir === state.engine.ra2Dir)) {
        changed = true;
      }
    }
    if (det.ra2Dir && det.ra2Dir !== state.engine.ra2Dir && (!state.engine.ra2Dir || !state.engine.ra2Valid)) {
      state.engine.ra2Dir = det.ra2Dir;
      changed = true;
    }
    applyManualInstallDetection(det);
    if (changed) {
      await persistConfig();
      await hydrateProfileModIfNewlyFound(hadBinBefore);
    }
    await ensureEngineVersionKnown();
    void refreshClassicMenuPreview();
    renderIfOpen();
  }

  async function revalidateInstall(): Promise<void> {
    if (!isTauriRuntime()) return;
    if (revalidateInFlight) {
      revalidateQueued = true;
      await revalidateInFlight;
      return;
    }
    revalidateInFlight = (async () => {
      try {
        do {
          revalidateQueued = false;
          await runRevalidateOnce();
        } while (revalidateQueued);
      } finally {
        revalidateInFlight = null;
      }
    })();
    await revalidateInFlight;
  }

  async function locateEngine(): Promise<void> {
    if (pickerBusy) return;
    pickerBusy = true;
    try {
      const hadBinBefore = Boolean(state.engine.veraBin);
      const picked = await pickVeraBinaryDialog();
      if (!picked) return;
      launchError = null;
      const accepted = await selectGameProgram(picked);
      if (accepted === false) {
        const msg = playText('chooseGameExe');
        launchError = msg;
        showToast(msg, 'warning');
        renderIfOpen();
        return;
      }
      if (!accepted) {
        renderIfOpen();
        return;
      }
      await persistConfig();
      await hydrateProfileModIfNewlyFound(hadBinBefore);
      await revalidateInstall();
      if (state.engine.autoCheckUpdates) {
        void deps.refreshUpdates(true);
      }
      renderIfOpen();
    } finally {
      pickerBusy = false;
    }
  }

  async function pickRa2Folder(): Promise<void> {
    if (pickerBusy) return;
    pickerBusy = true;
    try {
      const picked = await pickRa2FolderDialog();
      if (!picked) return;
      launchError = null;
      state.engine.ra2Dir = picked;
      state.engine.ra2Valid = false;
      state.engine.retailArchives = [];
      state.hdPreviewFailed.clear();
      await persistConfig();
      await revalidateInstall();
      if (!state.engine.ra2Valid) {
        const msg = chooserText(state.lang, 'invalidRa2Folder');
        launchError = msg;
        showToast(msg, 'warning');
      }
      renderIfOpen();
    } finally {
      pickerBusy = false;
    }
  }

  async function installEngine(): Promise<void> {
    if (state.updates.downloading || state.updates.installing) return;
    const hadBinBefore = Boolean(state.engine.veraBin);
    launchError = null;
    await deps.startEngineInstallerDownload();
    await hydrateProfileModIfNewlyFound(hadBinBefore);
    await revalidateInstall();
    renderIfOpen();
  }

  async function launchClassic(): Promise<void> {
    if (
      !installKnown ||
      launchingClassic ||
      pickerBusy ||
      state.updates.downloading ||
      state.updates.installing
    ) {
      return;
    }
    launchError = null;

    if (!state.engine.veraBin) {
      if (isTauriRuntime() && state.updates.result?.engine.latestTag) {
        await installEngine();
      } else if (isTauriRuntime()) {
        await locateEngine();
      } else {
        showToast(
          L(
            'Launching Original RA2 UI requires the native desktop app.',
            '启动原版红警界面需要运行桌面客户端。',
            'Das Starten der Original-RA2-Oberfläche erfordert die Desktop-App.',
            'การเปิดหน้าตา RA2 ต้นฉบับต้องใช้แอปเดสก์ท็อป',
            'Khởi chạy giao diện RA2 gốc yêu cầu ứng dụng máy tính.'
          ),
          'info'
        );
      }
      return;
    }

    if (!state.engine.ra2Dir || !state.engine.ra2Valid) {
      if (isTauriRuntime()) {
        await pickRa2Folder();
      }
      return;
    }

    if (!isTauriRuntime()) {
      showToast(
        L(
          'Launching Original RA2 UI requires the native desktop app.',
          '启动原版红警界面需要运行桌面客户端。',
          'Das Starten der Original-RA2-Oberfläche erfordert die Desktop-App.',
          'การเปิดหน้าตา RA2 ต้นฉบับต้องใช้แอปเดสก์ท็อป',
          'Khởi chạy giao diện RA2 gốc yêu cầu ứng dụng máy tính.'
        ),
        'info'
      );
      return;
    }

    launchingClassic = true;
    renderIfOpen();
    try {
      state.engine.lastLaunchMeta = null;
      await launchVeraDirect(
        state.engine.veraBin,
        state.engine.ra2Dir,
        state.user.activeMod,
        { exitLauncher: true }
      );
    } catch (err) {
      launchingClassic = false;
      launchError = String(err);
      renderIfOpen();
      showToast(String(err), 'warning');
    }
  }

  async function finishFullLauncherBoot(skipRejoinCheck = false): Promise<void> {
    if (!isTauriRuntime()) return;
    if (fullLauncherStarted) {
      // If boot() finished detecting veraBin after an early transition, hydrate probe & catalogs now.
      if (state.engine.veraBin && probedFullVeraBin !== state.engine.veraBin) {
        probedFullVeraBin = state.engine.veraBin;
        await Promise.all([deps.refreshEngineProbe(true), deps.refreshLocalCatalogs()]);
      }
      return;
    }
    fullLauncherStarted = true;
    probedFullVeraBin = state.engine.veraBin;

    if (isLiveOnline()) {
      state.qm.pool = null;
      const existingLobbyStatus = await fetchLobbyStatus(state.online.lobbyUrl).catch(() => null);
      if (existingLobbyStatus) deps.applyLobbyStatus(existingLobbyStatus);
      if (!skipRejoinCheck && (await deps.refreshRejoinOffer())) {
        if (!bootUrlView) deps.setTopSection('multiplayer', 'lobbies');
        deps.renderAll();
      }
    }

    await Promise.all([
      state.engine.veraBin ? deps.refreshEngineProbe(true) : Promise.resolve(),
      deps.refreshLocalCatalogs(),
      isLiveOnline() ? deps.refreshOnlinePublicData() : Promise.resolve(),
    ]);

    if (state.engine.discordRpcEnabled) {
      void configureDiscordRpc(true, state.engine.discordAppId)
        .then((st) => {
          if (st) state.discord.status = st;
          deps.syncDiscordPresence(true);
        })
        .catch(() => {});
    } else {
      void getDiscordRpcStatus()
        .then((st) => {
          if (st) state.discord.status = st;
        })
        .catch(() => {});
    }

    const needsVersionAwareUpdateCheck =
      !state.updates.result ||
      (!state.updates.result.engine.currentVersion && Boolean(deps.getInstalledEngineVersionString()));
    if (state.engine.autoCheckUpdates && needsVersionAwareUpdateCheck && !state.updates.checking) {
      void deps.refreshUpdates(true);
    }

    deps.startTelemetryPoll();
  }

  async function enterFullLauncherFromChooser(
    afterEnter?: () => void,
    opts?: { force?: boolean }
  ): Promise<void> {
    if (!open) {
      afterEnter?.();
      return;
    }
    if (!opts?.force && (!installKnown || launchingClassic)) {
      return;
    }
    deps.closeLangMenu();
    open = false;
    launchingClassic = false;
    launchError = null;
    document.body.classList.remove('chooser-mode');
    releaseChooserDom();
    await enterFullLauncher().catch(() => {});
    syncLauncherViewport();
    deps.ensureEarthInitialized();
    deps.syncEarthBackdropState();
    deps.menuMusicController.setPaused('chooser', false);
    deps.syncMenuMusicState(true);
    deps.renderAll();
    afterEnter?.();
    void finishFullLauncherBoot();
  }

  function openForBoot(): void {
    open = true;
    installKnown = false;
    launchingClassic = false;
    launchError = null;
    fullLauncherStarted = false;
    probedFullVeraBin = null;
    document.body.classList.add('chooser-mode');
    deps.menuMusicController.setPaused('chooser', true);
    renderIfOpen();
  }

  async function bypassBeforeReveal(): Promise<void> {
    open = false;
    document.body.classList.remove('chooser-mode');
    releaseChooserDom();
    deps.menuMusicController.setPaused('chooser', false);
    if (isTauriRuntime()) {
      await enterFullLauncher().catch(() => {});
    }
    deps.ensureEarthInitialized();
    deps.syncEarthBackdropState();
  }

  function renderIfOpen(): void {
    if (!open) return;
    const el = getEl();
    if (!el) return;
    el.classList.remove('hidden');
    const pending = deps.getPendingUpdateSummary();
    renderStartupChooser(
      el,
      {
        lang: state.lang,
        installKnown,
        veraBin: state.engine.veraBin,
        ra2Dir: state.engine.ra2Dir,
        ra2Valid: state.engine.ra2Valid,
        engineVersion: deps.getInstalledEngineVersionString(),
        activeMod: state.user.activeMod,
        latestEngineTag: state.updates.result?.engine.latestTag ?? null,
        hasEngineUpdate: pending.hasEngine,
        hasLauncherUpdate: pending.hasLauncher,
        updateBadgeLabel: pending.badgeLabel,
        downloadingEngine: state.updates.downloading && state.updates.downloadTarget === 'engine',
        installingEngine: state.updates.installing === 'engine',
        downloadProgress: state.updates.downloadProgress,
        downloadError: state.updates.downloadError,
        launchingClassic,
        launchError,
        classicMenuPreviewUrl: classicPreviewUrl,
      },
      {
        onEnterLauncher: () => {
          void enterFullLauncherFromChooser();
        },
        onLaunchClassic: () => {
          void launchClassic();
        },
        onInstallEngine: () => {
          void installEngine();
        },
        onOpenWebsite: () => {
          void openExternalUrl('https://vera20k.org').catch((err) => showToast(String(err), 'warning'));
        },
        onRecheckInstall: () => {
          void revalidateInstall();
        },
        onCancelDownload: () => {
          void cancelEngineDownload().catch(() => {});
        },
        onLocateEngine: () => {
          void locateEngine();
        },
        onPickRa2Folder: () => {
          void pickRa2Folder();
        },
        onOpenSettings: () => {
          void enterFullLauncherFromChooser(() => {
            deps.openAccountModal('install');
          });
        },
        onOpenUpdate: () => {
          const summary = deps.getPendingUpdateSummary();
          if (summary.hasEngine && !summary.hasLauncher) {
            void installEngine();
          } else {
            void enterFullLauncherFromChooser(() => {
              deps.openUpdatesCenter();
            });
          }
        },
        onToggleLangMenu: (anchor) => {
          deps.toggleLangMenu(anchor);
        },
      }
    );
  }

  function handleEngineExited(exitEvent: EngineExitEvent): boolean {
    if (!open || !launchingClassic) return false;
    launchingClassic = false;
    if (exitEvent.result === 'failed') {
      const lastLine = exitEvent.logTail
        ?.split('\n')
        .map((l) => l.trim())
        .filter(Boolean)
        .pop();
      launchError =
        lastLine || chooserText(state.lang, 'launchExitedCode', { code: String(exitEvent.exitCode) });
    }
    state.engine.running = null;
    renderIfOpen();
    return true;
  }

  function handleDownloadProgress(progress: InstallerDownloadProgress): void {
    if (open) {
      updateChooserDownloadProgressDom(progress, state.lang);
    }
  }

  function handleWindowFocus(): void {
    if (
      open &&
      installKnown &&
      !pickerBusy &&
      !state.updates.downloading &&
      !state.updates.installing &&
      (!state.engine.veraBin || !state.engine.ra2Valid)
    ) {
      void revalidateInstall();
    }
  }

  function handleKeydown(e: KeyboardEvent, inInput: boolean): boolean {
    if (!open) return false;
    const modalRoot = document.getElementById('modal-root');
    if (modalRoot && !modalRoot.classList.contains('hidden')) {
      return false;
    }
    if (e.key === 'Escape') {
      deps.hideFileDropOverlay();
      deps.closeLangMenu();
      return true;
    }
    if (document.getElementById('lang-menu-popover')) {
      return true;
    }
    if (inInput || e.metaKey || e.ctrlKey || e.altKey) return true;
    if (!installKnown || launchingClassic || !state.engine.veraBin) return true;
    if (e.key === '1') {
      e.preventDefault();
      void enterFullLauncherFromChooser();
    } else if (e.key === '2') {
      if (state.updates.downloading || state.updates.installing || pickerBusy) return true;
      e.preventDefault();
      void launchClassic();
    } else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
      const left = document.getElementById('sc-enter-launcher-btn');
      const right = document.getElementById('sc-launch-classic-btn');
      if (left && right) {
        e.preventDefault();
        (document.activeElement === left ? right : left).focus();
      }
    }
    return true;
  }

  return {
    isOpen,
    reset,
    setBootUrlView,
    setInstallKnown,
    ensureEngineVersionKnown,
    preloadClassicMenuPreview,
    openForBoot,
    bypassBeforeReveal,
    renderIfOpen,
    revalidateInstall,
    enterFullLauncherFromChooser,
    finishFullLauncherBoot,
    launchClassic,
    handleEngineExited,
    handleDownloadProgress,
    handleWindowFocus,
    handleKeydown,
  };
}

export type StartupChooserController = ReturnType<typeof createStartupChooserController>;
