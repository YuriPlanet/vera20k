import init, { fonts_ready, mount_retail, prepare_audio, restore_user_file, set_lock_cursor_override, set_persistence_callbacks, set_replay_callback, start_game } from './pkg/vera20k.js';
// Only a --threads package exports initThreadPool.
import * as engine from './pkg/vera20k.js';

const $ = selector => document.querySelector(selector);
const status = $('#status');
const statusLine = $('#status-line');
const statusStrip = $('#status-strip');
const stepsGuide = $('#steps-guide');
const storageStatus = $('#storage');
const picker = $('#files');
const pick = $('#pick');
const resume = $('#resume');
const resumeLabel = $('#resume-label');
const remember = $('#remember');
const clearImport = $('#clear-import');
const fullscreen = $('#fullscreen');
const diagnostics = $('#diagnostics');
const downloadLog = $('#download-log');
const drop = $('#drop');
const start = $('#start');
const canvas = $('#game');
const launcher = $('#launcher');
const hud = $('#hud');
const progress = $('#progress');
const progressPanel = $('#progress-panel');
const progressTitle = $('#progress-title');
const progressCount = $('#progress-count');
const progressFile = $('#progress-file');
const progressPct = $('#progress-pct');
const actionButtons = $('#action-buttons');
const folderDetail = $('#folder-detail');
const fileTotal = $('#file-total');
const mixStrip = $('#mix-strip');
const filesToggle = $('#files-toggle');
const changeFolder = $('#change-folder');
const whereLink = $('#where-link');
const downloadApp = $('#download-app');
const filesDialog = $('#files-dialog');
const toolsDialog = $('#tools-dialog');
const langEn = $('#lang-en');
const langZh = $('#lang-zh');
// Ignore executable installers and development metadata. The same formats
// may also appear in nested game resource folders.
const RESOURCE = /\.(mix|mmx|yrm|map|ini|pkt|csf|fnt|wav|aud|shp|pal|vxl|hva|tmp|pcx|bik)$/i;
// Red Alert 2's own map archive: the engine never mounts it, so it would only hold memory.
const UNUSED = /^multi\.mix$/i;

