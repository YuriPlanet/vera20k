import {
  detectInstall,
  importMapFiles,
  isTauriRuntime,
  revealMainWindow,
  type NativeDragDropEvent,
} from '../backend/tauriBridge';
import type { EarthController } from '../earth/spinningEarth';
import {
  buildDropOverlayModel,
  classifyDroppedPaths,
  extractHtml5DragNames,
  isExternalFileDrag,
} from '../features/mapLibraryTools';
import type { MenuMusicController } from '../features/menuMusic';
import { persistConfig } from '../state/persistence';
import { L, state } from '../state/store';
import { normalizePathForCompare, showToast } from '../ui/dom';
import { setSkirmishMapPath } from '../ui/rosterAndLobbyFormat';

export const APP_REVEAL_INSTALL_WAIT_MS = 800;
export const APP_REVEAL_FAILSAFE_MS = 10_000;
const APP_REVEAL_MEDIA_WAIT_MS = 1500;
const APP_REVEAL_PICTURE_WAIT_MS = 400;
const APP_REVEAL_WINDOW_WAIT_MS = 500;
const APP_REVEAL_FADE_MS = 220;

export type AppRevealState = 'booting' | 'revealing' | 'revealed';

export interface FileDropAndStartupDeps {
  renderAll: () => void;
  refreshEngineProbe: (silent?: boolean) => Promise<void>;
  refreshLocalCatalogs: () => Promise<void>;
  triggerRealReplayLaunch: (replayPath: string) => Promise<void>;
  beforeMapOrReplayDrop?: () => Promise<void>;
  getEarthCtrl: () => EarthController | null;
  menuMusicController: MenuMusicController;
}

