//! Mixdog's tokens on GPUI Kit (ADR 0015, decision 7).
//!
//! [`KIT_COLORS`] gives every field of the Kit's `ThemeColor` a CSS value over Mixdog's `--mx-*` tokens, evaluated with
//! [`TokenSet::evaluate`] so the theme-only tokens fall back as they did in the renderer and the hover and press mixes
//! are computed, not guessed. The roles the Kit has no field for (the window band, the reading sheet, the rail and tab
//! inks, the brand ink, the status hues) are the app's own global, [`AppTheme`]. Mixdog's `accent` ink
//! (`--mx-text-accent`) is [`AppTheme::accent_ink`] and never the Kit's `accent`, which is a hover wash.
//!
//! A 1px hairline throughout; the fonts and the two text sizes are the person's ([`crate::fonts`]).

use coy_theme::{Mode, TokenSet, Value};

use crate::fonts::Fonts;
use crate::import_gate::Appearance;
use gpui_kit::component::{Theme, ThemeColor, ThemeMode};
use gpui_kit::{App, Global, Hsla, Pixels, Rgba, WindowAppearance, px};

/// A CSS value over the tokens as a colour; `None` when it is not one.
pub fn color(tokens: &TokenSet, css: &str) -> Option<Hsla> {
    match tokens.evaluate(css)? {
        Value::Color(c) => Some(Hsla::from(Rgba { r: c.r, g: c.g, b: c.b, a: c.a })),
        _ => None,
    }
}

fn color_or_log(tokens: &TokenSet, field: &str, css: &str) -> Hsla {
    color(tokens, css).unwrap_or_else(|| {
        log::error!("theme: {field} = {css} is not a colour in {} mode", tokens.mode().name());
        gpui_kit::transparent_black()
    })
}

/// A length token in px.
fn length(tokens: &TokenSet, css: &str, fallback: f32) -> Pixels {
    match tokens.evaluate(css) {
        Some(Value::Length(value)) => px(value),
        _ => px(fallback),
    }
}

macro_rules! kit_colors {
    ($($field:ident: $css:literal,)*) => {
        /// Every row of the mapping: a Kit `ThemeColor` field and the CSS value it takes.
        pub const KIT_COLORS: &[(&str, &str)] = &[$((stringify!($field), $css)),*];

        fn assign_colors(colors: &mut ThemeColor, tokens: &TokenSet) {
            $(colors.$field = color_or_log(tokens, stringify!($field), $css);)*
        }
    };
}