const TEXT = {
    en: {
        webEdition: 'Web Edition',
        kicker: 'Red Alert 2 · Yuri’s Revenge',
        heroTitle: 'Play Yuri’s Revenge<br>in your browser',
        heroLeadSingle: 'Play Red Alert 2: Yuri’s Revenge directly from your own game files — nothing to install.',
        heroLeadOnline: 'Skirmish and VERA Online multiplayer powered directly by your own game files — nothing to install.',
        step1: '<strong>Choose your game folder</strong> — select the folder directly containing <code>ra2.mix</code> and <code>ra2md.mix</code>, or drop it anywhere here.',
        step2: '<strong>Launch &amp; play</strong> — game resources stay on this device; optionally remember your folder in Chrome or Edge.',
        dropHint: 'Drop your game folder here', dropSub: 'Choose the folder with ra2.mix and ra2md.mix',
        manifest: 'Game files', filesLabel: 'Files', filesButton: 'Inspect files', changeFolder: 'Change folder',
        present: 'found', absent: 'missing',
        pick: 'Choose game folder', start: 'Play game',
        copyingTitle: 'Copying to browser storage',
        engineDownloading: 'Downloading engine',
        engineInitializing: 'Initializing engine…',
        engineLoading: 'Loading engine…',
        waitingEngine: 'Finishing engine download…',
        mounting: 'Opening saved game files…',
        browserReady: 'Engine ready · choose your game folder',
        downloadApp: 'Download desktop / Android app',
        insecure: 'Open this page over HTTPS or from localhost; WebGPU needs a secure page.',
        noGpu: 'This browser has no WebGPU. Use a recent Chrome or Edge, or get the native app below.',
        engineFailed: error => `Could not load the engine: ${error}`,
        engineNotIsolated: 'Could not load the engine: This multi-threaded build needs COOP and COEP headers; the site is not sending them.',
        notIsolated: 'This multi-threaded build needs COOP and COEP headers; the site is not sending them.',
        reading: 'Reading folder…',
        notYr: 'Choose the folder that directly contains ra2.mix and ra2md.mix.',
        readFailed: 'Could not read the game folder. Check its permissions and try again.',
        remember: 'Remember this folder on this device',
        rememberFailed: 'Could not update the saved folder. Check your browser’s site settings.',
        clearImport: 'Forget folder and clear copies…',
        confirmClear: 'Forget the game folder and remove imported game files from this browser? Your original files, saves, settings and replays will stay.',
        cleared: 'Folder forgotten and imported copies removed.',
        clearFailed: 'Cleanup incomplete. Close other game tabs, check site storage and try again.',
        folderReadyTitle: 'Game folder ready',
        folderReady: (name, count, size) => `${name} · ${count} files · ${size}`,
        storedReadyTitle: 'Game files ready',
        storedReady: (name, count, size) => `${name} · ${count} files · ${size} · saved in browser`,
        storedCorrupt: 'Saved game files are incomplete. Choose your game folder again.',
        folderRemembered: name => `Saved folder: “${name}”`,
        importing: 'Preparing game files…',
        inUse: 'The game files are open in another tab of this site. Close it, then reload this page.',
        audioUnavailable: error => `Audio unavailable: ${error}`,
        startFailed: error => `Could not start: ${error}. Reload the page to try again.`,
        helpTitle: 'Help', helpHeading: 'Where is my folder?', close: 'Close',
        help1: 'Pick the Yuri’s Revenge install folder: the one that contains <code>ra2md.mix</code> and <code>ra2.mix</code>.',
        help2: 'Steam / EA app installs usually live under <code>Command and Conquer Red Alert II</code> in the library folder.',
        helpStore: 'Need the game files? <em>Command &amp; Conquer: The Ultimate Collection</em> is available on Steam and the EA app. Extract any <code>.zip</code> archive first before choosing the folder.',
        help3: 'Choose just the game folder. The launcher reads game resources from it and its subfolders and copies them into browser storage when you start.',
        help4: 'Online hosts can share the selected map and its preview with the room. Other game resources stay on this device.',
        helpPrivacy: 'Remembering a folder is optional. You can clear imported copies here and revoke folder permissions in your browser’s site settings.',
        help5: 'Needs WebGPU: a recent Chrome or Edge works best. Large installs need as much free disk space.',
        toolsTitle: 'Replays & Diagnostics',
        storage: 'Settings and saves are stored in this browser for this site.',
        replayHistory: 'Local diagnostic replays',
        downloadReplay: 'Download latest replay',
        replayUnavailable: error => `Local replays are unavailable: ${error}`,
        replaySaveFailed: error => `A replay could not be saved: ${error}`,
        exitReplayFailed: 'Game exited, but a replay could not be saved. Download it from this page before closing.',
        saving: 'Saving user data…', saved: 'User data saved in this browser.',
        storageFailed: error => `User data could not be saved in this browser: ${error}`,
        exiting: 'Game exited. Finishing pending saves…',
        exited: 'Game exited and user data saved. You can close this tab.',
        exitSaveFailed: 'Game exited, but user data could not be saved. Keep this tab open; closing it may lose changes.',
        resume: folder => `Continue with “${folder}”`,
        resumeDenied: 'The browser was not allowed to read that folder. Choose it again.',
        resumeGone: 'The remembered folder is no longer there. Choose it again.',
        fullscreen: 'Start in full screen',
        diagnostics: 'Copy diagnostics', copied: 'Copied', copyFailed: 'Copy failed; see the browser console',
        downloadLog: 'Download log',
        statOnline: 'online', statInGame: 'in game', statGames: 'in 24h', openLobbies: 'Open lobbies ↗',
    },
    zh: {
        webEdition: '网页版',
        kicker: '红色警戒 2 · 尤里的复仇',
        heroTitle: '在浏览器中游玩<br>《尤里的复仇》',
        heroLeadSingle: '使用本地原版游戏文件即可直接畅玩《红色警戒 2：尤里的复仇》，无需安装。',
        heroLeadOnline: '使用本地原版游戏文件即可直接畅玩遭遇战与 VERA Online 联机，无需安装。',
        step1: '<strong>选择游戏文件夹</strong> — 选中直接包含 <code>ra2.mix</code> 和 <code>ra2md.mix</code> 的安装目录，或直接拖放到窗口任意位置。',
        step2: '<strong>立即开战</strong> — 游戏资源保留在本机；在 Chrome 或 Edge 中可按需选择记住目录。',
        dropHint: '把游戏文件夹拖到这里', dropSub: '请选择包含 ra2.mix 和 ra2md.mix 的文件夹',
        manifest: '游戏资源', filesLabel: '文件', filesButton: '检查文件', changeFolder: '更换文件夹',
        present: '已找到', absent: '缺失',
        pick: '选择游戏文件夹', start: '开始游戏',
        copyingTitle: '正在复制到浏览器存储',
        engineDownloading: '正在下载引擎',
        engineInitializing: '正在初始化引擎…',
        engineLoading: '正在加载引擎…',
        waitingEngine: '正在等待引擎加载完成…',
        mounting: '正在载入已保存的游戏文件…',
        browserReady: '引擎已就绪 · 请选择游戏文件夹',
        downloadApp: '下载桌面版 / Android 版',
        insecure: '请通过 HTTPS 或 localhost 打开本页；WebGPU 需要安全页面。',
        noGpu: '当前浏览器不支持 WebGPU。请使用新版 Chrome 或 Edge，或下载下方客户端。',
        engineFailed: error => `引擎加载失败：${error}`,
        engineNotIsolated: '引擎加载失败：多线程版本需要 COOP 和 COEP 响应头，但当前网站没有发送。',
        notIsolated: '多线程版本需要 COOP 和 COEP 响应头，但当前网站没有发送。',
        reading: '正在读取文件夹…',
        notYr: '请选择直接包含 ra2.mix 和 ra2md.mix 的游戏文件夹。',
        readFailed: '无法读取游戏文件夹，请检查权限后重试。',
        remember: '在此设备上记住该文件夹',
        rememberFailed: '无法更新记住的文件夹，请检查浏览器的网站设置。',
        clearImport: '忘记文件夹并清除副本…',
        confirmClear: '忘记游戏文件夹并删除此浏览器中导入的游戏文件？原始文件、存档、设置和录像都会保留。',
        cleared: '已忘记文件夹并清除导入的副本。',
        clearFailed: '清理未完成。请关闭其他游戏标签页，检查网站存储后重试。',
        folderReadyTitle: '游戏文件夹已就绪',
        folderReady: (name, count, size) => `${name} · ${count} 个文件 · ${size}`,
        storedReadyTitle: '游戏文件已就绪',
        storedReady: (name, count, size) => `${name} · ${count} 个文件 · ${size} · 已保存在浏览器中`,
        storedCorrupt: '已保存的游戏文件不完整，请重新选择游戏文件夹。',
        folderRemembered: name => `已记住目录：“${name}”`,
        importing: '正在准备游戏文件…',
        inUse: '游戏文件正在本站的另一个标签页中使用。请关闭它，然后刷新本页。',
        audioUnavailable: error => `音频不可用：${error}`,
        startFailed: error => `无法启动：${error}。请刷新页面重试。`,
        helpTitle: '帮助', helpHeading: '游戏文件夹在哪里？', close: '关闭',
        help1: '选择《尤里的复仇》安装目录，即包含 <code>ra2md.mix</code> 和 <code>ra2.mix</code> 的文件夹。',
        help2: 'Steam / EA app 版本通常位于游戏库中的 <code>Command and Conquer Red Alert II</code> 目录。',
        helpStore: '还没有游戏文件？可在 Steam 或 EA app 购买《命令与征服：终极合集》。如果游戏在 <code>.zip</code> 压缩包中，请先解压后再选择文件夹。',
        help3: '请仅选择游戏文件夹。启动器会读取其中及子目录里的游戏资源，开始游戏时将其复制到浏览器存储。',
        help4: '联机时房主可能会向房间内的玩家共享所选地图及其预览图。其他游戏资源仅保留在本机。',
        helpPrivacy: '你可以选择是否记住文件夹。在此处可清除导入的副本，在浏览器的网站设置中可撤销文件夹访问权限。',
        help5: '需要 WebGPU，推荐使用新版 Chrome 或 Edge。完整安装需要同样多的可用磁盘空间。',
        toolsTitle: '录像与诊断',
        storage: '设置和存档保存在此浏览器中（仅限本站）。',
        replayHistory: '本机诊断录像',
        downloadReplay: '下载最新录像',
        replayUnavailable: error => `无法读取本机录像：${error}`,
        replaySaveFailed: error => `录像保存失败：${error}`,
        exitReplayFailed: '游戏已退出，但录像保存失败。请在关闭页面前下载录像。',
        saving: '正在保存用户数据…', saved: '用户数据已保存到此浏览器。',
        storageFailed: error => `无法在此浏览器中保存用户数据：${error}`,
        exiting: '游戏已退出，正在完成存档写入…',
        exited: '游戏已退出，用户数据已保存。可以关闭此标签页。',
        exitSaveFailed: '游戏已退出，但用户数据未能保存。请保留此标签页，关闭可能丢失更改。',
        modeSingle: '单人游戏。请仅选择游戏文件夹，资源只在本机读取。',
        modeOnline: '请仅选择游戏文件夹。联机时房主可能共享所选地图及其预览图。其他游戏资源只在本机读取。',
        resume: folder => `继续使用“${folder}”`,
        resumeDenied: '浏览器未获准读取该文件夹，请重新选择。',
        resumeGone: '上次记住的文件夹已不存在，请重新选择。',
        fullscreen: '以全屏模式启动',
        diagnostics: '复制诊断信息', copied: '已复制', copyFailed: '复制失败，请查看浏览器控制台',
        downloadLog: '下载日志',
        statOnline: '在线', statInGame: '对战中', statGames: '场 / 24h', openLobbies: '公开房间 ↗',
    },
};

