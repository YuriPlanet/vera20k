// Regression tests for launcher UI flows, error states, i18n, drag-and-drop, and live stats.
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const vm = require('node:vm');
const test = require('node:test');

const source = readFileSync(join(__dirname, '../host.js'), 'utf8').replace(/^import .*\n/gm, '');
const game = {'ra2.mix': 2, 'RA2MD.MIX': 1};
const noop = () => {};

async function createFixture(options = {}) {
    const elements = new Map();
    const winListeners = new Map();
    const docListeners = new Map();
    const classes = new WeakMap();
    function el(key) {
        if (!elements.has(key)) {
            const set = new Set();
            const obj = {
                textContent: '',
                innerHTML: '',
                dataset: {},
                attrs: {},
                hidden: ['#resume', '#remember-option', '#online-stats', '#progress-panel', '#start'].includes(key),
                classList: {
                    add: name => set.add(name),
                    remove: name => set.delete(name),
                    toggle: (name, force) => {
                        if (force === undefined) set.has(name) ? set.delete(name) : set.add(name);
                        else if (force) set.add(name);
                        else set.delete(name);
                    },
                    contains: name => set.has(name),
                },
                firstElementChild: {style: {}},
                closest: () => ({}),
                focus: noop,
                setAttribute(name, value) { this.attrs[name] = value; },
                removeAttribute(name) { delete this.attrs[name]; },
                addEventListener(name, fn) { this[name] = fn; },
                contains: () => false,
                querySelector: () => null,
            };
            classes.set(obj, set);
            elements.set(key, obj);
        }
        return elements.get(key);
    }

    const f = {
        el,
        saved: options.saved,
        removed: [],
        fetches: [],
        winListeners,
        docListeners,
    };

    function entry(name, data) {
        if (typeof data === 'number') {
            return {
                kind: 'file',
                name,
                async getFile() {
                    return {size: data, stream: () => ({pipeTo: noop})};
                },
            };
        }
        return {
            kind: 'directory',
            name,
            *values() {
                for (const [child, value] of Object.entries(data)) yield entry(child, value);
            },
        };
    }
    f.folder = data => entry('Red Alert II', data);

    const shortcut = {
        open(name) {
            if (name !== 'vera20k-wasm-launcher') throw Error('no saves');
            const request = {
                result: {
                    close: noop,
                    transaction() {
                        const tx = {
                            objectStore() {
                                const op = fn => {
                                    const r = {transaction: tx};
                                    queueMicrotask(() => { r.result = fn(); r.onsuccess?.(); });
                                    return r;
                                };
                                setImmediate(() => tx.oncomplete());
                                return {
                                    get: () => op(() => f.saved),
                                    put: item => op(() => { f.saved = item; }),
                                    delete: () => op(() => { f.saved = undefined; }),
                                };
                            },
                        };
                        return tx;
                    },
                },
            };
            queueMicrotask(() => request.onsuccess());
            return request;
        },
    };

    const storage = {
        getDirectory: async () => ({
            removeEntry: async name => { f.removed.push(name); },
            getDirectoryHandle: async () => ({
                getDirectoryHandle: async () => ({getFileHandle: async () => ({createWritable: async () => ({})})}),
                getFileHandle: async () => ({createWritable: async () => ({})}),
            }),
        }),
    };

    const addListener = map => (name, fn) => {
        if (!map.has(name)) map.set(name, []);
        map.get(name).push(fn);
    };
    const emit = (map, name, event) => {
        const results = [];
        for (const fn of map.get(name) || []) results.push(fn(event));
        return Promise.all(results);
    };
    f.emitWindow = (name, event) => emit(winListeners, name, event);
    f.emitDocument = (name, event) => emit(docListeners, name, event);

    const win = {
        addEventListener: addListener(winListeners),
        confirm: () => true,
        close: noop,
        showDirectoryPicker: options.showDirectoryPicker || (async () => f.folder(f.input)),
    };
    const nav = {language: options.language || 'en', gpu: options.gpu === undefined ? {} : options.gpu, storage: options.storage || storage};
    const context = {
        window: win,
        navigator: nav,
        showDirectoryPicker: win.showDirectoryPicker,
        indexedDB: shortcut,
        isSecureContext: options.isSecureContext ?? true,
        localStorage: {getItem: () => null, setItem: noop},
        document: {
            documentElement: {},
            querySelector: el,
            querySelectorAll: () => [],
            addEventListener: addListener(docListeners),
        },
        location: options.location || {search: '', protocol: 'http:', hostname: 'localhost'},
        URLSearchParams,
        Blob,
        Response,
        DOMException,
        AbortSignal,
        setTimeout: noop,
        clearTimeout: noop,
        init: options.init || noop,
        engine: {},
        prepare_audio: noop,
        fonts_ready: options.fonts_ready || noop,
        restore_user_file: noop,
        set_lock_cursor_override: noop,
        set_persistence_callbacks: noop,
        set_replay_callback: noop,
        mount_retail: options.mount_retail || noop,
        start_game: options.start_game || noop,
        fetch: options.fetch || (async (url, init) => {
            f.fetches.push({url, init});
            return new Response(JSON.stringify({online: 12, in_game: 4, games_24h: 88}), {status: 200});
        }),
    };
    if (options.online) context.veraSocketOpen = noop;
    if (options.veraPlayGateway) context.veraPlayGateway = options.veraPlayGateway;
    if (options.locks) nav.locks = {request: options.locks};
    f.context = context;

    const ready = vm.runInNewContext('(async () => {\n' + source + '\n})()', context);
    f.ready = ready;
    if (!options.deferReady) {
        await ready;
        await new Promise(resolve => setImmediate(resolve));
    } else {
        await new Promise(resolve => setImmediate(resolve));
        await new Promise(resolve => setImmediate(resolve));
    }
    f.pick = data => { f.input = data; return el('#pick').click(); };
    return f;
}

