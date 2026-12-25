import init, { fonts_ready, mount_retail, prepare_audio, restore_user_file, set_lock_cursor_override, set_persistence_callbacks, set_replay_callback, start_game } from './pkg/vera20k.js';
// Only a --threads package exports initThreadPool.
import * as engine from './pkg/vera20k.js';

const $ = selector => document.querySelector(selector);
const status = $('#status');
const storageStatus = $('#storage');
const picker = $('#files');
const pick = $('#pick');
const resume = $('#resume');
const resumeLabel = $('#resume-label');
const fullscreen = $('#fullscreen');
const diagnostics = $('#diagnostics');
const downloadLog = $('#download-log');
const drop = $('#drop');
const start = $('#start');
const canvas = $('#game');
const launcher = $('#launcher');
const hud = $('#hud');
const progress = $('#progress');
const folderDetail = $('#folder-detail');
const fileTotal = $('#file-total');
const steps = { browser: $('#step-browser'), folder: $('#step-folder'), start: $('#step-start') };
// Ignore executable installers and development metadata. The same formats
// may also appear in nested game resource folders.
const RESOURCE = /\.(mix|mmx|yrm|map|ini|pkt|csf|fnt|wav|aud|shp|pal|vxl|hva|tmp|pcx|bik)$/i;
// Red Alert 2's own map archive: the engine never mounts it, so it would only hold memory.
const UNUSED = /^multi\.mix$/i;

