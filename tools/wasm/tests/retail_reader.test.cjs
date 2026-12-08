// The retail file reader's protocol (src/web/retail_reader.js): the page's
// thread and the reader worker over the shared control block. A Node worker
// thread stands in for the browser's Worker and fake handles for OPFS.
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {resolve} = require('node:path');
const {test} = require('node:test');
const {Worker: NodeWorker} = require('node:worker_threads');
const {resolveObjectURL} = require('node:buffer');

const root = resolve(__dirname, '../../..');
const helper = readFileSync(resolve(root, 'src/web/retail_reader.js'));

// Run the worker source with the browser globals it uses, and hand it
// sync access handles over the files posted to it.
const PRELUDE = `
const {parentPort} = require('node:worker_threads');
globalThis.postMessage = (message) => parentPort.postMessage(message);
globalThis.close = () => process.exit(0);
`;
const EPILOGUE = `
parentPort.on('message', (data) => {
  // The origin private file system the worker opens the posted paths in.
  const files = new Map(data.fakeFiles.map((file) => [file.name, file]));
  delete data.fakeFiles;
  // Node has a navigator of its own, which plain assignment does not replace.
  Object.defineProperty(globalThis, 'navigator', {configurable: true, value: {storage: {getDirectory: async () => ({
    async getDirectoryHandle() { throw new Error('no folders here'); },
    async getFileHandle(name) {
      const file = files.get(name);
      if (!file) throw Object.assign(new Error('no ' + name), {name: 'NotFoundError'});
      return {
        name,
        async createSyncAccessHandle() {
          if (file.busy) throw Object.assign(new Error('locked'), {name: 'NoModificationAllowedError'});
          return {
            getSize: () => file.bytes.length,
            read(view, {at}) {
              if (file.noShared && view.buffer instanceof SharedArrayBuffer) throw new TypeError('no shared views');
              const part = file.bytes.subarray(at, at + view.length);
              view.set(part);
              return part.length;
            },
            close() {},
          };
        },
      };
    },
  })}}});
  onmessage({data});
});
`;
// The page's side: every fake file sits at the root, under its name, and the
// worker gets the same files to open.
let fakeFiles = [];
Object.defineProperty(globalThis, 'navigator', {configurable: true, value: {storage: {getDirectory: async () => ({
  async resolve(file) { fakeFiles = [...fakeFiles.filter((f) => f.name !== file.name), file]; return [file.name]; },
})}}});
class ShimWorker {
    constructor(url) {
        this.queue = [];
        this.ready = resolveObjectURL(url).text().then((source) => {
            this.worker = new NodeWorker(PRELUDE + source + EPILOGUE, {eval: true});
            this.worker.on('message', (data) => this.onmessage?.({data}));
            this.worker.on('error', (error) => this.onerror?.({message: error.message, preventDefault() {}}));
            for (const message of this.queue) this.worker.postMessage(message);
        });
    }
    postMessage(message) {
        message = {...message, fakeFiles: fakeFiles.map(({name, bytes, busy, noShared}) => ({name, bytes, busy, noShared}))};
        if (this.worker) this.worker.postMessage(message);
        else this.queue.push(message);
    }
    terminate() {
        this.ready.then(() => this.worker.terminate());
    }
}
globalThis.Worker = ShimWorker;
const modulePromise = import('data:text/javascript;base64,' + helper.toString('base64'));

const pattern = (length, seed) => Uint8Array.from({length}, (_, i) => (i * 7 + seed) % 251);
const read = (reader, id, at, length) => {
    const into = new Uint8Array(length);
    reader.veraReadRetail(id, at, into);
    return into;
};

test('reads ranges of every mounted file, a long one in pieces, and closes on a new mount', async () => {
    const reader = await modulePromise;
    // Over the 4 MiB the shared buffer carries.
    const archive = pattern((5 << 20) + 3, 1);
    const sound = pattern(10, 2);
    const sizes = await reader.veraMountRetail([{name: 'ra2md.mix', bytes: archive}, {name: 'x.wav', bytes: sound}], 10);
    assert.deepEqual([...sizes], [archive.length, sound.length]);
    assert.deepEqual(read(reader, 11, 2, 5), sound.subarray(2, 7));
    assert.deepEqual(read(reader, 10, 100, 64), archive.subarray(100, 164));
    assert.deepEqual(read(reader, 10, 0, archive.length), archive);
    // A failed read answers with the reason, and the next read works.
    assert.throws(() => read(reader, 11, 8, 4), /the file ends at 10/);
    assert.throws(() => read(reader, 12, 0, 1), /closed by a later mount/);
    assert.deepEqual(read(reader, 11, 0, 3), sound.subarray(0, 3));

    await reader.veraMountRetail([{name: 'other.mix', bytes: pattern(4, 3)}], 20);
    assert.throws(() => read(reader, 10, 0, 1), /closed by a later mount/);
    assert.deepEqual(read(reader, 20, 0, 4), pattern(4, 3));
    await reader.veraMountRetail([], 21);
    assert.throws(() => read(reader, 20, 0, 1), /No game files are open/);
});

test('a file another page holds rejects the mount with in_use', async () => {
    const reader = await modulePromise;
    await assert.rejects(
        reader.veraMountRetail([{name: 'ra2.mix', bytes: pattern(4, 0)}, {name: 'ra2md.mix', bytes: pattern(4, 0), busy: true}], 30),
        (error) => error instanceof Error && error.message.startsWith('in_use: ra2md.mix'),
    );
    assert.throws(() => read(reader, 30, 0, 1), /No game files are open/);
});

test('a browser whose read takes no shared view reads through a copy', async () => {
    const reader = await modulePromise;
    const bytes = pattern(100, 4);
    await reader.veraMountRetail([{name: 'a.mix', bytes, noShared: true}], 40);
    assert.deepEqual(read(reader, 40, 10, 90), bytes.subarray(10));
    assert.deepEqual(read(reader, 40, 0, 5), bytes.subarray(0, 5));
    await reader.veraMountRetail([], 41);
});