test('resume click deletes missing remembered folder, unhides picker, and shows resumeGone', async () => {
    const missingHandle = {
        kind: 'directory',
        name: 'Old YR',
        queryPermission: async () => 'granted',
        async *values() {
            throw new DOMException('Gone', 'NotFoundError');
        },
    };
    const f = await createFixture({saved: {optIn: true, handle: missingHandle}});
    assert.equal(f.el('#resume').hidden, false);
    assert.equal(f.el('#pick').hidden, true);
    await f.el('#resume').click();
    assert.equal(f.saved, undefined);
    assert.equal(f.el('#resume').hidden, true);
    assert.equal(f.el('#pick').hidden, false);
    assert.match(f.el('#status').textContent, /no longer there/);
});

test('browse non-AbortError unhides status strip and reports readFailed on first visit', async () => {
    const f = await createFixture({
        showDirectoryPicker: async () => { throw new DOMException('Blocked', 'SecurityError'); },
    });
    assert.equal(f.el('#status-strip').hidden, true);
    await f.el('#pick').click();
    assert.equal(f.el('#status-strip').hidden, false);
    assert.match(f.el('#status').textContent, /Could not read the game folder/);
    assert.equal(f.el('#pick').disabled, false);
});

test('launch error keeps start and picker disabled, re-enables cleanup, and releases lock', async () => {
    let lockHeld = false;
    const f = await createFixture({
        mount_retail: async () => { throw new Error('in_use: tab'); },
        locks: async (name, opts, fn) => {
            lockHeld = true;
            try { return await fn({}); } finally { lockHeld = false; }
        },
    });
    await f.pick(game);
    assert.equal(f.el('#start').disabled, false);
    await f.el('#start').click();
    assert.equal(lockHeld, false);
    assert.equal(f.el('#start').disabled, true);
    assert.equal(f.el('#pick').disabled, true);
    assert.equal(f.el('#clear-import').disabled, false);
    assert.equal(f.el('#progress-panel').hidden, true);
    assert.match(f.el('#status').textContent, /another tab/);
});

test('dragging non-file page content does not activate drop overlay or wipe selected folder', async () => {
    const f = await createFixture();
    await f.pick(game);
    assert.equal(f.el('#start').disabled, false);
    await f.emitWindow('dragenter', {
        dataTransfer: {types: ['text/plain']},
        preventDefault: noop,
    });
    assert.equal(f.el('#drop').classList.contains('over'), false);
    await f.emitDocument('drop', {
        target: {},
        dataTransfer: {types: ['text/plain'], items: []},
        preventDefault: noop,
    });
    assert.equal(f.el('#start').disabled, false);
    assert.match(f.el('#folder-detail').textContent, /Red Alert II/);
});