let lang = 'en';
try { lang = localStorage.getItem('vera20k-lang') || ''; } catch {}
if (!TEXT[lang]) lang = navigator.language?.toLowerCase().startsWith('zh') ? 'zh' : 'en';
// The packager writes the English mode line for this build; translations follow it.
const modeEnglish = $('#mode').textContent;
const online = typeof globalThis.veraSocketOpen === 'function';
// Dynamic text, re-rendered when the language changes.
const live = new Map();
function render(element, key, args) {
    const value = TEXT[lang][key];
    element.textContent = typeof value === 'function' ? value(...args) : value;
}
function say(element, key, ...args) {
    live.set(element, [key, args]);
    render(element, key, args);
}
function applyLanguage() {
    document.documentElement.lang = lang === 'zh' ? 'zh-CN' : 'en';
    for (const element of document.querySelectorAll('[data-i18n]')) element.textContent = TEXT[lang][element.dataset.i18n];
    for (const element of document.querySelectorAll('[data-i18n-html]')) element.innerHTML = TEXT[lang][element.dataset.i18nHtml];
    const heroLead = $('#hero-lead');
    if (heroLead) heroLead.textContent = TEXT[lang][online ? 'heroLeadOnline' : 'heroLeadSingle'];
    $('#mode').textContent = lang === 'en' ? modeEnglish : TEXT.zh[online ? 'modeOnline' : 'modeSingle'];
    langEn?.setAttribute?.('aria-pressed', String(lang === 'en'));
    langZh?.setAttribute?.('aria-pressed', String(lang === 'zh'));
    for (const [element, [key, args]] of live) render(element, key, args);
}
function setLanguage(next) {
    if (!TEXT[next] || next === lang) return;
    lang = next;
    try { localStorage.setItem('vera20k-lang', lang); } catch {}
    applyLanguage();
}
langEn?.addEventListener('click', () => setLanguage('en'));
langZh?.addEventListener('click', () => setLanguage('zh'));

function bindDialog(dialog, openers) {
    if (!dialog) return;
    for (const opener of openers) opener?.addEventListener('click', () => dialog.showModal?.());
    dialog.addEventListener('click', event => { if (event.target === dialog) dialog.close?.(); });
}
bindDialog($('#help'), [$('#help-toggle'), whereLink]);
bindDialog(filesDialog, [filesToggle]);
bindDialog(toolsDialog, [$('#tools-toggle')]);
applyLanguage();
setStatus('busy', 'engineLoading');

const fullscreenOption = fullscreen.closest('label');
fullscreenOption.hidden = true;
try { fullscreen.checked = localStorage.getItem('vera20k-fullscreen') === '1'; } catch {}
fullscreen.addEventListener('change', () => {
    try { localStorage.setItem('vera20k-fullscreen', fullscreen.checked ? '1' : '0'); } catch {}
});

// `?lock-cursor=on|off` (a launcher's choice): the Lock Cursor option is set so and saved, over
// what the player chose before. Without it the saved choice stands.
const lockCursor = (value => /^(on|1|yes|true)$/i.test(value) ? true : /^(off|0|no|false)$/i.test(value) ? false : undefined)(
    new URLSearchParams(location.search).get('lock-cursor') ?? '');

// In full screen the game keeps the keys the browser would otherwise take (Keyboard Lock API,
// Chrome and Edge). Escape among them: a short press reaches the game's pause menu instead of
// leaving full screen and letting go of a locked pointer (the Lock Cursor option); holding Escape
// for two seconds still leaves, as the API requires, and F11 stays the browser's. The lock applies only in full screen the page
// asked for (the start box or the Options page), whichever started it; other browsers ignore it.
const GAME_KEYS = ['Escape', 'Tab', 'AltLeft', 'AltRight', ...Array.from({ length: 10 }, (_, i) => `F${i + 1}`), 'F12'];
document.addEventListener('fullscreenchange', () => {
    if (document.fullscreenElement) navigator.keyboard?.lock?.(GAME_KEYS).catch(() => {});
    else navigator.keyboard?.unlock?.();
});

let workers = 0;
// A plain-text report for bug reports: build, browser, GPU, memory, storage and the folder check.
async function diagnosticReport() {
    const lines = [
        `VERA20k ${$('#build').textContent}`,
        `Browser: ${navigator.userAgent}`,
        `Screen: ${screen.width}×${screen.height} @${devicePixelRatio}x, window ${innerWidth}×${innerHeight}`,
        `CPU threads: ${navigator.hardwareConcurrency ?? '?'}, memory: ${navigator.deviceMemory ?? '?'} GB, secure: ${isSecureContext}`,
        `Workers: ${workers}, cross-origin isolated: ${globalThis.crossOriginIsolated ?? '?'}`,
    ];
    try {
        const adapter = await navigator.gpu?.requestAdapter();
        if (!adapter) lines.push('WebGPU: no adapter');
        else {
            const { vendor, architecture, device, description } = adapter.info ?? {};
            const { maxTextureDimension2D, maxBufferSize, maxStorageBufferBindingSize } = adapter.limits;
            lines.push(`WebGPU: ${[vendor, architecture, device, description].filter(Boolean).join(' / ') || 'adapter'}`,
                `WebGPU limits: texture ${maxTextureDimension2D}, buffer ${formatSize(maxBufferSize)}, storage binding ${formatSize(maxStorageBufferBindingSize)}`);
        }
    } catch (error) { lines.push(`WebGPU: ${error}`); }
    try {
        const { usage, quota } = await navigator.storage.estimate();
        lines.push(`Storage: ${formatSize(usage)} of ${formatSize(quota)}, persisted: ${await navigator.storage.persisted()}`);
    } catch (error) { lines.push(`Storage: ${error}`); }
    const checks = [...document.querySelectorAll('#checks div')].map(row => `${row.firstElementChild.textContent} ${row.lastElementChild.textContent}`);
    lines.push(`Game files: ${checks.join(', ')}`, `Status: ${status.textContent}`);
    if (folderDetail.textContent) lines.push(`Folder: ${folderDetail.textContent}`);
    try {
        const engineLog = engine.wasm_log_text?.();
        if (engineLog) lines.push('', 'Engine log:', engineLog.trimEnd());
    } catch {}
    return lines.join('\n');
}
diagnostics.addEventListener('click', async () => {
    const report = await diagnosticReport();
    let key = 'copied';
    try { await navigator.clipboard.writeText(report); }
    catch { console.info(report); key = 'copyFailed'; }
    diagnostics.textContent = TEXT[lang][key];
    setTimeout(() => { diagnostics.textContent = TEXT[lang].diagnostics; }, 2500);
});
downloadLog?.addEventListener('click', () => {
    let log = '';
    try { log = engine.wasm_log_text?.() ?? ''; } catch (error) { console.error(error); }
    const url = URL.createObjectURL(new Blob([log], {type: 'text/plain'}));
    const link = document.createElement('a');
    link.href = url;
    link.download = 'vera20k-browser-log.txt';
    document.body.appendChild(link);
    link.click();
    link.remove();
    // Keep the object URL alive until the browser has started the download.
    setTimeout(() => URL.revokeObjectURL(url), 1000);
});

