//! Appearance primitives shared by the host window and the settings GUI.
//!
//! The launcher paints its own Direct2D surface while the settings window uses
//! GPUI. Both derive their palette from the same Windows accent color and
//! backdrop mode, so the two windows stay visually consistent.

/// Pack RGB channels into the `0x00BBGGRR` layout used by Win32 colors.
pub const fn color(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

/// Blend `percent` of `accent` into `background` (0–100).
pub fn mix(background: u32, accent: u32, percent: u32) -> u32 {
    let channel = |shift: u32| -> u32 {
        let base = (background >> shift) & 255u32;
        let tint = (accent >> shift) & 255u32;
        (base * (100 - percent) + tint * percent + 50) / 100
    };
    channel(0) | channel(8) << 8 | channel(16) << 16
}

/// The current Windows shell accent color.
///
/// `UISettings` supplies the actual shell accent; DWM's glass color and cached
/// registry values can differ from the current accent palette.
#[cfg(windows)]
pub fn accent() -> u32 {
    // Keep the WinRT apartment alive for the thread: windows-rs caches
    // activation factories beyond a single `UISettings` object, so tearing the
    // apartment down after each read can invalidate later reads on that thread.
    windows_apartment::with_accent(|| {
        use windows::Win32::Graphics::Gdi::{GetSysColor, COLOR_HIGHLIGHT};
        use windows::UI::ViewManagement::{UIColorType, UISettings};

        UISettings::new()
            .and_then(|settings| settings.GetColorValue(UIColorType::Accent))
            .ok()
            .map(|accent| color(accent.R, accent.G, accent.B))
            .unwrap_or_else(|| unsafe { GetSysColor(COLOR_HIGHLIGHT) })
    })
}

#[cfg(windows)]
mod windows_apartment {
    use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_SINGLETHREADED};

    struct Apartment(bool);

    impl Apartment {
        fn new() -> Self {
            Self(unsafe { RoInitialize(RO_INIT_SINGLETHREADED).is_ok() })
        }
    }

    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                unsafe { RoUninitialize() };
            }
        }
    }

    thread_local! {
        static APARTMENT: Apartment = Apartment::new();
    }

    pub(super) fn with_accent<R>(read: impl FnOnce() -> R) -> R {
        APARTMENT.with(|_| read())
    }
}

#[cfg(not(windows))]
pub fn accent() -> u32 {
    color(0, 120, 212)
}

/// Host window palette shared with the settings GUI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub background: u32,
    pub surface: u32,
    pub text: u32,
    pub secondary: u32,
    pub hint: u32,
    pub border: u32,
    pub selection: u32,
    pub hover: u32,
    pub accent: u32,
}

impl Palette {
    pub fn for_backdrop(dark: bool, accent: u32, backdrop: &str) -> Self {
        let mut palette = Self::new(dark, accent);
        if backdrop == "acrylic" {
            // A more visible backdrop needs stronger contrast for small text.
            palette.secondary = if dark {
                color(214, 214, 218)
            } else {
                color(48, 48, 54)
            };
            palette.hint = mix(palette.background, palette.text, if dark { 64 } else { 76 });
        }
        palette
    }

    pub fn new(dark: bool, accent: u32) -> Self {
        if dark {
            Self {
                background: color(28, 28, 30),
                surface: color(38, 38, 41),
                text: color(247, 247, 247),
                secondary: color(190, 190, 194),
                hint: color(155, 155, 156),
                border: color(48, 48, 52),
                selection: mix(color(28, 28, 30), accent, 20),
                hover: color(36, 36, 40),
                accent,
            }
        } else {
            Self {
                background: color(250, 250, 252),
                surface: color(240, 240, 244),
                text: color(15, 15, 17),
                secondary: color(56, 56, 62),
                hint: color(82, 82, 88),
                border: color(225, 225, 230),
                selection: mix(color(250, 250, 252), accent, 12),
                hover: color(233, 233, 233),
                accent,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_and_accent_follow_the_supplied_color() {
        for dark in [false, true] {
            let red = Palette::new(dark, color(220, 50, 30));
            let green = Palette::new(dark, color(30, 160, 80));
            assert_eq!(red.accent, color(220, 50, 30));
            assert_eq!(green.accent, color(30, 160, 80));
            assert_ne!(red.selection, green.selection);
            assert_ne!(red.selection, red.background);
            assert_eq!(red.text, green.text);
            assert_eq!(red.background, green.background);
        }
    }

    #[test]
    fn acrylic_strengthens_small_text_contrast() {
        let solid = Palette::for_backdrop(true, color(0, 120, 212), "mica");
        let acrylic = Palette::for_backdrop(true, color(0, 120, 212), "acrylic");
        assert_ne!(solid.hint, acrylic.hint);
        assert_ne!(solid.secondary, acrylic.secondary);
        assert_eq!(solid.background, acrylic.background);
    }

    #[test]
    fn accent_reads_a_shell_color() {
        let accent = accent();
        assert_ne!(accent, 0);
    }
}