test('language switch toggles aria-pressed, heroLead mode copy, and dynamic folder status', async () => {
    const single = await createFixture({online: false});
    assert.equal(single.el('#lang-en').attrs['aria-pressed'], 'true');
    assert.doesNotMatch(single.el('#hero-lead').textContent, /VERA Online/);
    await single.pick(game);
    single.el('#lang-zh').click();
    assert.equal(single.el('#lang-zh').attrs['aria-pressed'], 'true');
    assert.equal(single.el('#lang-en').attrs['aria-pressed'], 'false');
    assert.match(single.el('#status').textContent, /游戏文件夹已就绪/);
    assert.match(single.el('#folder-detail').textContent, /个文件/);

    const online = await createFixture({online: true});
    assert.match(online.el('#hero-lead').textContent, /VERA Online/);
});

test('loadLiveStats skips custom origins and fails over across regional gateways with redirect error', async () => {
    const custom = await createFixture({
        online: true,
        location: {search: '', protocol: 'https:', hostname: 'custom.example.com'},
    });
    assert.deepEqual(custom.fetches.filter(r => String(r.url).includes('/v1/stats')), []);
    assert.equal(custom.el('#online-stats').hidden, true);

    const calls = [];
    const regional = await createFixture({
        online: true,
        location: {search: '', protocol: 'https:', hostname: 'play.vera20k.org'},
        veraPlayGateway: {
            initial: () => 'wss://wss.vera20k.com',
            alternate: () => 'wss://wss-eu.vera20k.org',
        },
        fetch: async (url, init) => {
            if (!String(url).includes('/v1/stats')) return new Response('map', {status: 200});
            calls.push({url, redirect: init.redirect, credentials: init.credentials});
            if (url.startsWith('https://wss.vera20k.com')) throw new Error('offline');
            return new Response(JSON.stringify({online: 9, in_game: 3, games_24h: 42}), {status: 200});
        },
    });
    assert.equal(calls.length, 2);
    assert.equal(calls[0].url, 'https://wss.vera20k.com/v1/stats');
    assert.equal(calls[1].url, 'https://wss-eu.vera20k.org/v1/stats');
    assert.equal(calls[0].redirect, 'error');
    assert.equal(calls[1].credentials, 'omit');
    assert.equal(regional.el('#online-stats').hidden, false);
    assert.equal(regional.el('#stat-online').textContent, '9');
    assert.equal(regional.el('#stat-ingame').textContent, '3');
    assert.equal(regional.el('#stat-games').textContent, '42');
});

test('stored OPFS import enables 1-click launch without re-copying or removing files', async () => {
    const mounted = [];
    let removed = 0;
    const makeFile = (name, size, text = '') => ({
        kind: 'file',
        name,
        async getFile() { return {size, text: async () => text}; },
    });
    const receipt = JSON.stringify({v: 1, folder: 'Red Alert II', files: 3, bytes: 1_800_000_000});
    const storedFiles = new Map([
        ['.vera20k-import.json', makeFile('.vera20k-import.json', receipt.length, receipt)],
        ['ra2.mix', makeFile('ra2.mix', 100)],
        ['ra2md.mix', makeFile('ra2md.mix', 200)],
        ['Taunts', {
            kind: 'directory',
            name: 'Taunts',
            async *values() { yield makeFile('taunt.wav', 50); },
        }],
    ]);
    const opfsFolder = {
        async getFileHandle(name) {
            if (!storedFiles.has(name)) throw new DOMException('Missing', 'NotFoundError');
            return storedFiles.get(name);
        },
        async removeEntry(name) { storedFiles.delete(name); },
        async *values() { for (const child of storedFiles.values()) yield child; },
    };
    const storage = {
        async getDirectory() {
            return {
                async removeEntry() { removed++; },
                async getDirectoryHandle(name) {
                    assert.equal(name, 'vera20k-game-files');
                    return opfsFolder;
                },
            };
        },
    };
    const f = await createFixture({
        storage,
        mount_retail: files => { mounted.push(...files.map(([p]) => p)); },
    });
    assert.equal(f.el('#start').disabled, false);
    assert.equal(f.el('#start').hidden, false);
    assert.match(f.el('#status').textContent, /Game files ready/);
    assert.match(f.el('#folder-detail').textContent, /saved in browser/);
    await f.el('#start').click();
    assert.equal(removed, 0);
    assert.deepEqual(mounted, ['ra2.mix', 'ra2md.mix', 'Taunts/taunt.wav']);
});

