//! Transient controls share the dashboard's window and input routing.
use super::{Button, Canvas, Menu, Mode, PanelRect, paint::*, tr};

impl Canvas<'_> {
    pub(super) fn dropdown(&mut self, menu: Menu, title: &str) {
        let b = Button::Menu(menu);
        let s = self.ui.scale;
        let r = self.ui.button(b);
        let open = self.model.dashboard.menu == Some(menu);
        let edge = if open || self.hovered(b) {
            self.theme.accent
        } else {
            0x60646b
        };
        let bg = if open {
            self.theme.selected
        } else if self.hovered(b) {
            HOVER
        } else if menu == Menu::Modes {
            WELL
        } else {
            CONTROL
        };
        self.frame(r, edge, bg);
        self.label(
            PanelRect::new(r.x + 10. * s, r.y, r.w - 38. * s, r.h),
            title,
            INK,
            13.,
            menu == Menu::Modes,
            false,
        );
        let up = (menu == Menu::Guide) != open;
        self.icon(
            [r.right() - 15. * s, r.y + r.h * 0.5],
            if up {
                &["   ##   ", "  ####  ", " ##  ## ", "##    ##"]
            } else {
                &["##    ##", " ##  ## ", "  ####  ", "   ##   "]
            },
            1.1,
            BODY,
        );
    }

    pub(super) fn popup(&mut self, menu: Menu) {
        let s = self.ui.scale;
        let panel = self.ui.menu(menu);
        self.fill(
            PanelRect::new(panel.x + 2. * s, panel.y + 3. * s, panel.w, panel.h),
            0x141519,
        );
        self.frame(panel, 0x626770, 0x303339);
        let model = self.model;
        match menu {
            Menu::Modes => {
                for mode in Mode::ALL {
                    let b = Button::Mode(mode);
                    let r = self.ui.button(b);
                    let selected = mode == model.mode;
                    if self.hovered(b) || selected {
                        self.fill(
                            r,
                            if self.hovered(b) {
                                HOVER
                            } else {
                                self.theme.selected
                            },
                        );
                    }
                    if selected {
                        self.fill(PanelRect::new(r.x, r.y, 3. * s, r.h), self.theme.accent);
                    }
                    let split = r.w * 0.44;
                    self.label(
                        PanelRect::new(r.x + 10. * s, r.y, split - 14. * s, r.h),
                        &mode.title(),
                        if selected { self.theme.highlight } else { INK },
                        12.6,
                        selected,
                        false,
                    );
                    self.label(
                        PanelRect::new(r.x + split, r.y, r.w - split - 6. * s, r.h),
                        &mode.description(),
                        MUTED,
                        11.9,
                        false,
                        false,
                    );
                }
            }
            Menu::Guide => {
                for (b, key) in [
                    (Button::Guide, "VERA:StreamGuide"),
                    (
                        Button::Preview,
                        if model.guide.preview {
                            "VERA:StreamEndPreview"
                        } else {
                            "VERA:StreamPreview"
                        },
                    ),
                    (Button::CopyGuide, "VERA:StreamCopyGuide"),
                ] {
                    if model.live && b == Button::Preview {
                        continue;
                    }
                    let r = self.ui.button(b);
                    if self.hovered(b) {
                        self.fill(r, self.theme.selected);
                    }
                    if b == Button::Guide {
                        self.frame(
                            PanelRect::new(r.x + 8. * s, r.y + 8. * s, 14. * s, 14. * s),
                            if model.guide.hidden {
                                DIM
                            } else {
                                self.theme.accent
                            },
                            WELL,
                        );
                        if !model.guide.hidden {
                            self.icon(
                                [r.x + 15. * s, r.y + 15. * s],
                                &[
                                    "       ##",
                                    "      ## ",
                                    "     ##  ",
                                    "##  ##   ",
                                    " ####    ",
                                    "  ##     ",
                                ],
                                1.1,
                                self.theme.highlight,
                            );
                        }
                    }
                    self.label(
                        PanelRect::new(r.x + 30. * s, r.y, r.w - 36. * s, r.h),
                        &tr(key),
                        if model.visible(b) { INK } else { DIM },
                        12.8,
                        false,
                        false,
                    );
                }
            }
            Menu::Help => {
                self.label(
                    self.rect(33., -3., 358., 25.),
                    &tr("VERA:StreamCapture"),
                    INK,
                    12.6,
                    true,
                    false,
                );
                self.label(
                    self.rect(33., 21., 358., 21.),
                    &tr("VERA:StreamLimit"),
                    MUTED,
                    12.3,
                    false,
                    false,
                );
                self.label(
                    self.rect(33., 42., 358., 21.),
                    &tr("VERA:StreamReplay"),
                    GOLD,
                    12.3,
                    false,
                    false,
                );
                self.fill(self.rect(32., 68., 360., 1.), BORDER);
                for (y, shortcut, key) in [
                    (73., "Ctrl+Alt+V", "VERA:ViewerGifts"),
                    (
                        98.,
                        "Ctrl+Alt+P",
                        if model.paused {
                            "VERA:StreamResume"
                        } else {
                            "VERA:StreamPause"
                        },
                    ),
                ] {
                    self.label(
                        self.rect(33., y, 106., 23.),
                        shortcut,
                        self.theme.highlight,
                        12.4,
                        true,
                        false,
                    );
                    self.text(self.rect(139., y, 250., 23.), &tr(key), BODY);
                }
            }
        }
    }
}
