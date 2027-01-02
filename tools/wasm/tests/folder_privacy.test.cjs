// Exercise the launcher's real event handlers with in-memory folders. The
// release check sets PLAY_REGIONAL_PACKAGE to test the final, split host too.
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const vm = require('node:vm');
const test = require('node:test');

const root = process.env.PLAY_REGIONAL_PACKAGE || join(__dirname, '..');
const source = readFileSync(join(root, 'host.js'), 'utf8').replace(/^import .*\n/gm, '');
const game = {'ra2.mix': 2, 'RA2MD.MIX': 1};
const noop = () => {};

async function fixture(saved, picker = true) {
    const elements = new Map();
    function el(key) {
        if (!elements.has(key)) elements.set(key, {
            textContent: '', dataset: {}, hidden: ['#resume', '#remember-option'].includes(key),
            classList: {add: noop, remove: noop, toggle: noop}, firstElementChild: {style: {}},
            closest: () => ({}), focus: noop, setAttribute: noop, removeAttribute: noop,
            addEventListener(name, fn) { this[name] = fn; },
        });
        return elements.get(key);
    }
    const f = {el, saved, allow: true, read: [], scanned: [], removed: [], copied: [], requests: [], mounted: []};
    function entry(name, data) {
        if (typeof data === 'number') return {kind:'file', name, async getFile() {
            f.read.push(name);
            return {size:data, stream: () => ({pipeTo: dest => f.copied.push(dest)})};
        }};
        return {kind:'directory', name, *values() {
            f.scanned.push(name);
            for (const [child, value] of Object.entries(data)) yield entry(child, value);
        }};
    }
    f.folder = data => entry('chosen', data);
    const shortcut = {
        open(name) {
            if (name !== 'vera20k-wasm-launcher') throw Error('No user saves or replays in this fixture');
            const request = {result:{close:noop, transaction() {
                const tx = {objectStore() {
                    const get = op => {
                        const r = {transaction:tx};
                        queueMicrotask(() => {r.result = op(); r.onsuccess?.();});
                        return r;
                    };
                    setImmediate(() => tx.oncomplete());
                    return {
                        get: key => get(() => f.saved),
                        put: item => get(() => {f.saved = item;}),
                        delete: key => get(() => {f.saved = undefined;}),
                    };
                }};
                return tx;
            }}};
            queueMicrotask(() => request.onsuccess());
            return request;
        },
    };
    const storage = {getDirectory: async () => ({
        removeEntry(name, opts) {
            if (f.blocked) throw Error('busy');
            f.removed.push([name,opts.recursive]);
        },
        getDirectoryHandle: name => ({
            getDirectoryHandle: sub => ({getFileHandle: file => ({createWritable: () => sub+'/'+file})}),
            getFileHandle: file => ({createWritable: () => file}),
        }),
    })};
    const window = {addEventListener:noop, confirm: () => f.allow, close:noop};
    if (picker) window.showDirectoryPicker = async options => {
        f.permission = options.mode;
        return f.folder(f.input);
    };
    const navigator = {language:'en', gpu:{}, storage};
    const context = {
        window, navigator, showDirectoryPicker:window.showDirectoryPicker, indexedDB:shortcut,
        isSecureContext:true, localStorage:{getItem:()=>null}, document:{documentElement:{},
            querySelector:el, querySelectorAll:()=>[], addEventListener:noop}, location:{search:''},
        URLSearchParams, Blob, Response, DOMException, setTimeout:noop, clearTimeout:noop,
        init:noop, engine:{}, prepare_audio:noop, fonts_ready:noop, restore_user_file:noop,
        set_lock_cursor_override:noop, set_persistence_callbacks:noop, set_replay_callback:noop,
        mount_retail: files => f.mounted.push(...files.map(([path])=>path)),
        start_game: (canvas,show) => {f.exit = () => show('Exited');},
        fetch: async url => {f.requests.push(url); return new Response('fixture');},
    };
    await vm.runInNewContext('(async()=>{\n'+source+'\n})()',context);
    assert.equal(el('#pick').disabled, false, el('#status').textContent);
    f.requests.length = 0;
    f.pick = data => {f.input = data; return el('#pick').click();};
    f.drop = items => el('#drop').drop({dataTransfer:{items}});
    f.change = paths => {el('#files').files=paths.map(webkitRelativePath=>({webkitRelativePath,size:1}));return el('#files').change();};
    f.opt = on => {el('#remember').checked = on; return el('#remember').change();};
    f.locks = request => {navigator.locks = {request};};
    return f;
}

test('rejects a library, unrelated files, incomplete installs and empty archives before walking children', async () => {
    for (const input of [{library:game}, {'notes.ini':1,'audio.wav':1}, {'ra2md.mix':1}, {...game,'ra2.mix':0}]) {
        const f = await fixture();
        await f.pick({...input,private:{'notes.ini':1}});
        assert.equal(f.permission,'read');
        assert.deepEqual(f.scanned,['chosen']);
        assert.ok(f.read.every(name=>name.toLowerCase()==='ra2.mix'));
        assert.equal(f.el('#start').disabled,true);
        assert.equal(f.el('#remember-option').hidden,true);
        assert.equal(f.saved,undefined);
        assert.deepEqual(f.removed,[]);
        assert.deepEqual(f.requests,[]);
    }
});

