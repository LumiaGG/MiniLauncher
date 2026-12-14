pub(super) use mini_launcher::appearance::{accent, mix};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Appearance {
    pub dark: bool,
    pub accent: u32,
    pub backdrop: String,
}

pub(super) struct Changes {
    pub colors: bool,
    pub frame: bool,
    pub fonts: bool,
}

impl Appearance {
    pub fn changes(&self, previous: Option<&Self>, force_frame: bool) -> Changes {
        Changes {
            colors: previous != Some(self),
            frame: force_frame
                || previous
                    .is_none_or(|old| old.dark != self.dark || old.backdrop != self.backdrop),
            fonts: previous.is_none_or(|old| old.dark != self.dark),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mini_launcher::appearance::{color, Palette};

    #[test]
    fn repeated_notifications_and_accent_changes_do_not_rebuild_material_or_fonts() {
        let initial = Appearance {
            dark: true,
            accent: 0x112233,
            backdrop: "mica".into(),
        };
        let first = initial.changes(None, false);
        assert!(first.colors && first.frame && first.fonts);
        for _ in 0..100 {
            let unchanged = initial.changes(Some(&initial), false);
            assert!(!unchanged.colors && !unchanged.frame && !unchanged.fonts);
        }
        let accent = Appearance {
            accent: 0x334455,
            ..initial.clone()
        };
        let changed = accent.changes(Some(&initial), false);
        assert!(changed.colors && !changed.frame && !changed.fonts);
        let backdrop = Appearance {
            backdrop: "acrylic".into(),
            ..initial.clone()
        };
        let changed = backdrop.changes(Some(&initial), false);
        assert!(changed.colors && changed.frame && !changed.fonts);
        let light = Appearance {
            dark: false,
            ..initial.clone()
        };
        let changed = light.changes(Some(&initial), false);
        assert!(changed.colors && changed.frame && changed.fonts);
        let reset = initial.changes(Some(&initial), true);
        assert!(!reset.colors && reset.frame && !reset.fonts);
    }

    #[test]
    fn selection_tracks_the_accent_in_both_themes() {
        for dark in [false, true] {
            let red = Palette::new(dark, color(220, 50, 30));
            let green = Palette::new(dark, color(30, 160, 80));
            assert_eq!(red.accent, color(220, 50, 30));
            assert_eq!(green.accent, color(30, 160, 80));
            assert_ne!(red.selection, green.selection);
            assert_ne!(red.selection, red.background);
            assert_eq!(red.text, green.text);
            assert_eq!(red.background, green.background);
            assert!((red.selection & 255) > ((red.selection >> 8) & 255));
            assert!(((green.selection >> 8) & 255) > (green.selection & 255));
        }
    }
}