function setStatus(tone, key, ...args) {
    status.dataset.tone = tone;
    if (statusLine) statusLine.dataset.tone = tone;
    say(status, key, ...args);
}
function setFolder(tone, key, ...args) {
    folderDetail.className = tone;
    if (key) {
        say(folderDetail, key, ...args);
        if (statusStrip) {
            statusStrip.hidden = false;
            statusStrip.classList?.remove('compact');
        }
    } else {
        live.delete(folderDetail);
        folderDetail.textContent = '';
    }
}
// `top` is the set of lower-case file names directly in the game folder, or null when unknown.
function showManifest(top, total = '—', showInlineWarn = false) {
    for (const cell of document.querySelectorAll('#checks [data-file]')) {
        if (!top) { live.delete(cell); cell.className = 'idle'; cell.textContent = '—'; continue; }
        const present = top.has(cell.dataset.file);
        cell.className = present ? 'ok' : 'missing';
        say(cell, present ? 'present' : 'absent');
    }
    for (const chip of document.querySelectorAll('#mix-strip [data-mix]')) {
        const badge = chip.querySelector('b');
        if (!top || !badge) { chip.className = 'mchip'; if (badge) badge.textContent = '—'; continue; }
        const present = top.has(chip.dataset.mix);
        chip.className = present ? 'mchip ok' : 'mchip missing';
        badge.textContent = present ? '✓' : '✕';
    }
    if (mixStrip) mixStrip.hidden = !showInlineWarn;
    fileTotal.className = top ? '' : 'idle';
    fileTotal.textContent = total;
}
let unsupportedBrowser = false;
function syncControls(canStart, showGuide = false) {
    if (unsupportedBrowser) {
        start.disabled = true;
        start.hidden = true;
        pick.hidden = true;
        resume.hidden = true;
        fullscreenOption.hidden = true;
        if (filesToggle) filesToggle.hidden = true;
        if (changeFolder) changeFolder.hidden = true;
        if (whereLink) whereLink.hidden = true;
        if (downloadApp) downloadApp.hidden = false;
        if (stepsGuide) stepsGuide.hidden = true;
        if (statusStrip) {
            statusStrip.hidden = false;
            statusStrip.classList?.remove('compact');
        }
        return;
    }
    if (downloadApp) downloadApp.hidden = true;
    const hasResume = !resume.hidden;
    start.disabled = !canStart;
    start.hidden = !canStart;
    pick.hidden = canStart || hasResume;
    fullscreenOption.hidden = !(canStart && document.fullscreenEnabled);
    if (filesToggle) filesToggle.hidden = !canStart;
    if (changeFolder) changeFolder.hidden = !(canStart || hasResume);
    if (whereLink) whereLink.hidden = canStart || hasResume;
    const guideVisible = showGuide && !canStart && !hasResume && status.dataset.tone !== 'err' && status.dataset.tone !== 'warn';
    if (stepsGuide) stepsGuide.hidden = !guideVisible;
    if (statusStrip) {
        statusStrip.hidden = guideVisible && !folderDetail.textContent;
        statusStrip.classList?.toggle('compact', guideVisible);
    }
}

let started = false;
let hudTimer;
const show = message => {
    if (message === 'Exited') { void finishExit(); return; }
    if (!started) {
        live.delete(status);
        status.textContent = message;
        if (statusStrip) statusStrip.hidden = false;
        return;
    }
    hud.hidden = false;
    hud.classList.remove('fade');
    hud.textContent = message;
    clearTimeout(hudTimer);
    hudTimer = setTimeout(() => hud.classList.add('fade'), 5000);
};

let database;
let storageFailed = false;
let pending = 0;
let saveQueue = Promise.resolve();
let exiting = false;
let releaseImports;
async function finishExit() {
    if (exiting) return;
    exiting = true;
    releaseImports?.();
    clearTimeout(hudTimer);
    canvas.hidden = true;
    hud.hidden = false;
    hud.classList.remove('fade');
    say(hud, 'exiting');
    await Promise.all([saveQueue, replayQueue]);
    if (replayFallback) {
        if (progressPanel) progressPanel.hidden = true;
        progress.hidden = true;
        launcher.classList.remove('leaving');
        launcher.hidden = false;
        start.disabled = true;
        $('#local-replays').open = true;
        say($('#replay-status'), storageFailed ? 'exitSaveFailed' : 'exitReplayFailed');
        toolsDialog?.showModal?.();
    }
    if (storageFailed) { say(hud, 'exitSaveFailed'); return; }
    if (replayFallback) { say(hud, 'exitReplayFailed'); return; }
    // Ordinary tabs may refuse close(); the saved, exited state stays visible.
    say(hud, 'exited');
    window.close();
}
const storageError = error => {
    storageFailed = true;
    say(storageStatus, 'storageFailed', error.message || String(error));
};
function storageTransaction(operation) {
    return new Promise((resolve, reject) => {
        const tx = database.transaction('files', 'readwrite');
        operation(tx.objectStore('files'));
        tx.oncomplete = resolve;
        tx.onabort = () => reject(tx.error || new Error('Storage transaction aborted'));
    });
}
function persist(operation) {
    if (!database) { storageError(new Error('Storage unavailable')); return; }
    pending++;
    say(storageStatus, 'saving');
    saveQueue = saveQueue.then(() => storageTransaction(operation)).catch(storageError).finally(() => {
        pending--;
        if (!pending && !storageFailed) say(storageStatus, 'saved');
    });
}
function readStorage(request) {
    return new Promise((resolve, reject) => {
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
    });
}
async function installPackagedMap() {
    const name = 'Arctic_Circle_16_Ice_Passages.map';
    const folder = '/saves/profile/Maps/';
    const path = folder + name;
    const receipt = folder + '.Arctic_Circle_16_Ice_Passages.installed';
    const keys = database ? await readStorage(database.transaction('files').objectStore('files').getAllKeys()) : [];
    if (keys.includes(receipt)) return;

    const modified = Date.now();
    let map;
    if (!keys.some(key => key.startsWith(folder) && key.slice(folder.length).toLowerCase() === name.toLowerCase())) {
        const response = await fetch('Maps/' + name);
        if (!response.ok) throw new Error(`Could not fetch ${name} (HTTP ${response.status})`);
        map = {path, bytes: new Uint8Array(await response.arrayBuffer()), modified};
    }
    if (database) {
        try {
            // Both records commit together. A second tab that raced this one restores the winner below.
            await storageTransaction(store => {
                if (map) store.add(map);
                store.add({path: receipt, bytes: new Uint8Array(), modified});
            });
            return;
        } catch (error) {
            if (error.name === 'ConstraintError') return;
            storageError(error);
        }
    }
    if (map) restore_user_file(map.path, map.bytes, modified);
}
async function restore() {
    database = await new Promise((resolve, reject) => {
        const request = indexedDB.open('vera20k-wasm-user-data', 1);
        request.onupgradeneeded = () => request.result.createObjectStore('files', { keyPath: 'path' });
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
        request.onblocked = () => reject(new Error('Close other game tabs to open storage'));
    }).catch(storageError);
    try { await installPackagedMap(); } catch (error) { console.warn('Packaged skirmish map unavailable', error); }
    if (!database) return;
    const records = await readStorage(database.transaction('files').objectStore('files').getAll());
    for (const { path, bytes, modified } of records) restore_user_file(path, new Uint8Array(bytes), modified);
}

