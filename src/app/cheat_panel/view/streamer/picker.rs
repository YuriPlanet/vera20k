//! The picker occupies the editor until a row is chosen or Back is pressed.
use super::{Button, CONTENT, Canvas, Source, paint::*, tr};

impl Canvas<'_> {
    pub(super) fn gift_picker(&mut self) {
        let Some(picker) = &self.model.dashboard.picker else {
            return;
        };
        let recent = picker.source == Source::Recent;
        let heading = if recent {
            "VERA:StreamReceived"
        } else {
            "VERA:StreamCatalog"
        };
        self.label(
            self.rect(0., 0., 295., 28.),
            &tr(heading),
            INK,
            15.,
            true,
            false,
        );
        self.button(Button::Back, &tr("VERA:StreamBack"), Tone::Standard);
        let search = self.ui.search();
        self.frame(search, self.theme.accent, WELL);
        self.field_text(search, &picker.query, &tr("VERA:StreamFindGift"), true);
        self.button(
            Button::ClearSearch,
            "×",
            if picker.query.is_empty() {
                Tone::Disabled
            } else {
                Tone::Standard
            },
        );
        self.table(
            77.,
            325.,
            &[
                (10., 184., "VERA:StreamGiftShort"),
                (208., 102., "VERA:StreamGiftID"),
                (329., 65., "VERA:StreamCoins"),
            ],
        );
        if picker.visible().len() == 0 {
            let key = if recent && picker.query.is_empty() {
                "VERA:StreamNoRecent"
            } else {
                "VERA:StreamNoGiftFound"
            };
            self.label(
                self.rect(9., 101., CONTENT - 18., 300. + self.ui.extra_height),
                &tr(key),
                MUTED,
                13.,
                false,
                true,
            );
        }
        for (i, choice) in picker.visible().enumerate() {
            let b = Button::Pick(i);
            let r = self.ui.button(b);
            if self.hovered(b) {
                self.fill(r, self.theme.selected);
            }
            if i > 0 {
                self.fill(super::PanelRect::new(r.x, r.y, r.w, self.ui.scale), RULE);
            }
            let cell = |x, w| {
                let mut rect = self.ui.rect(x, 0., w, 0.);
                rect.y = r.y;
                rect.h = r.h;
                rect
            };
            let name = cell(10., 187.);
            let id = cell(208., 105.);
            let price = cell(329., 66.);
            self.text(
                name,
                if choice.name.is_empty() {
                    "—"
                } else {
                    &choice.name
                },
                INK,
            );
            self.text(
                id,
                &choice.id.map_or_else(|| "—".into(), |v| format!("#{v}")),
                self.theme.highlight,
            );
            self.text(
                price,
                &choice.coins.map_or_else(|| "—".into(), |v| v.to_string()),
                GOLD,
            );
        }
        self.label(
            self.ui.below_list(0., 403., CONTENT, 22.),
            &tr("VERA:StreamPickHint"),
            MUTED,
            12.,
            false,
            false,
        );
        self.label(
            self.ui.below_list(0., 426., 257., 30.),
            &tr(if recent {
                "VERA:StreamNewest"
            } else {
                "VERA:StreamRegion"
            }),
            MUTED,
            12.,
            false,
            false,
        );
        let pages = picker.pages();
        if pages > 1 {
            for d in [-1, 1] {
                self.arrow(Button::Turn(d), d);
            }
            self.label(
                self.ui.below_list(296., 426., 74., 30.),
                &format!("{} / {pages}", picker.page + 1),
                BODY,
                12.6,
                true,
                true,
            );
        }
    }
}