export function createFileDropAndStartupController(deps: FileDropAndStartupDeps) {
  const {
    renderAll,
    refreshEngineProbe,
    refreshLocalCatalogs,
    triggerRealReplayLaunch,
    beforeMapOrReplayDrop,
    getEarthCtrl,
    menuMusicController,
  } = deps;

  let fileDropOverlayVisible = false;
  let fileDropPreviewPaths: string[] | null = null;
  let html5DragDepth = 0;
  let nativeDragActive = false;
  let appRevealState: AppRevealState = 'booting';

  function renderFileDropOverlay(): void {
    const overlay = document.getElementById('file-drop-overlay');
    if (!overlay) return;
    if (!fileDropOverlayVisible) {
      overlay.classList.add('hidden');
      overlay.setAttribute('aria-hidden', 'true');
      return;
    }
    const model = buildDropOverlayModel(fileDropPreviewPaths, state.lang);
    overlay.dataset.dropTone = model.tone;
    const badgeEl = document.getElementById('file-drop-badge');
    const titleEl = document.getElementById('file-drop-title');
    const subEl = document.getElementById('file-drop-subtitle');
    const detailEl = document.getElementById('file-drop-detail');
    if (badgeEl) badgeEl.textContent = model.badge;
    if (titleEl) titleEl.textContent = model.title;
    if (subEl) subEl.textContent = model.subtitle;
    if (detailEl) {
      if (model.detail) {
        detailEl.textContent = model.detail;
        detailEl.classList.remove('hidden');
      } else {
        detailEl.textContent = '';
        detailEl.classList.add('hidden');
      }
    }
    const mapChip = overlay.querySelector<HTMLElement>('[data-drop-chip="maps"]');
    const replayChip = overlay.querySelector<HTMLElement>('[data-drop-chip="replay"]');
    const folderChip = overlay.querySelector<HTMLElement>('[data-drop-chip="folder"]');
    mapChip?.classList.toggle('is-active', model.highlightMaps);
    replayChip?.classList.toggle('is-active', model.highlightReplay);
    if (folderChip) {
      folderChip.textContent = L('RA2 / YR Folder', 'RA2 / YR 目录', 'RA2 / YR-Ordner', 'โฟลเดอร์ RA2 / YR', 'Thư mục RA2 / YR');
      folderChip.classList.toggle('is-active', model.highlightFolder);
    }
    overlay.classList.remove('hidden');
    overlay.setAttribute('aria-hidden', 'false');
  }

  function showFileDropOverlay(paths?: readonly string[] | null): void {
    fileDropOverlayVisible = true;
    if (paths !== undefined) {
      if (paths && paths.length > 0) {
        fileDropPreviewPaths = [...paths];
      } else if (!nativeDragActive) {
        fileDropPreviewPaths = null;
      }
    }
    renderFileDropOverlay();
  }

  function hideFileDropOverlay(): void {
    html5DragDepth = 0;
    nativeDragActive = false;
    fileDropOverlayVisible = false;
    fileDropPreviewPaths = null;
    renderFileDropOverlay();
  }

  function syncOverlayOnRender(): void {
    if (!nativeDragActive && html5DragDepth > 1) {
      html5DragDepth = 1;
    }
    if (fileDropOverlayVisible) {
      renderFileDropOverlay();
    }
  }

  async function importDroppedOrPickedMaps(paths: string[]): Promise<void> {
    if (!paths.length) return;
    if (!isTauriRuntime()) {
      showToast(
        L(
          'Importing maps requires the native Tauri desktop app',
          '导入地图需要运行桌面客户端',
          'Zum Importieren von Karten ist die Desktop-App erforderlich',
          'การนำเข้าแผนที่ต้องใช้แอปเดสก์ท็อป',
          'Nhập bản đồ yêu cầu ứng dụng máy tính'
        ),
        'info'
      );
      return;
    }
    try {
      const imported = await importMapFiles(state.engine.veraBin, paths);
      await refreshLocalCatalogs();
      if (imported.length > 0) {
        setSkirmishMapPath(imported[0].path);
      }
      showToast(
        L(
          `Imported ${imported.length} map${imported.length === 1 ? '' : 's'} into VERA20k Maps`,
          `已导入 ${imported.length} 张地图到 VERA20k Maps 目录`,
          `${imported.length} ${imported.length === 1 ? 'Karte' : 'Karten'} in VERA20k-Karten importiert`,
          `นำเข้า ${imported.length} แผนที่ไปยังโฟลเดอร์ VERA20k Maps แล้ว`,
          `Đã nhập ${imported.length} bản đồ vào thư mục VERA20k Maps`
        ),
        'success'
      );
      renderAll();
    } catch (err) {
      showToast(String(err), 'warning');
    }
  }

  async function handleNativeFileDrop(paths: string[]): Promise<void> {
    if (!paths.length) return;
    const summary = classifyDroppedPaths(paths);
    if (summary.maps.length > 0 || summary.replays.length > 0) {
      if (beforeMapOrReplayDrop) {
        await beforeMapOrReplayDrop();
      }
      if (summary.maps.length > 0) {
        await importDroppedOrPickedMaps(summary.maps);
      }
      if (summary.replays.length > 0) {
        await triggerRealReplayLaunch(summary.replays[0]);
      }
      return;
    }
    for (const dropped of summary.other) {
      const det = await detectInstall(state.engine.veraBin, dropped).catch(() => null);
      const matchedDropped =
        Boolean(det?.ra2Valid && det.ra2Dir) &&
        normalizePathForCompare(det?.ra2Dir) === normalizePathForCompare(dropped);
      if (det && matchedDropped && det.ra2Dir) {
        state.engine.ra2Dir = det.ra2Dir;
        state.engine.ra2Valid = true;
        state.engine.retailArchives = det.retailArchives ?? [];
        state.hdPreviewFailed.clear();
        await persistConfig();
        renderAll();
        showToast(
          L(
            'Detected and saved retail RA2/YR folder ✓',
            '已识别并保存原版《尤里的复仇》目录 ✓',
            'Original-RA2/YR-Ordner erkannt & gespeichert ✓',
            'ตรวจพบและบันทึกโฟลเดอร์ RA2/YR แท้แล้ว ✓',
            'Đã nhận diện và lưu thư mục RA2/YR gốc ✓'
          ),
          'success'
        );
        void refreshEngineProbe(true);
        void refreshLocalCatalogs();
        return;
      }
    }
    showToast(
      L(
        'Dropped item is not a .map/.mpr/.yrm map, .vrep/.json/.json.gz replay, or valid retail RA2/YR folder',
        '拖入的文件不是有效的地图 (.map/.mpr/.yrm)、录像 (.vrep/.json/.json.gz) 或原版 RA2/YR 目录',
        'Abgelegtes Element ist weder eine .map/.mpr/.yrm-Karte, ein .vrep/.json/.json.gz-Replay noch ein gültiger RA2/YR-Ordner',
        'รายการที่วางไม่ใช่แผนที่ (.map/.mpr/.yrm) รีเพลย์ (.vrep/.json/.json.gz) หรือโฟลเดอร์ RA2/YR ที่ถูกต้อง',
        'Mục thả vào không phải bản đồ (.map/.mpr/.yrm), replay (.vrep/.json/.json.gz) hoặc thư mục RA2/YR hợp lệ'
      ),
      'info'
    );
  }

  function handleNativeDragDropEvent(ev: NativeDragDropEvent): void {
    if (ev.type === 'enter') {
      nativeDragActive = true;
      fileDropPreviewPaths = ev.paths.length > 0 ? [...ev.paths] : null;
      showFileDropOverlay();
    } else if (ev.type === 'over') {
      nativeDragActive = true;
      if (!fileDropOverlayVisible) showFileDropOverlay();
    } else if (ev.type === 'leave') {
      hideFileDropOverlay();
    } else if (ev.type === 'drop') {
      hideFileDropOverlay();
      if (ev.paths.length > 0) {
        void handleNativeFileDrop(ev.paths);
      }
    }
  }

  function wireWindowDragDropListeners(): void {
    window.addEventListener('dragenter', (e) => {
      if (!isExternalFileDrag(e.dataTransfer)) return;
      e.preventDefault();
      if (nativeDragActive) return;
      html5DragDepth += 1;
      const names = extractHtml5DragNames(e.dataTransfer);
      showFileDropOverlay(names.length > 0 ? names : null);
    });
    window.addEventListener('dragover', (e) => {
      if (!isExternalFileDrag(e.dataTransfer)) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
    });
    window.addEventListener('dragleave', (e) => {
      if (nativeDragActive) return;
      if (html5DragDepth > 0) {
        html5DragDepth -= 1;
      }
      const leftViewport =
        e.relatedTarget === null &&
        typeof e.clientX === 'number' &&
        typeof e.clientY === 'number' &&
        (e.clientX <= 0 || e.clientY <= 0 || e.clientX >= window.innerWidth || e.clientY >= window.innerHeight);
      if (fileDropOverlayVisible && (html5DragDepth <= 0 || leftViewport)) {
        hideFileDropOverlay();
      }
    });
    window.addEventListener('dragend', () => {
      if (!nativeDragActive && fileDropOverlayVisible) {
        hideFileDropOverlay();
      }
    });
    window.addEventListener('drop', (e) => {
      if (html5DragDepth <= 0 && !isExternalFileDrag(e.dataTransfer)) return;
      e.preventDefault();
      if (nativeDragActive) return;
      const names = extractHtml5DragNames(e.dataTransfer);
      hideFileDropOverlay();
      if (!isTauriRuntime() && names.length > 0) {
        const summary = classifyDroppedPaths(names);
        if (summary.replays.length > 0) {
          showToast(
            L(
              'Watching dropped replays requires the native Tauri desktop app',
              '拖放观战录像需要运行桌面客户端',
              'Zum Ansehen abgelegter Replays ist die Desktop-App erforderlich',
              'การเปิดดูรีเพลย์ที่ลากวางต้องใช้แอปเดสก์ท็อป',
              'Xem replay kéo thả yêu cầu ứng dụng máy tính'
            ),
            'info'
          );
        } else if (summary.maps.length > 0) {
          void importDroppedOrPickedMaps(summary.maps);
        } else {
          showToast(
            L(
              'Drop a .map/.mpr/.yrm map or .vrep/.json/.json.gz replay in the desktop app',
              '请在桌面客户端中拖入 .map/.mpr/.yrm 地图或 .vrep/.json/.json.gz 录像',
              'Lege eine .map/.mpr/.yrm-Karte oder ein .vrep/.json/.json.gz-Replay in der Desktop-App ab',
              'ลากไฟล์แผนที่ (.map/.mpr/.yrm) หรือรีเพลย์ (.vrep/.json/.json.gz) มาวางในแอปเดสก์ท็อป',
              'Kéo thả bản đồ (.map/.mpr/.yrm) hoặc replay (.vrep/.json/.json.gz) vào ứng dụng máy tính'
            ),
            'info'
          );
        }
      }
    });
  }

  function waitMs(ms: number): Promise<void> {
    return new Promise((resolve) => window.setTimeout(resolve, ms));
  }

  function afterFrames(count: number, maxMs: number): Promise<void> {
    return new Promise((resolve) => {
      let done = false;
      const finish = () => {
        if (done) return;
        done = true;
        resolve();
      };
      window.setTimeout(finish, maxMs);
      const step = (left: number) => {
        if (left <= 0) finish();
        else requestAnimationFrame(() => step(left - 1));
      };
      step(count);
    });
  }

  function decodeVisibleImages(): Promise<void> {
    const viewW = window.innerWidth;
    const viewH = window.innerHeight;
    const pending: Promise<void>[] = [];
    for (const img of Array.from(document.querySelectorAll('img'))) {
      if (!img.getAttribute('src') || typeof img.decode !== 'function') continue;
      const r = img.getBoundingClientRect();
      if (r.width <= 0 || r.height <= 0 || r.bottom <= 0 || r.right <= 0 || r.top >= viewH || r.left >= viewW) {
        continue;
      }
      pending.push(img.decode().catch(() => undefined));
    }
    return Promise.all(pending).then(() => undefined);
  }

  async function revealApp(): Promise<void> {
    if (appRevealState !== 'booting') return;
    appRevealState = 'revealing';
    performance.mark?.('vera:reveal');
    await Promise.race([revealMainWindow().catch(() => undefined), waitMs(APP_REVEAL_WINDOW_WAIT_MS)]);
    await afterFrames(2, 150);
    const root = document.documentElement;
    root.classList.add('app-revealing');
    root.classList.remove('app-booting');
    menuMusicController.setPaused('booting', false);
    window.setTimeout(() => {
      root.classList.remove('app-revealing');
      appRevealState = 'revealed';
    }, APP_REVEAL_FADE_MS + 80);
  }

  async function revealWhenReady(): Promise<void> {
    if (appRevealState !== 'booting') return;
    performance.mark?.('vera:ui-ready');
    try {
      const media = Promise.all([
        document.fonts?.ready,
        getEarthCtrl()?.whenFirstFrame(),
        Promise.race([decodeVisibleImages(), waitMs(APP_REVEAL_PICTURE_WAIT_MS)]),
      ]);
      await Promise.race([media.catch(() => undefined), waitMs(APP_REVEAL_MEDIA_WAIT_MS)]);
    } catch {
      // Showing the launcher matters more than waiting for its pictures.
    }
    await revealApp();
  }

  function getAppRevealState(): AppRevealState {
    return appRevealState;
  }

  function setAppRevealState(next: AppRevealState): void {
    appRevealState = next;
  }

  return {
    renderFileDropOverlay,
    showFileDropOverlay,
    hideFileDropOverlay,
    syncOverlayOnRender,
    importDroppedOrPickedMaps,
    handleNativeFileDrop,
    handleNativeDragDropEvent,
    wireWindowDragDropListeners,
    revealApp,
    revealWhenReady,
    getAppRevealState,
    setAppRevealState,
  };
}