// A replay is an exportable diagnostic, never an input to restore_user_file.
// Keep only the newest downloadable segment, outside the save schema.
let replayDb;
let replayQueue = Promise.resolve();
let replayPending = 0;
let replayFallback;
let replayDownloadUrl;
function replayTransaction(mode, operation) {
    return new Promise((resolve, reject) => {
        const tx = replayDb.transaction('segments', mode);
        let result;
        tx.oncomplete = () => resolve(result);
        tx.onerror = tx.onabort = () => reject(tx.error || new Error('Replay storage transaction aborted'));
        operation(tx.objectStore('segments'), value => { result = value; });
    });
}
function setReplayDownload(replay) {
    if (replayDownloadUrl) URL.revokeObjectURL(replayDownloadUrl);
    replayDownloadUrl = undefined;
    const link = $('#download-replay');
    link.hidden = !replay;
    link.removeAttribute('href');
    if (replay) {
        replayDownloadUrl = URL.createObjectURL(replay.blob);
        link.href = replayDownloadUrl;
        link.download = replay.name;
    }
}
async function openReplayArchive() {
    replayDb = await new Promise((resolve, reject) => {
        const request = indexedDB.open('vera20k-wasm-replays', 1);
        request.onupgradeneeded = () => request.result.createObjectStore('segments', { autoIncrement: true });
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
        request.onblocked = () => reject(new Error('Close other game tabs to open replay storage'));
    });
    const latest = await replayTransaction('readonly', (store, receive) => {
        const read = store.openCursor(null, 'prev');
        read.onsuccess = () => receive(read.result?.value);
    });
    setReplayDownload(latest);
}
async function startReplayCapture() {
    // Even an unavailable database must not disable the manual export fallback.
    set_replay_callback(recordReplay);
    try {
        await openReplayArchive();
    } catch (error) {
        say($('#replay-status'), 'replayUnavailable', error.message || String(error));
    }
}
function recordReplay(name, bytes) {
    // Blob takes a snapshot before the synchronous Rust callback returns.
    const replay = { name, blob: new Blob([bytes], { type: 'application/json' }) };
    replayPending++;
    replayQueue = replayQueue.then(() => replayTransaction('readwrite', store => {
        store.clear();
        store.add(replay);
    })).then(() => {
        replayFallback = undefined;
        setReplayDownload(replay);
        const replayStatus = $('#replay-status');
        live.delete(replayStatus);
        replayStatus.textContent = '';
    }).catch(error => {
        // Offer the latest failed write for manual export without misreporting
        // a settings/save failure. Earlier failed segments are not durable.
        replayFallback = replay;
        setReplayDownload(replayFallback);
        say($('#replay-status'), 'replaySaveFailed', error.message || String(error));
    }).finally(() => { replayPending--; });
}

// One-shot public online activity readout on official HTTPS online origins; fails silently if offline.
async function loadLiveStats() {
    const bar = $('#online-stats');
    if (!bar || !online || location.protocol !== 'https:' || typeof fetch !== 'function') return;
    const gateway = globalThis.veraPlayGateway;
    const origins = [];
    if (gateway?.initial) {
        const first = gateway.initial();
        if (typeof first === 'string' && first.startsWith('wss://')) {
            origins.push(first.replace(/^wss:/, 'https:'));
            const alt = gateway.alternate?.(first);
            if (typeof alt === 'string' && alt.startsWith('wss://') && alt !== first) {
                origins.push(alt.replace(/^wss:/, 'https:'));
            }
        }
    } else if (location.hostname === 'play.vera20k.org' || location.hostname?.endsWith('.vera20k.org')) {
        origins.push('https://wss.vera20k.com');
    }
    if (!origins.length) return;
    const valid = n => Number.isSafeInteger(n) && n >= 0;
    for (const origin of origins) {
        try {
            const response = await fetch(origin + '/v1/stats', {
                credentials: 'omit',
                redirect: 'error',
                cache: 'no-store',
                signal: AbortSignal.timeout ? AbortSignal.timeout(3500) : undefined,
            });
            if (!response.ok) continue;
            const body = await response.json();
            if (!valid(body?.online) || !valid(body?.in_game) || !valid(body?.games_24h)) continue;
            $('#stat-online').textContent = String(body.online);
            $('#stat-ingame').textContent = String(body.in_game);
            $('#stat-games').textContent = String(body.games_24h);
            bar.hidden = false;
            return;
        } catch {}
    }
}