kit_colors! {
    // Surfaces and ink: the reading sheet is the Kit's background (Root, panels, inputs); popovers take the popup
    // plate; borders are the hairline inks; muted is the first raised plate (skeletons, code backgrounds).
    background: "var(--mx-workspace-sheet)",
    foreground: "var(--mx-text)",
    border: "var(--mx-border)",
    input: "var(--mx-border)",
    muted: "var(--mx-bg-layer-1)",
    muted_foreground: "var(--mx-text-muted)",
    popover: "var(--mx-popup-bg)",
    popover_foreground: "var(--mx-text)",
    overlay: "var(--mx-scrim)",
    window_border: "var(--mx-border-structure)",
    caret: "var(--mx-text)",
    // The Kit's accent is a hover wash (menu and list rows), never the brand ink.
    accent: "var(--mx-hover)",
    accent_foreground: "var(--mx-text)",
    // Focus and selection: the neutral ring; a theme's selection role, else a light wash of the brand ink (Mixdog
    // left ::selection to the system).
    ring: "var(--mx-focus)",
    selection: "var(--mx-selection, color-mix(in srgb, var(--mx-text-accent) 32%, transparent))",
    // Links wear the inline-code ink (22-markdown.css).
    link: "var(--mx-md-code)",
    link_hover: "var(--mx-md-code)",
    link_active: "color-mix(in srgb, var(--mx-md-code) 80%, var(--mx-text))",
    // Primary: the accent fill and its text, with the button sheet's hover and press mixes (ui-tokens.css).
    primary: "var(--mx-accent-bg)",
    primary_foreground: "var(--mx-accent-fg, var(--mx-grey-50))",
    primary_hover: "color-mix(in srgb, var(--mx-accent-bg) 86%, white)",
    primary_active: "color-mix(in srgb, var(--mx-accent-bg) 86%, black)",
    // Secondary: the flat button plate (base, layer-1 on hover, the opaque pressed wash on press).
    secondary: "var(--mx-bg-base)",
    secondary_foreground: "var(--mx-text)",
    secondary_hover: "var(--mx-bg-layer-1)",
    secondary_active: "var(--mx-pressed-opaque)",
    // The Kit's default button is the same flat plate.
    button: "var(--mx-bg-base)",
    button_foreground: "var(--mx-text)",
    button_hover: "var(--mx-bg-layer-1)",
    button_active: "var(--mx-pressed-opaque)",
    button_primary: "var(--mx-accent-bg)",
    button_primary_foreground: "var(--mx-accent-fg, var(--mx-grey-50))",
    button_primary_hover: "color-mix(in srgb, var(--mx-accent-bg) 86%, white)",
    button_primary_active: "color-mix(in srgb, var(--mx-accent-bg) 86%, black)",
    button_secondary: "var(--mx-bg-base)",
    button_secondary_foreground: "var(--mx-text)",
    button_secondary_hover: "var(--mx-bg-layer-1)",
    button_secondary_active: "var(--mx-pressed-opaque)",
    // Status buttons: the status ink on its plate, the hover and press washes over the plate (as --mx-hover-opaque).
    button_danger: "var(--mx-danger-bg)",
    button_danger_foreground: "var(--mx-danger)",
    button_danger_hover: "color-mix(in srgb, var(--mx-text) 8%, var(--mx-danger-bg))",
    button_danger_active: "color-mix(in srgb, var(--mx-text) 12%, var(--mx-danger-bg))",
    button_warning: "var(--mx-warning-bg)",
    button_warning_foreground: "var(--mx-warning)",
    button_warning_hover: "color-mix(in srgb, var(--mx-text) 8%, var(--mx-warning-bg))",
    button_warning_active: "color-mix(in srgb, var(--mx-text) 12%, var(--mx-warning-bg))",
    button_success: "var(--mx-success-bg)",
    button_success_foreground: "var(--mx-success)",
    button_success_hover: "color-mix(in srgb, var(--mx-text) 8%, var(--mx-success-bg))",
    button_success_active: "color-mix(in srgb, var(--mx-text) 12%, var(--mx-success-bg))",
    button_info: "var(--mx-chip-bg)",
    button_info_foreground: "var(--mx-text-accent)",
    button_info_hover: "var(--mx-hover)",
    button_info_active: "var(--mx-pressed)",
    // Status fills (alerts, badges, notifications): the status ink as the fill, the sheet as the text on it.
    danger: "var(--mx-danger)",
    danger_foreground: "var(--mx-workspace-sheet)",
    danger_hover: "color-mix(in srgb, var(--mx-danger) 86%, var(--mx-text))",
    danger_active: "color-mix(in srgb, var(--mx-danger) 86%, var(--mx-workspace-sheet))",
    warning: "var(--mx-warning)",
    warning_foreground: "var(--mx-workspace-sheet)",
    warning_hover: "color-mix(in srgb, var(--mx-warning) 86%, var(--mx-text))",
    warning_active: "color-mix(in srgb, var(--mx-warning) 86%, var(--mx-workspace-sheet))",
    success: "var(--mx-success)",
    success_foreground: "var(--mx-workspace-sheet)",
    success_hover: "color-mix(in srgb, var(--mx-success) 86%, var(--mx-text))",
    success_active: "color-mix(in srgb, var(--mx-success) 86%, var(--mx-workspace-sheet))",
    // Mixdog has no info role: the brand ink stands in.
    info: "var(--mx-text-accent)",
    info_foreground: "var(--mx-workspace-sheet)",
    info_hover: "color-mix(in srgb, var(--mx-text-accent) 86%, var(--mx-text))",
    info_active: "color-mix(in srgb, var(--mx-text-accent) 86%, var(--mx-workspace-sheet))",
    // Lists and tables: no fill of their own (--mx-item-surface), the hover and pressed washes, the card header plate.
    list: "var(--mx-item-surface)",
    list_hover: "var(--mx-hover)",
    list_active: "var(--mx-pressed)",
    list_active_border: "var(--mx-border-strong)",
    list_even: "var(--mx-surface-plate)",
    list_head: "var(--mx-card-header-surface)",
    list_highlight_foreground: "var(--mx-text-accent)",
    table: "var(--mx-item-surface)",
    table_hover: "var(--mx-hover)",
    table_active: "var(--mx-pressed)",
    table_active_border: "var(--mx-border-strong)",
    table_even: "var(--mx-surface-plate)",
    table_head: "var(--mx-card-header-surface)",
    table_head_foreground: "var(--mx-text)",
    table_foot: "var(--mx-card-header-surface)",
    table_foot_foreground: "var(--mx-text-muted)",
    table_row_border: "var(--mx-border-muted)",
    // Tabs: the band behind them, the idle and selected inks, the selected tab's 6% plate (04-workspace-tabs.css).
    tab: "var(--mx-item-surface)",
    tab_active: "color-mix(in srgb, var(--mx-text) 6%, transparent)",
    tab_active_foreground: "var(--mx-text)",
    tab_foreground: "var(--mx-tab-idle-ink)",
    tab_bar: "var(--mx-window-band)",
    tab_bar_segmented: "var(--mx-chip-bg)",
    // The window band carries the title bar, the status bar and the side panel; seams are the structure hairline.
    title_bar: "var(--mx-window-band)",
    title_bar_border: "var(--mx-border-structure)",
    status_bar: "var(--mx-window-band)",
    status_bar_border: "var(--mx-border-structure)",
    sidebar: "var(--mx-window-band)",
    sidebar_foreground: "var(--mx-text)",
    sidebar_border: "var(--mx-border-structure)",
    sidebar_accent: "var(--mx-hover)",
    sidebar_accent_foreground: "var(--mx-text)",
    sidebar_primary: "var(--mx-pressed)",
    sidebar_primary_foreground: "var(--mx-text)",
    // Scrollbars: a clear track and Mixdog's one thumb ink.
    scrollbar: "var(--mx-item-surface)",
    scrollbar_thumb: "var(--mx-scrollbar-thumb)",
    scrollbar_thumb_hover: "var(--mx-scrollbar-thumb-hover)",
    // Controls: meters for tracks and fills, the white thumb, the raised plate for skeletons. Mixdog drew a ring around a switch
    // that is off; the Kit draws none, so its track is dark enough to be seen on a card.
    switch: "color-mix(in srgb, var(--mx-text) 48%, transparent)",
    switch_thumb: "var(--mx-grey-50)",
    slider_bar: "var(--mx-meter-track)",
    slider_thumb: "var(--mx-grey-50)",
    progress_bar: "var(--mx-meter-fill)",
    skeleton: "var(--mx-bg-layer-1)",
    // Containers: no fill (cards are a hairline frame), the card header plate for labels.
    accordion: "var(--mx-item-surface)",
    group_box: "var(--mx-surface-plate)",
    group_box_foreground: "var(--mx-text)",
    description_list_label: "var(--mx-card-header-surface)",
    description_list_label_foreground: "var(--mx-text-muted)",
    // Drag and drop: the accent line Mixdog draws for a drop.
    drag_border: "var(--mx-accent)",
    drop_target: "color-mix(in srgb, var(--mx-accent) 16%, transparent)",
    // Charts: the one categorical palette, the status inks for up and down, the muted hairline for the grid.
    chart_1: "var(--mx-chart-blue)",
    chart_2: "var(--mx-chart-teal)",
    chart_3: "var(--mx-chart-gold)",
    chart_4: "var(--mx-chart-purple)",
    chart_5: "var(--mx-chart-pink)",
    chart_bullish: "var(--mx-success)",
    chart_bearish: "var(--mx-danger)",
    chart_grid: "var(--mx-border-muted)",
    // Base hues: the status and chart inks, each light variant a 16% plate over the deepest surface (as the status
    // plates are mixed).
    red: "var(--mx-danger)",
    red_light: "var(--mx-danger-bg)",
    green: "var(--mx-success)",
    green_light: "var(--mx-success-bg)",
    blue: "var(--mx-text-accent)",
    blue_light: "color-mix(in srgb, var(--mx-text-accent) 16%, var(--mx-bg-deep))",
    yellow: "var(--mx-warning)",
    yellow_light: "var(--mx-warning-bg)",
    magenta: "var(--mx-merged)",
    magenta_light: "color-mix(in srgb, var(--mx-merged) 16%, var(--mx-bg-deep))",
    cyan: "var(--mx-chart-teal)",
    cyan_light: "color-mix(in srgb, var(--mx-chart-teal) 16%, var(--mx-bg-deep))",
}

