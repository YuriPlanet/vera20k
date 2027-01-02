const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const test = require('node:test');

const source = readFileSync(join(__dirname, '../../../src/app/leaf/map_library.js'));
const library = import('data:text/javascript;base64,' + source.toString('base64'));
const key = 'maps/' + 'a'.repeat(64);

test('the public catalog and a map can exceed the lobby message budget', async t => {
    const {readLibrary} = await library;
    const bytes = new Uint8Array(1024 * 1024 + 1);
    bytes[bytes.length - 1] = 42;
    const calls = [];
    t.mock.method(globalThis, 'fetch', async (path, options) => {
        calls.push(path);
        assert.equal(options.mode, 'same-origin');
        assert.equal(options.credentials, 'omit');
        assert.equal(options.redirect, 'error');
        assert.equal(options.headers, undefined);
        return new Response(bytes);
    });
    const progress = [];
    assert.deepEqual(await readLibrary('catalog', 32 * 1024 * 1024), bytes);
    assert.deepEqual(await readLibrary(key, bytes.length, size => progress.push(size)), bytes);
    assert.equal(progress.at(-1), bytes.length);
    assert.deepEqual(calls, ['/v1/library/catalog', '/v1/library/' + key]);
});

test('only library reads within the requested decoded byte limit are accepted', async t => {
    const {readLibrary} = await library;
    const mock = t.mock.method(globalThis, 'fetch', async () => new Response('unavailable', {status: 503}));
    for (const bad of ['../sessions', 'catalog?test', 'maps/abc', 'https://other.invalid/', key + '/']) {
        await assert.rejects(readLibrary(bad, 20), /Invalid/);
    }
    await assert.rejects(readLibrary('catalog', 32 * 1024 * 1024 + 1), /Invalid/);
    assert.equal(mock.mock.callCount(), 0);
    await assert.rejects(readLibrary('index', 20), /unavailable/);
    mock.mock.mockImplementation(async () => new Response(new ReadableStream({
        start(controller) {
            controller.enqueue(Uint8Array.of(1, 2));
            controller.enqueue(Uint8Array.of(3, 4));
            controller.close();
        }
    })));
    await assert.rejects(readLibrary(key, 3), /too large/);
    assert.deepEqual(await readLibrary('categories', 4), Uint8Array.of(1, 2, 3, 4));
});

test('Cancel also interrupts a download waiting for the first byte', async t => {
    const {readLibrary} = await library;
    t.mock.method(globalThis, 'fetch', (_, {signal}) => new Promise((_, reject) =>
        signal.addEventListener('abort', () => reject(new Error('aborted')))));
    await assert.rejects(readLibrary(key, 1024, () => false), /aborted/);
});

test('a cancelled partial map never reaches the chooser', async t => {
    const {readLibrary} = await library;
    t.mock.method(globalThis, 'fetch', async () => new Response(Uint8Array.of(1, 2)));
    await assert.rejects(readLibrary(key, 2, () => false), /cancelled/);
});