// Resources to import, as [path below the game folder, File].
let selection = [];
let storedImport;
const hasReadyFiles = () => selection.length > 0 || Boolean(storedImport);
const formatSize = bytes => bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`;
const formatMegabytes = bytes => `${(bytes / 1048576).toFixed(1)} MB`;

// Only accept a game installation at the selected root. Do not open files or
// descend into subfolders looking for an install elsewhere on the device.
const archives = ['ra2.mix', 'ra2md.mix'];
const resource = path => RESOURCE.test(path) && !UNUSED.test(path);
let selectedHandle;
let selectedFolderName = '';
function resetFolder() {
    selection = [];
    storedImport = undefined;
    selectedHandle = undefined;
    selectedFolderName = '';
    picker.value = '';
    remember.checked = false;
    $('#remember-option').hidden = true;
    showManifest(null);
    setFolder('');
    syncControls(false, false);
}
function choose(entries, handle, folderName = '') {
    const top = new Set(entries.filter(([path, file]) => !path.includes('/') && file.size > 0).map(([path]) => path.toLowerCase()));
    if (!archives.every(name => top.has(name))) {
        showManifest(entries.length ? top : null, '—', entries.length > 0);
        setStatus('err', 'notYr');
        return;
    }
    selection = entries.filter(([path]) => resource(path));
    const bytes = selection.reduce((sum, [, file]) => sum + file.size, 0);
    const missingAny = ['ra2.mix', 'ra2md.mix', 'langmd.mix', 'language.mix'].some(f => !top.has(f));
    showManifest(top, `${selection.length} · ${formatSize(bytes)}`, missingAny);
    selectedHandle = handle;
    selectedFolderName = handle?.name || folderName || 'Red Alert II';
    $('#remember-option').hidden = !handle;
    remember.checked = !!handle && handle === remembered;
    setStatus('ok', 'folderReadyTitle');
    setFolder('', 'folderReady', selectedFolderName, selection.length, formatSize(bytes));
    resume.hidden = true;
}

// A stored handle is only a shortcut. The browser owns the read permission.
const canRemember = 'showDirectoryPicker' in window;
let remembered;
function folderStore(mode, operation) {
    return new Promise((resolve, reject) => {
        const request = indexedDB.open('vera20k-wasm-launcher', 1);
        request.onupgradeneeded = () => request.result.createObjectStore('folders');
        request.onerror = () => reject(request.error);
        request.onsuccess = () => {
            const db = request.result;
            try {
                const result = operation(db.transaction('folders', mode).objectStore('folders'));
                result.transaction.oncomplete = () => resolve(result.result);
                result.transaction.onabort = () => reject(result.transaction.error);
            } catch (error) {
                reject(error);
            } finally {
                db.close(); // Waits for the pending transaction.
            }
        };
    });
}
async function loadShortcut(showResume = true) {
    // Earlier launchers saved even parent folders automatically. Retire
    // those references without requesting permission or reading the folder.
    const saved = await folderStore('readwrite', store => {
        const request = store.get('game');
        request.onsuccess = () => {
            if (request.result && !request.result.optIn) store.delete('game');
        };
        return request;
    });
    if (engineFailedFlag) return;
    if (saved?.optIn && saved.handle?.kind === 'directory') {
        remembered = saved.handle;
        say(resumeLabel, 'resume', remembered.name);
        if (showResume && !hasReadyFiles()) {
            resume.hidden = false;
            setStatus('ok', 'folderRemembered', remembered.name);
            syncControls(false, false);
        }
    }
}
const forgetShortcut = () => folderStore('readwrite', store => store.delete('game'));

async function readDirectory(directory, prefix = '', out = []) {
    const children = [];
    for await (const child of directory.values()) children.push(child);
    if (!prefix) {
        const required = archives.map(name => children.find(child =>
            child.kind === 'file' && child.name.toLowerCase() === name));
        if (required.some(child => !child)) return [];
        for (const child of required) {
            const file = await child.getFile();
            if (!file.size) return [];
            out.push([child.name, file]);
        }
    }
    for (const child of children) {
        const path = prefix + child.name;
        if (!prefix && archives.includes(path.toLowerCase())) continue;
        if (child.kind === 'directory') await readDirectory(child, path + '/', out);
        else if (resource(path)) out.push([path, await child.getFile()]);
    }
    return out;
}

// Older drag/drop APIs yield batches of entries. Expose the same lazy
// directory interface so they follow the picker’s root check too.
function droppedEntry(entry) {
    if (entry.isFile) return {
        kind: 'file', name: entry.name,
        getFile: () => new Promise((resolve, reject) => entry.file(resolve, reject)),
    };
    return {
        kind: 'directory', name: entry.name,
        async *values() {
            const reader = entry.createReader();
            for (;;) {
                const batch = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
                if (!batch.length) return;
                for (const child of batch) yield droppedEntry(child);
            }
        },
    };
}

function inputFiles(files) {
    // webkitdirectory supplies the entire list up front. Only strip the
    // one root component supplied by the browser.
    const root = files[0]?.webkitRelativePath.split('/')[0];
    if (!root || !files.every(file => file.webkitRelativePath.startsWith(root + '/'))) return { entries: [], name: '' };
    return { entries: files.map(file => [file.webkitRelativePath.slice(root.length + 1), file]), name: root };
}

let browserReady = false;
let engineReadyFlag = false;
let engineFailedFlag = false;
let folderBusy = false;
let launchPending = false;
let engineReady = Promise.resolve();
function setBusy(busy, showGuide = false) {
    clearImport.disabled = busy;
    pick.disabled = picker.disabled = resume.disabled = remember.disabled = busy || !browserReady || engineFailedFlag;
    if (changeFolder) changeFolder.disabled = busy || !browserReady || engineFailedFlag;
    drop.setAttribute('aria-disabled', String(pick.disabled));
    const hasFiles = !pick.disabled && hasReadyFiles();
    syncControls(hasFiles, showGuide && !busy);
    if (hasFiles && !engineReadyFlag) start.disabled = true;
}
async function selectFolder(read) {
    if (engineFailedFlag) return;
    folderBusy = true;
    resetFolder();
    setBusy(true);
    setStatus('busy', 'reading');
    if (statusStrip) statusStrip.hidden = false;
    try {
        await read();
    } catch {
        if (!engineFailedFlag) setStatus('err', 'readFailed');
    } finally {
        folderBusy = false;
        if (!engineFailedFlag) {
            setBusy(false);
            if (hasReadyFiles() && engineReadyFlag) start.focus();
        }
    }
}

// The engine reads the game files on demand from the origin private file system, so they are
// never held whole in memory (docs/en/wasm.md "Game files"). A picked folder is copied into OPFS
// once and tagged with a completion receipt so repeat visits can launch in one click.
const STORAGE_FOLDER = 'vera20k-game-files';
const IMPORT_RECEIPT = '.vera20k-import.json';
async function removeCopies() {
    const root = await navigator.storage.getDirectory();
    try { await root.removeEntry(STORAGE_FOLDER, { recursive: true }); }
    catch (error) { if (error.name !== 'NotFoundError') throw error; }
    return root;
}

async function loadStoredImport() {
    const root = await navigator.storage?.getDirectory?.().catch(() => null);
    if (!root?.getDirectoryHandle) return null;
    let folder;
    try { folder = await root.getDirectoryHandle(STORAGE_FOLDER); } catch { return null; }
    if (typeof folder?.getFileHandle !== 'function' || typeof folder?.values !== 'function') return null;
    let meta;
    try {
        const receipt = await folder.getFileHandle(IMPORT_RECEIPT);
        if (typeof receipt?.getFile !== 'function') return null;
        meta = JSON.parse(await (await receipt.getFile()).text());
    } catch {
        return null;
    }
    if (meta?.v !== 1 || !Number.isSafeInteger(meta.files) || meta.files < archives.length
        || !Number.isSafeInteger(meta.bytes) || meta.bytes <= 0) return null;
    const top = new Set();
    for await (const child of folder.values()) {
        if (child.kind !== 'file' || child.name.startsWith('.')) continue;
        const lower = child.name.toLowerCase();
        if (archives.includes(lower) || lower === 'langmd.mix' || lower === 'language.mix') {
            const file = await child.getFile();
            if (file.size > 0) top.add(lower);
        }
    }
    if (!archives.every(name => top.has(name))) return null;
    const name = typeof meta.folder === 'string' && meta.folder ? meta.folder : 'Red Alert II';
    return { folder: name, files: meta.files, bytes: meta.bytes, top };
}

async function readStoredHandles(directory, prefix = '', out = []) {
    for await (const child of directory.values()) {
        if (child.name.startsWith('.')) continue;
        const path = prefix + child.name;
        if (child.kind === 'directory') await readStoredHandles(child, path + '/', out);
        else if (child.kind === 'file' && resource(path)) out.push([path, child]);
    }
    return out;
}

// Keep other tabs from removing the files while a game still uses them.
async function withImports(action) {
    if (!navigator.locks) return action();
    return navigator.locks.request(STORAGE_FOLDER, { ifAvailable: true }, lock => {
        if (!lock) throw new DOMException('Busy', 'NoModificationAllowedError');
        return action();
    });
}

async function clearImportedFiles() {
    if (clearImport.disabled || !window.confirm(TEXT[lang].confirmClear)) return;
    setBusy(true);
    resetFolder();
    if (engineReadyFlag || engineFailedFlag) {
        if (progressPanel) progressPanel.hidden = true;
        progress.hidden = true;
    }
    resume.hidden = true;
    remembered = undefined;
    live.delete(resumeLabel);
    resumeLabel.textContent = '';
    try {
        const results = await Promise.allSettled([forgetShortcut(), withImports(removeCopies)]);
        const failed = results.some(result => result.status === 'rejected');
        setFolder(failed ? 'err' : '', failed ? 'clearFailed' : 'cleared');
        if (browserReady && !engineFailedFlag) {
            setStatus(engineReadyFlag ? 'ok' : 'busy', engineReadyFlag ? 'browserReady' : 'engineLoading');
        }
    } finally {
        if (!engineFailedFlag) setBusy(false, true);
        else clearImport.disabled = false;
    }
}

async function saveShortcut() {
    setBusy(true);
    try {
        if (remember.checked) {
            await folderStore('readwrite', store => store.put({ optIn: true, handle: selectedHandle }, 'game'));
            remembered = selectedHandle;
            say(resumeLabel, 'resume', remembered.name);
        } else {
            await forgetShortcut();
            remembered = undefined;
        }
        if (selection.length) {
            const bytes = selection.reduce((sum, [, file]) => sum + file.size, 0);
            setFolder('', 'folderReady', selectedFolderName, selection.length, formatSize(bytes));
        } else {
            setFolder('');
        }
    } catch {
        remember.checked = !!selectedHandle && selectedHandle === remembered;
        setFolder('err', 'rememberFailed');
    } finally {
        setBusy(false);
    }
}

async function copyToStorage(onFile) {
    const root = await removeCopies();
    const folder = await root.getDirectoryHandle(STORAGE_FOLDER, { create: true });
    const files = [];
    let totalBytes = 0;
    for (const [index, [path, file]] of selection.entries()) {
        onFile(index, path, file);
        totalBytes += file.size;
        const parts = path.split('/');
        let directory = folder;
        for (const part of parts.slice(0, -1)) directory = await directory.getDirectoryHandle(part, { create: true });
        const handle = await directory.getFileHandle(parts.at(-1), { create: true });
        // pipeTo closes the writable, which publishes the file.
        await file.stream().pipeTo(await handle.createWritable());
        files.push([path, handle]);
    }
    try {
        const receiptHandle = await folder.getFileHandle(IMPORT_RECEIPT, { create: true });
        const writable = await receiptHandle.createWritable();
        if (typeof writable?.write === 'function') {
            await writable.write(JSON.stringify({
                v: 1,
                folder: selectedFolderName || 'Red Alert II',
                files: files.length,
                bytes: totalBytes,
            }));
            await writable.close();
        }
    } catch {}
    return files;
}
const inUse = error => error?.name === 'NoModificationAllowedError' || String(error?.message).startsWith('in_use:');

globalThis.__veraEngineProgress = (loaded, total) => {
    if (engineReadyFlag || engineFailedFlag || started || launchPending) return;
    if (progressPanel) progressPanel.hidden = false;
    progress.hidden = false;
    const bar = progress.firstElementChild;
    if (total > 0) {
        const clamped = Math.min(loaded, total);
        const pct = Math.min(100, Math.round(100 * clamped / total));
        if (progressTitle) say(progressTitle, clamped >= total ? 'engineInitializing' : 'engineDownloading');
        if (progressCount) progressCount.textContent = `${formatMegabytes(clamped)} / ${formatMegabytes(total)}`;
        if (progressFile) progressFile.textContent = '';
        if (progressPct) progressPct.textContent = `${pct}%`;
        if (bar) bar.style.width = `${(100 * clamped / total).toFixed(1)}%`;
    } else {
        if (progressTitle) say(progressTitle, 'engineDownloading');
        if (progressCount) progressCount.textContent = formatMegabytes(loaded);
        if (progressFile) progressFile.textContent = '';
        if (progressPct) progressPct.textContent = '';
        if (bar) bar.style.width = '35%';
    }
};

async function launch() {
    if (start.disabled || !engineReadyFlag || !hasReadyFiles()) return;
    // Requested inside the click, before any await. Full screen puts the page edge at the screen
    // edge, so edge scrolling works; the engine keeps drawing its own cursor.
    if (fullscreen.checked && !document.fullscreenElement) {
        document.documentElement.requestFullscreen({ navigationUI: 'hide' }).catch(() => {});
    }
    const useStored = Boolean(storedImport) && !selection.length;
    const expectedStoredFiles = storedImport?.files ?? 0;
    launchPending = true;
    setBusy(true);
    if (actionButtons) actionButtons.hidden = true;
    if (filesToggle) filesToggle.hidden = true;
    try {
        try { prepare_audio(); } catch (error) { show(TEXT[lang].audioUnavailable(error)); }
        await withImports(async () => {
            let files;
            if (useStored) {
                setStatus('busy', 'mounting');
                if (progressPanel) progressPanel.hidden = true;
                progress.hidden = true;
                let folder;
                try {
                    const root = await navigator.storage.getDirectory();
                    folder = await root.getDirectoryHandle(STORAGE_FOLDER);
                    files = await readStoredHandles(folder);
                    const rootNames = new Set();
                    for (const [path, handle] of files) {
                        if (!path.includes('/') && archives.includes(path.toLowerCase())) {
                            const file = await handle.getFile();
                            if (file.size > 0) rootNames.add(path.toLowerCase());
                        }
                    }
                    if (!archives.every(name => rootNames.has(name)) || files.length !== expectedStoredFiles) {
                        storedImport = undefined;
                        try { await folder.removeEntry(IMPORT_RECEIPT); } catch {}
                        throw new Error('stored_incomplete');
                    }
                } catch (error) {
                    if (error?.name === 'NotFoundError') {
                        storedImport = undefined;
                        if (folder) try { await folder.removeEntry(IMPORT_RECEIPT); } catch {}
                        throw new Error('stored_incomplete');
                    }
                    throw error;
                }
            } else {
                if (progressPanel) progressPanel.hidden = false;
                progress.hidden = false;
                if (progressTitle) say(progressTitle, 'copyingTitle');
                const bar = progress.firstElementChild;
                if (progressCount) progressCount.textContent = `0 / ${selection.length}`;
                if (progressFile) progressFile.textContent = '';
                if (progressPct) progressPct.textContent = '0%';
                if (bar) bar.style.width = '0%';
                const total = selection.reduce((sum, [, file]) => sum + file.size, 0) || 1;
                let done = 0;
                files = await copyToStorage((index, path, file) => {
                    const pct = Math.min(100, Math.round(100 * done / total));
                    setStatus('busy', 'importing');
                    if (progressCount) progressCount.textContent = `${index + 1} / ${selection.length}`;
                    if (progressFile) progressFile.textContent = path;
                    if (progressPct) progressPct.textContent = `${pct}%`;
                    bar.style.width = `${(100 * done / total).toFixed(1)}%`;
                    done += file.size;
                });
                bar.style.width = '100%';
                if (progressPct) progressPct.textContent = '100%';
            }
            await mount_retail(files);
            // The engine began fetching its first fonts when it loaded.
            await fonts_ready();
            set_lock_cursor_override(lockCursor);
            start_game(canvas, show);
            started = true;
            launchPending = false;
            if (progressPanel) progressPanel.hidden = true;
            progress.hidden = true;
            launcher.classList.add('leaving');
            setTimeout(() => { if (!exiting || !replayFallback) launcher.hidden = true; }, 400);
            canvas.focus();
            if (navigator.locks && !exiting) await new Promise(resolve => { releaseImports = resolve; });
        });
    } catch (error) {
        launchPending = false;
        clearImport.disabled = false;
        if (progressPanel) progressPanel.hidden = true;
        progress.hidden = true;
        if (actionButtons) actionButtons.hidden = false;
        if (statusStrip) {
            statusStrip.hidden = false;
            statusStrip.classList?.remove('compact');
        }
        if (error?.message === 'stored_incomplete') {
            resetFolder();
            setStatus('warn', 'storedCorrupt');
            setBusy(false, false);
            return;
        }
        if (inUse(error)) setStatus('err', 'inUse');
        else setStatus('err', 'startFailed', String(error));
    }
}

// --- Startup ---
void loadLiveStats();

function bindFolderControls() {
    const browse = async () => {
        if (picker.disabled || engineFailedFlag) return;
        filesDialog?.close?.();
        if (!canRemember) { picker.click(); return; }
        let handle;
        try { handle = await showDirectoryPicker({ id: 'vera20k-game', mode: 'read' }); }
        catch (error) {
            if (engineFailedFlag) return;
            if (error?.name !== 'AbortError') {
                resetFolder();
                setStatus('err', 'readFailed');
                syncControls(false, false);
            }
            return;
        }
        if (engineFailedFlag) return;
        await selectFolder(async () => {
            const entries = await readDirectory(handle);
            if (!engineFailedFlag) choose(entries, handle);
        });
    };
    resume.addEventListener('click', () => selectFolder(async () => {
        let files;
        try {
            if (await remembered.queryPermission({ mode: 'read' }) !== 'granted'
                && await remembered.requestPermission({ mode: 'read' }) !== 'granted') {
                if (!engineFailedFlag) setStatus('warn', 'resumeDenied');
                return;
            }
            files = await readDirectory(remembered);
        } catch (error) {
            if (engineFailedFlag) return;
            if (error?.name === 'NotFoundError') {
                await forgetShortcut().catch(() => {});
                remembered = undefined;
                live.delete(resumeLabel);
                resumeLabel.textContent = '';
                resume.hidden = true;
                setStatus('warn', 'resumeGone');
                return;
            }
            throw error;
        }
        if (!engineFailedFlag) choose(files, remembered);
    }));
    remember.addEventListener('change', saveShortcut);
    pick.addEventListener('click', browse);
    changeFolder?.addEventListener('click', browse);
    $('#dialog-change')?.addEventListener('click', browse);
    picker.addEventListener('change', () => {
        const files = [...picker.files];
        const parsed = inputFiles(files);
        return selectFolder(() => { if (!engineFailedFlag) choose(parsed.entries, undefined, parsed.name); });
    });
    const hasFiles = event => Array.from(event?.dataTransfer?.types || []).includes('Files');
    let dragDepth = 0;
    const clearDrag = () => {
        dragDepth = 0;
        drop.classList.remove('over');
    };
    const handleDrop = event => {
        const types = event?.dataTransfer?.types;
        if (types && !Array.from(types).includes('Files')) {
            clearDrag();
            return;
        }
        event.preventDefault?.();
        clearDrag();
        if (picker.disabled || engineFailedFlag) return;
        // Grab both forms before the transfer expires at the first await.
        const items = event.dataTransfer.items;
        const item = items.length === 1 ? items[0] : null;
        const handle = item?.getAsFileSystemHandle?.().catch(() => null);
        const entry = item?.webkitGetAsEntry?.();
        return selectFolder(async () => {
            const folder = await handle;
            if (engineFailedFlag) return;
            if (folder?.kind === 'directory') {
                const entries = await readDirectory(folder);
                if (!engineFailedFlag) choose(entries, canRemember ? folder : undefined);
            } else if (entry?.isDirectory) {
                const entries = await readDirectory(droppedEntry(entry));
                if (!engineFailedFlag) choose(entries, undefined, entry.name);
            } else {
                choose([]);
            }
        });
    };
    // Full-window drag-and-drop overlay: only file drags activate it; drops anywhere on the page open cleanly.
    window.addEventListener('dragenter', event => {
        if (!hasFiles(event) || picker.disabled) return;
        event.preventDefault();
        dragDepth++;
        drop.classList.add('over');
    });
    document.addEventListener('dragover', event => {
        if (!hasFiles(event)) return;
        event.preventDefault();
    });
    window.addEventListener('dragleave', () => {
        if (!dragDepth) return;
        dragDepth = Math.max(0, dragDepth - 1);
        if (!dragDepth) drop.classList.remove('over');
    });
    window.addEventListener('dragend', clearDrag);
    window.addEventListener('blur', clearDrag);
    window.addEventListener('keydown', event => { if (event.key === 'Escape' && dragDepth) clearDrag(); });
    drop.addEventListener('drop', handleDrop);
    document.addEventListener('drop', event => {
        if (event.target === drop || drop.contains?.(event.target)) return;
        return handleDrop(event);
    });
    start.addEventListener('click', launch);
}

async function bootEngine() {
    try {
        await init();
        if (engine.initThreadPool) {
            // The main thread draws, or spins while the pool works, so it counts as one of the CPU
            // threads. The simulation worker waits while the pool runs its tick's work.
            workers = Math.max(1, (navigator.hardwareConcurrency ?? 2) - 1);
            await engine.initThreadPool(workers);
            // `?simulation-thread=1` (or `always`) ticks on the simulation worker; it is off by default.
            const simulationThread = new URLSearchParams(location.search).get('simulation-thread');
            if (simulationThread) engine.set_simulation_thread(simulationThread);
        }
        try { await restore(); } catch (error) { storageError(error); }
        set_persistence_callbacks((path, bytes, modified) => {
            // Copy before returning: the source may refer to transient Wasm memory.
            const copy = bytes.slice();
            persist(store => store.put({ path, bytes: copy, modified }));
        }, path => persist(store => store.delete(path)));
        await startReplayCapture();
        engineReadyFlag = true;
        if (!launchPending && !started) {
            if (progressPanel) progressPanel.hidden = true;
            progress.hidden = true;
            if (browserReady && !folderBusy) {
                if (hasReadyFiles()) {
                    setBusy(false, false);
                } else if (resume.hidden && status.dataset.tone !== 'err' && status.dataset.tone !== 'warn') {
                    setStatus('ok', 'browserReady');
                    syncControls(false, true);
                }
            }
        }
    } catch (error) {
        engineFailedFlag = true;
        browserReady = false;
        if (progressPanel) progressPanel.hidden = true;
        progress.hidden = true;
        if (actionButtons) actionButtons.hidden = false;
        const unisolated = engine.initThreadPool && !globalThis.crossOriginIsolated;
        if (unisolated) setStatus('err', 'engineNotIsolated');
        else setStatus('err', 'engineFailed', String(error));
        setBusy(true, false);
        clearImport.disabled = false;
    }
}

clearImport.addEventListener('click', clearImportedFiles);
window.addEventListener('beforeunload', event => {
    if (pending || storageFailed || replayPending || replayFallback) { event.preventDefault(); event.returnValue = ''; }
});

if (!isSecureContext || !navigator.gpu) {
    unsupportedBrowser = true;
    setStatus('err', isSecureContext ? 'noGpu' : 'insecure');
    syncControls(false, false);
    clearImport.disabled = false;
} else {
    // Start downloading and initializing Wasm immediately while checking local storage in parallel.
    engineReady = bootEngine();
    const saved = await loadStoredImport().catch(() => null);
    if (canRemember) await loadShortcut(!saved).catch(() => { if (!engineFailedFlag) setFolder('warn', 'rememberFailed'); });
    if (!engineFailedFlag) {
        bindFolderControls();
        browserReady = true;
        if (saved && !selection.length) {
            storedImport = saved;
            const missingAny = ['ra2.mix', 'ra2md.mix', 'langmd.mix', 'language.mix'].some(f => !saved.top.has(f));
            showManifest(saved.top, `${saved.files} · ${formatSize(saved.bytes)}`, missingAny);
            resume.hidden = true;
            setStatus('ok', 'storedReadyTitle');
            setFolder('', 'storedReady', saved.folder, saved.files, formatSize(saved.bytes));
        } else if (!hasReadyFiles() && resume.hidden && engineReadyFlag) {
            setStatus('ok', 'browserReady');
        }
        setBusy(false, !hasReadyFiles() && resume.hidden);
    }
    await engineReady;
}