/// Lays the tokens on the Kit's theme: every `ThemeColor` field, the two radii, and the font sizes the Kit takes.
pub fn apply_to_kit(tokens: &TokenSet, theme: &mut Theme) {
    assign_colors(&mut theme.colors, tokens);
    theme.mode = kit_mode(tokens.mode());
    theme.radius = length(tokens, "var(--mx-radius-md)", 6.0);
    theme.radius_lg = length(tokens, "var(--mx-radius-lg)", 10.0);
    theme.font_size = length(tokens, "var(--mx-font-ui)", 14.0);
    theme.mono_font_size = length(tokens, "var(--mx-font-code)", 13.0);
    theme.shadow = true;
}

pub fn kit_mode(mode: Mode) -> ThemeMode {
    match mode {
        Mode::Dark => ThemeMode::Dark,
        Mode::Light => ThemeMode::Light,
    }
}

/// Dark or light from the Appearance setting (Settings → Appearance): System follows the window's appearance, Dark and
/// Light hold whatever the system says (Mixdog's `resolveThemePreference`).
pub fn mode_for(setting: Appearance, window: WindowAppearance) -> Mode {
    match setting {
        Appearance::Dark => Mode::Dark,
        Appearance::Light => Mode::Light,
        Appearance::System => match window {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Mode::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => Mode::Light,
        },
    }
}

