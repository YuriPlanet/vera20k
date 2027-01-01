//! Superweapon cursors authored before Ares 0.D. Resolve the old inline
//! layout as the type is read so every consumer uses the normal cursor list.

use super::*;

impl MouseCursors {
    fn inline(&self, index: i32) -> Option<MouseCursor> {
        let entry = self.entries.get(usize::try_from(index).ok()?)?;
        entry.name.is_empty().then_some(entry.cursor)
    }

    // Empty names cannot be declared in an INI. Anonymous rows are immutable:
    // a later mode can change one power without changing a shared cursor.
    fn intern_inline(&mut self, cursor: MouseCursor) -> i32 {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.name.is_empty() && entry.cursor == cursor)
        {
            return index as i32;
        }
        let index = self.entries.len() as i32;
        self.entries.push(CursorTypeEntry {
            name: String::new(),
            cursor,
        });
        index
    }

    fn super_weapon_override(
        &mut self,
        section: &IniSection,
        key: &str,
        mut base: MouseCursor,
    ) -> Option<i32> {
        // Named cursors and explicit none take precedence over older tags.
        let named = self.read(section, key, i32::MIN);
        if named != i32::MIN {
            return Some(named);
        }
        let mut parts = section
            .read_name(key, 0x800)
            .filter(|text| text.contains(','))
            .into_iter()
            .flat_map(|text| text.split(','));
        let mut changed = false;
        for (suffix, field, minimum) in [
            ("Frame", &mut base.frame, 0),
            ("Count", &mut base.count, 1),
            ("Interval", &mut base.interval, 0),
            ("MiniFrame", &mut base.mini_frame, -1),
            ("MiniCount", &mut base.mini_count, -1),
        ] {
            let part = parts.next();
            let value = section.read_name(&format!("{key}.{suffix}"), 0x800);
            // An SHP frame index and the number of frames both fit a word.
            for text in [part, value].into_iter().flatten() {
                if let Some(number) = parse_ares_int(text.trim())
                    && (minimum..=i32::from(u16::MAX)).contains(&number)
                {
                    *field = number;
                    changed = true;
                }
            }
        }
        let point = section.read_name(&format!("{key}.HotSpot"), 0x800);
        let mut axes = point.into_iter().flat_map(|text| text.split(','));
        for (field, near, centre, far) in [
            (&mut base.hot_x, "left", "center", "right"),
            (&mut base.hot_y, "top", "middle", "bottom"),
        ] {
            for text in [parts.next(), axes.next()].into_iter().flatten() {
                if let Some(value) = hotspot(text, near, centre, far) {
                    *field = value;
                    changed = true;
                }
            }
        }
        changed.then(|| self.intern_inline(base))
    }
}

impl SuperWeaponCursors {
    pub fn read_pass(&mut self, section: &IniSection, cursors: &mut MouseCursors) {
        let _ares = crate::rules::ares_switch::ares_reads();
        let attack = MouseCursor {
            interval: 5,
            ..VANILLA[index::ATTACK as usize].1
        };
        let base = cursors.inline(self.cursor).unwrap_or(attack);
        if let Some(index) = cursors.super_weapon_override(section, "Cursor", base) {
            self.cursor = index;
        }
        let inherited = cursors.get(self.cursor).copied().unwrap_or(attack);
        let blocked = cursors.inline(self.no_cursor).unwrap_or(inherited);
        if let Some(index) = cursors.super_weapon_override(section, "NoCursor", blocked) {
            self.no_cursor = index;
        }
    }