const TEXT = {
    en: {
        tagline: 'Yuri’s Revenge · Web edition',
        browserTitle: 'Check browser', folderTitle: 'Import game files', startTitle: 'Start game',
        dropHint: 'Drop your game folder here', dropSub: 'or click to choose it',
        manifest: 'GAME FILES', filesLabel: 'Files', present: 'found', absent: 'missing',
        pick: 'Choose game folder', start: 'Start game',
        engineLoading: 'Loading engine…',
        browserReady: 'Engine ready. Choose your Yuri’s Revenge folder.',
        insecure: 'Open this page over HTTPS or from localhost; WebGPU needs a secure page.',
        noGpu: 'This browser has no WebGPU. Use a recent Chrome or Edge.',
        engineFailed: error => `Could not load the engine: ${error}`,
        notIsolated: 'This multi-threaded build needs COOP and COEP headers; the site is not sending them.',
        reading: 'Reading folder…',
        found: folder => `Using the game folder inside “${folder}”.`,
        noFiles: 'No game files found in that folder. Pick the Yuri’s Revenge install folder.',
        notYr: 'ra2md.mix was not found; this may not be a Yuri’s Revenge folder.',
        startReady: 'Ready. Click Start game.',
        importing: (n, total, name) => `Copying to browser storage ${n}/${total}: ${name}`,
        inUse: 'The game files are open in another tab of this site. Close it, then reload this page.',
        audioUnavailable: error => `Audio unavailable: ${error}`,
        startFailed: error => `Could not start: ${error}. Reload the page to try again.`,
        helpTitle: 'Help', helpHeading: 'Where is my game folder?', close: 'Close',
        help1: 'Pick the Yuri’s Revenge install folder: the one that contains <code>ra2md.mix</code> and <code>ra2.mix</code>.',
        help2: 'Steam / EA app installs usually live under <code>Command and Conquer Red Alert II</code> in the library folder.',
        help3: 'Choosing a parent folder is fine — the game folder inside it is found automatically.',
        help4: 'Nothing is uploaded. At each start the game files are copied into this site’s browser storage and read from there as the game needs them; Chrome and Edge remember the folder for next time.',
        help5: 'Needs WebGPU: a recent Chrome or Edge works best. Large installs need as much free disk space.',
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
        language: '中文',
        resume: folder => `Continue with “${folder}”`,
        resumeDenied: 'The browser was not allowed to read that folder. Choose it again.',
        resumeGone: 'The remembered folder is no longer there. Choose it again.',
        fullscreen: 'Start in full screen',
        diagnostics: 'Copy diagnostics', copied: 'Copied', copyFailed: 'Copy failed; see the browser console',
        downloadLog: 'Download log',
    },
    zh: {
        tagline: '尤里的复仇 · 网页版',
        browserTitle: '检查浏览器', folderTitle: '导入游戏资源', startTitle: '开始游戏',
        dropHint: '把游戏文件夹拖到这里', dropSub: '或点击此处选择',
        manifest: '游戏资源', filesLabel: '文件', present: '已找到', absent: '缺失',
        pick: '选择游戏文件夹', start: '开始游戏',
        engineLoading: '正在加载引擎…',
        browserReady: '引擎已就绪，请选择《尤里的复仇》游戏文件夹',
        insecure: '请通过 HTTPS 或 localhost 打开本页；WebGPU 需要安全页面。',
        noGpu: '当前浏览器不支持 WebGPU，请使用新版 Chrome 或 Edge。',
        engineFailed: error => `引擎加载失败：${error}`,
        notIsolated: '多线程版本需要 COOP 和 COEP 响应头，但当前网站没有发送。',
        reading: '正在读取文件夹…',
        found: folder => `已使用“${folder}”中的游戏目录。`,
        noFiles: '该文件夹中没有游戏文件，请选择《尤里的复仇》安装目录。',
        notYr: '未找到 ra2md.mix，这可能不是《尤里的复仇》目录。',
        startReady: '准备就绪，点击“开始游戏”',
        importing: (n, total, name) => `正在复制到浏览器存储 ${n}/${total}：${name}`,
        inUse: '游戏文件正在本站的另一个标签页中使用。请关闭它，然后刷新本页。',
        audioUnavailable: error => `音频不可用：${error}`,
        startFailed: error => `无法启动：${error}。请刷新页面重试。`,
        helpTitle: '帮助', helpHeading: '游戏文件夹在哪里？', close: '关闭',
        help1: '选择《尤里的复仇》安装目录，即包含 <code>ra2md.mix</code> 和 <code>ra2.mix</code> 的文件夹。',
        help2: 'Steam / EA app 版本通常位于游戏库中的 <code>Command and Conquer Red Alert II</code> 目录。',
        help3: '选择上一级文件夹也可以，会自动找到其中的游戏目录。',
        help4: '不会上传任何文件。每次开始时游戏文件会复制到本站的浏览器存储中，游戏需要时再从中读取；Chrome 和 Edge 会记住该文件夹，下次可直接使用。',
        help5: '需要 WebGPU，推荐使用新版 Chrome 或 Edge。完整安装需要同样多的可用磁盘空间。',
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
        language: 'English',
        modeSingle: '单人游戏。资源只在本机读取，不会上传。',
        modeOnline: '联机时可能共享所选地图，其它资源只在本机读取。',
        resume: folder => `继续使用“${folder}”`,
        resumeDenied: '浏览器未获准读取该文件夹，请重新选择。',
        resumeGone: '上次记住的文件夹已不存在，请重新选择。',
        fullscreen: '以全屏模式开始',
        diagnostics: '复制诊断信息', copied: '已复制', copyFailed: '复制失败，请查看浏览器控制台',
        downloadLog: '下载日志',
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
    $('#mode').textContent = lang === 'en' ? modeEnglish : TEXT.zh[online ? 'modeOnline' : 'modeSingle'];
    $('#lang').textContent = TEXT[lang].language;
    for (const [element, [key, args]] of live) render(element, key, args);
}
$('#lang').addEventListener('click', () => {
    lang = lang === 'en' ? 'zh' : 'en';
    try { localStorage.setItem('vera20k-lang', lang); } catch {}
    applyLanguage();
});
const help = $('#help');
$('#help-toggle').addEventListener('click', () => help.showModal());
help.addEventListener('click', event => { if (event.target === help) help.close(); });
applyLanguage();

fullscreen.closest('label').hidden = !document.fullscreenEnabled;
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
    say(status, key, ...args);
}
function setFolder(tone, key, ...args) {
    folderDetail.className = tone;
    if (key) say(folderDetail, key, ...args);
    else { live.delete(folderDetail); folderDetail.textContent = ''; }
}
const setStep = (step, state) => { step.dataset.state = state; };
// `top` is the set of lower-case file names directly in the game folder, or null when unknown.
function showManifest(top, total = '—') {
    for (const cell of document.querySelectorAll('#checks [data-file]')) {
        if (!top) { live.delete(cell); cell.className = 'idle'; cell.textContent = '—'; continue; }
        const present = top.has(cell.dataset.file);
        cell.className = present ? 'ok' : 'missing';
        say(cell, present ? 'present' : 'absent');
    }
    fileTotal.className = top ? '' : 'idle';
    fileTotal.textContent = total;
}
// The red plate always marks the next thing to do.
function ready(canStart) {
    start.disabled = !canStart;
    start.classList.toggle('primary', canStart);
    pick.classList.toggle('primary', !canStart && resume.hidden);
    pick.classList.toggle('secondary', canStart);
}