fn part_colors(mode: Mode) -> [&'static str; 4] {
    let (green, purple) = match mode {
        Mode::Dark => ("color-mix(in srgb, var(--mx-chart-green) 80%, black)", "color-mix(in srgb, var(--mx-chart-purple) 45%, white)"),
        Mode::Light => ("color-mix(in srgb, var(--mx-chart-green) 70%, black)", "color-mix(in srgb, var(--mx-chart-purple) 50%, black)"),
    };
    ["var(--mx-chart-blue)", "var(--mx-chart-gold)", green, purple]
}

/// Near the card in both modes: it stands behind the ones that have a name.
fn rest_color(mode: Mode) -> &'static str {
    match mode {
        Mode::Dark => "color-mix(in srgb, var(--mx-chart-grey) 60%, black)",
        Mode::Light => "color-mix(in srgb, var(--mx-chart-grey) 60%, white)",
    }
}

/// The roles the Kit has no field for, from the same tokens.
#[derive(Clone, Debug)]
pub struct AppTheme {
    pub mode: Mode,
    /// Mixdog's brand ink (`--mx-text-accent`): running marks, links in chrome, the jump control.
    pub accent_ink: Hsla,
    /// The title bar, rail and (dark) side panel band.
    pub window_band: Hsla,
    /// The main panel's reading sheet.
    pub sheet: Hsla,
    /// The side panel: the band in dark, the reading sheet in light (06-activity-rail.css).
    pub side_panel: Hsla,
    pub text: Hsla,
    pub text_soft: Hsla,
    pub text_muted: Hsla,
    pub text_time: Hsla,
    pub icon: Hsla,
    pub icon_muted: Hsla,
    pub row_title: Hsla,
    pub row_title_active: Hsla,
    /// The rail's resting glyph ink and its hover and selected tiles.
    pub rail_ink: Hsla,
    pub rail_tile_hover: Hsla,
    pub rail_tile_active: Hsla,
    pub tab_idle_ink: Hsla,
    pub tab_plate: Hsla,
    pub border_structure: Hsla,
    pub border_muted: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    /// Light mode's opaque row washes (a translucent wash shows under stacked actions).
    pub row_hover: Hsla,
    pub row_selected: Hsla,
    pub user_bubble: Hsla,
    pub composer_surface: Hsla,
    pub surface_plate: Hsla,
    pub card_header: Hsla,
    pub code_surface: Hsla,
    pub code_ink: Hsla,
    pub popup_bg: Hsla,
    pub accent_bg: Hsla,
    pub accent_fg: Hsla,
    pub accent_bg_hover: Hsla,
    pub danger: Hsla,
    pub danger_bg: Hsla,
    pub warning: Hsla,
    pub warning_bg: Hsla,
    pub success: Hsla,
    /// The session status hues (session-status.css): needs you, failed, running, finished unread.
    pub status_needs_you: Hsla,
    pub status_failed: Hsla,
    pub status_running: Hsla,
    pub status_unread: Hsla,
    /// The quiet approval button plate and its hover (8% and 13% of the ink).
    pub approval_button: Hsla,
    pub approval_button_hover: Hsla,
    pub chip_bg: Hsla,
    /// The settings page's plates (17-settings.css): the panel on `bg-base`, group cards on `bg-layer-1`.
    pub bg_base: Hsla,
    pub bg_layer_1: Hsla,
    /// The modal scrim behind the wizard and the settings dialogs.
    pub scrim: Hsla,
    /// The status pills' washes (`settings-status--warning`, `--danger`: 10% of the ink).
    pub warning_wash: Hsla,
    pub danger_wash: Hsla,
    pub success_bg: Hsla,
    /// The parts of a bar (`used/bars.rs`), and of what is left over beside them: Mixdog's chart inks, of which some are lighter or darker, so
    /// that any two stay apart on a card, also for a person who does not tell red from green.
    pub parts: [Hsla; 4],
    pub parts_rest: Hsla,
    pub titlebar_height: Pixels,
    pub radius_sm: Pixels,
    pub radius_md: Pixels,
    pub radius_lg: Pixels,
    pub radius_xl: Pixels,
    pub radius_sheet: Pixels,
    pub font_micro: Pixels,
    pub font_meta: Pixels,
    pub font_ui: Pixels,
    pub font_body: Pixels,
    pub font_reply: Pixels,
    pub font_code: Pixels,
    pub font_panel_title: Pixels,
    /// Page titles (Settings, the wizard's step titles sit above them at 29px).
    pub font_page_title: Pixels,
    pub line_page_title: Pixels,
    pub line_meta: Pixels,
    pub line_ui: Pixels,
    pub line_body: Pixels,
    pub line_prose: Pixels,
}