    // Apply the implicit fallback only to the final pair. Two explicitly
    // configured cursors can share a row until a later layer changes one.
    // An inline blocked row is always explicit. For named rows the retained
    // section distinguishes an explicit choice from the handler default.
    pub(crate) fn resolved(mut self, retained: &IniSection, cursors: &MouseCursors) -> Self {
        if cursors.inline(self.cursor).is_none() || cursors.inline(self.no_cursor).is_some() {
            return self;
        }
        // An unrecognized name in a later pass keeps the previous choice.
        let _ares = crate::rules::ares_switch::ares_reads();
        let explicit = retained.read_string_with("NoCursor", 2048, false, |found, name| {
            found
                || crate::rules::ini_parser::is_native_none_type_name(name)
                || cursors.find(name) == Some(self.no_cursor)
        });
        if !explicit {
            self.no_cursor = self.cursor;
        }
        self
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    #[test]
    fn split_and_compact_superweapon_cursors_resolve_through_the_normal_list() {
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[SuperWeaponTypes]\n0=Beacon\n1=Supply\n2=Scan\n3=Warp\n\
             [Beacon]\nType=SpyPlane\nAction=Custom\n\
             Cursor.Frame=77\nCursor.Count=6\nCursor.Interval=3\n\
             Cursor.MiniFrame=171\nCursor.MiniCount=4\nCursor.HotSpot=Right, Top\n\
             [Supply]\nType=ParaDrop\nAction=Custom\nCursor=77,6,3,171,4,right,top\n\
             [Scan]\nType=PsychicReveal\nAction=Custom\nCursor.Frame=77\n\
             NoCursor.Frame=88\nNoCursor.MiniFrame=-1\nNoCursor.HotSpot=Left,Bottom\n\
             [Warp]\nType=ChronoSphere\nAction=Custom\nNoCursor.Frame=101\n",
        ))
        .with_ares_mix(true);
        let first = RuleSet::from_rules_layers(&layers).unwrap();
        let beacon = first.ares_super_weapon_cursors("Beacon").unwrap();
        let supply = first.ares_super_weapon_cursors("Supply").unwrap();
        assert_eq!(beacon, supply);
        assert_eq!(beacon.cursor, beacon.no_cursor);
        let list = first.ares_mouse_cursors();
        assert_eq!(list.get(beacon.cursor), Some(&c(77, 6, 3, 171, 4, F, N)));
        let scan = first.ares_super_weapon_cursors("Scan").unwrap();
        assert_eq!(list.get(scan.cursor), Some(&c(77, 5, 5, 63, 5, C, C)));
        assert_eq!(list.get(scan.no_cursor), Some(&c(88, 5, 5, -1, 5, N, F)));

        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(
                "[Beacon]\nCursor.Frame=120\nCursor.Count=0\nCursor.MiniCount=2147483647\n\
             [Scan]\nNoCursor.Interval=7\n[Warp]\nCursor.Frame=100\n",
            ),
        );
        let loaded = RuleSet::from_rules_layers(&layers).unwrap();
        let list = loaded.ares_mouse_cursors();
        let beacon = loaded.ares_super_weapon_cursors("Beacon").unwrap();
        assert_eq!(list.get(beacon.cursor), Some(&c(120, 6, 3, 171, 4, F, N)));
        assert_eq!(beacon.cursor, beacon.no_cursor);
        let supply = loaded.ares_super_weapon_cursors("Supply").unwrap();
        assert_eq!(list.get(supply.cursor), Some(&c(77, 6, 3, 171, 4, F, N)));
        let scan = loaded.ares_super_weapon_cursors("Scan").unwrap();
        assert_eq!(list.get(scan.no_cursor), Some(&c(88, 5, 7, -1, 5, N, F)));
        let warp = loaded.ares_super_weapon_cursors("Warp").unwrap();
        assert_eq!(list.get(warp.cursor).unwrap().frame, 100);
        assert_eq!(list.get(warp.no_cursor).unwrap().frame, 101);
    }

    #[test]
    fn blocked_overrides_survive_a_later_change_to_the_target_cursor() {
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[SuperWeaponTypes]\n0=Beacon\n1=Scan\n2=Warp\n3=Pulse\n\
             [Beacon]\nType=SpyPlane\nCursor.Frame=77\nNoCursor.Frame=77\n\
             [Scan]\nType=SpyPlane\nNoCursor=AttackOutOfRange\n\
             [Warp]\nType=ChronoSphere\nCursor=none\nNoCursor=none\n\
             [Pulse]\nType=EMPulse\nNoCursor=AttackOutOfRange\n",
        ))
        .with_ares_mix(true);
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(
                "[Beacon]\nCursor.Frame=120\nCursor.MiniFrame=-1\n\
                 [Scan]\nCursor.Frame=120\nNoCursor=UnknownName\n\
                 [Warp]\nCursor.Frame=120\nNoCursor=UnknownName\n[Pulse]\nCursor.Frame=120\n",
            ),
        );
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        let list = rules.ares_mouse_cursors();
        let blocked = |name| {
            let pair = rules.ares_super_weapon_cursors(name).unwrap();
            assert_eq!(list.get(pair.cursor).unwrap().frame, 120);
            pair.no_cursor
        };
        assert_eq!(list.get(blocked("Beacon")), Some(&c(77, 5, 5, 63, 5, C, C)));
        assert_eq!(blocked("Scan"), index::ATTACK_OUT_OF_RANGE);
        assert_eq!(blocked("Warp"), -1);
        assert_eq!(blocked("Pulse"), index::ATTACK_OUT_OF_RANGE);
    }

    #[test]
    fn named_references_and_none_win_over_legacy_tags_and_stock_ignores_them() {
        let ini = IniFile::from_str(
            "[MouseCursors]\nPin=90,2,4,70,1,left,top\n\
             [SuperWeaponTypes]\n0=Scan\n1=Pulse\n\
             [Scan]\nType=SpyPlane\nAction=Custom\nCursor=Pin\nCursor.Frame=80\n\
             NoCursor=none\nNoCursor.Frame=30\n\
             [Pulse]\nType=SpyPlane\nAction=Custom\nCursor.Frame=-4\nCursor.Count=invalid\n",
        );
        let read = |ares| {
            RuleSet::from_rules_layers(&RulesLayerStack::new(ini.clone()).with_ares_mix(ares))
                .unwrap()
        };
        let rules = read(true);
        let cursors = rules.ares_mouse_cursors();
        let scan = rules.ares_super_weapon_cursors("Scan").unwrap();
        assert_eq!(Some(scan.cursor), cursors.find("Pin"));
        assert_eq!(scan.no_cursor, -1);
        let pulse = rules.ares_super_weapon_cursors("Pulse").unwrap();
        assert_eq!(pulse.cursor, index::SPY_PLANE);
        assert_eq!(pulse.no_cursor, index::DISALLOWED);
        assert_eq!(
            cursors.iter().count(),
            MouseCursors::default().iter().count() + 1
        );
        let stock = read(false);
        assert!(!stock.ares_form());
        assert_eq!(stock.ares_mouse_cursors(), &MouseCursors::default());
    }
}
