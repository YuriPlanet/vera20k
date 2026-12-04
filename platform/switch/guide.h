#pragma once

#ifdef __cplusplus
extern "C" {
#endif

/*
 * Show the applet-mode launch guide (bundled RGBA pages, software framebuffer;
 * no GPU/NVK). Returns:
 *    0 = user chose to exit
 *    1 = user chose "install desktop icon"
 *   <0 = the guide could not be shown (falls back to console text)
 */
int ver20k_applet_guide(void);

#ifdef __cplusplus
}
#endif