impl Global for AppTheme {}

impl AppTheme {
    pub fn from_tokens(tokens: &TokenSet) -> AppTheme {
        let c = |css: &str| color_or_log(tokens, "app", css);
        let l = |css: &str, fallback: f32| length(tokens, css, fallback);
        let light = tokens.mode() == Mode::Light;
        AppTheme {
            mode: tokens.mode(),
            accent_ink: c("var(--mx-text-accent)"),
            window_band: c("var(--mx-window-band)"),
            sheet: c("var(--mx-workspace-sheet)"),
            side_panel: if light { c("var(--mx-workspace-sheet)") } else { c("var(--mx-window-band)") },
            text: c("var(--mx-text)"),
            text_soft: c("var(--mx-text-soft)"),
            text_muted: c("var(--mx-text-muted)"),
            text_time: c("color-mix(in srgb, var(--mx-text-muted) 70%, var(--mx-accent))"),
            icon: c("var(--mx-icon)"),
            icon_muted: c("var(--mx-icon-muted)"),
            row_title: c("var(--mx-row-title-ink)"),
            row_title_active: c("var(--mx-row-title-ink-active)"),
            // White at 50% on the dark band; the theme's ink at 65% on the light one.
            rail_ink: if light { c("color-mix(in srgb, var(--mx-text) 65%, transparent)") } else { c("rgb(255 255 255 / 50%)") },
            rail_tile_hover: c("color-mix(in srgb, var(--mx-text) 6%, transparent)"),
            rail_tile_active: c("color-mix(in srgb, var(--mx-text) 11%, transparent)"),
            tab_idle_ink: c("var(--mx-tab-idle-ink)"),
            tab_plate: c("color-mix(in srgb, var(--mx-text) 6%, transparent)"),
            border_structure: c("var(--mx-border-structure)"),
            border_muted: c("var(--mx-border-muted)"),
            border: c("var(--mx-border)"),
            border_strong: c("var(--mx-border-strong)"),
            hover: c("var(--mx-hover)"),
            pressed: c("var(--mx-pressed)"),
            row_hover: if light { c("var(--mx-hover-opaque)") } else { c("var(--mx-hover)") },
            row_selected: if light { c("var(--mx-pressed-opaque)") } else { c("var(--mx-pressed)") },
            user_bubble: c("var(--mx-user-bubble)"),
            composer_surface: c("var(--mx-composer-surface)"),
            surface_plate: c("var(--mx-surface-plate)"),
            card_header: c("var(--mx-card-header-surface)"),
            code_surface: c("var(--mx-code-surface, var(--mx-bg-layer-1))"),
            code_ink: c("var(--mx-code-ink, var(--mx-text))"),
            popup_bg: c("var(--mx-popup-bg)"),
            accent_bg: c("var(--mx-accent-bg)"),
            accent_fg: c("var(--mx-accent-fg, var(--mx-grey-50))"),
            accent_bg_hover: c("color-mix(in srgb, var(--mx-accent-bg) 88%, var(--mx-grey-50))"),
            danger: c("var(--mx-danger)"),
            danger_bg: c("var(--mx-danger-bg)"),
            warning: c("var(--mx-warning)"),
            warning_bg: c("var(--mx-warning-bg)"),
            success: c("var(--mx-success)"),
            status_needs_you: c("var(--mx-warning)"),
            status_failed: c("var(--mx-danger)"),
            status_running: c("var(--mx-text-accent)"),
            status_unread: c("var(--mx-success)"),
            approval_button: c("color-mix(in srgb, var(--mx-text) 8%, transparent)"),
            approval_button_hover: c("color-mix(in srgb, var(--mx-text) 13%, transparent)"),
            chip_bg: c("var(--mx-chip-bg)"),
            bg_base: c("var(--mx-bg-base)"),
            bg_layer_1: c("var(--mx-bg-layer-1)"),
            scrim: c("var(--mx-scrim)"),
            warning_wash: c("color-mix(in srgb, var(--mx-warning) 10%, transparent)"),
            danger_wash: c("color-mix(in srgb, var(--mx-danger) 10%, transparent)"),
            success_bg: c("var(--mx-success-bg)"),
            parts: part_colors(tokens.mode()).map(c),
            parts_rest: c(rest_color(tokens.mode())),
            titlebar_height: l("var(--titlebar-height)", 35.0),
            radius_sm: l("var(--mx-radius-sm)", 3.0),
            radius_md: l("var(--mx-radius-md)", 6.0),
            radius_lg: l("var(--mx-radius-lg)", 10.0),
            radius_xl: l("var(--mx-radius-xl)", 12.0),
            radius_sheet: l("var(--mx-radius-sheet)", 16.0),
            font_micro: l("var(--mx-font-micro)", 12.0),
            font_meta: l("var(--mx-font-meta)", 13.0),
            font_ui: l("var(--mx-font-ui)", 14.0),
            font_body: l("var(--mx-font-body)", 15.0),
            font_reply: l("var(--mx-font-reply)", 15.0),
            font_code: l("var(--mx-font-code)", 13.0),
            font_panel_title: l("var(--mx-rail-panel-title)", 16.0),
            font_page_title: l("var(--mx-font-page-title)", 20.0),
            line_page_title: l("var(--mx-line-page-title)", 28.0),
            line_meta: l("var(--mx-line-meta)", 16.0),
            line_ui: l("var(--mx-line-ui)", 20.0),
            line_body: l("var(--mx-line-body)", 24.0),
            line_prose: l("var(--mx-line-prose)", 26.0),
        }
    }