test('only game resources reach browser storage, the original directory has no write methods', async () => {
    const f = await fixture();
    await f.pick({...game,'multi.mix':1,'readme.txt':1,'setup.exe':1,Taunts:{'sound.wav':3,'notes.txt':1}});
    assert.equal(f.el('#start').disabled,false);
    assert.equal(f.el('#remember').checked,false);
    await f.el('#start').click();
    assert.deepEqual(f.copied,['ra2.mix','RA2MD.MIX','Taunts/sound.wav']);
    assert.deepEqual(f.mounted,f.copied);
    assert.deepEqual(f.read,['ra2.mix','RA2MD.MIX','sound.wav']);
    assert.deepEqual(f.requests,[]);
    assert.equal(f.saved,undefined);
});

test('an invalid replacement clears the previous selection, including drag and directory input', async () => {
    const f = await fixture();
    const item = data => ({getAsFileSystemHandle:async()=>f.folder(data)});
    await f.drop([item(game)]);
    assert.equal(f.el('#start').disabled,false);
    await f.drop([item(game),item(game)]);
    assert.equal(f.el('#start').disabled,true);
    await f.drop([item({nested:game})]);
    assert.deepEqual(f.scanned,['chosen','chosen']);
    assert.equal(f.el('#start').disabled,true);
    const legacy = await fixture(undefined,false);
    for (const [paths,disabled] of [
        [['YR/ra2.mix','YR/RA2MD.MIX'],false], [['parent/YR/ra2.mix','parent/YR/ra2md.mix'],true],
        [['A/ra2.mix','B/ra2md.mix'],true], [['wrong/notes.ini'],true]]) {
        await legacy.change(paths);
        assert.equal(legacy.el('#start').disabled,disabled);
        assert.equal(legacy.el('#remember-option').hidden,true);
    }
});

test('legacy drops read every root batch and never open children of a parent directory', async () => {
    const f = await fixture(undefined,false);
    const drop = names => {
        const batches = names.map(name=>[{name,isFile:true,file:resolve=>resolve({size:1})}]);
        batches.push([{name:'extra',isDirectory:true,createReader:()=>{f.scanned.push('extra');return {readEntries:fn=>fn([])};}}]);
        return f.drop([{webkitGetAsEntry:()=>({isDirectory:true,createReader:()=>({readEntries:fn=>fn(batches.shift()||[])})})}]);
    };
    await drop(['file.ini']);
    assert.deepEqual(f.scanned,[]);
    assert.equal(f.el('#start').disabled,true);
    await drop(Object.keys(game));
    assert.equal(f.el('#start').disabled,false);
    assert.equal(f.saved,undefined);
});

test('legacy shortcuts retire unread, remembering requires opt-in and Continue checks read access', async () => {
    const f = await fixture({kind:'directory',name:'parent'});
    assert.equal(f.saved,undefined);
    assert.equal(f.el('#resume').hidden,true);
    await f.pick(game);
    assert.equal(f.saved,undefined);
    await f.opt(true);
    const modes = [];
    f.saved.handle.queryPermission = ({mode})=>{modes.push(mode);return 'prompt';};
    f.saved.handle.requestPermission = ({mode})=>{modes.push(mode);return 'denied';};
    const g = await fixture(f.saved);
    assert.equal(g.el('#resume').hidden,false);
    await g.el('#resume').click();
    assert.deepEqual(modes,['read','read']);
    assert.equal(g.el('#start').disabled,true);
    g.saved.handle.queryPermission = ()=>'granted';
    await g.el('#resume').click();
    assert.equal(g.el('#remember').checked,true);
    assert.equal(g.el('#start').disabled,false);
    await g.opt(false);
    assert.equal(g.saved,undefined);
});

test('cleanup requires confirmation and targets only the shortcut and imported copies', async () => {
    const f = await fixture();
    await f.pick(game);
    await f.opt(true);
    f.allow = false;
    await f.el('#clear-import').click();
    assert.ok(f.saved);
    assert.deepEqual(f.removed,[]);
    f.allow = true;
    await f.el('#clear-import').click();
    assert.deepEqual(f.removed,[['vera20k-game-files',true]]);
    assert.equal(f.saved,undefined);
    assert.equal(f.el('#start').disabled,true);
    assert.equal(f.el('#resume').hidden,true);
    assert.match(f.el('#folder-detail').textContent,/copies removed/);
});

test('a running game holds the import lock until exit', async () => {
    const f = await fixture();
    await f.pick(game);
    let held = false;
    f.locks(async (name,options,run) => {
        assert.equal(name,'vera20k-game-files');
        assert.equal(options.ifAvailable,true);
        held = true;
        try { await run({}); } finally { held = false; }
    });
    const started = f.el('#start').click();
    await new Promise(resolve=>setImmediate(resolve));
    assert.equal(held,true);
    assert.equal(f.el('#clear-import').disabled,true);
    f.exit();
    await started;
    assert.equal(held,false);
});

test('cleanup reports partial failure and avoids an import in use by another tab', async () => {
    const f = await fixture();
    await f.pick(game);
    await f.opt(true);
    f.locks((name,opts,run)=>run(null));
    await f.el('#clear-import').click();
    assert.deepEqual(f.removed,[]);
    assert.equal(f.saved,undefined);
    assert.match(f.el('#folder-detail').textContent,/incomplete/);
    assert.equal(f.el('#clear-import').disabled,false);
    f.locks((name,opts,run)=>run({}));
    f.blocked=true;
    await f.el('#clear-import').click();
    assert.match(f.el('#folder-detail').textContent,/incomplete/);
    f.blocked=false;
    await f.el('#clear-import').click();
    assert.deepEqual(f.removed,[['vera20k-game-files',true]]);
});
