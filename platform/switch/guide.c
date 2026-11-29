/* Applet-mode launch guide for VERA20K.
 *
 * Album / homebrew-menu launches are LibraryApplets; the full client (wgpu/NVK
 * + retail atlas) cannot run there, so the client must never start the game in
 * that domain. Instead this draws a couple of bundled guide pages with the
 * plain software framebuffer (no GPU service needed) and offers to install the
 * desktop forwarder, mirroring wiliwili's hint page.
 */
#include <switch.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "guide.h"

extern int ver20k_install_forwarder(void);

#define GUIDE_W 1280u
#define GUIDE_H 720u
#define GUIDE_BPP 4u
#define PAGE_BYTES ((size_t)GUIDE_W * GUIDE_H * GUIDE_BPP)

static unsigned char *load_page(const char *path) {
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    unsigned char *buf = (unsigned char *)malloc(PAGE_BYTES);
    if (!buf) { fclose(f); return NULL; }
    size_t n = fread(buf, 1, PAGE_BYTES, f);
    fclose(f);
    if (n != PAGE_BYTES) { free(buf); return NULL; }
    return buf;
}

static void present(Framebuffer *fb, const unsigned char *rgba) {
    u32 stride = 0;
    unsigned char *base = (unsigned char *)framebufferBegin(fb, &stride);
    if (!base) return;
    const size_t row = (size_t)GUIDE_W * GUIDE_BPP;
    if (stride == row) {
        memcpy(base, rgba, PAGE_BYTES);
    } else {
        u32 y;
        for (y = 0; y < GUIDE_H; ++y) {
            memcpy(base + (size_t)y * stride, rgba + (size_t)y * row, row);
        }
    }
    framebufferEnd(fb);
}

static void wait_any_exit(void) {
    PadState pad;
    padConfigureInput(1, HidNpadStyleSet_NpadStandard);
    padInitializeDefault(&pad);
    while (appletMainLoop()) {
        padUpdate(&pad);
        if (padGetButtonsDown(&pad) & HidNpadButton_Plus) break;
        svcSleepThread(16000000ULL);
    }
}

static int fail_console(const char *message, Framebuffer *fb, bool fb_open) {
    if (fb_open) framebufferClose(fb);
    consoleInit(NULL);
    printf("%s\n+ : exit\n", message);
    consoleUpdate(NULL);
    wait_any_exit();
    consoleExit(NULL);
    return -1;
}

int ver20k_applet_guide(void) {
    consoleExit(NULL);

    Framebuffer fb;
    if (R_FAILED(framebufferCreate(&fb, nwindowGetDefault(), GUIDE_W, GUIDE_H,
                                   PIXEL_FORMAT_RGBA_8888, 2))) {
        return fail_console("VERA20K: framebuffer unavailable in this launch mode.", &fb, false);
    }
    if (R_FAILED(framebufferMakeLinear(&fb))) {
        return fail_console("VERA20K: linear framebuffer unsupported here.", &fb, true);
    }
    if (R_FAILED(romfsInit())) {
        return fail_console("VERA20K: bundled guide resources (romfs) missing.", &fb, true);
    }

    unsigned char *pages[2];
    pages[0] = load_page("romfs:/page1.rgba");
    pages[1] = load_page("romfs:/page2.rgba");
    if (!pages[0] || !pages[1]) {
        free(pages[0]);
        free(pages[1]);
        romfsExit();
        return fail_console("VERA20K: guide images unreadable.", &fb, true);
    }

    PadState pad;
    padConfigureInput(1, HidNpadStyleSet_NpadStandard);
    padInitializeDefault(&pad);

    int page = 0;
    int result = 0;
    const unsigned char *shown = NULL;
    for (;;) {
        if (shown != pages[page]) {
            present(&fb, pages[page]);
            shown = pages[page];
        }
        padUpdate(&pad);
        u64 down = padGetButtonsDown(&pad);
        if (down & HidNpadButton_Plus) { result = 0; break; }
        if (down & HidNpadButton_B) {
            if (page == 0) { result = 0; break; }
            page = 0;
        }
        if (down & HidNpadButton_A) {
            if (page == 1) {
                int rc = ver20k_install_forwarder();
                result = (rc == 0) ? 1 : rc;
                break;
            }
            page = 1;
        }
        u64 nav = HidNpadButton_L | HidNpadButton_ZL | HidNpadButton_Left |
                  HidNpadButton_R | HidNpadButton_ZR | HidNpadButton_Right;
        if (down & nav) { page = page == 0 ? 1 : 0; }
        if (!appletMainLoop()) { result = 0; break; }
        svcSleepThread(16000000ULL);
    }

    free(pages[0]);
    free(pages[1]);
    romfsExit();
    framebufferClose(&fb);
    return result;
}