    pub fn global(cx: &App) -> &AppTheme {
        cx.global::<AppTheme>()
    }
}

/// Applies `mode` and the fonts in use to the Kit and the app: the Kit's own theme for the mode first (its highlight
/// theme), then the token mapping and the inks of code over it, since loading a mode replaces the colours.
pub fn apply(mode: Mode, cx: &mut App) {
    let fonts = Fonts::global(cx).clone();
    let tokens = TokenSet::build_with(mode, None, fonts.scales());
    Theme::change(kit_mode(mode), None, cx);
    Theme::update(cx, |theme| {
        apply_to_kit(&tokens, theme);
        theme.font_family = fonts.interface;
        theme.mono_font_family = fonts.code;
    });
    cx.set_global(AppTheme::from_tokens(&tokens));
    crate::workbench::file::colors::lay_on(cx);
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use coy_theme::color::{Hex, Rgba, blend, contrast_ratio};

    use super::*;

    /// The Kit's field names, from its own serialisation (the struct is `#[non_exhaustive]`).
    fn kit_fields() -> BTreeSet<String> {
        let value = serde_json::to_value(ThemeColor::default()).expect("ThemeColor serialises");
        value.as_object().expect("an object").keys().cloned().collect()
    }

    #[test]
    fn every_kit_colour_field_has_one_row() {
        let rows: Vec<&str> = KIT_COLORS.iter().map(|(field, _)| *field).collect();
        let unique: BTreeSet<String> = rows.iter().map(|field| field.to_string()).collect();
        assert_eq!(unique.len(), rows.len(), "a field is assigned twice");
        let fields = kit_fields();
        let missing: Vec<_> = fields.difference(&unique).collect();
        let unknown: Vec<_> = unique.difference(&fields).collect();
        assert!(missing.is_empty(), "Kit fields left at the Kit's default: {missing:?}");
        assert!(unknown.is_empty(), "rows that name no Kit field: {unknown:?}");
        // GPUI Kit 1.0.0's count; a Kit upgrade that adds a field fails here until the table assigns it.
        assert_eq!(fields.len(), 140);
    }

    #[test]
    fn every_row_is_a_colour_in_both_modes_and_reaches_its_field() {
        for mode in [Mode::Dark, Mode::Light] {
            let tokens = TokenSet::build(mode, None);
            for (field, css) in KIT_COLORS {
                assert!(color(&tokens, css).is_some(), "{field} = {css} is not a colour in {}", mode.name());
            }
            // A sentinel no token produces: after the mapping no field may still hold it.
            let sentinel = Hsla { h: 0.5, s: 0.123, l: 0.456, a: 0.789 };
            let mut colors = ThemeColor::default();
            let mut fill = serde_json::to_value(colors).unwrap();
            for value in fill.as_object_mut().unwrap().values_mut() {
                *value = serde_json::to_value(sentinel).unwrap();
            }
            colors = serde_json::from_value(fill).unwrap();
            assign_colors(&mut colors, &tokens);
            let after = serde_json::to_value(colors).unwrap();
            let left: Vec<_> =
                after.as_object().unwrap().iter().filter(|(_, value)| **value == serde_json::to_value(sentinel).unwrap()).map(|(k, _)| k.clone()).collect();
            assert!(left.is_empty(), "fields the mapping did not assign in {}: {left:?}", mode.name());
        }
    }

    #[test]
    fn the_brand_ink_stays_out_of_the_kit_accent() {
        let tokens = TokenSet::build(Mode::Dark, None);
        let mut colors = ThemeColor::default();
        assign_colors(&mut colors, &tokens);
        assert_eq!(colors.accent, color(&tokens, "var(--mx-hover)").unwrap());
        assert_ne!(colors.accent, color(&tokens, "var(--mx-text-accent)").unwrap());
        assert_eq!(AppTheme::from_tokens(&tokens).accent_ink, color(&tokens, "var(--mx-text-accent)").unwrap());
    }

    #[test]
    fn a_switch_that_is_off_is_seen_on_a_card_and_its_thumb_on_it() {
        for mode in [Mode::Dark, Mode::Light] {
            let tokens = TokenSet::build(mode, None);
            let field = |name: &str| KIT_COLORS.iter().find(|(field, _)| *field == name).unwrap().1;
            let ink = |css: &str| match tokens.evaluate(css) {
                Some(Value::Color(color)) => color,
                other => panic!("{css} is {other:?}"),
            };
            let page = ink("var(--mx-bg-base)").to_hex();
            let on = |color: Rgba, under: Hex| blend(Rgba { a: 1.0, ..color }.to_hex(), under, color.a.into());
            let card = on(ink("var(--mx-bg-layer-1)"), page);
            let track = on(ink(field("switch")), card);
            assert!(contrast_ratio(track, card) >= 2.9, "{} {}", mode.name(), contrast_ratio(track, card));
            assert!(contrast_ratio(ink(field("switch_thumb")).to_hex(), track) >= 2.9, "{}", mode.name());
        }
    }

    /// How far two colours are apart, in OKLab times 100, for somebody whose eyes do to light what `sees` says.
    fn apart(one: Rgba, other: Rgba, sees: &[[f64; 3]; 3]) -> f64 {
        let lab = |color: Rgba| {
            let light = [color.r, color.g, color.b].map(f64::from).map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
            let of = |row: &[f64; 3], by: &[f64; 3]| row.iter().zip(by).map(|(a, b)| a * b).sum::<f64>();
            let seen = sees.map(|row| of(&row, &light).clamp(0.0, 1.0));
            let cones = [[0.41222147, 0.53633254, 0.05144599], [0.21190350, 0.68069955, 0.10739696], [0.08830246, 0.28171884, 0.62997870]];
            let cones = cones.map(|row| of(&row, &seen).cbrt());
            let lab = [[0.21045426, 0.79361779, -0.00407205], [1.97799850, -2.42859221, 0.45059371], [0.02590404, 0.78277177, -0.80867577]];
            lab.map(|row| of(&row, &cones))
        };
        lab(one).iter().zip(lab(other)).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt() * 100.0
    }

    #[test]
    fn the_parts_of_a_bar_stay_apart_also_for_who_does_not_tell_red_from_green() {
        const ALL: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        // Machado, Oliveira and Fernandes (2009): without the cones for red, and without those for green.
        const NO_RED: [[f64; 3]; 3] = [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]];
        const NO_GREEN: [[f64; 3]; 3] = [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]];
        for mode in [Mode::Dark, Mode::Light] {
            let tokens = TokenSet::build(mode, None);
            let ink = |css: &str| match tokens.evaluate(css) {
                Some(Value::Color(color)) => color,
                other => panic!("{css} is {other:?}"),
            };
            let inks: Vec<Rgba> = part_colors(mode).into_iter().chain([rest_color(mode)]).map(ink).collect();
            for (at, one) in inks.iter().enumerate() {
                for other in &inks[at + 1..] {
                    assert!(apart(*one, *other, &ALL) >= 15.0, "{} {one:?} {other:?}", mode.name());
                    assert!([NO_RED, NO_GREEN].iter().all(|sees| apart(*one, *other, sees) >= 10.0), "{} {one:?} {other:?}", mode.name());
                }
            }
            let card = ink("var(--mx-bg-layer-1)").to_hex();
            assert!(inks[..4].iter().all(|ink| contrast_ratio(ink.to_hex(), card) >= 3.0), "{}", mode.name());
        }
    }

    #[test]
    fn radii_and_sizes_come_from_the_tokens() {
        let tokens = TokenSet::build(Mode::Light, None);
        let mut theme = Theme::default();
        apply_to_kit(&tokens, &mut theme);
        assert_eq!(theme.radius, px(6.));
        assert_eq!(theme.radius_lg, px(10.));
        assert_eq!(theme.font_size, px(14.));
        assert_eq!(theme.mono_font_size, px(13.));
        assert_eq!(theme.mode, ThemeMode::Light);
        let app = AppTheme::from_tokens(&tokens);
        assert_eq!(app.titlebar_height, px(35.));
        assert_eq!(app.side_panel, app.sheet, "the light side panel takes the reading sheet");
    }
}
