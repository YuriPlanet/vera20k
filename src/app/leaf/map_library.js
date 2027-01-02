// Public library objects are larger than lobby messages and need no session.
// Keep the request on the game origin, even for a custom browser host.
export async function readLibrary(key, limit, progress) {
    if (!/^(catalog|categories|index|maps\/[0-9a-f]{64})$/.test(key) ||
        !Number.isSafeInteger(limit) || limit <= 0 || limit > 32 * 1024 * 1024) {
        throw new Error('Invalid map library request');
    }
    const controller = new AbortController();
    const timeout = setTimeout(() => controller.abort(), 60000);
    let size = 0;
    // A cancelled download may still be waiting for its first byte.
    const poll = progress && setInterval(() => {
        if (!progress(size)) controller.abort();
    }, 100);
    try {
        const response = await fetch('/v1/library/' + key, {
            mode: 'same-origin', credentials: 'omit', redirect: 'error', signal: controller.signal,
        });
        if (response.status !== 200 || !response.body) throw new Error('Library unavailable');
        const reader = response.body.getReader();
        const chunks = [];
        for (;;) {
            const { value, done } = await reader.read();
            if (done) break;
            size += value.byteLength;
            if (size > limit) throw new Error('Library response too large');
            if (progress && !progress(size)) throw new Error('Download cancelled');
            chunks.push(value);
        }
        const bytes = new Uint8Array(size);
        let offset = 0;
        for (const chunk of chunks) {
            bytes.set(chunk, offset);
            offset += chunk.byteLength;
        }
        return bytes;
    } finally {
        clearTimeout(timeout);
        if (poll) clearInterval(poll);
        controller.abort();
    }
}
