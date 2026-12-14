//! Settings-window palette and native frame derived from the host appearance.
//!
//! The settings window uses GPUI while the launcher paints with Direct2D, but
//! both follow the configured theme, the Windows accent color and the configured
//! backdrop material. The palette keeps `background` opaque for dialogs and
//! fallbacks; the app shell paints the material-aware canvas itself.
use gpui_kit::{
    base::Root,
    component::{Theme, ThemeConfig, ThemeMode},
    transparent_black, App, Hsla, Rgba, Styled, Window, WindowAppearance,
    WindowBackgroundAppearance,
};
use mini_launcher::appearance as host;
use std::rc::Rc;
use toml::Value;

const MICA_ALPHA: f32 = 0.0;
const ACRYLIC_ALPHA: f32 = 184.0 / 255.0;
const SIDEBAR_MICA_ALPHA: f32 = 0.60;
const SIDEBAR_ACRYLIC_ALPHA: f32 = 0.80;
const ON_ACCENT_LIGHT: u32 = host::color(0xF7, 0xF9, 0xFD);
const ON_ACCENT_DARK: u32 = host::color(0x0F, 0x0F, 0x11);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Backdrop {
    Solid,
    Mica,
    Acrylic,
}

impl Backdrop {
    fn parse(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some("none") => Self::Solid,
            Some("acrylic") => Self::Acrylic,
            _ => Self::Mica,
        }
    }

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Solid => "none",
            Self::Mica => "mica",
            Self::Acrylic => "acrylic",
        }
    }

    fn native_type(self) -> i32 {
        match self {
            Self::Solid => 1,
            Self::Mica => 2,
            Self::Acrylic => 3,
        }
    }

    pub(super) fn window_background(self) -> WindowBackgroundAppearance {
        match self {
            Self::Solid => WindowBackgroundAppearance::Opaque,
            Self::Mica | Self::Acrylic => WindowBackgroundAppearance::MicaBackdrop,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub dark: bool,
    pub accent: u32,
    pub backdrop: Backdrop,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Appearance {
    pub request: Request,
    pub material: bool,
    pub canvas: Hsla,
}

fn system_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

/// Derive the requested appearance from the edited settings and current system
/// appearance. Unknown values fall back to the launcher defaults.
pub(super) fn request(value: &Value, window_appearance: WindowAppearance) -> Request {
    let dark = match value.get("theme").and_then(Value::as_str).map(str::trim) {
        Some("dark") => true,
        Some("light") => false,
        _ => system_dark(window_appearance),
    };
    Request {
        dark,
        accent: host::accent(),
        backdrop: Backdrop::parse(value.get("backdrop").and_then(Value::as_str)),
    }
}

fn state(request: Request, material: bool) -> Appearance {
    let appearance = Appearance {
        request,
        material,
        canvas: transparent_black(),
    };
    Appearance {
        canvas: canvas_color(appearance),
        ..appearance
    }
}

fn canvas_color(appearance: Appearance) -> Hsla {
    let palette = host::Palette::for_backdrop(
        appearance.request.dark,
        appearance.request.accent,
        appearance.request.backdrop.as_str(),
    );
    let alpha = if !appearance.material {
        1.0
    } else {
        match appearance.request.backdrop {
            Backdrop::Solid => 1.0,
            Backdrop::Mica => MICA_ALPHA,
            Backdrop::Acrylic => ACRYLIC_ALPHA,
        }
    };
    hsla(palette.background, alpha)
}

fn hsla(rgb: u32, alpha: f32) -> Hsla {
    Rgba {
        r: (rgb & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        a: alpha,
    }
    .into()
}

fn hex(rgb: u32) -> String {
    format!(
        "#{:02X}{:02X}{:02X}",
        rgb & 0xFF,
        (rgb >> 8) & 0xFF,
        (rgb >> 16) & 0xFF
    )
}

fn rgba(rgb: u32, alpha: f32) -> String {
    format!(
        "#{:02X}{:02X}{:02X}{:02X}",
        rgb & 0xFF,
        (rgb >> 8) & 0xFF,
        (rgb >> 16) & 0xFF,
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8
    )
}

fn border_color(request: Request) -> u32 {
    let palette =
        host::Palette::for_backdrop(request.dark, request.accent, request.backdrop.as_str());
    host::mix(
        palette.border,
        request.accent,
        if request.dark { 8 } else { 6 },
    )
}

fn relative_luminance(rgb: u32) -> f32 {
    fn channel(value: u32) -> f32 {
        let color = value as f32 / 255.0;
        if color <= 0.04045 {
            color / 12.92
        } else {
            ((color + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(rgb & 0xFF)
        + 0.7152 * channel((rgb >> 8) & 0xFF)
        + 0.0722 * channel((rgb >> 16) & 0xFF)
}

fn contrast_ratio(first: f32, second: f32) -> f32 {
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

fn readable_foreground(accent: u32) -> u32 {
    let luminance = relative_luminance(accent);
    let light = relative_luminance(ON_ACCENT_LIGHT);
    let dark = relative_luminance(ON_ACCENT_DARK);
    if contrast_ratio(luminance, light) >= contrast_ratio(luminance, dark) {
        ON_ACCENT_LIGHT
    } else {
        ON_ACCENT_DARK
    }
}

fn mode(dark: bool) -> ThemeMode {
    if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    }
}

/// Register palettes before the window opens. Material support can only be
/// confirmed once the native window exists, so this assumes the requested
/// material is available; [`apply`] corrects the fallback if it is not.
pub(super) fn install(cx: &mut App, request: Request) {
    let appearance = state(request, request.backdrop != Backdrop::Solid);
    update_theme(cx, appearance);
    Theme::change(mode(appearance.request.dark), None, cx);
}

/// Apply the requested appearance to the window and return the effective state.
pub(super) fn apply(window: &mut Window, cx: &mut App, request: Request) -> Appearance {
    let material = apply_material(window, request);
    let appearance = state(request, material);
    update_theme(cx, appearance);
    Theme::change(mode(appearance.request.dark), Some(window), cx);
    paint_root_surface(window, cx, appearance);
    appearance
}

/// Re-assert the native title bar and border colors after an appearance
/// broadcast; GPUI resets the DWM dark mode to the system setting after its
/// appearance callbacks finish.
pub(super) fn reassert_frame(window: &Window, appearance: Appearance) {
    #[cfg(windows)]
    if let Some(hwnd) = window_hwnd(window) {
        apply_frame(hwnd, appearance.request);
    }
    #[cfg(not(windows))]
    let _ = (window, appearance);
}

fn update_theme(cx: &mut App, appearance: Appearance) {
    let light = palette((*Theme::global(cx).light_theme).clone(), appearance);
    let dark = palette((*Theme::global(cx).dark_theme).clone(), appearance);
    Theme::update(cx, |theme| {
        theme.light_theme = Rc::new(light);
        theme.dark_theme = Rc::new(dark);
    });
}

fn paint_root_surface(window: &mut Window, cx: &mut App, appearance: Appearance) {
    // The view is built before `gpui_kit::open_window` creates its Root; the
    // launch path applies again once the Root exists.
    if window.root::<Root>().and_then(|root| root).is_none() {
        return;
    }
    let background = if appearance.material {
        transparent_black()
    } else {
        appearance.canvas
    };
    Root::update(window, cx, |root, _, _| {
        root.style().background = Some(background.into());
    });
}

fn palette(mut config: ThemeConfig, appearance: Appearance) -> ThemeConfig {
    let request = appearance.request;
    let dark = request.dark;
    let accent = request.accent;
    let base = host::Palette::for_backdrop(dark, accent, request.backdrop.as_str());
    let canvas = base.background;
    let surface = base.surface;
    let text = base.text;
    let muted_text = base.hint;
    let border = border_color(request);
    let hover = host::mix(base.hover, accent, if dark { 18 } else { 8 });
    let sidebar_base = host::mix(canvas, 0, if dark { 18 } else { 6 });
    let selected = base.selection;
    let selected_text = host::mix(accent, text, if dark { 35 } else { 25 });
    let primary_foreground = readable_foreground(accent);
    let primary_hover = host::mix(accent, 0xFFFFFF, if dark { 12 } else { 10 });
    let primary_active = host::mix(accent, 0, if dark { 14 } else { 12 });
    let link = if dark {
        host::mix(accent, 0xFFFFFF, 40)
    } else {
        host::mix(accent, 0, 12)
    };
    let link_hover = if dark {
        host::mix(accent, 0xFFFFFF, 55)
    } else {
        host::mix(accent, 0, 22)
    };
    let link_active = if dark {
        host::mix(accent, 0xFFFFFF, 25)
    } else {
        host::mix(accent, 0, 32)
    };
    let selection = rgba(
        if dark {
            host::mix(accent, 0xFFFFFF, 25)
        } else {
            accent
        },
        if dark {
            0x55 as f32 / 255.0
        } else {
            0x33 as f32 / 255.0
        },
    );
    let canvas_paint = if !appearance.material {
        hex(canvas)
    } else {
        match request.backdrop {
            Backdrop::Solid => hex(canvas),
            Backdrop::Mica => rgba(canvas, MICA_ALPHA),
            Backdrop::Acrylic => rgba(canvas, ACRYLIC_ALPHA),
        }
    };
    let sidebar_paint = if !appearance.material {
        hex(sidebar_base)
    } else {
        match request.backdrop {
            Backdrop::Solid => hex(sidebar_base),
            Backdrop::Mica => rgba(sidebar_base, SIDEBAR_MICA_ALPHA),
            Backdrop::Acrylic => rgba(sidebar_base, SIDEBAR_ACRYLIC_ALPHA),
        }
    };
    config.name = if dark {
        "MiniLauncher Charcoal"
    } else {
        "MiniLauncher Pearl"
    }
    .into();
    config.radius = Some(8);
    config.radius_lg = Some(14);
    config.font_family = Some("Microsoft YaHei UI".into());
    let colors = &mut config.colors;
    macro_rules! set {
        ($value:expr; $($field:ident),+ $(,)?) => {
            $(colors.$field = Some(($value).to_string().into());)+
        };
    }
    set!(hex(canvas); background);
    set!(canvas_paint; list, table, tab_bar, scrollbar);
    set!(sidebar_paint; sidebar);
    set!(hex(sidebar_base); title_bar, muted, secondary, tab, tab_bar_segmented);
    set!(hex(surface); group_box, popover, button, tab_active, table_head, table_foot, accordion);
    set!(hex(hover); accent, button_hover, button_active, secondary_hover, secondary_active, list_hover, table_hover);
    set!(hex(border); border, input, sidebar_border, title_bar_border, table_row_border, switch, scrollbar_thumb, window_border);
    set!(hex(text); foreground, group_box_foreground, group_box_title_foreground, popover_foreground,
        button_foreground, secondary_foreground, accent_foreground, sidebar_foreground,
        tab_active_foreground, table_head_foreground, table_foot_foreground,
        button_secondary_foreground);
    set!(hex(muted_text); muted_foreground, tab_foreground, scrollbar_thumb_hover);
    set!(hex(accent); primary, button_primary, sidebar_primary, ring, list_active_border, table_active_border, progress_bar);
    set!(hex(selected); sidebar_accent, list_active, table_active, list_even, table_even);
    set!(hex(selected_text); sidebar_accent_foreground);
    set!(hex(primary_foreground); primary_foreground, button_primary_foreground, sidebar_primary_foreground);
    set!("#F7F9FD"; switch_thumb);
    set!(hex(primary_hover); primary_hover, button_primary_hover);
    set!(hex(primary_active); primary_active, button_primary_active);
    set!(hex(link); link, caret);
    set!(hex(link_hover); link_hover);
    set!(hex(link_active); link_active);
    set!(selection; selection);
    set!(if dark { "#0D111980" } else { "#24313F40" }; overlay);
    config
}

#[cfg(windows)]
fn window_hwnd(window: &Window) -> Option<windows_sys::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as *mut core::ffi::c_void),
        _ => None,
    }
}

#[cfg(windows)]
fn apply_material(window: &mut Window, request: Request) -> bool {
    let Some(hwnd) = window_hwnd(window) else {
        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        return false;
    };
    apply_frame(hwnd, request);
    if request.backdrop == Backdrop::Solid {
        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        set_backdrop(hwnd, request.backdrop);
        return false;
    }
    // MicaBackdrop also makes GPUI clear its swap chain transparently; the
    // DWM attribute below selects the configured material.
    window.set_background_appearance(WindowBackgroundAppearance::MicaBackdrop);
    let active = set_backdrop(hwnd, request.backdrop);
    if !active {
        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
    }
    active
}

#[cfg(windows)]
fn apply_frame(hwnd: windows_sys::Win32::Foundation::HWND, request: Request) {
    use windows_sys::Win32::Graphics::Dwm::*;

    let dark: i32 = request.dark.into();
    let rounded = DWMWCP_ROUND;
    let border = border_color(request);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &dark as *const _ as _,
            4,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &rounded as *const _ as _,
            4,
        );
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR as u32, &border as *const _ as _, 4);
    }
}

#[cfg(windows)]
fn set_backdrop(hwnd: windows_sys::Win32::Foundation::HWND, backdrop: Backdrop) -> bool {
    use windows_sys::Win32::Graphics::Dwm::*;
    use windows_sys::Win32::UI::Controls::MARGINS;

    let requested = backdrop.native_type();
    let supported = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            &requested as *const _ as _,
            4,
        )
    } >= 0
        && requested != Backdrop::Solid.native_type();
    let margin = if supported { -1 } else { 0 };
    let margins = MARGINS {
        cxLeftWidth: margin,
        cxRightWidth: margin,
        cyTopHeight: margin,
        cyBottomHeight: margin,
    };
    let extended = unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) } >= 0;
    supported && extended
}