let started = false;
let hudTimer;
const show = message => {
    if (message === 'Exited') { void finishExit(); return; }
    if (!started) {
        live.delete(status);
        status.textContent = message;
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
async function finishExit() {
    if (exiting) return;
    exiting = true;
    clearTimeout(hudTimer);
    canvas.hidden = true;
    hud.hidden = false;
    hud.classList.remove('fade');
    say(hud, 'exiting');
    await Promise.all([saveQueue, replayQueue]);
    if (replayFallback) {
        launcher.classList.remove('leaving');
        launcher.hidden = false;
        start.disabled = true;
        $('#local-replays').open = true;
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
        $('#replay-status').textContent = '';
    }).catch(error => {
        // Offer the latest failed write for manual export without misreporting
        // a settings/save failure. Earlier failed segments are not durable.
        replayFallback = replay;
        setReplayDownload(replayFallback);
        say($('#replay-status'), 'replaySaveFailed', error.message || String(error));
    }).finally(() => { replayPending--; });
}

// Resources to import, as [path below the game folder, File].
let selection = [];
const formatSize = bytes => bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`;

// `entries` hold paths relative to what the player picked or dropped. The game folder is
// the shallowest one holding ra2md.mix, so a parent folder works too.
function choose(entries) {
    const depth = path => path.split('/').length;
    const key = entries.filter(([path]) => /(^|\/)ra2md\.mix$/i.test(path)).sort((a, b) => depth(a[0]) - depth(b[0]))[0];
    let root;
    if (key) root = key[0].slice(0, key[0].length - 'ra2md.mix'.length);
    else {
        // Without a marker, drop the picked folder's own name as before.
        const first = entries[0]?.[0].split('/')[0];
        root = entries.length && entries.every(([path]) => path.startsWith(`${first}/`)) ? `${first}/` : '';
    }
    selection = entries
        .filter(([path]) => path.startsWith(root))
        .map(([path, file]) => [path.slice(root.length), file])
        .filter(([path]) => RESOURCE.test(path) && !UNUSED.test(path));

    if (!selection.length) {
        showManifest(null);
        setFolder('err', 'noFiles');
        setStatus('err', 'noFiles');
        setStep(steps.folder, 'error');
        setStep(steps.start, 'waiting');
        ready(false);
        return false;
    }
    const top = new Set(selection.filter(([path]) => !path.includes('/')).map(([path]) => path.toLowerCase()));
    const bytes = selection.reduce((sum, [, file]) => sum + file.size, 0);
    showManifest(top, `${selection.length} · ${formatSize(bytes)}`);
    const subfolder = root.replace(/\/$/, '');
    const nested = key && subfolder && subfolder !== entries[0][0].split('/')[0] ? subfolder : '';
    if (!key) setFolder('warn', 'notYr');
    else if (nested) setFolder('', 'found', nested);
    else setFolder('');
    setStatus('ok', 'startReady');
    setStep(steps.folder, key ? 'done' : 'warn');
    setStep(steps.start, 'active');
    resume.hidden = true;
    ready(true);
    start.focus();
    return true;
}
const folderError = error => { folderDetail.className = 'err'; folderDetail.textContent = String(error); };

// Chrome and Edge can keep a read handle to the game folder between visits. It lives in its
// own database so the user-data database keeps its schema; only the handle is stored, never files.
const canRemember = 'showDirectoryPicker' in window;
let remembered;
function folderStore(mode, operation) {
    return new Promise((resolve, reject) => {
        const request = indexedDB.open('vera20k-wasm-launcher', 1);
        request.onupgradeneeded = () => request.result.createObjectStore('folders');
        request.onerror = () => reject(request.error);
        request.onsuccess = () => {
            const db = request.result;
            const result = operation(db.transaction('folders', mode).objectStore('folders'));
            result.transaction.oncomplete = () => { db.close(); resolve(result.result); };
            result.transaction.onerror = result.transaction.onabort = () => { db.close(); reject(result.transaction.error); };
        };
    });
}
const rememberFolder = handle => folderStore('readwrite', store => store.put(handle, 'game')).catch(() => {});
async function readDirectory(handle, prefix = `${handle.name}/`, out = []) {
    for await (const child of handle.values()) {
        if (child.kind === 'file') out.push([prefix + child.name, await child.getFile()]);
        else await readDirectory(child, `${prefix}${child.name}/`, out);
    }
    return out;
}
async function openFolder(handle) {
    setFolder('', 'reading');
    if (choose(await readDirectory(handle))) rememberFolder(handle);
}

async function dropped(items) {
    const out = [];
    async function walk(entry) {
        if (entry.isFile) {
            out.push([entry.fullPath.replace(/^\//, ''), await new Promise((resolve, reject) => entry.file(resolve, reject))]);
            return;
        }
        const reader = entry.createReader();
        for (;;) {
            const batch = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
            if (!batch.length) break;
            for (const child of batch) await walk(child);
        }
    }
    for (const entry of items) await walk(entry);
    return out;
}

// The engine reads the game files on demand from the origin private file system, so they are
// never held whole in memory (docs/en/wasm.md "Game files"). A picked folder is not there: copy the
// chosen files in, fresh at each start so two installs never mix, then mount the copies.
const STORAGE_FOLDER = 'vera20k-game-files';
async function copyToStorage(onFile) {
    const root = await navigator.storage.getDirectory();
    try { await root.removeEntry(STORAGE_FOLDER, { recursive: true }); }
    catch (error) { if (error.name !== 'NotFoundError') throw error; }
    const folder = await root.getDirectoryHandle(STORAGE_FOLDER, { create: true });
    const files = [];
    for (const [index, [path, file]] of selection.entries()) {
        onFile(index, path, file);
        const parts = path.split('/');
        let directory = folder;
        for (const part of parts.slice(0, -1)) directory = await directory.getDirectoryHandle(part, { create: true });
        const handle = await directory.getFileHandle(parts.at(-1), { create: true });
        // pipeTo closes the writable, which publishes the file.
        await file.stream().pipeTo(await handle.createWritable());
        files.push([path, handle]);
    }
    return files;
}
const inUse = error => error?.name === 'NoModificationAllowedError' || String(error?.message).startsWith('in_use:');

async function launch() {
    // Requested inside the click, before any await. Full screen puts the page edge at the screen
    // edge, so edge scrolling works; the engine keeps drawing its own cursor.
    if (fullscreen.checked && !document.fullscreenElement) {
        document.documentElement.requestFullscreen({ navigationUI: 'hide' }).catch(() => {});
    }
    start.disabled = true;
    pick.disabled = true;
    picker.disabled = true;
    drop.setAttribute('aria-disabled', 'true');
    try {
        try { prepare_audio(); } catch (error) { show(TEXT[lang].audioUnavailable(error)); }
        progress.hidden = false;
        const bar = progress.firstElementChild;
        const total = selection.reduce((sum, [, file]) => sum + file.size, 0) || 1;
        let done = 0;
        const files = await copyToStorage((index, path, file) => {
            setStatus('busy', 'importing', index + 1, selection.length, path);
            bar.style.width = `${(100 * done / total).toFixed(1)}%`;
            done += file.size;
        });
        bar.style.width = '100%';
        await mount_retail(files);
        // The engine began fetching its first fonts when it loaded.
        await fonts_ready();
        set_lock_cursor_override(lockCursor);
        start_game(canvas, show);
        started = true;
        launcher.classList.add('leaving');
        setTimeout(() => { if (!exiting || !replayFallback) launcher.hidden = true; }, 400);
        canvas.focus();
    } catch (error) {
        setStep(steps.start, 'error');
        if (inUse(error)) setStatus('err', 'inUse');
        else setStatus('err', 'startFailed', String(error));
    }
}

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

    if (!isSecureContext || !navigator.gpu) {
        setStep(steps.browser, 'error');
        setStatus('err', isSecureContext ? 'noGpu' : 'insecure');
    } else {
        setStep(steps.browser, 'done');
        setStep(steps.folder, 'active');
        setStatus('ok', 'browserReady');
        pick.disabled = false;
        picker.disabled = false;
        drop.setAttribute('aria-disabled', 'false');
        const browse = async () => {
            if (picker.disabled) return;
            if (!canRemember) { picker.click(); return; }
            let handle;
            try { handle = await showDirectoryPicker({ id: 'vera20k-game', mode: 'read' }); }
            catch (error) { if (error.name !== 'AbortError') folderError(error); return; }
            try { await openFolder(handle); } catch (error) { folderError(error); }
        };
        if (canRemember) {
            folderStore('readonly', store => store.get('game')).then(handle => {
                if (!handle || selection.length) return;
                remembered = handle;
                say(resumeLabel, 'resume', handle.name);
                resume.hidden = false;
                ready(false);
            }).catch(() => {});
        }
        resume.addEventListener('click', async () => {
            try {
                if (await remembered.queryPermission({ mode: 'read' }) !== 'granted'
                    && await remembered.requestPermission({ mode: 'read' }) !== 'granted') {
                    setFolder('warn', 'resumeDenied');
                    return;
                }
                await openFolder(remembered);
            } catch (error) {
                if (error.name !== 'NotFoundError') { folderError(error); return; }
                folderStore('readwrite', store => store.delete('game')).catch(() => {});
                resume.hidden = true;
                ready(false);
                setFolder('warn', 'resumeGone');
            }
        });
        pick.addEventListener('click', browse);
        drop.addEventListener('click', browse);
        drop.addEventListener('keydown', event => {
            if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); browse(); }
        });
        picker.addEventListener('change', () => {
            choose([...picker.files].map(file => [file.webkitRelativePath || file.name, file]));
        });
        // A drop outside the zone would otherwise make the browser open the file.
        for (const type of ['dragover', 'drop']) document.addEventListener(type, event => event.preventDefault());
        drop.addEventListener('dragover', () => drop.classList.add('over'));
        drop.addEventListener('dragleave', event => {
            if (!drop.contains(event.relatedTarget)) drop.classList.remove('over');
        });
        drop.addEventListener('drop', async event => {
            drop.classList.remove('over');
            if (picker.disabled) return;
            // Entries and handles must be taken before the first await; the transfer expires afterwards.
            const list = [...event.dataTransfer.items];
            const handles = list.map(item => item.getAsFileSystemHandle?.().catch(() => null));
            const items = list.map(item => item.webkitGetAsEntry?.()).filter(Boolean);
            setFolder('', 'reading');
            try {
                if (choose(await dropped(items)) && handles.length === 1) {
                    const handle = await handles[0];
                    if (handle?.kind === 'directory') rememberFolder(handle);
                }
            } catch (error) { folderError(error); }
        });
        start.addEventListener('click', launch);
    }
} catch (error) {
    setStep(steps.browser, 'error');
    const unisolated = engine.initThreadPool && !globalThis.crossOriginIsolated;
    setStatus('err', 'engineFailed', unisolated ? TEXT[lang].notIsolated : String(error));
}
window.addEventListener('beforeunload', event => {
    if (pending || storageFailed || replayPending || replayFallback) { event.preventDefault(); event.returnValue = ''; }
});
