// The Lock Cursor option in the browser: the Pointer Lock API takes the whole pointer,
// and the game moves its own cursor from the mouse's motion
// (`PlatformState::move_locked_cursor`).

// iPhone and iPad are left out. iOS WebKit has no `document.exitPointerLock`, so
// releasing threw on every frame and the page stayed black. An iPad says it is
// a Mac but has touch points.
const platformOf = navigator => navigator.userAgentData?.platform || navigator.platform || '';
const isMac = navigator => /^mac/i.test(platformOf(navigator));

function isAppleTouch(navigator) {
    return /^(iphone|ipad|ipod)/i.test(platformOf(navigator))
        || (isMac(navigator) && navigator.maxTouchPoints > 1);
}

export function pointerLockSupported(canvas) {
    const document = canvas.ownerDocument;
    const navigator = document.defaultView.navigator;
    return typeof canvas.requestPointerLock === 'function'
        && typeof document.exitPointerLock === 'function'
        && !isAppleTouch(navigator);
}

export function pointerLocked(canvas) {
    return canvas.ownerDocument.pointerLockElement === canvas;
}

// `unadjustedMovement` asks for raw mouse counts, so a fast flick into a screen
// edge does not arrive as one large jump. macOS keeps its acceleration, without
// which the cursor moves several times slower than the player is used to. A
// browser that refuses the option for any reason but a missing click locks
// the plain way; a missing click is retried by the next click in the game.
export function requestPointerLock(canvas) {
    if (pointerLocked(canvas)) return;
    const navigator = canvas.ownerDocument.defaultView.navigator;
    const plain = () => {
        try { canvas.requestPointerLock()?.catch?.(() => {}); } catch {}
    };
    if (isMac(navigator)) {
        plain();
        return;
    }
    try {
        const result = canvas.requestPointerLock({ unadjustedMovement: true });
        result?.catch?.(error => {
            if (error?.name !== 'NotAllowedError' && error?.name !== 'SecurityError' && !pointerLocked(canvas)) plain();
        });
    } catch (error) {
        if (error?.name !== 'NotAllowedError' && error?.name !== 'SecurityError') plain();
    }
}

export function exitPointerLock(canvas) {
    if (pointerLocked(canvas)) canvas.ownerDocument.exitPointerLock();
}
