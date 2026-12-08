// One message channel and one timer that wake the event loop for the page's
// life (loop_wake.rs). winit makes a new channel, closure and timeout for every
// wake when the browser has no scheduler.postTask, and Safari keeps that
// garbage for gigabytes while the page holds the game's memory.
let wake = null;
let timer = 0;
let posted = false;
let wanted = false;
const channel = new MessageChannel();
channel.port1.onmessage = () => {
    posted = false;
    if (wanted) {
        wanted = false;
        wake();
    }
};
const fire = () => {
    timer = 0;
    wake();
};

export function installLoopWake(callback) {
    wake = callback;
}

export function loopWakeNow() {
    if (timer) {
        clearTimeout(timer);
        timer = 0;
    }
    wanted = true;
    if (!posted) {
        posted = true;
        channel.port2.postMessage(undefined);
    }
}

export function loopWakeIn(ms) {
    wanted = false;
    if (timer) clearTimeout(timer);
    timer = setTimeout(fire, ms);
}

export function loopSleep() {
    wanted = false;
    if (timer) {
        clearTimeout(timer);
        timer = 0;
    }
}

export function hasPostTask() {
    return typeof globalThis.scheduler?.postTask === "function";
}