#[cfg(not(windows))]
fn apply_material(window: &mut Window, request: Request) -> bool {
    let _ = request;
    window.set_background_appearance(WindowBackgroundAppearance::Opaque);
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_request(dark: bool, accent: u32, backdrop: Backdrop) -> Request {
        Request {
            dark,
            accent,
            backdrop,
        }
    }

    fn config(request: Request, material: bool) -> ThemeConfig {
        let appearance = state(request, material);
        let mut base = ThemeConfig::default();
        base.mode = mode(request.dark);
        palette(base, appearance)
    }

    fn theme(request: Request, material: bool) -> Theme {
        let mut theme = Theme::default();
        theme.apply_config(&Rc::new(config(request, material)));
        theme
    }

    #[test]
    fn both_palettes_resolve_layered_surfaces_and_matching_control_tokens() {
        for dark in [false, true] {
            let request = make_request(dark, host::color(0, 120, 212), Backdrop::Mica);
            let config = Rc::new(config(request, true));
            let mut theme = Theme::default();
            theme.apply_config(&config);
            assert_ne!(theme.background, theme.group_box);
            assert_ne!(theme.background, theme.sidebar);
            assert_eq!(theme.primary, theme.button_primary);
            assert_eq!(theme.tokens.group_box.color, theme.group_box);
            assert_eq!(theme.tokens.popover.color, theme.popover);
            assert_eq!(config.radius_lg, Some(14));
        }
    }

    #[test]
    fn accent_color_moves_primary_selection_and_readable_text() {
        let red = config(
            make_request(true, host::color(220, 50, 30), Backdrop::Mica),
            true,
        );
        let blue = config(
            make_request(true, host::color(0, 120, 212), Backdrop::Mica),
            true,
        );
        let yellow = config(
            make_request(false, host::color(255, 185, 0), Backdrop::Mica),
            true,
        );
        assert_ne!(red.colors.primary, blue.colors.primary);
        assert_ne!(red.colors.sidebar_accent, blue.colors.sidebar_accent);
        assert_ne!(red.colors.button_primary, blue.colors.button_primary);
        assert_ne!(red.colors.accent, blue.colors.accent);
        assert_eq!(
            yellow.colors.primary_foreground,
            Some(hex(ON_ACCENT_DARK).into())
        );
        assert_eq!(
            blue.colors.primary_foreground,
            Some(hex(ON_ACCENT_LIGHT).into())
        );
    }

    #[test]
    fn backdrop_material_changes_alpha_without_making_dialogs_transparent() {
        let solid = theme(
            make_request(true, host::color(0, 120, 212), Backdrop::Solid),
            false,
        );
        let mica = theme(
            make_request(true, host::color(0, 120, 212), Backdrop::Mica),
            true,
        );
        let acrylic = theme(
            make_request(true, host::color(0, 120, 212), Backdrop::Acrylic),
            true,
        );
        for theme in [&solid, &mica, &acrylic] {
            assert!((theme.background.a - 1.0).abs() < f32::EPSILON);
        }
        assert!((solid.sidebar.a - 1.0).abs() < f32::EPSILON);
        assert!((mica.sidebar.a - SIDEBAR_MICA_ALPHA).abs() < 0.01);
        assert!((acrylic.sidebar.a - SIDEBAR_ACRYLIC_ALPHA).abs() < 0.01);
    }

    #[test]
    fn request_reads_theme_and_backdrop_with_defaults() {
        let value: Value = toml::from_str("theme = 'dark'\nbackdrop = 'acrylic'\n").unwrap();
        let req = request(&value, WindowAppearance::Light);
        assert!(req.dark);
        assert_eq!(req.backdrop, Backdrop::Acrylic);
        let value: Value = toml::from_str("theme = 'system'\n").unwrap();
        let req = request(&value, WindowAppearance::Dark);
        assert!(req.dark);
        assert_eq!(req.backdrop, Backdrop::Mica);
        assert_eq!(Backdrop::parse(Some("none")), Backdrop::Solid);
        assert_eq!(Backdrop::Solid.native_type(), 1);
        assert_eq!(Backdrop::Acrylic.native_type(), 3);
    }

    #[test]
    fn shell_accent_is_available() {
        assert_ne!(host::accent(), 0);
    }
}
