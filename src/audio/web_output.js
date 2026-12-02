// The audio thread's side of web_output.rs: one AudioWorklet node plays the
// ring of mixed frames the main thread writes into the Wasm memory, and asks
// for more every REFILL_FRAMES it plays.
//
// With shared Wasm memory (the threaded build) the worklet reads the ring and
// both cursors in place. Otherwise each refill's new frames are copied to the
// worklet, which keeps its own ring and reports how far it has played.

const PROCESSOR = `
const REFILL_FRAMES = 1024;
class VeraOutput extends AudioWorkletProcessor {
    constructor() {
        super();
        this.samples = null;
        this.played = 0;
        this.port.onmessage = (event) => {
            const message = event.data;
            if (message.memory) {
                // In place: the ring and [read, written] live in the Wasm memory.
                this.samples = new Float32Array(message.memory.buffer, message.ring, message.frames * 2);
                this.cursor = new Uint32Array(message.memory.buffer, message.cursor, 2);
                this.frames = message.frames;
                this.copies = false;
            } else if (message.frames) {
                // Copied: this side keeps the ring and both cursors.
                this.samples = new Float32Array(message.frames * 2);
                this.cursor = new Uint32Array(2);
                this.frames = message.frames;
                this.copies = true;
            } else {
                const mask = this.frames - 1;
                const data = message.samples;
                for (let i = 0; i < data.length / 2; i++) {
                    const k = ((message.at + i) & mask) * 2;
                    this.samples[k] = data[i * 2];
                    this.samples[k + 1] = data[i * 2 + 1];
                }
                this.cursor[1] = (message.at + data.length / 2) >>> 0;
            }
        };
    }
    process(_inputs, outputs) {
        const out = outputs[0];
        const left = out[0];
        const right = out[1] || out[0];
        const n = left.length;
        let got = 0;
        if (this.samples) {
            const read = Atomics.load(this.cursor, 0);
            const written = Atomics.load(this.cursor, 1);
            got = Math.min((written - read) >>> 0, n);
            const mask = this.frames - 1;
            for (let i = 0; i < got; i++) {
                const k = ((read + i) & mask) * 2;
                left[i] = this.samples[k];
                right[i] = this.samples[k + 1];
            }
            Atomics.store(this.cursor, 0, (read + got) >>> 0);
            this.played += n;
            if (this.played >= REFILL_FRAMES) {
                this.played = 0;
                this.port.postMessage(this.copies ? this.cursor[0] : null);
            }
        }
        // A gap, never an overlap: a ring the main thread could not refill in
        // time plays silence until it catches up.
        for (let i = got; i < n; i++) {
            left[i] = 0;
            right[i] = 0;
        }
        return true;
    }
}
registerProcessor("vera-output", VeraOutput);
`;

export function startAudioOutput(context, memory, ring, frames, cursor, refill) {
    const shared = typeof SharedArrayBuffer !== "undefined" && memory.buffer instanceof SharedArrayBuffer;
    const output = { node: null, shared, memory, ring, frames, cursor, sent: 0 };
    const url = URL.createObjectURL(new Blob([PROCESSOR], { type: "text/javascript" }));
    context.audioWorklet.addModule(url).then(() => {
        URL.revokeObjectURL(url);
        const node = new AudioWorkletNode(context, "vera-output", {
            numberOfInputs: 0,
            numberOfOutputs: 1,
            outputChannelCount: [2],
        });
        if (shared) {
            node.port.onmessage = refill;
            node.port.postMessage({ memory, ring, frames, cursor });
        } else {
            node.port.onmessage = (event) => {
                // A grown memory replaces its buffer: view it again each time.
                new Uint32Array(memory.buffer, cursor, 1)[0] = event.data;
                refill();
            };
            node.port.postMessage({ frames });
        }
        node.connect(context.destination);
        output.node = node;
        refill();
    }).catch((error) => console.error("Browser audio output did not start:", error));
    return output;
}

// The frames up to `written` are in the ring; a copying output sends the new ones.
export function publishAudio(output, written) {
    if (output.shared || !output.node || output.sent === written) return;
    const mask = output.frames - 1;
    const count = (written - output.sent) >>> 0;
    const ring = new Float32Array(output.memory.buffer, output.ring, output.frames * 2);
    const samples = new Float32Array(count * 2);
    for (let i = 0; i < count; i++) {
        const k = ((output.sent + i) & mask) * 2;
        samples[i * 2] = ring[k];
        samples[i * 2 + 1] = ring[k + 1];
    }
    output.node.port.postMessage({ samples, at: output.sent }, [samples.buffer]);
    output.sent = written;
}