test('folder picker unlocks and progress bar updates while Wasm engine is still downloading', async () => {
    let resolveInit;
    const initPromise = new Promise(resolve => { resolveInit = resolve; });
    const f = await createFixture({
        deferReady: true,
        init: () => initPromise,
    });
    // Picker is already enabled while init() is still in flight.
    assert.equal(f.el('#pick').disabled, false);
    f.context.__veraEngineProgress(8 * 1048576, 16 * 1048576);
    assert.equal(f.el('#progress-panel').hidden, false);
    assert.equal(f.el('#progress-count').textContent, '8.0 MB / 16.0 MB');
    assert.equal(f.el('#progress-pct').textContent, '50%');
    // Pick folder while engine downloads: Play stays gated until init finishes so audio runs in click gesture.
    await f.pick(game);
    assert.equal(f.el('#start').hidden, false);
    assert.equal(f.el('#start').disabled, true);
    resolveInit();
    await f.ready;
    assert.equal(f.el('#start').disabled, false);
    assert.equal(f.el('#progress-panel').hidden, true);
    await f.el('#start').click();
    assert.equal(f.el('#progress-panel').hidden, true);
});

test('stored OPFS launch recovers cleanly when files are evicted or incomplete before Play', async () => {
    const makeFile = (name, size, text = '') => ({
        kind: 'file',
        name,
        async getFile() { return {size, text: async () => text}; },
    });
    const receipt = JSON.stringify({v: 1, folder: 'Red Alert II', files: 3, bytes: 1_800_000_000});
    const storedFiles = new Map([
        ['.vera20k-import.json', makeFile('.vera20k-import.json', receipt.length, receipt)],
        ['ra2.mix', makeFile('ra2.mix', 100)],
        ['ra2md.mix', makeFile('ra2md.mix', 200)],
        ['langmd.mix', makeFile('langmd.mix', 50)],
    ]);
    let evicted = false;
    const opfsFolder = {
        async getFileHandle(name) {
            if (!storedFiles.has(name)) throw new DOMException('Missing', 'NotFoundError');
            return storedFiles.get(name);
        },
        async removeEntry(name) { storedFiles.delete(name); },
        async *values() { for (const child of storedFiles.values()) yield child; },
    };
    const storage = {
        async getDirectory() {
            return {
                async removeEntry() {},
                async getDirectoryHandle() {
                    if (evicted) throw new DOMException('Evicted', 'NotFoundError');
                    return opfsFolder;
                },
            };
        },
    };
    const f = await createFixture({storage});
    assert.equal(f.el('#start').disabled, false);
    evicted = true;
    await f.el('#start').click();
    assert.equal(f.el('#start').disabled, true);
    assert.equal(f.el('#pick').disabled, false);
    assert.equal(f.el('#pick').hidden, false);
    assert.match(f.el('#status').textContent, /incomplete/);
});

test('engine init failure is not overwritten by concurrent storage checks or clearImportedFiles', async () => {
    const f = await createFixture({
        init: async () => { throw new Error('wasm load failed'); },
    });
    assert.match(f.el('#status').textContent, /wasm load failed/);
    assert.equal(f.el('#pick').disabled, true);
    assert.equal(f.el('#clear-import').disabled, false);
    await f.el('#clear-import').click();
    assert.match(f.el('#status').textContent, /wasm load failed/);
    assert.equal(f.el('#pick').disabled, true);
});

test('browser without WebGPU or insecure context shows native download link and skips Wasm download', async () => {
    let initCalls = 0;
    const noGpu = await createFixture({
        gpu: null,
        init: () => { initCalls++; },
    });
    assert.equal(initCalls, 0);
    assert.equal(noGpu.el('#download-app').hidden, false);
    assert.equal(noGpu.el('#pick').hidden, true);
    assert.match(noGpu.el('#status').textContent, /WebGPU/);

    const insecure = await createFixture({
        isSecureContext: false,
        init: () => { initCalls++; },
    });
    assert.equal(initCalls, 0);
    assert.equal(insecure.el('#download-app').hidden, false);
    assert.match(insecure.el('#status').textContent, /HTTPS/);
});
