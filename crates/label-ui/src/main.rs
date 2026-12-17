//! Native egui shell for the pure-Rust label studio.
//!
//! The canvas is rendered by `label-render`, not by the UI toolkit, so what the
//! user sees and what the printer receives come from the same scene.

use calamine::Reader;
use eframe::egui;
use glass::{CanvasData, FrostCache, GlassMode, GlassPrefs};
use label_btw::BtwFile;
use label_core::{
    BarcodeElement, Document, Element, ElementBase, QrElement, ShapeElement, TableColumn,
    TableElement, TextElement, Variable,
};
use label_print::{default_printer, list_printers, send_raw};
use label_render::{
    render_cpcl, render_dpl, render_epl, render_ipl, render_pdf, render_png, render_rgba,
    render_tspl_copies, render_zpl,
};
use label_store::{ComponentEntry, LabelEntry, Store};
use rfd::FileDialog;
use std::collections::HashMap;
use std::sync::{
    LazyLock,
    atomic::{AtomicBool, Ordering},
};

mod glass;

// ---------------------------------------------------------------------------
// Material 3 Expressive design tokens
// ---------------------------------------------------------------------------

/// Every color, shape, metric and type size used by the designer chrome.
///
/// Draw code must read from this struct (or from the helpers below) instead of
/// hard-coding `Color32` values, corner radii or font sizes. Token names
/// describe roles, never colors, so a dark theme is a swap of values.
struct UiTokens {
    // --- M3 color roles -------------------------------------------------
    primary: egui::Color32,
    on_primary: egui::Color32,
    /// Secondary accent: the menu focus indicator.
    secondary: egui::Color32,
    secondary_container: egui::Color32,
    on_secondary_container: egui::Color32,
    surface: egui::Color32,
    surface_container_low: egui::Color32,
    surface_container: egui::Color32,
    surface_container_high: egui::Color32,
    surface_container_highest: egui::Color32,
    on_surface: egui::Color32,
    on_surface_variant: egui::Color32,
    outline: egui::Color32,
    outline_variant: egui::Color32,
    error: egui::Color32,
    warning: egui::Color32,
    success: egui::Color32,
    info: egui::Color32,

    // --- canvas ---------------------------------------------------------
    selection_fill: egui::Color32,
    hover_stroke: egui::Color32,
    ruler_band: egui::Color32,
    grid_minor: egui::Color32,
    grid_major: egui::Color32,
    ruler_tick: egui::Color32,
    ruler_text: egui::Color32,
    selection_stroke: egui::Color32,
    selection_handle_fill: egui::Color32,
    marquee_fill: egui::Color32,
    marquee_stroke: egui::Color32,
    /// Opaque pasteboard behind the page; the canvas is never glass.
    canvas_pasteboard: egui::Color32,
    /// Opaque paper face of the label; stays paper-white in dark mode.
    page_fill: egui::Color32,
    // --- glass (MD3E: a role-coloured tint, a sheen and two edges) -------
    /// Docked chrome: menu bar, toolbar and status bar.
    glass_chrome_fill: egui::Color32,
    /// Left navigation panel.
    glass_panel_fill: egui::Color32,
    /// Right property panel (one tonal step up).
    glass_panel_strong_fill: egui::Color32,
    /// Floating surfaces over the canvas, such as the toast.
    glass_float_fill: egui::Color32,
    /// Menus, dropdowns, popovers and tooltips.
    glass_menu_fill: egui::Color32,
    /// Dialogs.
    glass_dialog_fill: egui::Color32,
    /// Filled inputs and combos sitting on a glass panel.
    glass_input_fill: egui::Color32,
    /// Sheen laid over every glass fill.
    glass_sheen: egui::Color32,
    /// 1px boundary of a glass surface.
    glass_edge_outer: egui::Color32,
    /// 1px highlight along the top and left edges of a glass surface.
    glass_edge_inner: egui::Color32,
    /// 1px contact shadow that bites a floating surface onto its backdrop.
    glass_edge_shadow: egui::Color32,
    /// Modal scrim behind a dialog.
    glass_scrim: egui::Color32,
    // --- elevation (shadows are reserved for floating surfaces) ---------
    shadow_page: egui::Shadow,
    /// Level 2: menus and popovers.
    shadow_level2: egui::Shadow,
    /// Level 3: dialogs.
    shadow_level3: egui::Shadow,
    // --- state layers (M3: hover 8%, pressed 10%, dragged 16%) -----------
    hover_alpha: u8,
    pressed_alpha: u8,
    dragged_alpha: u8,
    disabled_alpha: f32,
    // --- motion (M3 duration tokens, in seconds) -------------------------
    /// State layer fade.
    t_state: f32,
    /// Menus and popovers opening.
    t_overlay: f32,
    /// Dialogs entering.
    t_dialog: f32,
    // --- shape scale ----------------------------------------------------
    radius_none: u8,
    radius_xs: u8,
    radius_sm: u8,
    radius_md: u8,
    radius_xl: u8,
    /// Capsule: half of the 32px control height (epaint clamps to the rect).
    radius_full: u8,
    // --- metrics --------------------------------------------------------
    /// One captioned row of the two-row toolbar.
    toolbar_row_height: f32,
    /// Single-row docked toolbar.
    toolbar_docked_height: f32,
    control_height: f32,
    list_row_height: f32,
    rail_tab_height: f32,
    /// Active indicator of a navigation destination (a 56 x 32 capsule).
    rail_indicator_width: f32,
    input_height: f32,
    status_bar_height: f32,
    panel_padding: f32,
    section_gap: f32,
    group_gap: f32,
    item_gap: f32,
    icon_size: f32,
    /// Leading icon of a list row (expressive list: 20px).
    list_icon_size: f32,
    /// Visual size of a square icon button (zoom steppers, dialog close).
    icon_button: f32,
    /// Hit area of an icon button; the visual stays centred inside it.
    icon_hit: f32,
    /// Square icon chip (align, distribute, flip).
    icon_chip: f32,
    /// Illustration of an empty state.
    empty_state_icon: f32,
    toast_max_width: f32,
    toast_duration: f32,
    /// Hit area of an inline row toggle.
    toggle_hit: f32,
    prop_label_width: f32,
    canvas_padding: f32,
    /// Strip reserved for the pinned rulers.
    ruler_thickness: f32,
    selection_handle: f32,
    focus_ring_width: f32,
    /// Gap between a control and its focus ring.
    focus_offset: f32,
    batch_preview_max_height: f32,

    // --- type scale -----------------------------------------------------
    label_large: f32,
    body_medium: f32,
    body_small: f32,
    headline_small: f32,
    title_large: f32,
    title_small: f32,
    prop_label: f32,
    prop_value: f32,
}

fn light_tokens() -> UiTokens {
    UiTokens {
        // M3 role structure; the primary hue keeps the LabelForge accent and the
        // containers are its tonal variants.
        primary: egui::Color32::from_rgb(0x25, 0x63, 0xEB),
        on_primary: egui::Color32::from_rgb(0xFF, 0xFF, 0xFF),
        secondary: egui::Color32::from_rgb(0x54, 0x5F, 0x71),
        secondary_container: egui::Color32::from_rgb(0xE8, 0xDE, 0xF8),
        on_secondary_container: egui::Color32::from_rgb(0x4A, 0x44, 0x58),
        surface: egui::Color32::from_rgb(0xFE, 0xF7, 0xFF),
        surface_container_low: egui::Color32::from_rgb(0xF7, 0xF2, 0xFA),
        surface_container: egui::Color32::from_rgb(0xF3, 0xED, 0xF7),
        surface_container_high: egui::Color32::from_rgb(0xEC, 0xE6, 0xF0),
        surface_container_highest: egui::Color32::from_rgb(0xE6, 0xE0, 0xE9),
        on_surface: egui::Color32::from_rgb(0x1D, 0x1B, 0x20),
        on_surface_variant: egui::Color32::from_rgb(0x49, 0x45, 0x4F),
        outline: egui::Color32::from_rgb(0x79, 0x74, 0x7E),
        outline_variant: egui::Color32::from_rgb(0xCA, 0xC4, 0xD0),
        // Status text roles; every one clears 4.5:1 on the docked surfaces.
        error: egui::Color32::from_rgb(0xB3, 0x26, 0x1E),
        warning: egui::Color32::from_rgb(0x7A, 0x4A, 0x00),
        success: egui::Color32::from_rgb(0x15, 0x65, 0x2B),
        info: egui::Color32::from_rgb(0x1D, 0x4F, 0xD8),

        selection_fill: egui::Color32::from_rgba_unmultiplied_const(0x25, 0x63, 0xEB, 0x14),
        hover_stroke: egui::Color32::from_rgba_unmultiplied_const(0x25, 0x63, 0xEB, 0x99),
        ruler_band: egui::Color32::from_rgba_unmultiplied_const(0x25, 0x63, 0xEB, 0x38),
        grid_minor: egui::Color32::from_rgba_unmultiplied_const(0xCA, 0xC4, 0xD0, 0x70),
        grid_major: egui::Color32::from_rgba_unmultiplied_const(0x79, 0x74, 0x7E, 0x60),
        ruler_tick: egui::Color32::from_rgb(0x79, 0x74, 0x7E),
        ruler_text: egui::Color32::from_rgb(0x49, 0x45, 0x4F),
        selection_stroke: egui::Color32::from_rgb(0x25, 0x63, 0xEB),
        selection_handle_fill: egui::Color32::from_rgb(0xFF, 0xFF, 0xFF),
        marquee_fill: egui::Color32::from_rgba_unmultiplied_const(0x25, 0x63, 0xEB, 0x22),
        marquee_stroke: egui::Color32::from_rgb(0x25, 0x63, 0xEB),
        canvas_pasteboard: egui::Color32::from_rgb(0xF4, 0xF1, 0xEB),
        page_fill: egui::Color32::from_rgb(0xFF, 0xFF, 0xFF),
        // Glass fills are a role colour plus an alpha; the alpha floor keeps
        // on-surface-variant text at 5.62:1 over the worst backdrop (black).
        glass_chrome_fill: egui::Color32::from_rgba_unmultiplied_const(0xF3, 0xED, 0xF7, 0xD6),
        glass_panel_fill: egui::Color32::from_rgba_unmultiplied_const(0xF3, 0xED, 0xF7, 0xD6),
        glass_panel_strong_fill: egui::Color32::from_rgba_unmultiplied_const(
            0xEC, 0xE6, 0xF0, 0xD6,
        ),
        glass_float_fill: egui::Color32::from_rgba_unmultiplied_const(0xF3, 0xED, 0xF7, 0xE0),
        glass_menu_fill: egui::Color32::from_rgba_unmultiplied_const(0xF3, 0xED, 0xF7, 0xEB),
        glass_dialog_fill: egui::Color32::from_rgba_unmultiplied_const(0xEC, 0xE6, 0xF0, 0xF5),
        glass_input_fill: egui::Color32::from_rgba_unmultiplied_const(0xE6, 0xE0, 0xE9, 0xE0),
        glass_sheen: egui::Color32::from_rgba_unmultiplied_const(0xFF, 0xFF, 0xFF, 0x0F),
        glass_edge_outer: egui::Color32::from_rgba_unmultiplied_const(0xCA, 0xC4, 0xD0, 0xFF),
        glass_edge_inner: egui::Color32::from_rgba_unmultiplied_const(0xFF, 0xFF, 0xFF, 0x8C),
        glass_edge_shadow: egui::Color32::from_rgba_unmultiplied_const(0x00, 0x00, 0x00, 0x24),
        glass_scrim: egui::Color32::from_rgba_unmultiplied_const(0x00, 0x00, 0x00, 0x52),
        shadow_page: egui::Shadow {
            offset: [0, 1],
            blur: 8,
            spread: 0,
            color: egui::Color32::from_black_alpha(30),
        },
        // egui has one shadow layer, so the official key + ambient pair is
        // folded into a single 18% black layer.
        shadow_level2: egui::Shadow {
            offset: [0, 2],
            blur: 6,
            spread: 2,
            color: egui::Color32::from_black_alpha(46),
        },
        shadow_level3: egui::Shadow {
            offset: [0, 4],
            blur: 8,
            spread: 3,
            color: egui::Color32::from_black_alpha(46),
        },
        hover_alpha: 20,   // 8%
        pressed_alpha: 26, // 10%
        dragged_alpha: 41, // 16%
        disabled_alpha: 0.38,
        t_state: 0.100,
        t_overlay: 0.150,
        t_dialog: 0.200,
        radius_none: 0,
        radius_xs: 4,
        radius_sm: 8,
        radius_md: 12,
        radius_xl: 28,
        // The largest radius epaint takes; it clamps to the rect, so every
        // capsule stays a capsule whatever its size.
        radius_full: 255,
        toolbar_row_height: 56.0,
        toolbar_docked_height: 64.0,
        control_height: 32.0,
        list_row_height: 34.0,
        rail_tab_height: 48.0,
        rail_indicator_width: 56.0,
        input_height: 40.0,
        status_bar_height: 32.0,
        panel_padding: 8.0,
        section_gap: 16.0,
        group_gap: 8.0,
        item_gap: 4.0,
        icon_size: 24.0,
        list_icon_size: 20.0,
        icon_button: 28.0,
        icon_hit: 40.0,
        icon_chip: 28.0,
        empty_state_icon: 40.0,
        toast_max_width: 420.0,
        toast_duration: 4.0,
        toggle_hit: 32.0,
        prop_label_width: 96.0,
        canvas_padding: 24.0,
        ruler_thickness: 24.0,
        selection_handle: 8.0,
        focus_ring_width: 3.0,
        focus_offset: 2.0,

        batch_preview_max_height: 200.0,
        label_large: 14.0,
        body_medium: 14.0,
        body_small: 12.0,
        headline_small: 24.0,
        title_large: 20.0,
        title_small: 14.0,
        prop_label: 12.0,
        prop_value: 14.0,
    }
}

/// The dark palette: M3 neutral surfaces with the same role structure. The
/// label paper stays white; only the chrome and pasteboard change.
fn dark_tokens() -> UiTokens {
    UiTokens {
        primary: egui::Color32::from_rgb(0xA9, 0xC7, 0xFF),
        on_primary: egui::Color32::from_rgb(0x00, 0x31, 0x5B),
        secondary: egui::Color32::from_rgb(0xBC, 0xC7, 0xDB),
        secondary_container: egui::Color32::from_rgb(0x4A, 0x44, 0x58),
        on_secondary_container: egui::Color32::from_rgb(0xE8, 0xDE, 0xF8),
        surface: egui::Color32::from_rgb(0x14, 0x12, 0x18),
        surface_container_low: egui::Color32::from_rgb(0x1D, 0x1B, 0x20),
        surface_container: egui::Color32::from_rgb(0x21, 0x1F, 0x26),
        surface_container_high: egui::Color32::from_rgb(0x2B, 0x29, 0x30),
        surface_container_highest: egui::Color32::from_rgb(0x36, 0x34, 0x3B),
        on_surface: egui::Color32::from_rgb(0xE6, 0xE0, 0xE9),
        on_surface_variant: egui::Color32::from_rgb(0xCA, 0xC4, 0xD0),
        outline: egui::Color32::from_rgb(0x93, 0x8F, 0x99),
        outline_variant: egui::Color32::from_rgb(0x49, 0x45, 0x4F),
        error: egui::Color32::from_rgb(0xFF, 0xB4, 0xAB),
        warning: egui::Color32::from_rgb(0xFF, 0xB9, 0x5C),
        success: egui::Color32::from_rgb(0x7B, 0xD8, 0x8F),
        info: egui::Color32::from_rgb(0xA9, 0xC7, 0xFF),
        selection_fill: egui::Color32::from_rgba_unmultiplied_const(0xA9, 0xC7, 0xFF, 0x29),
        hover_stroke: egui::Color32::from_rgba_unmultiplied_const(0xA9, 0xC7, 0xFF, 0x99),
        ruler_band: egui::Color32::from_rgba_unmultiplied_const(0xA9, 0xC7, 0xFF, 0x38),
        grid_minor: egui::Color32::from_rgba_unmultiplied_const(0x49, 0x45, 0x4F, 0x70),
        grid_major: egui::Color32::from_rgba_unmultiplied_const(0x93, 0x8F, 0x99, 0x60),
        ruler_tick: egui::Color32::from_rgb(0x93, 0x8F, 0x99),
        ruler_text: egui::Color32::from_rgb(0xCA, 0xC4, 0xD0),
        selection_stroke: egui::Color32::from_rgb(0xA9, 0xC7, 0xFF),
        selection_handle_fill: egui::Color32::from_rgb(0x14, 0x12, 0x18),
        marquee_fill: egui::Color32::from_rgba_unmultiplied_const(0xA9, 0xC7, 0xFF, 0x22),
        marquee_stroke: egui::Color32::from_rgb(0xA9, 0xC7, 0xFF),
        canvas_pasteboard: egui::Color32::from_rgb(0x0F, 0x0D, 0x13),
        page_fill: egui::Color32::from_rgb(0xFF, 0xFF, 0xFF),
        glass_chrome_fill: egui::Color32::from_rgba_unmultiplied_const(0x21, 0x1F, 0x26, 0xDB),
        glass_panel_fill: egui::Color32::from_rgba_unmultiplied_const(0x21, 0x1F, 0x26, 0xDB),
        glass_panel_strong_fill: egui::Color32::from_rgba_unmultiplied_const(
            0x2B, 0x29, 0x30, 0xDB,
        ),
        glass_float_fill: egui::Color32::from_rgba_unmultiplied_const(0x21, 0x1F, 0x26, 0xE6),
        glass_menu_fill: egui::Color32::from_rgba_unmultiplied_const(0x21, 0x1F, 0x26, 0xF0),
        glass_dialog_fill: egui::Color32::from_rgba_unmultiplied_const(0x2B, 0x29, 0x30, 0xF7),
        glass_input_fill: egui::Color32::from_rgba_unmultiplied_const(0x36, 0x34, 0x3B, 0xE6),
        glass_sheen: egui::Color32::from_rgba_unmultiplied_const(0x00, 0x00, 0x00, 0x1F),
        glass_edge_outer: egui::Color32::from_rgba_unmultiplied_const(0x49, 0x45, 0x4F, 0xFF),
        glass_edge_inner: egui::Color32::from_rgba_unmultiplied_const(0xFF, 0xFF, 0xFF, 0x2E),
        glass_edge_shadow: egui::Color32::from_rgba_unmultiplied_const(0x00, 0x00, 0x00, 0x66),
        glass_scrim: egui::Color32::from_rgba_unmultiplied_const(0x00, 0x00, 0x00, 0x52),
        shadow_page: egui::Shadow {
            offset: [0, 1],
            blur: 8,
            spread: 0,
            color: egui::Color32::from_black_alpha(80),
        },
        shadow_level2: egui::Shadow {
            offset: [0, 2],
            blur: 6,
            spread: 2,
            color: egui::Color32::from_black_alpha(100),
        },
        shadow_level3: egui::Shadow {
            offset: [0, 4],
            blur: 8,
            spread: 3,
            color: egui::Color32::from_black_alpha(120),
        },
        ..light_tokens()
    }
}

/// Set before the first `TOKENS` read in `main`; tests keep the light palette.
static DARK_THEME: AtomicBool = AtomicBool::new(false);

fn set_dark_theme(dark: bool) {
    DARK_THEME.store(dark, Ordering::Relaxed);
}

static TOKENS: LazyLock<UiTokens> = LazyLock::new(|| {
    if DARK_THEME.load(Ordering::Relaxed) {
        dark_tokens()
    } else {
        light_tokens()
    }
});

/// M3 state layer: one translucent tone laid over a component's container.
/// The container keeps its own alpha, so a state layer on a glass fill stays
/// glass instead of turning opaque.
fn state_layer(base: egui::Color32, overlay: egui::Color32, alpha: u8) -> egui::Color32 {
    let alpha = alpha as u32;
    let mix = |base: u8, overlay: u8| -> u8 {
        ((base as u32 * (255 - alpha) + overlay as u32 * alpha + 127) / 255) as u8
    };
    egui::Color32::from_rgba_unmultiplied(
        mix(base.r(), overlay.r()),
        mix(base.g(), overlay.g()),
        mix(base.b(), overlay.b()),
        base.a(),
    )
}

fn apply_theme(ctx: &egui::Context, glass: &GlassPrefs) {
    // egui's stock fonts have no CJK glyphs; add Microsoft YaHei when present
    // so Chinese labels, file names, and document names render in the UI.
    if let Ok(bytes) = std::fs::read("C:/Windows/Fonts/msyh.ttc") {
        ctx.add_font(egui::FontInsert {
            name: "Microsoft YaHei".to_string(),
            data: egui::FontData::from_owned(bytes),
            families: vec![egui::InsertFontFamily {
                family: egui::FontFamily::Proportional,
                priority: egui::FontPriority::Highest,
            }],
        });
    }

    // M3 type scale: label-large 14/20, body-medium 14/20, body-small 12/16,
    // headline-small 24/32.
    let mut style = egui::Style::default();
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::proportional(TOKENS.headline_small),
    );
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional(TOKENS.body_medium),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::proportional(TOKENS.label_large),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::proportional(TOKENS.body_small),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        egui::FontId::monospace(TOKENS.body_small),
    );
    style.text_styles.insert(
        egui::TextStyle::Name("prop-value".into()),
        egui::FontId::proportional(TOKENS.prop_value),
    );
    style.drag_value_text_style = egui::TextStyle::Name("prop-value".into());

    style.spacing.item_spacing = egui::vec2(TOKENS.item_gap, TOKENS.item_gap);
    style.spacing.window_margin = egui::Margin::same(24);
    style.spacing.button_padding = egui::vec2(12.0, 4.0);
    style.spacing.menu_margin = egui::Margin::same(8);
    style.spacing.indent = 16.0;
    style.spacing.interact_size = egui::vec2(TOKENS.control_height, TOKENS.control_height);
    style.spacing.combo_width = 170.0;
    style.spacing.combo_height = TOKENS.control_height;
    style.spacing.text_edit_width = 220.0;
    style.spacing.tooltip_width = 320.0;
    style.spacing.icon_width = 18.0;
    style.spacing.icon_width_inner = 12.0;
    style.spacing.icon_spacing = TOKENS.group_gap;
    style.spacing.slider_width = 120.0;
    style.spacing.extra_text_line_spacing = 2.0;
    // egui drives its own popup and widget fades from one duration; menus
    // and popovers open on the overlay token, state layers use `t_state`.
    // Windows' "show animations" off turns every transition into a cut.
    style.animation_time = if glass.reduced_motion {
        0.0
    } else {
        TOKENS.t_overlay
    };

    // Docked chrome uses elevation 0 and separates with 1px rules; only
    // menus and dialogs keep a shadow.
    let mut visuals = if glass.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.override_text_color = Some(TOKENS.on_surface);
    visuals.weak_text_color = Some(TOKENS.on_surface_variant);
    visuals.panel_fill = TOKENS.surface_container;
    // Every popup egui opens (menus, dropdowns, tooltips) paints its
    // container from `window_fill`.
    visuals.window_fill = TOKENS.glass_menu_fill;
    visuals.faint_bg_color = TOKENS.surface_container_low;
    visuals.extreme_bg_color = TOKENS.surface_container_highest;
    visuals.text_edit_bg_color = Some(TOKENS.glass_input_fill);
    visuals.hyperlink_color = TOKENS.primary;
    visuals.warn_fg_color = TOKENS.warning;
    visuals.error_fg_color = TOKENS.error;
    visuals.window_stroke = egui::Stroke::new(1.0, TOKENS.glass_edge_outer);
    visuals.window_corner_radius = egui::CornerRadius::same(TOKENS.radius_sm);
    visuals.window_shadow = TOKENS.shadow_level3;
    visuals.popup_shadow = TOKENS.shadow_level2;
    // Menu container: extra-small radius, elevation 2.
    visuals.menu_corner_radius = egui::CornerRadius::same(TOKENS.radius_xs);

    visuals.selection.bg_fill = TOKENS.secondary_container;
    visuals.selection.stroke = egui::Stroke::new(2.0, TOKENS.primary);
    visuals.disabled_alpha = TOKENS.disabled_alpha;
    visuals.grid.striped = false;
    visuals.table.striped = false;
    visuals.slider_trailing_fill = true;

    let hover = state_layer(
        TOKENS.surface_container,
        TOKENS.on_surface,
        TOKENS.hover_alpha,
    );
    let pressed = state_layer(
        TOKENS.surface_container,
        TOKENS.on_surface,
        TOKENS.pressed_alpha,
    );

    visuals.widgets.noninteractive.bg_fill = TOKENS.surface_container;
    visuals.widgets.noninteractive.weak_bg_fill = TOKENS.surface_container;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, TOKENS.outline_variant);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(TOKENS.radius_none);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TOKENS.on_surface_variant);
    visuals.widgets.noninteractive.expansion = 0.0;

    // Inactive widgets are text buttons: no container, no border.
    visuals.widgets.inactive.bg_fill = TOKENS.surface_container_highest;
    visuals.widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, TOKENS.outline_variant);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(TOKENS.radius_sm);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TOKENS.on_surface_variant);
    visuals.widgets.inactive.expansion = 0.0;

    visuals.widgets.hovered.bg_fill = state_layer(
        TOKENS.surface_container_highest,
        TOKENS.on_surface,
        TOKENS.hover_alpha,
    );
    visuals.widgets.hovered.weak_bg_fill = hover;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, TOKENS.outline);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(TOKENS.radius_sm);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, TOKENS.on_surface);
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = state_layer(
        TOKENS.surface_container_highest,
        TOKENS.on_surface,
        TOKENS.pressed_alpha,
    );
    visuals.widgets.active.weak_bg_fill = pressed;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(2.0, TOKENS.primary);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(TOKENS.radius_sm);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, TOKENS.on_surface);
    visuals.widgets.active.expansion = 0.0;

    visuals.widgets.open.bg_fill = TOKENS.surface_container_highest;
    visuals.widgets.open.weak_bg_fill = TOKENS.surface_container_highest;
    visuals.widgets.open.bg_stroke = egui::Stroke::new(2.0, TOKENS.primary);
    visuals.widgets.open.corner_radius = egui::CornerRadius::same(TOKENS.radius_sm);
    visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0, TOKENS.on_surface);
    visuals.widgets.open.expansion = 0.0;

    style.visuals = visuals;
    ctx.set_theme(if glass.dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    ctx.set_global_style(style);
}

// ---------------------------------------------------------------------------
// M3 widgets: icons, buttons, list rows, property rows
// ---------------------------------------------------------------------------

/// Glyphs are drawn with the painter (no icon font dependency) inside a 24px
/// box, at one size and one stroke weight.
#[derive(Clone, Copy)]
enum Icon {
    Objects,
    Library,
    Templates,
    Components,
    Products,
    Text,
    Barcode,
    Qr,
    Shape,
    Table,
    Image,
    Line,
    Path,
    Lock,
    LockOpen,
    Eye,
    EyeOff,
    // Chrome
    Check,
    Warning,
    Error,
    Info,
    Close,
    Plus,
    Minus,
    Fit,
    Export,
    Printer,
    Document,
    Variables,
    Master,
    Position,
    // Arrange
    AlignLeft,
    AlignCenterH,
    AlignRight,
    AlignTop,
    AlignMiddleV,
    AlignBottom,
    DistributeH,
    DistributeV,
    FlipH,
    FlipV,
}

fn element_icon(element: &Element) -> Icon {
    match element {
        Element::Text(_) => Icon::Text,
        Element::Shape(_) => Icon::Shape,
        Element::Line(_) => Icon::Line,
        Element::Barcode(_) => Icon::Barcode,
        Element::Qr(_) => Icon::Qr,
        Element::Image(_) => Icon::Image,
        Element::Path(_) => Icon::Path,
        Element::Table(_) => Icon::Table,
    }
}

fn draw_icon(painter: &egui::Painter, rect: egui::Rect, icon: Icon, color: egui::Color32) {
    // The glyph scales with its slot, so a 20px list icon keeps the same
    // proportions as a 24px toolbar icon.
    let glyph = rect.shrink(rect.width() / 6.0);
    let stroke = egui::Stroke::new(1.5, color);
    let inside = egui::StrokeKind::Inside;
    let center = glyph.center();
    let (w, h) = (glyph.width(), glyph.height());
    match icon {
        Icon::Text => {
            painter.line_segment(
                [
                    egui::pos2(glyph.left(), glyph.top() + 1.0),
                    egui::pos2(glyph.right(), glyph.top() + 1.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(center.x, glyph.top() + 1.0),
                    egui::pos2(center.x, glyph.bottom()),
                ],
                stroke,
            );
        }
        Icon::Barcode => {
            for (index, width) in [1.5_f32, 3.0, 1.5, 3.0].into_iter().enumerate() {
                let x = glyph.left() + w * (index as f32 + 0.5) / 4.0;
                painter.line_segment(
                    [egui::pos2(x, glyph.top()), egui::pos2(x, glyph.bottom())],
                    egui::Stroke::new(width, color),
                );
            }
        }
        Icon::Qr => {
            let cell = w / 2.0;
            for (cx, cy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)] {
                let cell_rect = egui::Rect::from_min_size(
                    egui::pos2(
                        glyph.left() + cx * cell + 1.0,
                        glyph.top() + cy * cell + 1.0,
                    ),
                    egui::vec2(cell - 2.0, cell - 2.0),
                );
                painter.rect_filled(cell_rect, 1.0, color);
            }
        }
        Icon::Shape => {
            painter.circle_stroke(center, w / 2.0 - 1.0, stroke);
        }
        Icon::Table => {
            painter.rect_stroke(glyph, 1.0, stroke, inside);
            painter.line_segment(
                [
                    egui::pos2(glyph.left(), center.y),
                    egui::pos2(glyph.right(), center.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(center.x, glyph.top()),
                    egui::pos2(center.x, glyph.bottom()),
                ],
                stroke,
            );
        }
        Icon::Image => {
            painter.rect_stroke(glyph, 1.0, stroke, inside);
            painter.circle_filled(
                egui::pos2(glyph.left() + w * 0.3, glyph.top() + h * 0.32),
                1.5,
                color,
            );
            painter.line_segment(
                [
                    egui::pos2(glyph.left() + w * 0.12, glyph.bottom() - 2.0),
                    egui::pos2(glyph.left() + w * 0.45, glyph.top() + h * 0.55),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(glyph.left() + w * 0.45, glyph.top() + h * 0.55),
                    egui::pos2(glyph.right() - 2.0, glyph.bottom() - 2.0),
                ],
                stroke,
            );
        }
        Icon::Line | Icon::Path => {
            painter.line_segment(
                [
                    egui::pos2(glyph.left(), glyph.bottom()),
                    egui::pos2(glyph.right(), glyph.top()),
                ],
                stroke,
            );
            painter.circle_filled(egui::pos2(glyph.left(), glyph.bottom()), 2.0, color);
            painter.circle_filled(egui::pos2(glyph.right(), glyph.top()), 2.0, color);
        }
        Icon::Objects => {
            let back = egui::Rect::from_min_size(
                glyph.min + egui::vec2(4.0, 0.0),
                glyph.size() - egui::vec2(4.0, 4.0),
            );
            let front = egui::Rect::from_min_size(
                glyph.min + egui::vec2(0.0, 4.0),
                glyph.size() - egui::vec2(4.0, 4.0),
            );
            painter.rect_stroke(back, 2.0, stroke, inside);
            painter.rect_stroke(front, 2.0, stroke, inside);
        }
        Icon::Library => {
            let points = [
                egui::pos2(glyph.left() + 1.0, glyph.top()),
                egui::pos2(glyph.right() - 1.0, glyph.top()),
                egui::pos2(glyph.right() - 1.0, glyph.bottom()),
                egui::pos2(center.x, glyph.bottom() - 4.0),
                egui::pos2(glyph.left() + 1.0, glyph.bottom()),
            ];
            for pair in points.windows(2) {
                painter.line_segment([pair[0], pair[1]], stroke);
            }
            painter.line_segment([points[4], points[0]], stroke);
        }
        Icon::Templates => {
            painter.rect_stroke(glyph, 2.0, stroke, inside);
            painter.line_segment(
                [
                    egui::pos2(glyph.left(), glyph.top() + h * 0.3),
                    egui::pos2(glyph.right(), glyph.top() + h * 0.3),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(glyph.left() + w * 0.4, glyph.top() + h * 0.3),
                    egui::pos2(glyph.left() + w * 0.4, glyph.bottom()),
                ],
                stroke,
            );
        }
        Icon::Components => {
            let small = egui::Rect::from_min_size(glyph.min, egui::vec2(w * 0.6, h * 0.6));
            let big = egui::Rect::from_min_size(
                glyph.min + egui::vec2(w * 0.4, h * 0.4),
                glyph.size() * 0.6,
            );
            painter.rect_stroke(small, 2.0, stroke, inside);
            painter.rect_filled(big, 2.0, color);
        }
        Icon::Products => {
            painter.rect_stroke(glyph, 2.0, stroke, inside);
            painter.line_segment(
                [
                    egui::pos2(glyph.left(), glyph.top() + h * 0.36),
                    egui::pos2(glyph.right(), glyph.top() + h * 0.36),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(glyph.left(), glyph.top() + h * 0.68),
                    egui::pos2(glyph.right(), glyph.top() + h * 0.68),
                ],
                stroke,
            );
        }
        Icon::Lock | Icon::LockOpen => {
            let locked = matches!(icon, Icon::Lock);
            let body = egui::Rect::from_min_max(
                egui::pos2(glyph.left() + w * 0.14, glyph.top() + h * 0.42),
                egui::pos2(glyph.right() - w * 0.14, glyph.bottom()),
            );
            if locked {
                painter.rect_filled(body, 1.5, color);
            } else {
                painter.rect_stroke(body, 1.5, stroke, inside);
            }
            // Shackle: a closed arch when locked, an open one when unlocked.
            let shift = if locked { 0.0 } else { w * 0.2 };
            let left = glyph.left() + w * 0.3 + shift;
            let right = glyph.right() - w * 0.3 + shift;
            let top = glyph.top() + if locked { 0.0 } else { h * 0.1 };
            let bottom = body.top() + 1.0;
            painter.line_segment([egui::pos2(left, bottom), egui::pos2(left, top)], stroke);
            painter.line_segment([egui::pos2(left, top), egui::pos2(right, top)], stroke);
            if locked {
                painter.line_segment([egui::pos2(right, top), egui::pos2(right, bottom)], stroke);
            }
        }
        Icon::Eye | Icon::EyeOff => {
            let mut outline = Vec::with_capacity(14);
            for step in 0..=13 {
                let angle = std::f32::consts::TAU * step as f32 / 13.0;
                outline.push(egui::pos2(
                    center.x + angle.cos() * w / 2.0,
                    center.y + angle.sin() * h * 0.32,
                ));
            }
            painter.line(outline, stroke);
            painter.circle_filled(center, (w * 0.14).max(1.0), color);
            if matches!(icon, Icon::EyeOff) {
                painter.line_segment(
                    [
                        egui::pos2(glyph.left(), glyph.bottom()),
                        egui::pos2(glyph.right(), glyph.top()),
                    ],
                    stroke,
                );
            }
        }
        Icon::Check => {
            let knee = egui::pos2(glyph.left() + w * 0.34, glyph.bottom() - 1.0);
            painter.line_segment([egui::pos2(glyph.left(), center.y), knee], stroke);
            painter.line_segment([knee, egui::pos2(glyph.right(), glyph.top() + 1.0)], stroke);
        }
        Icon::Warning => {
            let apex = egui::pos2(center.x, glyph.top());
            let base_left = egui::pos2(glyph.left(), glyph.bottom());
            let base_right = egui::pos2(glyph.right(), glyph.bottom());
            painter.line_segment([apex, base_left], stroke);
            painter.line_segment([base_left, base_right], stroke);
            painter.line_segment([base_right, apex], stroke);
            painter.line_segment(
                [
                    egui::pos2(center.x, glyph.top() + h * 0.36),
                    egui::pos2(center.x, glyph.top() + h * 0.64),
                ],
                stroke,
            );
            painter.circle_filled(egui::pos2(center.x, glyph.bottom() - 1.5), 1.0, color);
        }
        Icon::Error | Icon::Info => {
            painter.circle_stroke(center, w / 2.0 - 0.5, stroke);
            if matches!(icon, Icon::Error) {
                let d = w * 0.18;
                painter.line_segment(
                    [
                        egui::pos2(center.x - d, center.y - d),
                        egui::pos2(center.x + d, center.y + d),
                    ],
                    stroke,
                );
                painter.line_segment(
                    [
                        egui::pos2(center.x + d, center.y - d),
                        egui::pos2(center.x - d, center.y + d),
                    ],
                    stroke,
                );
            } else {
                painter.line_segment(
                    [
                        egui::pos2(center.x, center.y),
                        egui::pos2(center.x, glyph.bottom() - h * 0.24),
                    ],
                    stroke,
                );
                painter.circle_filled(egui::pos2(center.x, center.y - h * 0.2), 1.0, color);
            }
        }
        Icon::Close => {
            painter.line_segment([glyph.left_top(), glyph.right_bottom()], stroke);
            painter.line_segment([glyph.right_top(), glyph.left_bottom()], stroke);
        }
        Icon::Plus | Icon::Minus => {
            painter.line_segment(
                [
                    egui::pos2(glyph.left(), center.y),
                    egui::pos2(glyph.right(), center.y),
                ],
                stroke,
            );
            if matches!(icon, Icon::Plus) {
                painter.line_segment(
                    [
                        egui::pos2(center.x, glyph.top()),
                        egui::pos2(center.x, glyph.bottom()),
                    ],
                    stroke,
                );
            }
        }
        Icon::Fit => {
            let k = w * 0.32;
            for (x, y, dx, dy) in [
                (glyph.left(), glyph.top(), 1.0, 1.0),
                (glyph.right(), glyph.top(), -1.0, 1.0),
                (glyph.right(), glyph.bottom(), -1.0, -1.0),
                (glyph.left(), glyph.bottom(), 1.0, -1.0),
            ] {
                let corner = egui::pos2(x, y);
                painter.line_segment([corner, egui::pos2(x + dx * k, y)], stroke);
                painter.line_segment([corner, egui::pos2(x, y + dy * k)], stroke);
            }
        }
        Icon::Export => {
            let tray = h * 0.3;
            painter.line_segment(
                [
                    egui::pos2(glyph.left(), glyph.bottom() - tray),
                    egui::pos2(glyph.left(), glyph.bottom()),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(glyph.left(), glyph.bottom()),
                    egui::pos2(glyph.right(), glyph.bottom()),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(glyph.right(), glyph.bottom()),
                    egui::pos2(glyph.right(), glyph.bottom() - tray),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(center.x, glyph.bottom() - tray * 0.6),
                    egui::pos2(center.x, glyph.top()),
                ],
                stroke,
            );
            let head = w * 0.24;
            painter.line_segment(
                [
                    egui::pos2(center.x - head, glyph.top() + head),
                    egui::pos2(center.x, glyph.top()),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(center.x + head, glyph.top() + head),
                    egui::pos2(center.x, glyph.top()),
                ],
                stroke,
            );
        }
        Icon::Printer => {
            let body = egui::Rect::from_min_max(
                egui::pos2(glyph.left(), glyph.top() + h * 0.3),
                egui::pos2(glyph.right(), glyph.bottom() - h * 0.22),
            );
            painter.rect_stroke(body, 1.5, stroke, inside);
            let paper = egui::Rect::from_min_max(
                egui::pos2(glyph.left() + w * 0.2, glyph.top()),
                egui::pos2(glyph.right() - w * 0.2, glyph.top() + h * 0.3),
            );
            painter.rect_stroke(paper, 0.0, stroke, inside);
            for x in [glyph.left() + w * 0.2, glyph.right() - w * 0.2] {
                painter.line_segment(
                    [egui::pos2(x, glyph.bottom()), egui::pos2(x, body.bottom())],
                    stroke,
                );
            }
        }
        Icon::Document => {
            painter.rect_stroke(glyph, 1.5, stroke, inside);
            for step in 0..3 {
                let y = glyph.top() + h * (0.3 + 0.2 * step as f32);
                painter.line_segment(
                    [
                        egui::pos2(glyph.left() + w * 0.22, y),
                        egui::pos2(glyph.right() - w * 0.22, y),
                    ],
                    stroke,
                );
            }
        }
        Icon::Variables => {
            for side in [-1.0_f32, 1.0] {
                let edge = center.x + side * w / 2.0;
                let inset = center.x + side * (w / 2.0 - w * 0.26);
                painter.line(
                    vec![
                        egui::pos2(inset, glyph.top()),
                        egui::pos2(edge - side * w * 0.14, center.y - h * 0.14),
                        egui::pos2(edge, center.y),
                        egui::pos2(edge - side * w * 0.14, center.y + h * 0.14),
                        egui::pos2(inset, glyph.bottom()),
                    ],
                    stroke,
                );
            }
        }
        Icon::Master => {
            painter.rect_stroke(glyph, 1.5, stroke, inside);
            let inner = egui::Rect::from_min_max(
                egui::pos2(glyph.left() + w * 0.26, glyph.top() + h * 0.26),
                egui::pos2(glyph.right() - w * 0.26, glyph.bottom() - h * 0.26),
            );
            painter.rect_filled(inner, 1.0, color);
        }
        Icon::Position => {
            painter.line_segment(
                [
                    egui::pos2(glyph.left(), center.y),
                    egui::pos2(glyph.right(), center.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(center.x, glyph.top()),
                    egui::pos2(center.x, glyph.bottom()),
                ],
                stroke,
            );
            let head = w * 0.2;
            for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let tip = egui::pos2(center.x + dx * w / 2.0, center.y + dy * h / 2.0);
                let back = egui::vec2(-dx, -dy) * head;
                let side = egui::vec2(-dy, dx) * head * 0.8;
                painter.line_segment([tip, tip + back + side], stroke);
                painter.line_segment([tip, tip + back - side], stroke);
            }
        }
        Icon::AlignLeft
        | Icon::AlignCenterH
        | Icon::AlignRight
        | Icon::AlignTop
        | Icon::AlignMiddleV
        | Icon::AlignBottom => {
            // Three bars of different length, flush with the aligned edge.
            let (stacked, edge) = match icon {
                Icon::AlignLeft => (false, 0.0),
                Icon::AlignCenterH => (false, 0.5),
                Icon::AlignRight => (false, 1.0),
                Icon::AlignTop => (true, 0.0),
                Icon::AlignMiddleV => (true, 0.5),
                _ => (true, 1.0),
            };
            let thick = w * 0.18;
            for (index, length) in [1.0_f32, 0.62, 0.82].into_iter().enumerate() {
                let offset = (index as f32 + 0.5) / 3.0;
                let len = if stacked { w } else { h } * length;
                let rect = if stacked {
                    let y = glyph.top() + h * offset - thick / 2.0;
                    let x = match edge {
                        0.0 => glyph.left(),
                        0.5 => center.x - len / 2.0,
                        _ => glyph.right() - len,
                    };
                    egui::Rect::from_min_max(egui::pos2(x, y), egui::pos2(x + len, y + thick))
                } else {
                    let x = glyph.left() + w * offset - thick / 2.0;
                    let y = match edge {
                        0.0 => glyph.top(),
                        0.5 => center.y - len / 2.0,
                        _ => glyph.bottom() - len,
                    };
                    egui::Rect::from_min_max(egui::pos2(x, y), egui::pos2(x + thick, y + len))
                };
                painter.rect_filled(rect, 0.5, color);
            }
        }
        Icon::DistributeH | Icon::DistributeV => {
            let horizontal = matches!(icon, Icon::DistributeH);
            let thick = w * 0.16;
            for (index, length) in [0.5_f32, 1.0, 0.5].into_iter().enumerate() {
                let offset = index as f32 / 2.0;
                let len = h * length;
                let rect = if horizontal {
                    let x = glyph.left() + (w - thick) * offset;
                    egui::Rect::from_min_max(
                        egui::pos2(x, center.y - len / 2.0),
                        egui::pos2(x + thick, center.y + len / 2.0),
                    )
                } else {
                    let y = glyph.top() + (h - thick) * offset;
                    egui::Rect::from_min_max(
                        egui::pos2(center.x - len / 2.0, y),
                        egui::pos2(center.x + len / 2.0, y + thick),
                    )
                };
                painter.rect_filled(rect, 0.5, color);
            }
        }
        Icon::FlipH | Icon::FlipV => {
            // A solid triangle mirrored by an outlined one across the axis.
            let gap = w * 0.1;
            let (solid, outline) = if matches!(icon, Icon::FlipH) {
                (
                    [
                        egui::pos2(glyph.left(), glyph.top()),
                        egui::pos2(glyph.left(), glyph.bottom()),
                        egui::pos2(center.x - gap, center.y),
                    ],
                    [
                        egui::pos2(glyph.right(), glyph.top()),
                        egui::pos2(glyph.right(), glyph.bottom()),
                        egui::pos2(center.x + gap, center.y),
                    ],
                )
            } else {
                (
                    [
                        egui::pos2(glyph.left(), glyph.top()),
                        egui::pos2(glyph.right(), glyph.top()),
                        egui::pos2(center.x, center.y - gap),
                    ],
                    [
                        egui::pos2(glyph.left(), glyph.bottom()),
                        egui::pos2(glyph.right(), glyph.bottom()),
                        egui::pos2(center.x, center.y + gap),
                    ],
                )
            };
            painter.add(egui::Shape::convex_polygon(
                solid.to_vec(),
                color,
                egui::Stroke::NONE,
            ));
            painter.line(outline.to_vec(), stroke);
            painter.line_segment([outline[2], outline[0]], stroke);
        }
    }
}

/// Leading icon slot of a section header or toolbar (24px).
fn icon_slot(ui: &mut egui::Ui, icon: Icon, color: egui::Color32) {
    icon_slot_sized(ui, icon, color, TOKENS.icon_size);
}

fn icon_slot_sized(ui: &mut egui::Ui, icon: Icon, color: egui::Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    draw_icon(ui.painter(), rect, icon, color);
}

/// Focus indicator: 3px thick and 2px outside the control, so the ring never
/// covers the control's own state layer.
fn focus_ring(ui: &egui::Ui, response: &egui::Response, radius: u8) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(TOKENS.focus_offset),
            egui::CornerRadius::same(radius),
            egui::Stroke::new(TOKENS.focus_ring_width, TOKENS.primary),
            egui::StrokeKind::Outside,
        );
    }
}

/// Menu focus indicator: menus take the secondary role and keep the ring
/// inside the row, where the menu container already owns the boundary.
fn menu_focus_ring(ui: &egui::Ui, response: &egui::Response, radius: u8) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect,
            egui::CornerRadius::same(radius),
            egui::Stroke::new(TOKENS.focus_ring_width, TOKENS.secondary),
            egui::StrokeKind::Inside,
        );
    }
}

/// Focus ring for a widget that does not hand back a [`egui::Response`], such
/// as a combo box button: the ring is drawn from the response registered under
/// its id this frame.
fn focus_ring_by_id(ui: &egui::Ui, id_salt: &str, radius: u8) {
    let id = ui.make_persistent_id(id_salt);
    if let Some(response) = ui.ctx().read_response(id) {
        focus_ring(ui, &response, radius);
    }
}

/// Checkbox with the desktop focus ring.
fn m3_checkbox(ui: &mut egui::Ui, checked: &mut bool, label: &str) -> egui::Response {
    let response = ui.checkbox(checked, label);
    focus_ring(ui, &response, TOKENS.radius_xs);
    response
}

/// Inline row toggle (lock, visibility): a 32px hit area with a painted glyph,
/// a hover state layer that fades in and a focus ring. `on` picks the filled
/// glyph.
fn m3_toggle_icon(
    ui: &mut egui::Ui,
    on_icon: Icon,
    off_icon: Icon,
    on: bool,
    tooltip: &str,
) -> egui::Response {
    let size = egui::vec2(TOKENS.toggle_hit, TOKENS.toggle_hit);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hover = hover_fade(ui, &response);
    if hover > 0.0 {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(TOKENS.radius_full),
            state_layer(
                TOKENS.surface_container,
                TOKENS.on_surface_variant,
                scaled_alpha(TOKENS.hover_alpha, hover),
            ),
        );
    }
    let color = if on {
        TOKENS.primary
    } else {
        TOKENS.on_surface_variant
    };
    draw_icon(
        ui.painter(),
        rect.shrink((TOKENS.toggle_hit - TOKENS.list_icon_size) / 2.0),
        if on { on_icon } else { off_icon },
        color,
    );
    focus_ring(ui, &response, TOKENS.radius_full);
    response.on_hover_text(tooltip)
}

/// How far a control's state layer has faded in, on the M3 state duration.
fn hover_fade(ui: &egui::Ui, response: &egui::Response) -> f32 {
    ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        response.hovered(),
        TOKENS.t_state,
    )
}

/// A state-layer alpha scaled by an animation progress.
fn scaled_alpha(alpha: u8, progress: f32) -> u8 {
    (alpha as f32 * progress).round() as u8
}

/// Square icon button: a 40px hit area around a 28px visual, with a hover
/// state layer, a focus ring and the disabled alpha. `surface` is the
/// container the button sits on; `selected` turns it into a secondary-container
/// toggle.
fn m3_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    surface: egui::Color32,
    selected: bool,
    tooltip: &str,
) -> egui::Response {
    let size = egui::vec2(TOKENS.icon_hit, TOKENS.icon_hit);
    let (hit, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let rect = egui::Rect::from_center_size(
        hit.center(),
        egui::vec2(TOKENS.icon_button, TOKENS.icon_button),
    );
    let enabled = ui.is_enabled();
    let (fill, on) = if selected {
        (TOKENS.secondary_container, TOKENS.on_secondary_container)
    } else {
        (egui::Color32::TRANSPARENT, TOKENS.on_surface_variant)
    };
    let base = if selected { fill } else { surface };
    let hover = hover_fade(ui, &response);
    let shown = if !enabled {
        egui::Color32::TRANSPARENT
    } else if response.is_pointer_button_down_on() {
        state_layer(base, on, TOKENS.pressed_alpha)
    } else if hover > 0.0 {
        state_layer(base, on, scaled_alpha(TOKENS.hover_alpha, hover))
    } else {
        fill
    };
    if shown != egui::Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(TOKENS.radius_full), shown);
    }
    let color = if enabled {
        on
    } else {
        on.gamma_multiply(TOKENS.disabled_alpha)
    };
    let inset = (TOKENS.icon_button - TOKENS.list_icon_size) / 2.0;
    draw_icon(ui.painter(), rect.shrink(inset), icon, color);
    if enabled {
        focus_ring(ui, &response, TOKENS.radius_full);
    }
    response.on_hover_text(tooltip)
}

#[derive(Clone, Copy)]
enum BtnKind {
    Text,
    Tonal,
    Filled,
}

/// Which focus indicator a control takes.
#[derive(Clone, Copy)]
enum Focus {
    /// 3px primary ring, 2px outside the control.
    Outer,
    /// 3px secondary ring inside the row, the menu indicator.
    Menu,
}

/// M3 button: 32px control, hover 8% / pressed 10% state layer and a focus
/// indicator. `surface` is the container the button sits on.
fn m3_button(
    ui: &mut egui::Ui,
    label: impl Into<egui::WidgetText>,
    kind: BtnKind,
    surface: egui::Color32,
    min_size: egui::Vec2,
    radius: u8,
    focus: Focus,
) -> egui::Response {
    let enabled = ui.is_enabled();
    let (container, on_container, border) = if !enabled {
        // Disabled: a 12% on-surface container and an on-surface label, with
        // no state layer; the disabled scope dims the control to 38%.
        let fill = if matches!(kind, BtnKind::Text) {
            egui::Color32::TRANSPARENT
        } else {
            state_layer(surface, TOKENS.on_surface, 31)
        };
        (fill, TOKENS.on_surface, egui::Stroke::NONE)
    } else {
        match kind {
            BtnKind::Text => (
                egui::Color32::TRANSPARENT,
                TOKENS.primary,
                egui::Stroke::NONE,
            ),
            BtnKind::Tonal => (
                TOKENS.secondary_container,
                TOKENS.on_secondary_container,
                egui::Stroke::NONE,
            ),
            BtnKind::Filled => (TOKENS.primary, TOKENS.on_primary, egui::Stroke::NONE),
        }
    };
    let base = if container == egui::Color32::TRANSPARENT {
        surface
    } else {
        container
    };
    let hover = state_layer(base, on_container, TOKENS.hover_alpha);
    let pressed = state_layer(base, on_container, TOKENS.pressed_alpha);
    // The global `override_text_color` is the body colour; a filled button
    // must carry its own on-container colour or its label turns into
    // light-on-light in the dark palette.
    let label = label.into().color(on_container);
    let response = ui
        .scope(|ui| {
            let visuals = ui.visuals_mut();
            for (state, fill) in [(0, container), (1, hover), (2, pressed), (3, container)] {
                let widget = match state {
                    0 => &mut visuals.widgets.inactive,
                    1 => &mut visuals.widgets.hovered,
                    2 => &mut visuals.widgets.active,
                    _ => &mut visuals.widgets.open,
                };
                widget.weak_bg_fill = fill;
                widget.bg_stroke = border;
                widget.fg_stroke = egui::Stroke::new(1.0, on_container);
            }
            ui.add(
                egui::Button::new(label)
                    .min_size(min_size)
                    .corner_radius(egui::CornerRadius::same(radius)),
            )
        })
        .inner;
    if enabled {
        match focus {
            Focus::Outer => focus_ring(ui, &response, radius),
            Focus::Menu => menu_focus_ring(ui, &response, radius),
        }
    }
    response
}

fn chrome_button(ui: &mut egui::Ui, label: impl Into<egui::WidgetText>) -> egui::Response {
    m3_button(
        ui,
        label,
        BtnKind::Text,
        TOKENS.surface_container,
        egui::vec2(0.0, TOKENS.control_height),
        TOKENS.radius_full,
        Focus::Outer,
    )
}
/// Text button sitting on the property editor surface.
fn panel_button(ui: &mut egui::Ui, label: impl Into<egui::WidgetText>) -> egui::Response {
    m3_button(
        ui,
        label,
        BtnKind::Text,
        TOKENS.surface_container_high,
        egui::vec2(0.0, TOKENS.control_height),
        TOKENS.radius_full,
        Focus::Outer,
    )
}

/// Tonal button on the given surface.
fn tonal_button(
    ui: &mut egui::Ui,
    surface: egui::Color32,
    label: impl Into<egui::WidgetText>,
) -> egui::Response {
    m3_button(
        ui,
        label,
        BtnKind::Tonal,
        surface,
        egui::vec2(0.0, TOKENS.control_height),
        TOKENS.radius_full,
        Focus::Outer,
    )
}

fn chrome_tonal_button(ui: &mut egui::Ui, label: impl Into<egui::WidgetText>) -> egui::Response {
    tonal_button(ui, TOKENS.surface_container, label)
}

/// Tonal button sitting on the property editor surface.
fn panel_tonal_button(ui: &mut egui::Ui, label: impl Into<egui::WidgetText>) -> egui::Response {
    tonal_button(ui, TOKENS.surface_container_high, label)
}

fn chrome_filled_button(
    ui: &mut egui::Ui,
    label: impl Into<egui::WidgetText>,
    min_width: f32,
) -> egui::Response {
    m3_button(
        ui,
        label,
        BtnKind::Filled,
        TOKENS.surface_container,
        egui::vec2(min_width, TOKENS.control_height),
        TOKENS.radius_full,
        Focus::Outer,
    )
}

/// Menu item: a text button on the menu surface, so menus speak the same
/// button language as the toolbar and dialogs. The row takes the menu focus
/// indicator and the menu's own corner radius.
fn menu_item(ui: &mut egui::Ui, label: impl Into<egui::WidgetText>) -> egui::Response {
    m3_button(
        ui,
        label,
        BtnKind::Text,
        TOKENS.surface_container,
        egui::vec2(0.0, TOKENS.control_height),
        TOKENS.radius_xs,
        Focus::Menu,
    )
}

fn dialog_tonal_button(ui: &mut egui::Ui, label: impl Into<egui::WidgetText>) -> egui::Response {
    m3_button(
        ui,
        label,
        BtnKind::Tonal,
        TOKENS.surface_container_high,
        egui::vec2(0.0, TOKENS.control_height),
        TOKENS.radius_full,
        Focus::Outer,
    )
}

fn dialog_button(ui: &mut egui::Ui, label: impl Into<egui::WidgetText>) -> egui::Response {
    m3_button(
        ui,
        label,
        BtnKind::Text,
        TOKENS.surface_container_high,
        egui::vec2(0.0, TOKENS.control_height),
        TOKENS.radius_full,
        Focus::Outer,
    )
}

fn dialog_filled_button(ui: &mut egui::Ui, label: impl Into<egui::WidgetText>) -> egui::Response {
    m3_button(
        ui,
        label,
        BtnKind::Filled,
        TOKENS.surface_container_high,
        egui::vec2(0.0, TOKENS.control_height),
        TOKENS.radius_full,
        Focus::Outer,
    )
}

/// Empty-state hint (body-small, on-surface-variant).
fn empty_hint(text: &str) -> egui::RichText {
    egui::RichText::new(text)
        .size(TOKENS.body_small)
        .color(TOKENS.on_surface_variant)
}

/// Visuals of a selectable control (chip, tool button): no container when
/// idle, a secondary-container capsule with an on-secondary-container label
/// when selected. Set explicitly so the control looks the same whatever
/// input visuals surround it.
fn selectable_visuals(
    ui: &mut egui::Ui,
    selected: bool,
    surface: egui::Color32,
    radius: u8,
    outlined: bool,
) {
    let fill = if selected {
        TOKENS.secondary_container
    } else {
        egui::Color32::TRANSPARENT
    };
    let on = if selected {
        TOKENS.on_secondary_container
    } else {
        TOKENS.on_surface_variant
    };
    let base = if selected { fill } else { surface };
    let hover = state_layer(base, on, TOKENS.hover_alpha);
    let pressed = state_layer(base, on, TOKENS.pressed_alpha);
    let border = if !selected && outlined {
        egui::Stroke::new(1.0, TOKENS.outline_variant)
    } else {
        egui::Stroke::NONE
    };
    let visuals = ui.visuals_mut();
    for (state, fill) in [(0, fill), (1, hover), (2, pressed), (3, fill)] {
        let widget = match state {
            0 => &mut visuals.widgets.inactive,
            1 => &mut visuals.widgets.hovered,
            2 => &mut visuals.widgets.active,
            _ => &mut visuals.widgets.open,
        };
        widget.weak_bg_fill = fill;
        widget.bg_stroke = border;
        widget.fg_stroke = egui::Stroke::new(1.0, on);
        widget.corner_radius = egui::CornerRadius::same(radius);
    }
    visuals.selection.bg_fill = TOKENS.secondary_container;
    visuals.selection.stroke = egui::Stroke::new(1.0, TOKENS.on_secondary_container);
}

/// Filter chip: 32px high; unselected = 12px radius with an outline, selected =
/// capsule with a secondary-container fill (shape carries the state).
fn m3_chip(
    ui: &mut egui::Ui,
    label: impl Into<egui::WidgetText>,
    selected: bool,
) -> egui::Response {
    let radius = if selected {
        TOKENS.radius_full
    } else {
        TOKENS.radius_md
    };
    let response = ui
        .scope(|ui| {
            selectable_visuals(ui, selected, TOKENS.surface_container_high, radius, true);
            ui.add(
                egui::Button::selectable(selected, label)
                    .min_size(egui::vec2(0.0, TOKENS.control_height))
                    .corner_radius(egui::CornerRadius::same(radius)),
            )
        })
        .inner;
    focus_ring(ui, &response, radius);
    response
}

/// Icon chip: a square 28px filter chip, capsule and filled when selected.
fn m3_icon_chip(ui: &mut egui::Ui, icon: Icon, selected: bool, tooltip: &str) -> egui::Response {
    let size = egui::vec2(TOKENS.icon_chip, TOKENS.icon_chip);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let (fill, on) = if selected {
        (TOKENS.secondary_container, TOKENS.on_secondary_container)
    } else {
        (egui::Color32::TRANSPARENT, TOKENS.on_surface_variant)
    };
    let base = if selected {
        fill
    } else {
        TOKENS.surface_container_high
    };
    let shown = if response.is_pointer_button_down_on() {
        state_layer(base, on, TOKENS.pressed_alpha)
    } else if response.hovered() {
        state_layer(base, on, TOKENS.hover_alpha)
    } else {
        fill
    };
    let radius = egui::CornerRadius::same(TOKENS.radius_full);
    if shown != egui::Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, radius, shown);
    }
    if !selected {
        ui.painter().rect_stroke(
            rect,
            radius,
            egui::Stroke::new(1.0, TOKENS.outline_variant),
            egui::StrokeKind::Inside,
        );
    }
    let inset = (TOKENS.icon_chip - TOKENS.list_icon_size) / 2.0;
    draw_icon(ui.painter(), rect.shrink(inset), icon, on);
    focus_ring(ui, &response, TOKENS.radius_full);
    response.on_hover_text(tooltip)
}

/// Radio indicator of a selectable list row; the row itself is the click target.
fn radio_dot(ui: &mut egui::Ui, selected: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
    ui.painter().circle_stroke(
        rect.center(),
        7.0,
        egui::Stroke::new(
            1.5,
            if selected {
                TOKENS.primary
            } else {
                TOKENS.outline
            },
        ),
    );
    if selected {
        ui.painter()
            .circle_filled(rect.center(), 4.0, TOKENS.primary);
    }
}

/// List row: 34px high, hover 8% state layer, selected = secondary-container.
/// The row itself is the click target and `add` lays its content out on top, so
/// only the row's own interactive children take a click away from it.
fn list_row<R>(
    ui: &mut egui::Ui,
    selected: bool,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> (egui::Response, R) {
    let size = egui::vec2(ui.available_width(), TOKENS.list_row_height);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = response.contains_pointer();
    let fill = if selected {
        if hovered {
            state_layer(
                TOKENS.secondary_container,
                TOKENS.on_secondary_container,
                TOKENS.hover_alpha,
            )
        } else {
            TOKENS.secondary_container
        }
    } else if hovered {
        // State layer tone is on-surface-variant for plain controls.
        state_layer(
            TOKENS.surface_container,
            TOKENS.on_surface_variant,
            TOKENS.hover_alpha,
        )
    } else {
        egui::Color32::TRANSPARENT
    };
    if fill != egui::Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(TOKENS.radius_sm), fill);
    }
    let inner = ui
        .scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.allocate_ui_with_layout(
                rect.size(),
                egui::Layout::left_to_right(egui::Align::Center),
                add,
            )
            .inner
        })
        .inner;
    focus_ring(ui, &response, TOKENS.radius_sm);
    (response, inner)
}

/// Count pill shown next to a section title.
fn count_badge(ui: &mut egui::Ui, count: usize) {
    let galley = ui.painter().layout_no_wrap(
        count.to_string(),
        egui::FontId::proportional(TOKENS.body_small),
        TOKENS.on_surface_variant,
    );
    let size = egui::vec2(galley.size().x + 12.0, 20.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(
        rect,
        egui::CornerRadius::same(TOKENS.radius_full),
        TOKENS.surface_container_highest,
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0),
        galley,
        TOKENS.on_surface_variant,
    );
}

/// Trailing slot of a section header: an optional count pill and an optional
/// action button with its tooltip.
#[derive(Clone, Copy)]
struct HeaderSlot<'a> {
    badge: Option<usize>,
    action: Option<(&'a str, &'a str)>,
}

impl<'a> HeaderSlot<'a> {
    const NONE: HeaderSlot<'static> = HeaderSlot {
        badge: None,
        action: None,
    };

    fn count(count: usize) -> Self {
        Self {
            badge: Some(count),
            action: None,
        }
    }

    fn count_action(count: usize, action: (&'a str, &'a str)) -> Self {
        Self {
            badge: Some(count),
            action: Some(action),
        }
    }
}

/// Section header: leading icon, title-small label, an optional count pill and
/// an optional trailing action. Returns `true` when the action was clicked.
fn section_header(
    ui: &mut egui::Ui,
    surface: egui::Color32,
    icon: Icon,
    title: &str,
    slot: HeaderSlot<'_>,
) -> bool {
    let mut clicked = false;
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), TOKENS.control_height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(TOKENS.group_gap, TOKENS.group_gap);
            icon_slot(ui, icon, TOKENS.on_surface_variant);
            ui.label(
                egui::RichText::new(title)
                    .size(TOKENS.title_small)
                    .strong()
                    .color(TOKENS.on_surface),
            );
            if let Some(count) = slot.badge {
                count_badge(ui, count);
            }
            if let Some((action, tooltip)) = slot.action {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if tonal_button(ui, surface, action)
                        .on_hover_text(tooltip)
                        .clicked()
                    {
                        clicked = true;
                    }
                });
            }
        },
    );
    clicked
}

/// Empty state: an illustration, a title, one line of guidance and an optional
/// action. Returns `true` when the action was clicked.
fn empty_state(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    hint: &str,
    action: Option<&str>,
) -> bool {
    let mut clicked = false;
    ui.add_space(TOKENS.section_gap);
    ui.vertical_centered(|ui| {
        icon_slot_sized(ui, icon, TOKENS.on_surface_variant, TOKENS.empty_state_icon);
        ui.add_space(TOKENS.group_gap);
        ui.label(
            egui::RichText::new(title)
                .size(TOKENS.body_medium)
                .strong()
                .color(TOKENS.on_surface),
        );
        ui.add_space(2.0);
        // Laid out by hand so the wrapped hint is centred on the illustration.
        let galley = ui.painter().layout(
            hint.to_string(),
            egui::FontId::proportional(TOKENS.body_small),
            TOKENS.on_surface_variant,
            ui.available_width().min(TOKENS.toast_max_width),
        );
        let (rect, _) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
        ui.painter()
            .galley(rect.min, galley, TOKENS.on_surface_variant);
        if let Some(action) = action {
            ui.add_space(TOKENS.group_gap);
            if tonal_button(ui, TOKENS.surface_container, action).clicked() {
                clicked = true;
            }
        }
    });
    ui.add_space(TOKENS.section_gap);
    clicked
}

/// Group title inside a dialog or a nested editor (title-small).
fn prop_title(ui: &mut egui::Ui, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .size(TOKENS.title_small)
            .strong()
            .color(TOKENS.on_surface),
    );
    ui.add_space(TOKENS.item_gap);
}

/// Gap and rule between two property groups.
fn prop_section_gap(ui: &mut egui::Ui) {
    ui.add_space(TOKENS.group_gap);
    h_divider(ui);
    ui.add_space(TOKENS.group_gap);
}

/// List row content: a truncating primary label with a trailing caption.
fn row_text_with_caption(ui: &mut egui::Ui, primary: &str, caption: &str) {
    let caption_width = ui
        .painter()
        .layout_no_wrap(
            caption.to_string(),
            egui::FontId::proportional(TOKENS.body_small),
            TOKENS.on_surface_variant,
        )
        .size()
        .x;
    let width = (ui.available_width() - caption_width - TOKENS.group_gap).max(40.0);
    ui.add_sized(
        egui::vec2(width, TOKENS.list_row_height),
        egui::Label::new(
            egui::RichText::new(primary)
                .size(TOKENS.body_medium)
                .color(TOKENS.on_surface),
        )
        .truncate(),
    );
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.label(
            egui::RichText::new(caption)
                .size(TOKENS.body_small)
                .color(TOKENS.on_surface_variant),
        );
    });
}

/// File name of a stored label without its extension.
fn file_stem(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("")
        .to_string()
}

/// Property row: 96px label column and a control column that fills the rest of
/// the panel, so every control shares the same right edge. Units belong inside
/// the control (a drag-value suffix), not in a column of their own.
fn prop_row<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let height = TOKENS.input_height;
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(TOKENS.group_gap, TOKENS.group_gap);
            ui.allocate_ui_with_layout(
                egui::vec2(TOKENS.prop_label_width, height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(
                        egui::RichText::new(label)
                            .size(TOKENS.prop_label)
                            .color(TOKENS.on_surface_variant),
                    );
                },
            );
            let control_width = ui.available_width().max(48.0);
            ui.allocate_ui_with_layout(
                egui::vec2(control_width, height),
                egui::Layout::left_to_right(egui::Align::Center),
                add,
            )
            .inner
        },
    )
    .inner
}

/// Property block for multi-line content (chips, toggles): the same 96px label
/// column with a wrapping control column instead of a fixed-height row.
fn prop_block<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(TOKENS.group_gap, TOKENS.group_gap);
        ui.allocate_ui_with_layout(
            egui::vec2(TOKENS.prop_label_width, TOKENS.control_height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    egui::RichText::new(label)
                        .size(TOKENS.prop_label)
                        .color(TOKENS.on_surface_variant),
                );
            },
        );
        let width = ui.available_width();
        ui.allocate_ui_with_layout(
            egui::vec2(width, 0.0),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| ui.horizontal_wrapped(add).inner,
        )
        .inner
    })
    .inner
}

/// Filled text field: the glass input fill, 40px high, fills the column.
fn prop_text(ui: &mut egui::Ui, text: &mut String) -> egui::Response {
    let width = ui.available_width();
    let response = ui.add(
        egui::TextEdit::singleline(text)
            .desired_width(f32::INFINITY)
            .min_size(egui::vec2(width, TOKENS.input_height))
            .align(egui::Align2::LEFT_CENTER),
    );
    focus_ring(ui, &response, TOKENS.radius_xs);
    response
}

fn prop_multiline(ui: &mut egui::Ui, text: &mut String, rows: usize) -> egui::Response {
    let width = ui.available_width();
    let response = ui.add(
        egui::TextEdit::multiline(text)
            .desired_width(f32::INFINITY)
            .desired_rows(rows)
            .min_size(egui::vec2(width, TOKENS.input_height)),
    );
    focus_ring(ui, &response, TOKENS.radius_xs);
    response
}

fn prop_drag_value(ui: &mut egui::Ui, widget: egui::DragValue<'_>) -> egui::Response {
    let width = ui.available_width();
    let response = ui.add(widget.min_size(egui::vec2(width, TOKENS.input_height)));
    if response.dragged() {
        // Dragging a value is the M3 dragged state: a 16% state layer.
        ui.painter().rect_filled(
            response.rect,
            egui::CornerRadius::same(TOKENS.radius_xs),
            state_layer(
                TOKENS.glass_input_fill,
                TOKENS.on_surface,
                TOKENS.dragged_alpha,
            ),
        );
    }
    focus_ring(ui, &response, TOKENS.radius_xs);
    response
}

fn prop_combo_width(ui: &egui::Ui) -> f32 {
    ui.available_width()
}

/// Inner margin of the docked bars: 16px leading and trailing, 4px vertical.
const BAR_MARGIN: egui::Margin = egui::Margin::symmetric(16, 4);

/// Inner margin of the status bar: 16px leading and trailing, no padding.
const STATUS_MARGIN: egui::Margin = egui::Margin::symmetric(16, 0);

/// Inner margin of the docked panels.
fn panel_margin() -> egui::Margin {
    egui::Margin::same(TOKENS.panel_padding as i8)
}

/// Docked panel frame: full-bleed, square corners, elevation 0. The rule
/// against the canvas comes from [`paint_docked_glass`].
fn panel_frame(fill: egui::Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(egui::CornerRadius::same(TOKENS.radius_none))
        .inner_margin(panel_margin())
}

/// Docked bar frame for the menu bar, toolbar and status bar: full-bleed,
/// square corners, elevation 0.
fn glass_bar_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(TOKENS.glass_chrome_fill)
        .corner_radius(egui::CornerRadius::same(TOKENS.radius_none))
        .inner_margin(BAR_MARGIN)
}

/// The side of a docked surface that meets the canvas.
#[derive(Clone, Copy)]
enum DockEdge {
    Top,
    Bottom,
    Left,
    Right,
}

/// The surface rect behind a content `ui` whose frame insets it by `margin`.
fn surface_rect(ui: &egui::Ui, margin: egui::Margin) -> egui::Rect {
    ui.max_rect().expand2(egui::vec2(
        (margin.left + margin.right) as f32 / 2.0,
        (margin.top + margin.bottom) as f32 / 2.0,
    ))
}

/// The glass recipe every surface shares, painted over its own fill: the 6%
/// sheen and the 1px highlight along the top and left edges. The highlight is
/// the surface outline again, clipped to the two bands that carry it.
fn paint_glass_sheen(painter: &egui::Painter, rect: egui::Rect, radius: u8) {
    painter.rect_filled(rect, egui::CornerRadius::same(radius), TOKENS.glass_sheen);
    let inner = rect.shrink(1.0);
    let band = radius.max(2) as f32;
    let stroke = egui::Stroke::new(1.0, TOKENS.glass_edge_inner);
    let corner = egui::CornerRadius::same(radius.saturating_sub(1));
    painter
        .with_clip_rect(egui::Rect::from_min_max(
            rect.min,
            egui::pos2(rect.max.x, rect.min.y + band),
        ))
        .rect_stroke(inner, corner, stroke, egui::StrokeKind::Inside);
    painter
        .with_clip_rect(egui::Rect::from_min_max(
            rect.min,
            egui::pos2(rect.min.x + band, rect.max.y),
        ))
        .rect_stroke(inner, corner, stroke, egui::StrokeKind::Inside);
}

/// Paints the cached blurred canvas over `clip`, mapped onto the label page.
/// Surfaces that overlap only the pasteboard around the page get no frost.
fn paint_frost(
    painter: &egui::Painter,
    clip: egui::Rect,
    page_rect: egui::Rect,
    texture: egui::TextureId,
) {
    if !clip.intersects(page_rect) {
        return;
    }
    painter.with_clip_rect(clip).image(
        texture,
        page_rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
}

/// How long the frost stays off after the canvas stops changing. A drag or a
/// window resize changes the picture every frame; the blur is rebuilt once the
/// picture has been still for this long.
const FROST_HOLD: std::time::Duration = std::time::Duration::from_millis(160);

/// Paints the cached blurred canvas behind every open popup: the File and Help
/// menus, ComboBox dropdowns and context menus, in the main window and in the
/// dialogs.
///
/// egui shows popups on `Order::Foreground` areas, so the frost goes on an
/// `Order::Middle` area of its own: above the panels and the canvas, below the
/// popup, which keeps its own translucent glass fill. The scan runs at the end
/// of the frame, where egui memory already holds this frame's popup
/// rectangles. egui remembers one open popup per viewport and keeps the layers
/// of closed popups in its layer list, so every layer is checked against the
/// open popup id and a popup that closed this frame leaves no frost behind.
/// `canvas_clip` is where the canvas is visible, so a popup that hangs over a
/// side panel never blurs a page that is scrolled underneath it.
///
/// A dialog is an `Order::Middle` window, the same order as the frost area, and
/// egui sorts a layer to the top of its order when it is interacted with or
/// newly shown. `move_to_top` keeps the frost above the dialog surface in both
/// cases, and the `Order::Foreground` popup is still painted over it. The frost
/// is clipped to the popup rectangle, so it never reaches dialog content
/// outside the popup.
fn paint_popup_frost(
    ctx: &egui::Context,
    frost: Option<egui::TextureId>,
    page_rect: egui::Rect,
    canvas_clip: egui::Rect,
) {
    let Some(texture) = frost else {
        return;
    };
    if !egui::Popup::is_any_open(ctx) {
        return;
    }
    let layers: Vec<egui::LayerId> = ctx.memory(|mem| {
        mem.layer_ids()
            .filter(|layer| layer.order == egui::Order::Foreground)
            .collect()
    });
    for layer in layers {
        if !egui::Popup::is_id_open(ctx, layer.id) {
            continue;
        }
        let Some(rect) = ctx.memory(|mem| mem.area_rect(layer.id)) else {
            continue;
        };
        let clip = rect.intersect(canvas_clip);
        if !clip.intersects(page_rect) {
            continue;
        }
        let frost_layer = egui::LayerId::new(egui::Order::Middle, layer.id.with("frost"));
        egui::Area::new(frost_layer.id)
            .order(egui::Order::Middle)
            .interactable(false)
            .fixed_pos(clip.min)
            .default_size(clip.size())
            .show(ctx, |ui| {
                // The area owns the frost rectangle; the painter clips to it.
                let _ = ui.allocate_exact_size(clip.size(), egui::Sense::hover());
                paint_frost(ui.painter(), clip, page_rect, texture)
            });
        ctx.move_to_top(frost_layer);
    }
}

/// The 1px contact shadow that bites a floating surface onto its backdrop.
fn paint_edge_shadow(painter: &egui::Painter, rect: egui::Rect, radius: u8) {
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(radius),
        egui::Stroke::new(1.0, TOKENS.glass_edge_shadow),
        egui::StrokeKind::Outside,
    );
}

/// Glass treatment of a dialog: the sheen, the inner highlight and the contact
/// shadow. They are painted through the window's layer, because the content's
/// own clip rect stops short of the surface edge.
fn paint_dialog_glass(ui: &egui::Ui) {
    let fill = surface_rect(ui, DIALOG_MARGIN);
    let painter = ui.ctx().layer_painter(ui.layer_id());
    paint_glass_sheen(&painter, fill, TOKENS.radius_xl);
    // The contact shadow goes around the 1px edge, not around the fill.
    paint_edge_shadow(&painter, fill.expand(1.0), TOKENS.radius_xl);
}

/// Glass treatment of a docked surface: the sheen, the inner highlight and the
/// 1px outline-variant rule on the side that meets the canvas.
fn paint_docked_glass(ui: &egui::Ui, margin: egui::Margin, edge: DockEdge) {
    let rect = surface_rect(ui, margin);
    paint_glass_sheen(ui.painter(), rect, TOKENS.radius_none);
    let (from, to) = match edge {
        DockEdge::Top => (
            egui::pos2(rect.left(), rect.top()),
            egui::pos2(rect.right(), rect.top()),
        ),
        DockEdge::Bottom => (
            egui::pos2(rect.left(), rect.bottom()),
            egui::pos2(rect.right(), rect.bottom()),
        ),
        DockEdge::Left => (
            egui::pos2(rect.left(), rect.top()),
            egui::pos2(rect.left(), rect.bottom()),
        ),
        DockEdge::Right => (
            egui::pos2(rect.right(), rect.top()),
            egui::pos2(rect.right(), rect.bottom()),
        ),
    };
    ui.painter()
        .line_segment([from, to], egui::Stroke::new(1.0, TOKENS.outline_variant));
}

/// The window base. With a DWM backdrop the window clear colour is
/// transparent and the desktop shows through the translucent chrome; the
/// canvas and docked panels paint their own opaque fills on top. Without one,
/// an opaque `surface` wash keeps every translucent token readable.
fn paint_glass_background(ui: &egui::Ui, glass: &GlassPrefs, mode: GlassMode) {
    if glass.os_backdrop(mode) {
        return;
    }
    let rect = ui.max_rect();
    ui.painter()
        .with_clip_rect(rect)
        .rect_filled(rect, 0.0, TOKENS.surface);
}

/// Filled-input visuals for the property editor: the glass input fill, a 1px
/// outline-variant border and a primary border while the field is focused; the
/// 3px focus ring itself comes from [`focus_ring`].
fn input_visuals(ui: &mut egui::Ui) {
    let base = TOKENS.glass_input_fill;
    let hover = state_layer(base, TOKENS.on_surface, TOKENS.hover_alpha);
    let pressed = state_layer(base, TOKENS.on_surface, TOKENS.pressed_alpha);
    let visuals = ui.visuals_mut();
    for (index, fill) in [(0, base), (1, hover), (2, pressed), (3, base)] {
        let widget = match index {
            0 => &mut visuals.widgets.inactive,
            1 => &mut visuals.widgets.hovered,
            2 => &mut visuals.widgets.active,
            _ => &mut visuals.widgets.open,
        };
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = match index {
            0 => egui::Stroke::new(1.0, TOKENS.outline_variant),
            1 => egui::Stroke::new(1.0, TOKENS.outline),
            _ => egui::Stroke::new(1.0, TOKENS.primary),
        };
        widget.fg_stroke = egui::Stroke::new(1.0, TOKENS.on_surface);
        widget.corner_radius = egui::CornerRadius::same(TOKENS.radius_xs);
    }
    visuals.text_edit_bg_color = Some(base);
}

/// 1px outline-variant rule.
fn v_divider(ui: &mut egui::Ui, height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, height), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, TOKENS.outline_variant);
}

/// 1px outline-variant rule across the available width.
fn h_divider(ui: &mut egui::Ui) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, TOKENS.outline_variant);
}

/// Inner padding of a dialog.
const DIALOG_MARGIN: egui::Margin = egui::Margin::same(24);

/// Room the level 3 shadow needs around a dialog surface. egui clips a frame
/// to its own window, so the window has to own the shadow's reach or the
/// shadow never shows.
fn dialog_shadow_margin() -> egui::Margin {
    let reach = TOKENS.shadow_level3.margin();
    egui::Margin {
        left: reach.left.ceil() as i8,
        right: reach.right.ceil() as i8,
        top: reach.top.ceil() as i8,
        bottom: reach.bottom.ceil() as i8,
    }
}

/// M3 Expressive dialog frame: 28px radius, 24px padding, elevation 3 and a
/// 1px outline-variant edge. `opacity` fades the surface with the scrim.
fn dialog_frame(opacity: f32) -> egui::Frame {
    egui::Frame::new()
        .fill(TOKENS.glass_dialog_fill.gamma_multiply(opacity))
        .corner_radius(egui::CornerRadius::same(TOKENS.radius_xl))
        .inner_margin(DIALOG_MARGIN)
        .outer_margin(dialog_shadow_margin())
        .stroke(egui::Stroke::new(
            1.0,
            TOKENS.glass_edge_outer.gamma_multiply(opacity),
        ))
        .shadow(egui::Shadow {
            color: TOKENS.shadow_level3.color.gamma_multiply(opacity),
            ..TOKENS.shadow_level3
        })
}

/// Scrim behind the dialogs, faded in on the M3 dialog duration. Called every
/// frame so the fade has a running value; the scrim itself only shows while a
/// dialog is open. Returns the progress the dialog surfaces fade with.
fn dialog_scrim(
    ctx: &egui::Context,
    open: bool,
    frost: Option<egui::TextureId>,
    page_rect: egui::Rect,
) -> f32 {
    let progress =
        ctx.animate_bool_with_time(egui::Id::unique("dialog-scrim"), open, TOKENS.t_dialog);
    if !open {
        return 1.0;
    }
    let rect = ctx.viewport_rect();
    egui::Area::new(egui::Id::unique("dialog-scrim"))
        .order(egui::Order::Middle)
        .interactable(false)
        .fixed_pos(rect.min)
        .default_size(rect.size())
        .show(ctx, |ui| {
            let painter = ui.painter();
            if let Some(texture) = frost {
                paint_frost(painter, ui.max_rect(), page_rect, texture);
            }
            painter.rect_filled(
                ui.max_rect(),
                0.0,
                TOKENS.glass_scrim.gamma_multiply(progress),
            );
        });
    progress
}

/// Dialog header: leading icon, headline title, an optional supporting line
/// and a close button. Returns `true` when the close button was clicked.
fn dialog_header(ui: &mut egui::Ui, icon: Icon, title: &str, support: Option<&str>) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(TOKENS.group_gap, TOKENS.group_gap);
        icon_slot(ui, icon, TOKENS.primary);
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new(title)
                    .size(TOKENS.headline_small)
                    .strong()
                    .color(TOKENS.on_surface),
            );
            if let Some(support) = support {
                ui.label(
                    egui::RichText::new(support)
                        .size(TOKENS.body_small)
                        .color(TOKENS.on_surface_variant),
                );
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if m3_icon_button(
                ui,
                Icon::Close,
                TOKENS.surface_container_high,
                false,
                "Close  (Esc)",
            )
            .clicked()
            {
                close = true;
            }
        });
    });
    ui.add_space(TOKENS.group_gap);
    h_divider(ui);
    ui.add_space(TOKENS.group_gap);
    close
}

/// Pinned action row of a dialog: a divider, then right-aligned actions.
fn dialog_actions(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(TOKENS.group_gap);
    h_divider(ui);
    ui.add_space(TOKENS.group_gap);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(TOKENS.group_gap, TOKENS.group_gap);
        add(ui);
    });
}

/// Toolbar group separator: 8px on both sides of a 1px outline-variant rule.
fn group_divider(ui: &mut egui::Ui) {
    ui.add_space(TOKENS.group_gap);
    v_divider(ui, TOKENS.control_height);
    ui.add_space(TOKENS.group_gap);
}

/// Toolbar tool button: capsule, selected = secondary-container.
fn m3_tool_button(
    ui: &mut egui::Ui,
    label: impl Into<egui::WidgetText>,
    selected: bool,
) -> egui::Response {
    let response = ui
        .scope(|ui| {
            selectable_visuals(
                ui,
                selected,
                TOKENS.surface_container,
                TOKENS.radius_full,
                false,
            );
            ui.add(
                egui::Button::selectable(selected, label)
                    .min_size(egui::vec2(72.0, TOKENS.control_height))
                    .corner_radius(egui::CornerRadius::same(TOKENS.radius_full)),
            )
        })
        .inner;
    focus_ring(ui, &response, TOKENS.radius_full);
    response
}

/// One toolbar row of the given height. A row that is wider than the window
/// wraps instead of clipping.
fn toolbar_row<R>(
    ui: &mut egui::Ui,
    height: f32,
    fits: bool,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    if fits {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), height),
            egui::Layout::left_to_right(egui::Align::Center),
            add,
        )
        .inner
    } else {
        ui.horizontal_wrapped(add).inner
    }
}

fn group_divider_width() -> f32 {
    2.0 * TOKENS.group_gap + 1.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToolbarLayout {
    Single,
    Double,
}

/// Toolbar layout for the available width: one docked row when all six groups
/// fit side by side, otherwise two balanced rows (FILE/TOOLS/INSERT/HISTORY
/// and CANVAS/PRINT). The flag is false when even a row is too wide.
fn toolbar_layout(available: f32, groups: &[f32; 6]) -> (ToolbarLayout, bool) {
    let divider = group_divider_width();
    let single = groups.iter().sum::<f32>() + 5.0 * divider;
    if single <= available {
        return (ToolbarLayout::Single, true);
    }
    let first = groups[0] + groups[1] + groups[2] + groups[4] + 3.0 * divider;
    let second = groups[3] + groups[5] + divider;
    (ToolbarLayout::Double, first.max(second) <= available)
}

/// Rulers pinned to the top and left edges of the canvas viewport; the ticks
/// follow the page as it scrolls.
fn draw_rulers(
    ui: &egui::Ui,
    outer: egui::Rect,
    viewport: egui::Rect,
    page: egui::Rect,
    page_mm: (f64, f64),
    selection_mm: Option<(f64, f64, f64, f64)>,
) {
    let painter = ui.painter().with_clip_rect(outer);
    let thickness = TOKENS.ruler_thickness;
    let top = egui::Rect::from_min_max(
        egui::pos2(viewport.left(), viewport.top() - thickness),
        egui::pos2(viewport.right(), viewport.top()),
    );
    let left = egui::Rect::from_min_max(
        egui::pos2(viewport.left() - thickness, viewport.top()),
        egui::pos2(viewport.left(), viewport.bottom()),
    );
    let corner = egui::Rect::from_min_max(top.min, egui::pos2(viewport.left(), viewport.top()));
    for strip in [top, left, corner] {
        painter.rect_filled(
            strip,
            egui::CornerRadius::same(TOKENS.radius_none),
            TOKENS.surface_container_low,
        );
    }
    let edge = egui::Stroke::new(1.0, TOKENS.outline_variant);
    painter.line_segment([top.left_bottom(), top.right_bottom()], edge);
    painter.line_segment([left.right_top(), left.right_bottom()], edge);

    let px_per_mm_x = (page.width() / page_mm.0.max(f64::EPSILON) as f32).max(f32::EPSILON);
    let px_per_mm_y = (page.height() / page_mm.1.max(f64::EPSILON) as f32).max(f32::EPSILON);
    let tick = egui::Stroke::new(0.8, TOKENS.ruler_tick);
    let font = egui::FontId::proportional(TOKENS.body_small);

    // The selection's extent on both rulers, so its position reads off the
    // scale without measuring on the page.
    if let Some((x0, y0, x1, y1)) = selection_mm {
        let band_x = egui::Rect::from_min_max(
            egui::pos2(page.left() + x0 as f32 * px_per_mm_x, top.top()),
            egui::pos2(page.left() + x1 as f32 * px_per_mm_x, top.bottom()),
        );
        let band_y = egui::Rect::from_min_max(
            egui::pos2(left.left(), page.top() + y0 as f32 * px_per_mm_y),
            egui::pos2(left.right(), page.top() + y1 as f32 * px_per_mm_y),
        );
        for band in [band_x.intersect(top), band_y.intersect(left)] {
            painter.rect_filled(
                band,
                egui::CornerRadius::same(TOKENS.radius_none),
                TOKENS.ruler_band,
            );
        }
    }
    painter.text(
        corner.center(),
        egui::Align2::CENTER_CENTER,
        "mm",
        font.clone(),
        TOKENS.ruler_text,
    );

    let mut step = 10.0_f64;
    while step * (px_per_mm_x as f64) < 36.0 {
        step *= 2.0;
    }
    let mut mm = 0.0_f64;
    while mm <= page_mm.0 + 1e-6 {
        let x = page.left() + mm as f32 * px_per_mm_x;
        if x >= viewport.left() - 1.0 && x <= viewport.right() + 1.0 {
            painter.line_segment(
                [
                    egui::pos2(x, top.bottom() - 4.0),
                    egui::pos2(x, top.bottom()),
                ],
                tick,
            );
            let align = if mm <= 0.01 {
                egui::Align2::LEFT_BOTTOM
            } else if (mm - page_mm.0).abs() < 0.05 {
                egui::Align2::RIGHT_BOTTOM
            } else {
                egui::Align2::CENTER_BOTTOM
            };
            painter.text(
                egui::pos2(x, top.bottom() - 5.0),
                align,
                format!("{mm:.0}"),
                font.clone(),
                TOKENS.ruler_text,
            );
        }
        mm += step;
    }

    let mut step = 10.0_f64;
    while step * (px_per_mm_y as f64) < 36.0 {
        step *= 2.0;
    }
    let mut mm = 0.0_f64;
    while mm <= page_mm.1 + 1e-6 {
        let y = page.top() + mm as f32 * px_per_mm_y;
        if y >= viewport.top() - 1.0 && y <= viewport.bottom() + 1.0 {
            painter.line_segment(
                [
                    egui::pos2(left.right() - 4.0, y),
                    egui::pos2(left.right(), y),
                ],
                tick,
            );
            painter.text(
                egui::pos2(left.right() - 5.0, y),
                egui::Align2::RIGHT_CENTER,
                format!("{mm:.0}"),
                font.clone(),
                TOKENS.ruler_text,
            );
        }
        mm += step;
    }
}

/// Extra space before the page so a label smaller than the viewport sits in the
/// middle of the canvas instead of hugging the top-left corner.
fn center_offset(viewport: egui::Vec2, content: egui::Vec2) -> egui::Vec2 {
    ((viewport - content).max(egui::Vec2::ZERO) * 0.5).floor()
}

/// Zoom that fits the label texture into the canvas viewport.
fn fit_zoom(viewport: egui::Vec2, texture: egui::Vec2, padding: f32) -> f32 {
    let usable = viewport - egui::vec2(padding, padding);
    let fit_x = usable.x / texture.x.max(1.0);
    let fit_y = usable.y / texture.y.max(1.0);
    fit_x.min(fit_y).clamp(0.25, 4.0)
}

/// Spans of `[start, end]` that no covered interval overlaps, written to
/// `out`. The canvas grid is drawn only in these gaps, so it never crosses an
/// object.
fn uncovered_spans(covered: &mut Vec<(f32, f32)>, start: f32, end: f32, out: &mut Vec<(f32, f32)>) {
    out.clear();
    covered.retain(|&(a, b)| b > start && a < end);
    covered.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut cursor = start;
    for &(a, b) in covered.iter() {
        if a > cursor {
            out.push((cursor, a.min(end)));
        }
        cursor = cursor.max(b);
        if cursor >= end {
            break;
        }
    }
    if cursor < end {
        out.push((cursor, end));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusKind {
    Info,
    Success,
    Warning,
    Error,
}

/// Semantic class of a status-bar message.
fn status_kind(status: &str) -> StatusKind {
    let text = status.to_ascii_lowercase();
    if ["failed", "error", "cannot", "rejected", "unavailable"]
        .iter()
        .any(|word| text.contains(word))
    {
        StatusKind::Error
    } else if text.starts_with("recovered") {
        StatusKind::Success
    } else if [
        "autosave",
        "locked",
        "no printer",
        "needs at least",
        "select at least",
        "select one or more",
    ]
    .iter()
    .any(|word| text.contains(word))
    {
        StatusKind::Warning
    } else if [
        "saved",
        "opened",
        "imported",
        "exported",
        "sent",
        "printed",
        "loaded",
        "applied",
        "inserted",
        "grouped",
        "ungrouped",
        "aligned",
        "distributed",
        "reordered",
        "deleted",
        "resized",
        "element added",
        "master cleared",
    ]
    .iter()
    .any(|prefix| text.starts_with(prefix))
    {
        StatusKind::Success
    } else {
        StatusKind::Info
    }
}

impl StatusKind {
    fn color(self) -> egui::Color32 {
        match self {
            StatusKind::Info => TOKENS.info,
            StatusKind::Success => TOKENS.success,
            StatusKind::Warning => TOKENS.warning,
            StatusKind::Error => TOKENS.error,
        }
    }

    fn icon(self) -> Icon {
        match self {
            StatusKind::Info => Icon::Info,
            StatusKind::Success => Icon::Check,
            StatusKind::Warning => Icon::Warning,
            StatusKind::Error => Icon::Error,
        }
    }
}

/// Whether a status message deserves a snackbar: errors always, successes only
/// for the ones that finish a job (a save, an export, a print), never for the
/// nudges that follow every edit.
fn toastable(status: &str) -> bool {
    if status_kind(status) == StatusKind::Error {
        return true;
    }
    let text = status.to_ascii_lowercase();
    [
        "saved",
        "opened",
        "imported",
        "exported",
        "sent",
        "printed",
        "loaded",
        "recovered",
    ]
    .iter()
    .any(|prefix| text.starts_with(prefix))
}

/// Transient snackbar shown over the canvas when a job finishes or fails.
struct Toast {
    message: String,
    kind: StatusKind,
    shown_at: std::time::Instant,
}

impl Toast {
    fn new(message: &str) -> Self {
        Self {
            message: message.to_string(),
            kind: status_kind(message),
            shown_at: std::time::Instant::now(),
        }
    }

    fn expired(&self) -> bool {
        self.shown_at.elapsed().as_secs_f32() >= TOKENS.toast_duration
    }
}

/// Draws the toast at the bottom of `outer`. Returns `true` when the user
/// dismissed it. The toast floats over the canvas, so it takes the float
/// glass fill, elevation 2 and a contact shadow; an error also gets a 1px
/// error edge so the state never rests on colour alone.
fn show_toast(
    ui: &mut egui::Ui,
    outer: egui::Rect,
    toast: &Toast,
    frost: Option<egui::TextureId>,
    page_rect: egui::Rect,
) -> bool {
    let painter = ui.painter().with_clip_rect(outer);
    let icon = TOKENS.list_icon_size;
    let chrome = 2.0 * TOKENS.section_gap + icon + TOKENS.group_gap;
    let wrap = (outer.width() - chrome - 16.0).min(TOKENS.toast_max_width);
    let galley = painter.layout(
        toast.message.clone(),
        egui::FontId::proportional(TOKENS.body_medium),
        TOKENS.on_surface,
        wrap.max(120.0),
    );
    let size = egui::vec2(galley.size().x + chrome, galley.size().y.max(icon) + 20.0);
    let rect = egui::Rect::from_center_size(
        egui::pos2(outer.center().x, outer.bottom() - 16.0 - size.y / 2.0),
        size,
    );
    let radius = egui::CornerRadius::same(TOKENS.radius_sm);
    if let Some(texture) = frost {
        paint_frost(&painter, rect, page_rect, texture);
    }
    painter.add(TOKENS.shadow_level2.as_shape(rect, radius));
    painter.rect_filled(rect, radius, TOKENS.glass_float_fill);
    paint_glass_sheen(&painter, rect, TOKENS.radius_sm);
    let edge = if toast.kind == StatusKind::Error {
        TOKENS.error
    } else {
        TOKENS.glass_edge_outer
    };
    painter.rect_stroke(
        rect,
        radius,
        egui::Stroke::new(1.0, edge),
        egui::StrokeKind::Inside,
    );
    paint_edge_shadow(&painter, rect, TOKENS.radius_sm);
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(
            rect.left() + TOKENS.section_gap + icon / 2.0,
            rect.center().y,
        ),
        egui::vec2(icon, icon),
    );
    draw_icon(&painter, icon_rect, toast.kind.icon(), toast.kind.color());
    painter.galley(
        egui::pos2(
            icon_rect.right() + TOKENS.group_gap,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        TOKENS.on_surface,
    );
    ui.interact(rect, ui.scope_id().with("toast"), egui::Sense::click())
        .on_hover_text("Click to dismiss")
        .clicked()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusDensity {
    Full,
    Compact,
}

/// Status-bar density for the available width: every segment and a zoom slider,
/// or the essential segments with zoom steppers only.
fn status_density(available: f32) -> StatusDensity {
    if available >= 1100.0 {
        StatusDensity::Full
    } else {
        StatusDensity::Compact
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeftTab {
    Objects,
    Library,
    Templates,
    Products,
}

impl LeftTab {
    const ALL: [LeftTab; 4] = [
        LeftTab::Objects,
        LeftTab::Library,
        LeftTab::Templates,
        LeftTab::Products,
    ];

    fn title(self) -> &'static str {
        match self {
            LeftTab::Objects => "Objects",
            LeftTab::Library => "Library",
            LeftTab::Templates => "Templates",
            LeftTab::Products => "Products",
        }
    }

    fn icon(self) -> Icon {
        match self {
            LeftTab::Objects => Icon::Objects,
            LeftTab::Library => Icon::Library,
            LeftTab::Templates => Icon::Templates,
            LeftTab::Products => Icon::Products,
        }
    }
}

fn tab_label_width(ui: &egui::Ui, tab: LeftTab) -> f32 {
    ui.painter()
        .layout_no_wrap(
            tab.title().to_string(),
            egui::FontId::proportional(TOKENS.body_small),
            TOKENS.on_surface,
        )
        .size()
        .x
}

/// Horizontal padding of a navigation tab.
const TAB_PAD: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabMode {
    IconLabel,
    Text,
    Icon,
}

/// Width of one destination tab: its content, never less than the 56px the
/// active indicator needs.
fn tab_width(mode: TabMode, text_width: f32) -> f32 {
    let content = match mode {
        TabMode::IconLabel => TOKENS.list_icon_size + TOKENS.item_gap + text_width + TAB_PAD * 2.0,
        TabMode::Text => text_width + TAB_PAD * 2.0,
        TabMode::Icon => TOKENS.list_icon_size + TAB_PAD * 2.0,
    };
    content.max(TOKENS.rail_indicator_width)
}

/// Widest navigation form that fits the panel: icon with label, label only,
/// then icon only (the section header names the active destination).
fn tab_mode(available: f32, text_widths: &[f32; 4]) -> TabMode {
    let row = |mode: TabMode, gaps: f32| {
        text_widths
            .iter()
            .map(|width| tab_width(mode, *width))
            .sum::<f32>()
            + gaps
    };
    let with_icon = row(
        TabMode::IconLabel,
        TOKENS.item_gap * (text_widths.len() as f32 - 1.0),
    );
    let text_only = row(TabMode::Text, 0.0);
    if with_icon <= available {
        TabMode::IconLabel
    } else if text_only <= available {
        TabMode::Text
    } else {
        TabMode::Icon
    }
}

/// Navigation-rail destination: a 48px tall row whose selected state is a
/// 56x32 secondary-container capsule with an emphasized label.
fn rail_tab(ui: &mut egui::Ui, tab: LeftTab, selected: bool, mode: TabMode) -> egui::Response {
    let text_width = match mode {
        TabMode::Icon => 0.0,
        _ => tab_label_width(ui, tab),
    };
    let width = tab_width(mode, text_width);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, TOKENS.rail_tab_height),
        egui::Sense::click(),
    );

    let capsule =
        egui::Rect::from_center_size(rect.center(), egui::vec2(width, TOKENS.control_height));
    let fill = if selected {
        TOKENS.secondary_container
    } else if response.hovered() {
        state_layer(
            TOKENS.surface_container,
            TOKENS.on_surface_variant,
            TOKENS.hover_alpha,
        )
    } else {
        egui::Color32::TRANSPARENT
    };
    if fill != egui::Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(capsule, egui::CornerRadius::same(TOKENS.radius_full), fill);
    }
    let color = if selected {
        TOKENS.on_secondary_container
    } else {
        TOKENS.on_surface_variant
    };
    let icon_rect = egui::Rect::from_center_size(
        match mode {
            TabMode::IconLabel => egui::pos2(
                capsule.left() + TAB_PAD + TOKENS.list_icon_size / 2.0,
                capsule.center().y,
            ),
            _ => capsule.center(),
        },
        egui::vec2(TOKENS.list_icon_size, TOKENS.list_icon_size),
    );
    if mode != TabMode::Text {
        draw_icon(ui.painter(), icon_rect, tab.icon(), color);
    }
    if mode != TabMode::Icon {
        let mut label = egui::RichText::new(tab.title())
            .size(TOKENS.body_small)
            .color(color);
        if selected {
            label = label.strong();
        }
        let galley = egui::WidgetText::from(label).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::FontId::proportional(TOKENS.body_small),
        );
        ui.painter().galley(
            egui::pos2(
                match mode {
                    TabMode::IconLabel => icon_rect.right() + TOKENS.item_gap,
                    _ => capsule.left() + TAB_PAD,
                },
                capsule.center().y - galley.size().y / 2.0,
            ),
            galley,
            color,
        );
    }
    focus_ring(ui, &response, TOKENS.radius_full);
    response.on_hover_text(tab.title())
}

/// Left-panel navigation strip: the four destinations, in the widest form the
/// panel can hold.
fn left_nav(ui: &mut egui::Ui, current: LeftTab) -> Option<LeftTab> {
    let text_widths = LeftTab::ALL.map(|tab| tab_label_width(ui, tab));
    let mode = tab_mode(ui.available_width(), &text_widths);
    let mut chosen = None;
    ui.horizontal(|ui| {
        // Labeled tabs sit edge to edge, like a connected button group.
        ui.spacing_mut().item_spacing = egui::vec2(
            if mode == TabMode::IconLabel {
                TOKENS.item_gap
            } else {
                0.0
            },
            TOKENS.item_gap,
        );
        for tab in LeftTab::ALL {
            if rail_tab(ui, tab, tab == current, mode).clicked() {
                chosen = Some(tab);
            }
        }
    });
    chosen
}

fn toolbar_group<R>(ui: &mut egui::Ui, caption: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.vertical(|ui| {
        ui.label(
            egui::RichText::new(caption)
                .size(TOKENS.body_small)
                .strong()
                .color(TOKENS.on_surface_variant),
        );
        ui.add_space(2.0);
        ui.horizontal(add).inner
    })
    .inner
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToolbarGroup {
    File,
    Tools,
    Insert,
    Canvas,
    History,
    Print,
}

fn main() -> eframe::Result<()> {
    // `label-studio <label.json> [master.json] [--open=batch|export|print]`
    let mut path = None;
    let mut master_path = None;
    let mut open = None;
    for arg in std::env::args().skip(1) {
        if let Some(dialog) = arg.strip_prefix("--open=") {
            open = Some(dialog.to_string());
        } else if path.is_none() {
            path = Some(arg);
        } else if master_path.is_none() {
            master_path = Some(arg);
        }
    }
    let path = path.unwrap_or_else(|| "samples/product-label.json".to_string());
    let doc = Document::load(&path).unwrap_or_else(|err| {
        eprintln!("cannot load {path}: {err}");
        std::process::exit(1);
    });
    let mut glass = GlassPrefs::load();
    if let Ok(theme) = std::env::var("LABELFORGE_THEME") {
        glass.dark = theme.eq_ignore_ascii_case("dark");
    }
    let glass_mode = GlassMode::from_env();
    set_dark_theme(glass.dark);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([1280.0, 720.0])
            .with_transparent(glass.os_backdrop(glass_mode)),
        ..Default::default()
    };
    eframe::run_native(
        "LabelForge",
        options,
        Box::new(|cc| {
            glass::spawn_backdrop_thread(glass.dark, glass.os_backdrop(glass_mode));
            let mut app = LabelApp::new(cc, doc, path, master_path, glass, glass_mode);
            if let Some(dialog) = &open {
                app.open_dialog(dialog);
            }
            Ok(Box::new(app))
        }),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ZoomMode {
    /// The label follows the canvas: resizing the window re-fits it.
    Fit,
    /// The user picked a zoom; it survives a resize.
    Manual,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ExportFormat {
    #[default]
    Png,
    Pdf,
    Zpl,
    Epl,
    Cpcl,
    Ipl,
    Dpl,
}

impl ExportFormat {
    const ALL: [ExportFormat; 7] = [
        ExportFormat::Png,
        ExportFormat::Pdf,
        ExportFormat::Zpl,
        ExportFormat::Epl,
        ExportFormat::Cpcl,
        ExportFormat::Ipl,
        ExportFormat::Dpl,
    ];

    fn name(self) -> &'static str {
        match self {
            ExportFormat::Png => "PNG",
            ExportFormat::Pdf => "PDF",
            ExportFormat::Zpl => "ZPL",
            ExportFormat::Epl => "EPL2",
            ExportFormat::Cpcl => "CPCL",
            ExportFormat::Ipl => "IPL",
            ExportFormat::Dpl => "DPL",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            ExportFormat::Png => "png",
            ExportFormat::Pdf => "pdf",
            ExportFormat::Zpl => "zpl",
            ExportFormat::Epl => "epl",
            ExportFormat::Cpcl => "cpcl",
            ExportFormat::Ipl => "ipl",
            ExportFormat::Dpl => "dpl",
        }
    }

    fn filter(self) -> (&'static str, &'static [&'static str]) {
        match self {
            ExportFormat::Png => ("PNG image", &["png"]),
            ExportFormat::Pdf => ("PDF", &["pdf"]),
            ExportFormat::Zpl => ("ZPL job", &["zpl"]),
            ExportFormat::Epl => ("EPL2 job", &["epl"]),
            ExportFormat::Cpcl => ("CPCL job", &["cpcl"]),
            ExportFormat::Ipl => ("IPL job", &["ipl"]),
            ExportFormat::Dpl => ("DPL job", &["dpl"]),
        }
    }

    /// What the format is for, shown next to its name.
    fn caption(self) -> &'static str {
        match self {
            ExportFormat::Png => "Raster image",
            ExportFormat::Pdf => "Print-ready document",
            _ => "Printer command language",
        }
    }

    /// Resolutions the format is offered at, in dpi.
    fn dpis(self) -> &'static [f32] {
        match self {
            ExportFormat::Png | ExportFormat::Pdf => &[203.0, 300.0, 600.0],
            _ => &[203.0, 300.0],
        }
    }
}

/// The offered resolution closest to `dpi`.
fn nearest_dpi(dpi: f32, offered: &[f32]) -> f32 {
    offered
        .iter()
        .copied()
        .min_by(|a, b| (a - dpi).abs().total_cmp(&(b - dpi).abs()))
        .unwrap_or(dpi)
}

#[derive(Default)]
struct ExportState {
    open: bool,
    format: ExportFormat,
    dpi: f32,
}

#[derive(Default)]
struct PrintState {
    open: bool,
    copies: u32,
    /// Outcome of the last print attempt, shown inside the dialog.
    status: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Select,
    Text,
    Barcode,
    Qr,
    Shape,
    Table,
}

#[derive(Clone, Copy)]
enum AlignMode {
    Left,
    CenterH,
    Right,
    Top,
    MiddleV,
    Bottom,
}

#[derive(Clone, Copy)]
enum Order {
    Front,
    Back,
    Up,
    Down,
}

struct Marquee {
    start: (f64, f64),
    current: (f64, f64),
    add: bool,
    base: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Handle {
    NorthWest,
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
}

struct ResizeState {
    handle: Handle,
    bounds: (f64, f64, f64, f64),
    origins: Vec<(usize, f64, f64, f64, f64)>,
}

struct LabelApp {
    doc: Document,
    path: String,
    texture: Option<egui::TextureHandle>,
    /// CPU RGBA of the rendered label, the source of overlay frost.
    canvas: Option<CanvasData>,
    /// Cached blurred canvas texture, rebuilt only when `canvas.epoch` moves.
    frost: FrostCache,
    /// Frost stays off until this instant: for [`FROST_HOLD`] after a drag
    /// ends and after the viewport changes size.
    frost_resume_at: Option<std::time::Instant>,
    /// Viewport content size the last frost decision was taken at.
    frost_viewport: egui::Vec2,
    /// Where the label page sits on screen, in points, this frame.
    canvas_page_rect: egui::Rect,
    glass: GlassPrefs,
    glass_mode: GlassMode,
    texture_size: egui::Vec2,
    zoom: f32,
    zoom_mode: ZoomMode,
    /// Canvas viewport the fit zoom was computed for; a change re-fits while
    /// the zoom mode is [`ZoomMode::Fit`].
    fit_viewport: egui::Vec2,
    /// Pointer position over the page, in millimetres.
    cursor_mm: Option<(f64, f64)>,
    toast: Option<Toast>,
    /// Status text the toast logic has already seen.
    last_status: String,
    export: ExportState,
    print: PrintState,
    selected: Vec<usize>,
    tool: Tool,
    dirty: bool,
    error: Option<String>,
    status: String,
    undo: Vec<Document>,
    redo: Vec<Document>,
    in_history: bool,
    printers: Vec<String>,
    printer: Option<String>,
    print_protocol: String,
    snap: bool,
    grid_mm: f64,
    show_grid: bool,
    show_rulers: bool,
    dragging: bool,
    next_group: u64,
    marquee: Option<Marquee>,
    resize: Option<ResizeState>,
    store: Option<Store>,
    library: Vec<LabelEntry>,
    template_store: Option<Store>,
    templates: Vec<LabelEntry>,
    component_store: Option<Store>,
    components: Vec<ComponentEntry>,
    product_headers: Vec<String>,
    products: Vec<HashMap<String, String>>,
    master: Option<Document>,
    master_path: Option<String>,
    last_autosave: std::time::Instant,
    batch: BatchState,
    left_tab: LeftTab,
    /// Measured toolbar group widths, cached for the width they were taken at.
    toolbar_probe: Option<(u32, [f32; 6])>,
}

#[derive(Default)]
struct BatchState {
    open: bool,
    path: Option<String>,
    headers: Vec<String>,
    rows: Vec<HashMap<String, String>>,
    selected: Vec<bool>,
    copies: u32,
    protocol: String,
    preview: Option<egui::TextureHandle>,
    preview_label: String,
    status: String,
}

impl LabelApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        doc: Document,
        path: String,
        master_path: Option<String>,
        glass: GlassPrefs,
        glass_mode: GlassMode,
    ) -> Self {
        Self::with_context_glass(&cc.egui_ctx, doc, path, master_path, glass, glass_mode)
    }

    #[cfg(test)]
    fn with_context(
        ctx: &egui::Context,
        doc: Document,
        path: String,
        master_path: Option<String>,
    ) -> Self {
        Self::with_context_glass(
            ctx,
            doc,
            path,
            master_path,
            GlassPrefs::default(),
            GlassMode::FollowSystem,
        )
    }

    fn with_context_glass(
        ctx: &egui::Context,
        doc: Document,
        path: String,
        master_path: Option<String>,
        glass: GlassPrefs,
        glass_mode: GlassMode,
    ) -> Self {
        apply_theme(ctx, &glass);
        let printers: Vec<String> = list_printers()
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.name)
            .collect();
        let printer = printers
            .iter()
            .find(|name| {
                let lower = name.to_ascii_lowercase();
                lower.contains("xprinter")
                    || lower.contains("tsc")
                    || lower.contains("zebra")
                    || lower.contains("label")
            })
            .cloned()
            .or_else(|| {
                default_printer().filter(|name| {
                    let lower = name.to_ascii_lowercase();
                    lower.contains("xprinter")
                        || lower.contains("tsc")
                        || lower.contains("zebra")
                        || lower.contains("label")
                })
            })
            .or_else(|| printers.first().cloned());
        let next_group = doc
            .elements
            .iter()
            .filter_map(|element| {
                element
                    .base()
                    .group
                    .strip_prefix("grp-")
                    .and_then(|value| value.parse::<u64>().ok())
            })
            .max()
            .unwrap_or(0)
            + 1;
        let store = Store::new("data").ok();
        let library = store
            .as_ref()
            .and_then(|store| store.list_labels().ok())
            .unwrap_or_default();
        let template_store = Store::new("data/templates").ok();
        let templates = template_store
            .as_ref()
            .and_then(|store| store.list_labels().ok())
            .unwrap_or_default();
        let component_store = Store::new("data").ok();
        let components = component_store
            .as_ref()
            .and_then(|store| store.list_components().ok())
            .unwrap_or_default();
        let (product_headers, products) =
            read_product_csv(std::path::Path::new("data/products.csv")).unwrap_or_default();
        let mut master = None;
        let mut master_path = master_path;
        if let Some(path) = &master_path {
            match Document::load(path) {
                Ok(loaded) => {
                    if doc.merge_master(&loaded).is_ok() {
                        master = Some(loaded);
                    } else {
                        eprintln!("master page size does not match {path}");
                        master_path = None;
                    }
                }
                Err(err) => {
                    eprintln!("cannot load master {path}: {err}");
                    master_path = None;
                }
            }
        }
        let mut app = Self {
            doc,
            path,
            texture: None,
            canvas: None,
            frost: FrostCache::default(),
            frost_resume_at: None,
            frost_viewport: egui::Vec2::ZERO,
            canvas_page_rect: egui::Rect::NOTHING,
            glass,
            glass_mode,
            texture_size: egui::Vec2::ZERO,
            zoom: 1.0,
            zoom_mode: ZoomMode::Fit,
            fit_viewport: egui::Vec2::ZERO,
            cursor_mm: None,
            toast: None,
            last_status: String::new(),
            export: ExportState {
                format: ExportFormat::Png,
                dpi: 300.0,
                ..Default::default()
            },
            print: PrintState {
                copies: 1,
                ..Default::default()
            },
            selected: Vec::new(),
            tool: Tool::Select,
            dirty: true,
            error: None,
            status: "Ready".to_string(),
            undo: Vec::new(),
            redo: Vec::new(),
            in_history: false,
            printers,
            printer,
            print_protocol: "auto".to_string(),
            snap: true,
            grid_mm: 1.0,
            show_grid: true,
            show_rulers: true,
            dragging: false,
            next_group,
            marquee: None,
            resize: None,
            store,
            library,
            template_store,
            templates,
            component_store,
            components,
            product_headers,
            products,
            master,
            master_path,
            last_autosave: std::time::Instant::now(),
            batch: BatchState {
                copies: 1,
                protocol: "auto".to_string(),
                ..Default::default()
            },
            left_tab: LeftTab::Objects,
            toolbar_probe: None,
        };
        app.rebuild(ctx);
        if std::path::Path::new("out/autosave.json").exists() {
            app.status = "Autosave available: File → Recover autosave".to_string();
        }
        if let Ok(status) = std::env::var("LABELFORGE_DEBUG_STATUS") {
            app.status = status;
        }
        app
    }

    /// Opens a dialog by name, for scripted captures and smoke runs.
    fn open_dialog(&mut self, name: &str) {
        match name {
            "batch" => self.batch.open = true,
            "export" => self.export.open = true,
            "print" => self.print.open = true,
            _ => {}
        }
    }

    /// Changes the zoom by a factor and leaves fit mode.
    fn step_zoom(&mut self, factor: f32) {
        self.zoom = (self.zoom * factor).clamp(0.25, 4.0);
        self.zoom_mode = ZoomMode::Manual;
    }

    /// One toolbar group, self-contained so it can be laid out on its own.
    fn draw_toolbar_group(&mut self, ui: &mut egui::Ui, group: ToolbarGroup) {
        match group {
            ToolbarGroup::File => {
                toolbar_group(ui, "FILE", |ui| {
                    if chrome_button(ui, "Open")
                        .on_hover_text("Open a label  (Ctrl+O)")
                        .clicked()
                    {
                        self.open_file();
                    }
                    if chrome_button(ui, "Save")
                        .on_hover_text("Save the label  (Ctrl+S)")
                        .clicked()
                    {
                        self.save();
                    }
                    group_divider(ui);
                    if chrome_button(ui, "PNG")
                        .on_hover_text("Export the label as PNG")
                        .clicked()
                    {
                        self.export_format(ExportFormat::Png, 203.0);
                    }
                    if chrome_button(ui, "PDF")
                        .on_hover_text("Export the label as PDF")
                        .clicked()
                    {
                        self.export_format(ExportFormat::Pdf, 300.0);
                    }
                });
            }
            ToolbarGroup::Tools => {
                toolbar_group(ui, "TOOLS", |ui| {
                    if m3_tool_button(ui, "Select", matches!(self.tool, Tool::Select))
                        .on_hover_text("Select, move and resize objects")
                        .clicked()
                    {
                        self.tool = Tool::Select;
                    }
                });
            }
            ToolbarGroup::Insert => {
                toolbar_group(ui, "INSERT", |ui| {
                    for (label, hint, tool) in [
                        ("+ Text", "Insert a text object", Tool::Text),
                        ("+ Barcode", "Insert a barcode object", Tool::Barcode),
                        ("+ QR", "Insert a QR code object", Tool::Qr),
                        ("+ Shape", "Insert a shape object", Tool::Shape),
                        ("+ Table", "Insert a table object", Tool::Table),
                    ] {
                        if chrome_button(ui, label).on_hover_text(hint).clicked() {
                            self.add_element(tool);
                        }
                    }
                });
            }
            ToolbarGroup::Canvas => {
                toolbar_group(ui, "CANVAS", |ui| {
                    if chrome_button(ui, "Fit")
                        .on_hover_text(
                            "Fit the label to the canvas; the label follows the window size",
                        )
                        .clicked()
                    {
                        self.zoom_mode = ZoomMode::Fit;
                        self.fit_viewport = egui::Vec2::ZERO;
                    }
                    m3_checkbox(ui, &mut self.snap, "Snap")
                        .on_hover_text("Snap to the grid, the page and other objects");
                    ui.label(
                        egui::RichText::new("Grid")
                            .size(TOKENS.body_medium)
                            .color(TOKENS.on_surface_variant),
                    );
                    let grid = ui
                        .add(
                            egui::DragValue::new(&mut self.grid_mm)
                                .speed(0.1)
                                .range(0.1..=20.0)
                                .suffix(" mm"),
                        )
                        .on_hover_text("Grid size");
                    focus_ring(ui, &grid, TOKENS.radius_xs);
                    m3_checkbox(ui, &mut self.show_grid, "Show grid")
                        .on_hover_text("Show the grid behind the objects");
                    m3_checkbox(ui, &mut self.show_rulers, "Rulers")
                        .on_hover_text("Show rulers pinned to the canvas edges");
                });
            }
            ToolbarGroup::History => {
                toolbar_group(ui, "HISTORY", |ui| {
                    ui.add_enabled_ui(!self.undo.is_empty(), |ui| {
                        if chrome_button(ui, "Undo")
                            .on_hover_text("Undo  (Ctrl+Z)")
                            .clicked()
                        {
                            self.undo();
                        }
                    });
                    ui.add_enabled_ui(!self.redo.is_empty(), |ui| {
                        if chrome_button(ui, "Redo")
                            .on_hover_text("Redo  (Ctrl+Y)")
                            .clicked()
                        {
                            self.redo();
                        }
                    });
                });
            }
            ToolbarGroup::Print => {
                toolbar_group(ui, "PRINT", |ui| {
                    if chrome_filled_button(ui, "Print", 84.0)
                        .on_hover_text("Print the label…  (Ctrl+P)")
                        .clicked()
                    {
                        self.print.open = true;
                        self.print.status.clear();
                    }
                    if chrome_tonal_button(ui, "Batch…")
                        .on_hover_text("Batch print from a record table")
                        .clicked()
                    {
                        self.batch.open = true;
                    }
                    egui::ComboBox::from_id_salt("protocol-select")
                        .width(96.0)
                        .height(TOKENS.control_height)
                        .selected_text(self.print_protocol.as_str())
                        .show_ui(ui, |ui| {
                            for protocol in ["auto", "tspl", "zpl", "epl", "cpcl", "ipl", "dpl"] {
                                ui.selectable_value(
                                    &mut self.print_protocol,
                                    protocol.to_string(),
                                    protocol,
                                );
                            }
                        });
                    focus_ring_by_id(ui, "protocol-select", TOKENS.radius_xs);
                    let printers = self.printers.clone();
                    egui::ComboBox::from_id_salt("printer-select")
                        .width(190.0)
                        .height(TOKENS.control_height)
                        .selected_text(self.printer.as_deref().unwrap_or("(no printer)"))
                        .show_ui(ui, |ui| {
                            for name in printers {
                                ui.selectable_value(&mut self.printer, Some(name.clone()), name);
                            }
                        });
                    focus_ring_by_id(ui, "printer-select", TOKENS.radius_xs);
                });
            }
        }
    }

    /// Width of one toolbar group, measured in an invisible sizing pass so the
    /// layout decision never depends on a guessed breakpoint.
    fn toolbar_group_width(&mut self, ui: &mut egui::Ui, group: ToolbarGroup) -> f32 {
        let mut probe = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("toolbar-probe")
                .max_rect(egui::Rect::from_min_size(
                    ui.cursor().min,
                    egui::vec2(8192.0, TOKENS.toolbar_row_height),
                ))
                .invisible()
                .sizing_pass(),
        );
        self.draw_toolbar_group(&mut probe, group);
        probe.min_rect().width()
    }

    fn toolbar_widths(&mut self, ui: &mut egui::Ui) -> [f32; 6] {
        let key = ui.available_width().round() as u32;
        if let Some((cached_key, widths)) = self.toolbar_probe
            && cached_key == key
        {
            return widths;
        }
        let widths = [
            self.toolbar_group_width(ui, ToolbarGroup::File),
            self.toolbar_group_width(ui, ToolbarGroup::Tools),
            self.toolbar_group_width(ui, ToolbarGroup::Insert),
            self.toolbar_group_width(ui, ToolbarGroup::Canvas),
            self.toolbar_group_width(ui, ToolbarGroup::History),
            self.toolbar_group_width(ui, ToolbarGroup::Print),
        ];
        self.toolbar_probe = Some((key, widths));
        widths
    }

    /// Docked toolbar: one row when every group fits, otherwise two balanced
    /// rows.
    fn show_toolbar(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing = egui::vec2(TOKENS.item_gap, TOKENS.item_gap);
        // Applied before measuring, so the probe sees the same visuals as the
        // real pass.
        input_visuals(ui);
        let widths = self.toolbar_widths(ui);
        let (layout, fits) = toolbar_layout(ui.available_width(), &widths);
        let height = match layout {
            ToolbarLayout::Single => TOKENS.toolbar_docked_height,
            ToolbarLayout::Double => TOKENS.toolbar_row_height,
        };
        match layout {
            ToolbarLayout::Single => {
                toolbar_row(ui, height, fits, |ui| {
                    for group in [
                        ToolbarGroup::File,
                        ToolbarGroup::Tools,
                        ToolbarGroup::Insert,
                        ToolbarGroup::Canvas,
                        ToolbarGroup::History,
                    ] {
                        self.draw_toolbar_group(ui, group);
                        group_divider(ui);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.draw_toolbar_group(ui, ToolbarGroup::Print);
                    });
                });
            }
            ToolbarLayout::Double => {
                toolbar_row(ui, height, fits, |ui| {
                    let groups = [
                        ToolbarGroup::File,
                        ToolbarGroup::Tools,
                        ToolbarGroup::Insert,
                        ToolbarGroup::History,
                    ];
                    for (index, group) in groups.into_iter().enumerate() {
                        if index > 0 {
                            group_divider(ui);
                        }
                        self.draw_toolbar_group(ui, group);
                    }
                });
                toolbar_row(ui, height, fits, |ui| {
                    self.draw_toolbar_group(ui, ToolbarGroup::Canvas);
                    group_divider(ui);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.draw_toolbar_group(ui, ToolbarGroup::Print);
                    });
                });
            }
        }
    }

    fn effective_doc(&self) -> Document {
        match &self.master {
            Some(master) => self
                .doc
                .merge_master(master)
                .unwrap_or_else(|_| self.doc.clone()),
            None => self.doc.clone(),
        }
    }

    fn set_master_dialog(&mut self) {
        if let Some(path) = FileDialog::new()
            .add_filter("Label JSON", &["json", "lbl"])
            .pick_file()
        {
            match Document::load(&path) {
                Ok(master) => match self.doc.merge_master(&master) {
                    Ok(_) => {
                        self.master = Some(master);
                        self.master_path = Some(path.to_string_lossy().into_owned());
                        self.dirty = true;
                        self.status = format!("Master page {}", path.display());
                    }
                    Err(err) => self.status = format!("Master page rejected: {err}"),
                },
                Err(err) => self.status = format!("Master load failed: {err}"),
            }
        }
    }

    /// Whether the frost texture must stay off this frame. Dragging or
    /// resizing an object changes the canvas picture every frame, so the blur
    /// and its texture upload wait for [`FROST_HOLD`] of quiet and then run
    /// once. A viewport resize moves the page under the overlays and is held
    /// the same way. Dragging a side-panel divider is not covered: it changes
    /// neither the viewport size nor the canvas picture, so the cached frost
    /// is still right.
    fn frost_on_hold(&mut self, ctx: &egui::Context, viewport: egui::Vec2) -> bool {
        let now = std::time::Instant::now();
        // A zero size is the first frame, not a resize.
        let resized = self.frost_viewport != egui::Vec2::ZERO
            && (self.frost_viewport - viewport).length() > 0.5;
        self.frost_viewport = viewport;
        if resized {
            self.frost_resume_at = Some(now + FROST_HOLD);
        }
        if self.dragging || self.resize.is_some() {
            return true;
        }
        match self.frost_resume_at {
            Some(deadline) if now < deadline => {
                // Without this the hold would only end on the next input.
                ctx.request_repaint_after(deadline - now);
                true
            }
            _ => {
                self.frost_resume_at = None;
                false
            }
        }
    }

    fn rebuild(&mut self, ctx: &egui::Context) {
        let doc = self.effective_doc();
        match render_rgba(&doc, 150.0) {
            Ok(rgba) => {
                let size = [rgba.width() as usize, rgba.height() as usize];
                let pixels = rgba.as_raw().clone();
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
                self.texture =
                    Some(ctx.load_texture("label-canvas", image, egui::TextureOptions::LINEAR));
                self.texture_size = egui::vec2(size[0] as f32, size[1] as f32);
                let epoch = self.canvas.as_ref().map_or(1, |canvas| canvas.epoch + 1);
                self.canvas = Some(CanvasData {
                    width: size[0],
                    height: size[1],
                    pixels,
                    epoch,
                });
                self.error = None;
            }
            Err(err) => {
                self.error = Some(err.to_string());
                self.texture = None;
                self.canvas = None;
            }
        }
        self.dirty = false;
    }

    /// Type name shown for an object in the layer list.
    fn element_kind(element: &Element) -> &'static str {
        match element {
            Element::Text(_) => "Text",
            Element::Shape(_) => "Shape",
            Element::Line(_) => "Line",
            Element::Barcode(_) => "Barcode",
            Element::Qr(_) => "QR",
            Element::Image(_) => "Image",
            Element::Path(_) => "Path",
            Element::Table(_) => "Table",
        }
    }

    fn hit_test(doc: &Document, x: f64, y: f64) -> Option<usize> {
        for (index, element) in doc.elements.iter().enumerate().rev() {
            let base = element.base();
            if base.hidden || base.locked {
                continue;
            }
            if x >= base.x && x <= base.x + base.w && y >= base.y && y <= base.y + base.h {
                return Some(index);
            }
        }
        None
    }

    fn group_members(doc: &Document, index: usize) -> Vec<usize> {
        let Some(element) = doc.elements.get(index) else {
            return Vec::new();
        };
        let group = &element.base().group;
        if group.is_empty() {
            return vec![index];
        }
        doc.elements
            .iter()
            .enumerate()
            .filter(|(_, element)| element.base().group == *group)
            .map(|(index, _)| index)
            .collect()
    }

    fn normalize_selection(&mut self) {
        self.selected.sort_unstable();
        self.selected.dedup();
    }

    fn select_only(&mut self, index: usize) {
        if index >= self.doc.elements.len() {
            return;
        }
        if self.doc.elements[index].base().locked {
            self.status = "Object is locked".to_string();
            return;
        }
        self.selected = Self::group_members(&self.doc, index);
    }

    fn toggle_select(&mut self, index: usize) {
        let members = Self::group_members(&self.doc, index);
        if members.is_empty() {
            return;
        }
        if members.iter().all(|member| self.selected.contains(member)) {
            self.selected.retain(|selected| !members.contains(selected));
        } else {
            for member in members {
                if !self.selected.contains(&member) {
                    self.selected.push(member);
                }
            }
        }
        self.normalize_selection();
    }

    fn select_all(&mut self) {
        self.selected = (0..self.doc.elements.len())
            .filter(|index| !self.doc.elements[*index].base().locked)
            .collect();
    }

    fn selection_bounds(doc: &Document, indexes: &[usize]) -> Option<(f64, f64, f64, f64)> {
        let mut bounds: Option<(f64, f64, f64, f64)> = None;
        for &index in indexes {
            let Some(element) = doc.elements.get(index) else {
                continue;
            };
            let base = element.base();
            let (x0, y0, x1, y1) = (base.x, base.y, base.x + base.w, base.y + base.h);
            bounds = Some(match bounds {
                Some((ax0, ay0, ax1, ay1)) => (ax0.min(x0), ay0.min(y0), ax1.max(x1), ay1.max(y1)),
                None => (x0, y0, x1, y1),
            });
        }
        bounds
    }

    fn movable_selection(&self) -> Vec<usize> {
        self.selected
            .iter()
            .copied()
            .filter(|&index| {
                self.doc
                    .elements
                    .get(index)
                    .is_some_and(|element| !element.base().locked)
            })
            .collect()
    }

    fn snap_delta(doc: &Document, moving: &[usize], dx: f64, dy: f64, grid: f64) -> (f64, f64) {
        let Some((x0, y0, x1, y1)) = Self::selection_bounds(doc, moving) else {
            return (dx, dy);
        };
        let (bx, by, bw, bh) = (x0 + dx, y0 + dy, x1 - x0, y1 - y0);
        let threshold = 1.0;
        let anchors_x = [0.0, bw / 2.0, bw];
        let anchors_y = [0.0, bh / 2.0, bh];
        let mut offsets_x = Vec::new();
        let mut offsets_y = Vec::new();
        for line in [0.0, doc.page.w / 2.0, doc.page.w] {
            for anchor in anchors_x {
                offsets_x.push(line - (bx + anchor));
            }
        }
        for line in [0.0, doc.page.h / 2.0, doc.page.h] {
            for anchor in anchors_y {
                offsets_y.push(line - (by + anchor));
            }
        }
        for (index, element) in doc.elements.iter().enumerate() {
            if moving.contains(&index) {
                continue;
            }
            let base = element.base();
            for line in [base.x, base.x + base.w / 2.0, base.x + base.w] {
                for anchor in anchors_x {
                    offsets_x.push(line - (bx + anchor));
                }
            }
            for line in [base.y, base.y + base.h / 2.0, base.y + base.h] {
                for anchor in anchors_y {
                    offsets_y.push(line - (by + anchor));
                }
            }
        }
        if grid > 0.0 {
            for line in [bx, bx + bw / 2.0, bx + bw] {
                offsets_x.push((line / grid).round() * grid - line);
            }
            for line in [by, by + bh / 2.0, by + bh] {
                offsets_y.push((line / grid).round() * grid - line);
            }
        }
        let best = |offsets: Vec<f64>| {
            offsets
                .into_iter()
                .filter(|offset| offset.abs() <= threshold)
                .min_by(|a, b| a.abs().total_cmp(&b.abs()))
                .unwrap_or(0.0)
        };
        (dx + best(offsets_x), dy + best(offsets_y))
    }

    fn arrange_ui(&mut self, ui: &mut egui::Ui) {
        section_header(
            ui,
            TOKENS.surface_container_high,
            Icon::Objects,
            "Arrange",
            HeaderSlot::count(self.selected.len()),
        );
        ui.horizontal(|ui| {
            if panel_tonal_button(ui, "Group")
                .on_hover_text("Group the selected objects  (Ctrl+G)")
                .clicked()
            {
                self.group_selection();
            }
            if panel_tonal_button(ui, "Ungroup")
                .on_hover_text("Ungroup the selected objects  (Ctrl+Shift+G)")
                .clicked()
            {
                self.ungroup_selection();
            }
        });
        prop_block(ui, "Align", |ui| {
            for (icon, hint, mode) in [
                (Icon::AlignLeft, "Align left", AlignMode::Left),
                (
                    Icon::AlignCenterH,
                    "Align horizontal center",
                    AlignMode::CenterH,
                ),
                (Icon::AlignRight, "Align right", AlignMode::Right),
                (Icon::AlignTop, "Align top", AlignMode::Top),
                (
                    Icon::AlignMiddleV,
                    "Align vertical middle",
                    AlignMode::MiddleV,
                ),
                (Icon::AlignBottom, "Align bottom", AlignMode::Bottom),
            ] {
                if m3_icon_chip(ui, icon, false, hint).clicked() {
                    self.align_selection(mode);
                }
            }
        });
        prop_block(ui, "Distribute", |ui| {
            if m3_icon_chip(ui, Icon::DistributeH, false, "Equal horizontal spacing").clicked() {
                self.distribute_selection(true);
            }
            if m3_icon_chip(ui, Icon::DistributeV, false, "Equal vertical spacing").clicked() {
                self.distribute_selection(false);
            }
        });
        prop_block(ui, "Order", |ui| {
            for (label, hint, order) in [
                ("Front", "Bring to front", Order::Front),
                ("Back", "Send to back", Order::Back),
                ("Up", "Bring forward", Order::Up),
                ("Down", "Send backward", Order::Down),
            ] {
                if m3_chip(ui, label, false).on_hover_text(hint).clicked() {
                    self.reorder_selection(order);
                }
            }
        });
        prop_block(ui, "Flip", |ui| {
            if m3_icon_chip(ui, Icon::FlipH, false, "Flip horizontally").clicked() {
                self.flip_selection(true);
            }
            if m3_icon_chip(ui, Icon::FlipV, false, "Flip vertically").clicked() {
                self.flip_selection(false);
            }
        });
    }

    fn align_selection(&mut self, mode: AlignMode) {
        let Some((x0, y0, x1, y1)) = Self::selection_bounds(&self.doc, &self.selected) else {
            return;
        };
        let moving = self.movable_selection();
        for index in moving {
            let base = self.doc.elements[index].base_mut();
            let (w, h) = (base.w, base.h);
            match mode {
                AlignMode::Left => base.x = x0,
                AlignMode::CenterH => base.x = (x0 + x1 - w) / 2.0,
                AlignMode::Right => base.x = x1 - w,
                AlignMode::Top => base.y = y0,
                AlignMode::MiddleV => base.y = (y0 + y1 - h) / 2.0,
                AlignMode::Bottom => base.y = y1 - h,
            }
        }
        self.dirty = true;
        self.status = format!("Aligned {} object(s)", self.selected.len());
    }

    fn distribute_selection(&mut self, horizontal: bool) {
        let moving = self.movable_selection();
        if moving.len() < 3 {
            self.status = "Distribute needs at least 3 unlocked objects".to_string();
            return;
        }
        let mut centers: Vec<(usize, f64)> = moving
            .iter()
            .map(|&index| {
                let base = self.doc.elements[index].base();
                (
                    index,
                    if horizontal {
                        base.x + base.w / 2.0
                    } else {
                        base.y + base.h / 2.0
                    },
                )
            })
            .collect();
        centers.sort_by(|a, b| a.1.total_cmp(&b.1));
        let first = centers.first().map(|value| value.1).unwrap_or(0.0);
        let last = centers.last().map(|value| value.1).unwrap_or(0.0);
        let step = (last - first) / (centers.len() - 1) as f64;
        for (position, (index, _)) in centers.iter().enumerate() {
            let center = first + step * position as f64;
            let base = self.doc.elements[*index].base_mut();
            if horizontal {
                base.x = center - base.w / 2.0;
            } else {
                base.y = center - base.h / 2.0;
            }
        }
        self.dirty = true;
        self.status = if horizontal {
            "Distributed horizontally"
        } else {
            "Distributed vertically"
        }
        .to_string();
    }

    fn group_selection(&mut self) {
        if self.selected.len() < 2 {
            self.status = "Select at least 2 objects to group".to_string();
            return;
        }
        let id = format!("grp-{}", self.next_group);
        self.next_group += 1;
        for index in self.selected.clone() {
            if let Some(element) = self.doc.elements.get_mut(index) {
                element.base_mut().group = id.clone();
            }
        }
        self.dirty = true;
        self.status = format!("Grouped {} object(s) as {id}", self.selected.len());
    }

    fn ungroup_selection(&mut self) {
        let mut changed = 0;
        for index in self.selected.clone() {
            if let Some(element) = self.doc.elements.get_mut(index)
                && !element.base().group.is_empty()
            {
                element.base_mut().group.clear();
                changed += 1;
            }
        }
        self.dirty = changed > 0;
        self.status = format!("Ungrouped {changed} object(s)");
    }

    fn reorder_selection(&mut self, order: Order) {
        if self.selected.is_empty() {
            return;
        }
        let flags: Vec<bool> = (0..self.doc.elements.len())
            .map(|index| self.selected.contains(&index))
            .collect();
        let mut items: Vec<(Element, bool)> = std::mem::take(&mut self.doc.elements)
            .into_iter()
            .zip(flags)
            .collect();
        match order {
            Order::Front => items.sort_by_key(|(_, selected)| !*selected),
            Order::Back => items.sort_by_key(|(_, selected)| *selected),
            Order::Up => {
                for index in (1..items.len()).rev() {
                    if items[index].1 && !items[index - 1].1 {
                        items.swap(index - 1, index);
                    }
                }
            }
            Order::Down => {
                for index in 0..items.len().saturating_sub(1) {
                    if items[index].1 && !items[index + 1].1 {
                        items.swap(index, index + 1);
                    }
                }
            }
        }
        self.selected = items
            .iter()
            .enumerate()
            .filter(|(_, (_, selected))| *selected)
            .map(|(index, _)| index)
            .collect();
        self.doc.elements = items.into_iter().map(|(element, _)| element).collect();
        self.dirty = true;
        self.status = "Reordered objects".to_string();
    }

    fn delete_selection(&mut self) {
        if self.selected.is_empty() {
            return;
        }
        let mut indexes = self.selected.clone();
        indexes.sort_unstable();
        indexes.dedup();
        let count = indexes.len();
        for index in indexes.into_iter().rev() {
            if index < self.doc.elements.len() {
                self.doc.elements.remove(index);
            }
        }
        self.status = format!("Deleted {count} element(s)");
        self.selected.clear();
        self.dirty = true;
    }

    fn nudge_selection(&mut self, dx: f64, dy: f64) {
        let moving = self.movable_selection();
        if moving.is_empty() {
            return;
        }
        for index in moving {
            let base = self.doc.elements[index].base_mut();
            base.x += dx;
            base.y += dy;
        }
        self.dirty = true;
    }

    fn handle_at(bounds: (f64, f64, f64, f64), x: f64, y: f64, tolerance: f64) -> Option<Handle> {
        let (x0, y0, x1, y1) = bounds;
        let near_left = (x - x0).abs() <= tolerance;
        let near_right = (x - x1).abs() <= tolerance;
        let near_top = (y - y0).abs() <= tolerance;
        let near_bottom = (y - y1).abs() <= tolerance;
        let within_x = x >= x0 - tolerance && x <= x1 + tolerance;
        let within_y = y >= y0 - tolerance && y <= y1 + tolerance;
        if !within_x || !within_y {
            return None;
        }
        if near_left && near_top {
            Some(Handle::NorthWest)
        } else if near_right && near_top {
            Some(Handle::NorthEast)
        } else if near_right && near_bottom {
            Some(Handle::SouthEast)
        } else if near_left && near_bottom {
            Some(Handle::SouthWest)
        } else if near_top && within_x {
            Some(Handle::North)
        } else if near_bottom && within_x {
            Some(Handle::South)
        } else if near_left && within_y {
            Some(Handle::West)
        } else if near_right && within_y {
            Some(Handle::East)
        } else {
            None
        }
    }

    fn resizable_bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let moving = self.movable_selection();
        if moving.is_empty() {
            None
        } else {
            Self::selection_bounds(&self.doc, &moving)
        }
    }

    fn apply_resize(
        &mut self,
        handle: Handle,
        bounds: (f64, f64, f64, f64),
        origins: &[(usize, f64, f64, f64, f64)],
        mx: f64,
        my: f64,
    ) {
        const MIN_SIZE: f64 = 1.0;
        let (ox0, oy0, ox1, oy1) = bounds;
        let (mut nx0, mut ny0, mut nx1, mut ny1) = bounds;
        match handle {
            Handle::NorthWest => {
                nx0 = mx.clamp(0.0, ox1 - MIN_SIZE);
                ny0 = my.clamp(0.0, oy1 - MIN_SIZE);
            }
            Handle::North => {
                ny0 = my.clamp(0.0, oy1 - MIN_SIZE);
            }
            Handle::NorthEast => {
                nx1 = mx.clamp(ox0 + MIN_SIZE, self.doc.page.w);
                ny0 = my.clamp(0.0, oy1 - MIN_SIZE);
            }
            Handle::East => {
                nx1 = mx.clamp(ox0 + MIN_SIZE, self.doc.page.w);
            }
            Handle::SouthEast => {
                nx1 = mx.clamp(ox0 + MIN_SIZE, self.doc.page.w);
                ny1 = my.clamp(oy0 + MIN_SIZE, self.doc.page.h);
            }
            Handle::South => {
                ny1 = my.clamp(oy0 + MIN_SIZE, self.doc.page.h);
            }
            Handle::SouthWest => {
                nx0 = mx.clamp(0.0, ox1 - MIN_SIZE);
                ny1 = my.clamp(oy0 + MIN_SIZE, self.doc.page.h);
            }
            Handle::West => {
                nx0 = mx.clamp(0.0, ox1 - MIN_SIZE);
            }
        }
        if nx1 - nx0 < MIN_SIZE || ny1 - ny0 < MIN_SIZE {
            return;
        }
        let sx = (nx1 - nx0) / (ox1 - ox0).max(0.01);
        let sy = (ny1 - ny0) / (oy1 - oy0).max(0.01);
        for &(index, x, y, w, h) in origins {
            if let Some(element) = self.doc.elements.get_mut(index) {
                let base = element.base_mut();
                base.x = nx0 + (x - ox0) * sx;
                base.y = ny0 + (y - oy0) * sy;
                base.w = (w * sx).max(0.1);
                base.h = (h * sy).max(0.1);
            }
        }
        self.dirty = true;
        self.status = "Resized".to_string();
    }

    fn flip_selection(&mut self, horizontal: bool) {
        let moving = self.movable_selection();
        if moving.is_empty() {
            return;
        }
        for index in moving {
            let base = self.doc.elements[index].base_mut();
            if horizontal {
                base.flip_h = !base.flip_h;
            } else {
                base.flip_v = !base.flip_v;
            }
        }
        self.dirty = true;
        self.status = if horizontal {
            "Flipped horizontally"
        } else {
            "Flipped vertically"
        }
        .to_string();
    }

    fn default_base(&self, w: f64, h: f64) -> ElementBase {
        ElementBase {
            id: format!("el-{}", self.doc.elements.len() + 1),
            group: String::new(),
            x: 10.0,
            y: 10.0 + (self.doc.elements.len() as f64 % 6.0) * 4.0,
            w,
            h,
            rot: 0.0,
            flip_h: false,
            flip_v: false,
            hidden: false,
            locked: false,
        }
    }

    fn add_element(&mut self, tool: Tool) {
        let element = match tool {
            Tool::Text => Element::Text(TextElement {
                base: self.default_base(50.0, 10.0),
                html: "新建文本".to_string(),
                font: "Microsoft YaHei".to_string(),
                size: 12.0,
                color: "#000000".to_string(),
                bold: false,
                italic: false,
                underline: false,
                align: "left".to_string(),
                dir: "auto".to_string(),
                valign: "top".to_string(),
                line_height: 0.0,
                letter_spacing: 0.0,
                pad: [0.5, 0.5, 0.5, 0.5],
                wrap: true,
                fit: false,
                fill: None,
                stroke: None,
                stroke_w: 0.0,
                radius: 0.0,
            }),
            Tool::Barcode => Element::Barcode(BarcodeElement {
                base: self.default_base(50.0, 18.0),
                format: "CODE128".to_string(),
                value: "123456789".to_string(),
                show_text: true,
                text_size: 8.0,
                font: "Arial".to_string(),
                color: "#000000".to_string(),
            }),
            Tool::Qr => Element::Qr(QrElement {
                base: self.default_base(20.0, 20.0),
                value: "https://example.com".to_string(),
                ecc: "M".to_string(),
                color: "#000000".to_string(),
            }),
            Tool::Shape => Element::Shape(ShapeElement {
                base: self.default_base(30.0, 18.0),
                shape: "rect".to_string(),
                fill: None,
                stroke: Some("#000000".to_string()),
                stroke_w: 0.4,
                radius: 0.0,
                dash: None,
            }),
            Tool::Table => Element::Table(TableElement {
                base: self.default_base(70.0, 35.0),
                columns: vec![
                    TableColumn {
                        title: "Item".to_string(),
                        width: 30.0,
                        field: String::new(),
                    },
                    TableColumn {
                        title: "Qty".to_string(),
                        width: 15.0,
                        field: String::new(),
                    },
                    TableColumn {
                        title: "Price".to_string(),
                        width: 25.0,
                        field: String::new(),
                    },
                ],
                rows: vec![
                    vec![
                        "Product A".to_string(),
                        "2".to_string(),
                        "12.50".to_string(),
                    ],
                    vec!["Product B".to_string(), "1".to_string(), "8.00".to_string()],
                ],
                font: "Microsoft YaHei".to_string(),
                size: 9.0,
                color: "#000000".to_string(),
                header: true,
                header_bold: true,
                header_fill: Some("#EEF2F7".to_string()),
                grid: Some("#8A939E".to_string()),
                row_height: 0.0,
                pad: 0.8,
            }),
            Tool::Select => return,
        };
        self.doc.elements.push(element);
        self.selected = vec![self.doc.elements.len() - 1];
        self.dirty = true;
        self.status = "Element added".to_string();
    }

    fn save(&mut self) {
        match self.doc.save(&self.path) {
            Ok(()) => self.status = format!("Saved {}", self.path),
            Err(err) => self.status = format!("Save failed: {err}"),
        }
    }

    fn import_btw(&mut self, objects: bool) {
        let Some(path) = FileDialog::new()
            .add_filter("BarTender label", &["btw"])
            .pick_file()
        else {
            return;
        };
        match BtwFile::open(&path).and_then(|btw| {
            let name = path
                .file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or("Imported BTW");
            if objects {
                btw.to_document_objects(name, None, 203.0)
            } else {
                btw.to_document_preferred(name, None, 203.0)
            }
        }) {
            Ok(doc) => {
                self.doc = doc;
                let mut target = path.clone();
                target.set_extension("json");
                self.path = target.to_string_lossy().into_owned();
                self.selected.clear();
                self.marquee = None;
                self.resize = None;
                self.master = None;
                self.master_path = None;
                self.dirty = true;
                self.status = if objects {
                    format!(
                        "Imported {} editable object(s) from {}; Save As to keep it",
                        self.doc.elements.len(),
                        path.display()
                    )
                } else {
                    format!(
                        "Imported flat preview from {}; Save As to keep it",
                        path.display()
                    )
                };
            }
            Err(err) => self.status = format!("BTW import failed: {err}"),
        }
    }

    fn open_file(&mut self) {
        if let Some(path) = FileDialog::new()
            .add_filter("Label JSON", &["json", "lbl"])
            .pick_file()
        {
            match Document::load(&path) {
                Ok(doc) => {
                    self.doc = doc;
                    self.path = path.to_string_lossy().into_owned();
                    self.selected.clear();
                    self.marquee = None;
                    self.resize = None;
                    self.master = None;
                    self.master_path = None;
                    self.dirty = true;
                    self.status = format!("Opened {}", path.display());
                }
                Err(err) => self.status = format!("Open failed: {err}"),
            }
        }
    }

    fn save_as(&mut self) {
        let name = std::path::Path::new(&self.path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("label.json")
            .to_string();
        if let Some(path) = FileDialog::new()
            .add_filter("Label JSON", &["json", "lbl"])
            .set_file_name(&name)
            .save_file()
        {
            match self.doc.save(&path) {
                Ok(()) => {
                    self.path = path.to_string_lossy().into_owned();
                    self.status = format!("Saved {}", path.display());
                }
                Err(err) => self.status = format!("Save failed: {err}"),
            }
        }
    }

    fn autosave(&mut self) {
        if self.last_autosave.elapsed() < std::time::Duration::from_secs(2) {
            return;
        }
        if std::fs::create_dir_all("out").is_ok() && self.doc.save("out/autosave.json").is_ok() {
            self.last_autosave = std::time::Instant::now();
        }
    }

    fn recover_autosave(&mut self) {
        match Document::load("out/autosave.json") {
            Ok(doc) => {
                self.doc = doc;
                self.selected.clear();
                self.marquee = None;
                self.resize = None;
                self.dirty = true;
                self.status = "Recovered out/autosave.json".to_string();
            }
            Err(err) => self.status = format!("Autosave load failed: {err}"),
        }
    }

    fn refresh_library(&mut self) {
        self.library = self
            .store
            .as_ref()
            .and_then(|store| store.list_labels().ok())
            .unwrap_or_default();
    }

    fn refresh_templates(&mut self) {
        self.templates = self
            .template_store
            .as_ref()
            .and_then(|store| store.list_labels().ok())
            .unwrap_or_default();
    }

    fn refresh_components(&mut self) {
        self.components = self
            .component_store
            .as_ref()
            .and_then(|store| store.list_components().ok())
            .unwrap_or_default();
    }

    fn load_products_csv(&mut self) {
        if let Some(path) = FileDialog::new()
            .add_filter("Product CSV", &["csv"])
            .pick_file()
        {
            match read_product_csv(&path) {
                Some((headers, rows)) => {
                    let count = rows.len();
                    self.product_headers = headers;
                    self.products = rows;
                    self.status = format!("Loaded {count} product(s) from {}", path.display());
                }
                None => self.status = format!("Product load failed: {}", path.display()),
            }
        }
    }

    fn product_display(&self, index: usize) -> String {
        let Some(row) = self.products.get(index) else {
            return String::new();
        };
        let preferred = ["NAME", "PRODUCT", "MODEL", "TITLE"];
        let column = self
            .product_headers
            .iter()
            .position(|header| {
                preferred
                    .iter()
                    .any(|name| header.eq_ignore_ascii_case(name))
            })
            .unwrap_or(0);
        let value = self
            .product_headers
            .get(column)
            .and_then(|header| row.get(header))
            .cloned()
            .unwrap_or_default();
        if value.is_empty() {
            format!("Row {}", index + 1)
        } else {
            value
        }
    }

    /// Second field of a product record, shown as the row caption.
    fn product_caption(&self, index: usize) -> String {
        let Some(row) = self.products.get(index) else {
            return String::new();
        };
        let primary = self.product_display(index);
        self.product_headers
            .iter()
            .filter_map(|header| row.get(header))
            .map(|value| value.trim())
            .find(|value| !value.is_empty() && *value != primary)
            .unwrap_or_default()
            .to_string()
    }

    fn apply_product(&mut self, index: usize) {
        let Some(row) = self.products.get(index).cloned() else {
            return;
        };
        let name = self.product_display(index);
        for (key, value) in row {
            if key.is_empty() {
                continue;
            }
            match self
                .doc
                .variables
                .iter_mut()
                .find(|variable| variable.name == key)
            {
                Some(variable) => variable.value = value,
                None => self.doc.variables.push(Variable { name: key, value }),
            }
        }
        self.dirty = true;
        self.status = format!("Applied product {name}");
    }

    fn save_template(&mut self) {
        let Some(store) = &self.template_store else {
            self.status = "Template store unavailable".to_string();
            return;
        };
        let name = format!("{} 模板", self.doc.name);
        match store.save_label(&self.doc, Some(&name)) {
            Ok(entry) => {
                self.status = format!("Saved template {}", entry.name);
                self.refresh_templates();
            }
            Err(err) => self.status = format!("Template save failed: {err}"),
        }
    }

    fn insert_template(&mut self, index: usize) {
        let Some(entry) = self.templates.get(index).cloned() else {
            return;
        };
        let template = match Document::load(&entry.path) {
            Ok(doc) => doc,
            Err(err) => {
                self.status = format!("Template load failed: {err}");
                return;
            }
        };
        let first = self.doc.elements.len();
        let added = template.elements.len();
        for element in template.elements {
            self.doc.elements.push(element);
        }
        if added > 1 {
            let id = format!("grp-{}", self.next_group);
            self.next_group += 1;
            for index in first..self.doc.elements.len() {
                self.doc.elements[index].base_mut().group = id.clone();
            }
        }
        for variable in template.variables {
            if !self
                .doc
                .variables
                .iter()
                .any(|existing| existing.name == variable.name)
            {
                self.doc.variables.push(variable);
            }
        }
        self.selected = (first..self.doc.elements.len()).collect();
        self.dirty = true;
        self.status = format!("Inserted template {} ({added} objects)", entry.name);
    }

    fn save_component(&mut self) {
        if self.selected.is_empty() {
            self.status = "Select one or more objects to save as a component".to_string();
            return;
        }
        let elements: Vec<Element> = self
            .selected
            .iter()
            .filter_map(|index| self.doc.elements.get(*index).cloned())
            .collect();
        let Some(store) = self.component_store.as_ref() else {
            self.status = "Component store unavailable".to_string();
            return;
        };
        let name = format!("Component {}", self.components.len() + 1);
        match store.save_component(&name, &elements) {
            Ok(entry) => {
                self.refresh_components();
                self.status = format!(
                    "Saved component {} ({} objects)",
                    entry.name, entry.elements
                );
            }
            Err(err) => self.status = format!("Component save failed: {err}"),
        }
    }

    fn insert_component(&mut self, index: usize) {
        let Some(entry) = self.components.get(index).cloned() else {
            return;
        };
        let Some(store) = self.component_store.as_ref() else {
            self.status = "Component store unavailable".to_string();
            return;
        };
        let elements = match store.load_component(&entry.uid) {
            Ok(elements) => elements,
            Err(err) => {
                self.status = format!("Component load failed: {err}");
                return;
            }
        };
        let min_x = elements
            .iter()
            .map(|element| element.base().x)
            .fold(f64::INFINITY, f64::min);
        let min_y = elements
            .iter()
            .map(|element| element.base().y)
            .fold(f64::INFINITY, f64::min);
        let first = self.doc.elements.len();
        let added = elements.len();
        for mut element in elements {
            let base = element.base_mut();
            base.x += 5.0 - min_x;
            base.y += 5.0 - min_y;
            base.group.clear();
            self.doc.elements.push(element);
        }
        if added > 1 {
            let id = format!("grp-{}", self.next_group);
            self.next_group += 1;
            for index in first..self.doc.elements.len() {
                self.doc.elements[index].base_mut().group = id.clone();
            }
        }
        self.selected = (first..self.doc.elements.len()).collect();
        self.dirty = true;
        self.status = format!("Inserted component {} ({added} objects)", entry.name);
    }

    fn save_to_library(&mut self) {
        let Some(store) = &self.store else {
            self.status = "Library unavailable".to_string();
            return;
        };
        match store.save_label(&self.doc, None) {
            Ok(entry) => {
                self.status = format!("Saved {} to library", entry.name);
                self.refresh_library();
            }
            Err(err) => self.status = format!("Library save failed: {err}"),
        }
    }

    fn load_from_library(&mut self, index: usize) {
        let Some(entry) = self.library.get(index).cloned() else {
            return;
        };
        match Document::load(&entry.path) {
            Ok(doc) => {
                self.doc = doc;
                self.path = entry.path;
                self.selected.clear();
                self.marquee = None;
                self.resize = None;
                self.master = None;
                self.master_path = None;
                self.dirty = true;
                self.status = format!("Loaded {} from library", entry.name);
            }
            Err(err) => self.status = format!("Library load failed: {err}"),
        }
    }

    /// Writes the label in `format` at `dpi`, asking for the target path.
    fn export_format(&mut self, format: ExportFormat, dpi: f32) {
        let (filter, extensions) = format.filter();
        let Some(path) = FileDialog::new()
            .add_filter(filter, extensions)
            .set_file_name(format!("label.{}", format.extension()))
            .save_file()
        else {
            return;
        };
        let dpi = dpi as f64;
        let doc = self.effective_doc();
        let written = match format {
            ExportFormat::Png => render_png(&doc, dpi, &path).map_err(|err| err.to_string()),
            ExportFormat::Pdf => render_pdf(&doc, dpi, &path).map_err(|err| err.to_string()),
            _ => {
                let job = match format {
                    ExportFormat::Zpl => render_zpl(&doc, dpi, 1),
                    ExportFormat::Epl => render_epl(&doc, dpi, 2.0, 4.0, 8, 1),
                    ExportFormat::Cpcl => render_cpcl(&doc, dpi, 1),
                    ExportFormat::Ipl => render_ipl(&doc, dpi, 1),
                    _ => render_dpl(&doc, dpi, 4.0, 8, 1),
                };
                job.map_err(|err| err.to_string())
                    .and_then(|bytes| std::fs::write(&path, bytes).map_err(|err| err.to_string()))
            }
        };
        self.status = match written {
            Ok(()) => format!("Exported {}", path.display()),
            Err(err) => format!("{} export failed: {err}", format.name()),
        };
    }

    /// Sends `copies` copies of the label to the selected printer. Returns the
    /// status line on success and the reason on failure.
    fn print_label(&mut self, copies: u32) -> Result<String, String> {
        let Some(printer) = self.printer.clone().or_else(default_printer) else {
            return Err("No printer selected".to_string());
        };
        let protocol = detect_protocol(&self.print_protocol, &printer);
        let doc = self.effective_doc();
        match render_batch_protocol(&doc, protocol, copies.max(1)) {
            Ok(bytes) => match send_raw(&printer, &bytes, &doc.name) {
                Ok(n) => Ok(format!(
                    "Sent {n} bytes {} to {printer}",
                    protocol.to_ascii_uppercase()
                )),
                Err(err) => Err(format!("Print failed: {err}")),
            },
            Err(err) => Err(format!("Label job render failed: {err}")),
        }
    }

    fn show_batch_window(&mut self, ctx: &egui::Context, opacity: f32) {
        if !self.batch.open {
            return;
        }
        let printers = self.printers.clone();
        let mut printer_sel = self.printer.clone();
        let mut open = self.batch.open;
        let mut choose_clicked = false;
        let mut use_products_clicked = false;
        let mut select_all = false;
        let mut clear = false;
        let mut preview_clicked = false;
        let mut print_clicked = false;

        let batch = &mut self.batch;
        // Keep the whole dialog inside the screen: the body scrolls and the
        // action row stays pinned, so the buttons are always reachable.
        let max_height = (ctx.viewport_rect().height() - 96.0).max(420.0);
        let selected_rows = batch.selected.iter().filter(|selected| **selected).count();
        let row_count = batch.rows.len();
        egui::Window::new("batch-print")
            .title_bar(false)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(680.0)
            // The surface itself stays at 560x420: the window also owns the
            // 14px the level 3 shadow reaches out to.
            .min_size([574.0, 434.0])
            .max_size([900.0, max_height])


            .frame(dialog_frame(opacity))
            .show(ctx, |ui| {
            paint_dialog_glass(ui);
            ui.spacing_mut().item_spacing = egui::vec2(TOKENS.group_gap, TOKENS.group_gap);
            input_visuals(ui);
            if dialog_header(
                ui,
                Icon::Printer,
                "Batch print",
                Some("One label per record, printed in table order."),
            ) {
                open = false;
            }
            egui::ScrollArea::vertical()
                .id_salt("batch-body")
                .max_height((max_height - 200.0).max(200.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    prop_title(ui, "Source");
                    ui.label(
                        egui::RichText::new(batch.path.as_deref().unwrap_or("(no file loaded)"))
                            .size(TOKENS.body_medium)
                            .color(if batch.path.is_some() {
                                TOKENS.on_surface
                            } else {
                                TOKENS.on_surface_variant
                            }),
                    );
                    ui.horizontal(|ui| {
                        if dialog_tonal_button(ui, "Choose CSV/XLSX…").clicked() {
                            choose_clicked = true;
                        }
                        if dialog_tonal_button(ui, "Use loaded products").clicked() {
                            use_products_clicked = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if dialog_button(ui, "Clear").clicked() {
                                clear = true;
                            }
                            if dialog_button(ui, "Select all").clicked() {
                                select_all = true;
                            }
                        });
                    });
                    ui.add_space(TOKENS.group_gap);
                    prop_title(
                        ui,
                        &format!("Records · {selected_rows} of {row_count} selected"),
                    );
                    if batch.rows.is_empty() {
                        empty_state(
                            ui,
                            Icon::Products,
                            "No records loaded",
                            "Choose a CSV or XLSX file, or reuse the products loaded in the Products panel.",
                            None,
                        );
                    } else {
                    egui::ScrollArea::vertical()
                        .id_salt("batch-rows")
                        .max_height(240.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            egui::Grid::new("batch-grid")
                                .spacing([TOKENS.group_gap, TOKENS.group_gap])
                                .show(ui, |ui| {
                                    ui.label("");
                                    for header in &batch.headers {
                                        ui.label(
                                            egui::RichText::new(header)
                                                .size(TOKENS.body_small)
                                                .strong()
                                                .color(TOKENS.on_surface_variant),
                                        );
                                    }
                                    ui.end_row();
                                    for (index, row) in batch.rows.iter().enumerate() {
                                        let mut checked =
                                            batch.selected.get(index).copied().unwrap_or(false);
                                        if m3_checkbox(ui, &mut checked, "").changed()
                                            && let Some(slot) = batch.selected.get_mut(index)
                                        {
                                            *slot = checked;
                                        }
                                        ui.label(
                                            egui::RichText::new(batch_row_label(
                                                &batch.headers,
                                                row,
                                                index,
                                            ))
                                            .size(TOKENS.body_medium),
                                        );
                                        for header in &batch.headers {
                                            ui.label(
                                                egui::RichText::new(
                                                    row.get(header)
                                                        .map(String::as_str)
                                                        .unwrap_or(""),
                                                )
                                                .size(TOKENS.body_medium),
                                            );
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                    }
                    ui.add_space(TOKENS.group_gap);
                    prop_title(ui, "Output");
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Copies")
                                .size(TOKENS.prop_label)
                                .color(TOKENS.on_surface_variant),
                        );
                        let copies = ui.add(
                            egui::DragValue::new(&mut batch.copies)
                                .range(1..=999)
                                .min_size(egui::vec2(96.0, TOKENS.input_height)),
                        );
                        focus_ring(ui, &copies, TOKENS.radius_xs);
                        ui.add_space(TOKENS.group_gap);
                        ui.label(
                            egui::RichText::new("Protocol")
                                .size(TOKENS.prop_label)
                                .color(TOKENS.on_surface_variant),
                        );
                        egui::ComboBox::from_id_salt("batch-protocol")
                            .width(96.0)
                            .height(TOKENS.input_height)
                            .selected_text(batch.protocol.as_str())
                            .show_ui(ui, |ui| {
                                for protocol in ["auto", "tspl", "zpl", "epl", "cpcl", "ipl", "dpl"]
                                {
                                    ui.selectable_value(
                                        &mut batch.protocol,
                                        protocol.to_string(),
                                        protocol,
                                    );
                                }
                            });
                        focus_ring_by_id(ui, "batch-protocol", TOKENS.radius_xs);
                        ui.add_space(TOKENS.group_gap);
                        ui.label(
                            egui::RichText::new("Printer")
                                .size(TOKENS.prop_label)
                                .color(TOKENS.on_surface_variant),
                        );
                        egui::ComboBox::from_id_salt("batch-printer")
                            .width(190.0)
                            .height(TOKENS.input_height)
                            .selected_text(printer_sel.as_deref().unwrap_or("(no printer)"))
                            .show_ui(ui, |ui| {
                                for name in &printers {
                                    ui.selectable_value(&mut printer_sel, Some(name.clone()), name);
                                }
                            });
                        focus_ring_by_id(ui, "batch-printer", TOKENS.radius_xs);
                    });
                    if let Some(texture) = &batch.preview {
                        ui.add_space(TOKENS.group_gap);
                        prop_title(ui, "Preview");
                        // The preview is capped so a tall label can never push
                        // the actions out of the dialog.
                        let size = texture.resolution_vec2();
                        let width = 360.0f32;
                        let preview_height = TOKENS.batch_preview_max_height;
                        let height = if size.x > 0.0 {
                            (size.y / size.x * width).min(preview_height)
                        } else {
                            width
                        };
                        let width = if size.y > 0.0 {
                            (size.x / size.y * height).min(width)
                        } else {
                            width
                        };
                        ui.label(
                            egui::RichText::new(&batch.preview_label)
                                .size(TOKENS.body_small)
                                .color(TOKENS.on_surface_variant),
                        );
                        ui.image((texture.id(), egui::vec2(width, height)));
                    }
                    if !batch.status.is_empty() {
                        let kind = status_kind(&batch.status);
                        ui.horizontal(|ui| {
                            icon_slot_sized(ui, kind.icon(), kind.color(), TOKENS.list_icon_size);
                            ui.label(
                                egui::RichText::new(&batch.status)
                                    .size(TOKENS.body_small)
                                    .color(kind.color()),
                            );
                        });
                    }
                });
            dialog_actions(ui, |ui| {
                ui.add_enabled_ui(selected_rows > 0, |ui| {
                    if dialog_filled_button(ui, "Print selected").clicked() {
                        print_clicked = true;
                    }
                });
                ui.add_enabled_ui(row_count > 0, |ui| {
                    if dialog_button(ui, "Preview").clicked() {
                        preview_clicked = true;
                    }
                });
            });
        });

        self.batch.open = open;
        self.printer = printer_sel;

        if choose_clicked
            && let Some(path) = FileDialog::new()
                .add_filter("Tables", &["csv", "xlsx", "xls"])
                .pick_file()
        {
            match read_batch_table(&path) {
                Ok((headers, rows)) => {
                    let count = rows.len();
                    self.batch.selected = vec![true; count];
                    self.batch.headers = headers;
                    self.batch.rows = rows;
                    self.batch.path = Some(path.to_string_lossy().into_owned());
                    self.batch.preview = None;
                    self.batch.preview_label.clear();
                    self.batch.status = format!("Loaded {count} row(s)");
                }
                Err(err) => self.batch.status = format!("Load failed: {err}"),
            }
        }
        if use_products_clicked {
            self.batch.headers = self.product_headers.clone();
            self.batch.rows = self.products.clone();
            self.batch.selected = vec![true; self.batch.rows.len()];
            self.batch.path = Some("(loaded products)".to_string());
            self.batch.preview = None;
            self.batch.preview_label.clear();
            self.batch.status = format!("Using {} product row(s)", self.batch.rows.len());
        }
        if select_all {
            self.batch.selected.iter_mut().for_each(|slot| *slot = true);
        }
        if clear {
            self.batch
                .selected
                .iter_mut()
                .for_each(|slot| *slot = false);
        }
        if preview_clicked {
            self.refresh_batch_preview(ctx);
        }
        if print_clicked {
            self.print_batch_selected();
        }
    }

    fn show_export_window(&mut self, ctx: &egui::Context, opacity: f32) {
        if !self.export.open {
            return;
        }
        let mut open = self.export.open;
        let mut export_clicked = false;
        let format = self.export.format;
        let dpis = format.dpis();
        egui::Window::new("export")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(520.0)
            .frame(dialog_frame(opacity))
            .show(ctx, |ui| {
                paint_dialog_glass(ui);
                ui.spacing_mut().item_spacing = egui::vec2(TOKENS.group_gap, TOKENS.group_gap);
                input_visuals(ui);
                if dialog_header(
                    ui,
                    Icon::Export,
                    "Export",
                    Some("Write the label to a file."),
                ) {
                    open = false;
                }
                prop_title(ui, "Format");
                for candidate in ExportFormat::ALL {
                    let selected = candidate == format;
                    let (row, _) = list_row(ui, selected, |ui| {
                        radio_dot(ui, selected);
                        ui.add_space(TOKENS.item_gap);
                        let mut name = egui::RichText::new(candidate.name())
                            .size(TOKENS.body_medium)
                            .color(if selected {
                                TOKENS.on_secondary_container
                            } else {
                                TOKENS.on_surface
                            });
                        if selected {
                            name = name.strong();
                        }
                        ui.label(name);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(candidate.caption())
                                    .size(TOKENS.body_small)
                                    .color(TOKENS.on_surface_variant),
                            );
                        });
                    });
                    if row.clicked() {
                        self.export.format = candidate;
                        self.export.dpi = nearest_dpi(self.export.dpi, candidate.dpis());
                    }
                }
                ui.add_space(TOKENS.group_gap);
                prop_title(ui, "Resolution");
                ui.horizontal(|ui| {
                    for dpi in dpis {
                        if m3_chip(
                            ui,
                            format!("{dpi:.0} dpi"),
                            (self.export.dpi - dpi).abs() < 0.5,
                        )
                        .clicked()
                        {
                            self.export.dpi = *dpi;
                        }
                    }
                });
                ui.add_space(TOKENS.item_gap);
                ui.label(
                    egui::RichText::new(format!(
                        "label.{} · {:.0} × {:.0} mm at {:.0} dpi",
                        format.extension(),
                        self.doc.page.w,
                        self.doc.page.h,
                        self.export.dpi
                    ))
                    .size(TOKENS.body_small)
                    .color(TOKENS.on_surface_variant),
                );
                dialog_actions(ui, |ui| {
                    if dialog_filled_button(ui, "Export…").clicked() {
                        export_clicked = true;
                    }
                    if dialog_button(ui, "Cancel").clicked() {
                        open = false;
                    }
                });
            });
        self.export.open = open && !export_clicked;
        if export_clicked {
            self.export_format(format, self.export.dpi);
        }
    }

    fn show_print_window(&mut self, ctx: &egui::Context, opacity: f32) {
        if !self.print.open {
            return;
        }
        let printers = self.printers.clone();
        let mut printer_sel = self.printer.clone();
        let mut open = self.print.open;
        let mut print_clicked = false;
        let has_printer = !printers.is_empty();
        let summary = format!(
            "{} · {:.0} × {:.0} mm · {} object(s)",
            self.doc.name,
            self.doc.page.w,
            self.doc.page.h,
            self.doc.elements.len()
        );
        let texture = self.texture.clone();
        let status = self.print.status.clone();
        egui::Window::new("print")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(480.0)
            .frame(dialog_frame(opacity))
            .show(ctx, |ui| {
                paint_dialog_glass(ui);
                ui.spacing_mut().item_spacing = egui::vec2(TOKENS.group_gap, TOKENS.group_gap);
                input_visuals(ui);
                if dialog_header(ui, Icon::Printer, "Print", Some(&summary)) {
                    open = false;
                }
                if let Some(texture) = &texture {
                    // The same raster the canvas shows, on a page-coloured card.
                    let resolution = texture.resolution_vec2();
                    let scale = (TOKENS.batch_preview_max_height / resolution.y.max(1.0))
                        .min(380.0 / resolution.x.max(1.0));
                    egui::Frame::new()
                        .fill(TOKENS.page_fill)
                        .stroke(egui::Stroke::new(1.0, TOKENS.outline_variant))
                        .inner_margin(egui::Margin::same(TOKENS.group_gap as i8))
                        .show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                ui.image((texture.id(), resolution * scale));
                            });
                        });
                }
                prop_row(ui, "Printer", |ui| {
                    let width = prop_combo_width(ui);
                    egui::ComboBox::from_id_salt("print-printer")
                        .width(width)
                        .height(TOKENS.input_height)
                        .selected_text(printer_sel.as_deref().unwrap_or("(no printer)"))
                        .show_ui(ui, |ui| {
                            for name in &printers {
                                ui.selectable_value(&mut printer_sel, Some(name.clone()), name);
                            }
                        });
                    focus_ring_by_id(ui, "print-printer", TOKENS.radius_xs);
                });
                prop_row(ui, "Protocol", |ui| {
                    let width = prop_combo_width(ui);
                    egui::ComboBox::from_id_salt("print-protocol")
                        .width(width)
                        .height(TOKENS.input_height)
                        .selected_text(self.print_protocol.as_str())
                        .show_ui(ui, |ui| {
                            for protocol in ["auto", "tspl", "zpl", "epl", "cpcl", "ipl", "dpl"] {
                                ui.selectable_value(
                                    &mut self.print_protocol,
                                    protocol.to_string(),
                                    protocol,
                                );
                            }
                        });
                    focus_ring_by_id(ui, "print-protocol", TOKENS.radius_xs);
                });
                prop_row(ui, "Copies", |ui| {
                    prop_drag_value(
                        ui,
                        egui::DragValue::new(&mut self.print.copies).range(1..=999),
                    )
                    .changed()
                });
                if !status.is_empty() {
                    let kind = status_kind(&status);
                    ui.horizontal(|ui| {
                        icon_slot_sized(ui, kind.icon(), kind.color(), TOKENS.list_icon_size);
                        ui.label(
                            egui::RichText::new(&status)
                                .size(TOKENS.body_small)
                                .color(kind.color()),
                        );
                    });
                }
                dialog_actions(ui, |ui| {
                    ui.add_enabled_ui(has_printer, |ui| {
                        if dialog_filled_button(ui, "Print").clicked() {
                            print_clicked = true;
                        }
                    });
                    if dialog_button(ui, "Cancel").clicked() {
                        open = false;
                    }
                });
            });
        self.print.open = open;
        self.printer = printer_sel;
        if print_clicked {
            match self.print_label(self.print.copies) {
                Ok(message) => {
                    self.status = message;
                    self.print.status.clear();
                    self.print.open = false;
                }
                Err(err) => {
                    self.status = err.clone();
                    self.print.status = err;
                }
            }
        }
    }

    fn refresh_batch_preview(&mut self, ctx: &egui::Context) {
        let row_index = self
            .batch
            .selected
            .iter()
            .position(|selected| *selected)
            .unwrap_or(0);
        let Some(row) = self.batch.rows.get(row_index).cloned() else {
            self.batch.status = "No rows to preview".to_string();
            return;
        };
        let mut doc = self.effective_doc();
        apply_batch_row(&mut doc, &row);
        match render_rgba(&doc, 203.0) {
            Ok(rgba) => {
                let size = [rgba.width() as usize, rgba.height() as usize];
                let image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                self.batch.preview =
                    Some(ctx.load_texture("batch-preview", image, egui::TextureOptions::LINEAR));
                let label = batch_row_label(&self.batch.headers, &row, row_index);
                self.batch.preview_label = label.clone();
                self.batch.status = format!("Preview: {label}");
                ctx.request_repaint();
            }
            Err(err) => {
                self.batch.preview = None;
                self.batch.status = format!("Preview render failed: {err}");
            }
        }
    }

    fn print_batch_selected(&mut self) {
        let Some(printer) = self.printer.clone().or_else(default_printer) else {
            self.batch.status = "No printer selected".to_string();
            return;
        };
        let protocol = detect_protocol(&self.batch.protocol, &printer);
        let copies = self.batch.copies.max(1);
        let selected: Vec<usize> = self
            .batch
            .selected
            .iter()
            .enumerate()
            .filter_map(|(index, selected)| selected.then_some(index))
            .collect();
        if selected.is_empty() {
            self.batch.status = "No rows selected".to_string();
            return;
        }
        let mut sent = 0usize;
        let mut failed = 0usize;
        let mut last_error = String::new();
        for index in selected {
            let Some(row) = self.batch.rows.get(index).cloned() else {
                continue;
            };
            let mut doc = self.effective_doc();
            apply_batch_row(&mut doc, &row);
            match render_batch_protocol(&doc, protocol, copies) {
                Ok(bytes) => match send_raw(&printer, &bytes, &doc.name) {
                    Ok(_) => sent += copies as usize,
                    Err(err) => {
                        failed += copies as usize;
                        last_error = err.to_string();
                    }
                },
                Err(err) => {
                    failed += copies as usize;
                    last_error = err.to_string();
                }
            }
        }
        self.batch.status = if failed == 0 {
            format!(
                "Printed {sent} label(s) {} to {printer}",
                protocol.to_ascii_uppercase()
            )
        } else {
            format!(
                "Printed {sent} label(s), {failed} failed {} to {printer}: {last_error}",
                protocol.to_ascii_uppercase()
            )
        };
    }

    fn undo(&mut self) {
        if let Some(previous) = self.undo.pop() {
            self.redo.push(self.doc.clone());
            self.doc = previous;
            self.selected.clear();
            self.dirty = true;
            self.in_history = true;
            self.status = "Undo".to_string();
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(self.doc.clone());
            self.doc = next;
            self.selected.clear();
            self.dirty = true;
            self.in_history = true;
            self.status = "Redo".to_string();
        }
    }
}

type ProductRows = (Vec<String>, Vec<HashMap<String, String>>);

fn read_product_csv(path: &std::path::Path) -> Option<ProductRows> {
    let mut reader = csv::Reader::from_path(path).ok()?;
    let headers: Vec<String> = reader
        .headers()
        .ok()?
        .iter()
        .map(|header| header.to_string())
        .collect();
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record.ok()?;
        let mut values = HashMap::new();
        for (header, value) in headers.iter().zip(record.iter()) {
            values.insert(header.clone(), value.to_string());
        }
        rows.push(values);
    }
    Some((headers, rows))
}

fn batch_row_label(headers: &[String], row: &HashMap<String, String>, index: usize) -> String {
    for header in headers {
        if let Some(value) = row.get(header) {
            let value = value.trim();
            if !value.is_empty() {
                return value.to_string();
            }
        }
    }
    format!("Row {}", index + 1)
}

fn apply_batch_row(doc: &mut Document, row: &HashMap<String, String>) {
    for (key, value) in row {
        if key.is_empty() {
            continue;
        }
        if let Some(variable) = doc
            .variables
            .iter_mut()
            .find(|variable| variable.name.eq_ignore_ascii_case(key))
        {
            variable.value = value.clone();
        } else {
            doc.variables.push(Variable {
                name: key.clone(),
                value: value.clone(),
            });
        }
    }
}

fn detect_protocol<'a>(selection: &'a str, printer: &str) -> &'a str {
    if selection != "auto" {
        return selection;
    }
    let lower = printer.to_ascii_lowercase();
    if lower.contains("zebra") {
        if lower.contains("ql") || lower.contains("mobile") || lower.contains("cameo") {
            "cpcl"
        } else {
            "zpl"
        }
    } else if lower.contains("argox")
        || lower.contains("godex")
        || lower.contains("sato")
        || lower.contains("citizen")
    {
        "epl"
    } else if lower.contains("intermec") {
        "ipl"
    } else if lower.contains("datamax") || lower.contains("honeywell") {
        "dpl"
    } else {
        "tspl"
    }
}

fn render_batch_protocol(
    doc: &Document,
    protocol: &str,
    copies: u32,
) -> Result<Vec<u8>, label_render::RenderError> {
    match protocol {
        "zpl" => render_zpl(doc, 203.0, copies),
        "epl" => render_epl(doc, 203.0, 2.0, 4.0, 8, copies),
        "cpcl" => render_cpcl(doc, 203.0, copies),
        "ipl" => render_ipl(doc, 203.0, copies),
        "dpl" => render_dpl(doc, 203.0, 4.0, 8, copies),
        _ => render_tspl_copies(doc, 203.0, 2.0, 4.0, 8, copies),
    }
}

fn read_batch_table(path: &std::path::Path) -> Result<ProductRows, String> {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "csv" => {
            let mut reader =
                csv::Reader::from_path(path).map_err(|err| format!("cannot open CSV: {err}"))?;
            let headers: Vec<String> = reader
                .headers()
                .map_err(|err| format!("cannot read CSV header: {err}"))?
                .iter()
                .map(|header| header.to_string())
                .collect();
            let mut rows = Vec::new();
            for record in reader.records() {
                let record = record.map_err(|err| format!("cannot read CSV row: {err}"))?;
                let mut values = HashMap::new();
                for (header, value) in headers.iter().zip(record.iter()) {
                    values.insert(header.clone(), value.to_string());
                }
                rows.push(values);
            }
            Ok((headers, rows))
        }
        "xlsx" | "xls" => {
            let mut workbook = calamine::open_workbook_auto(path)
                .map_err(|err| format!("cannot open workbook: {err}"))?;
            let range = workbook
                .worksheet_range_at(0)
                .ok_or_else(|| "the workbook has no worksheet".to_string())?
                .map_err(|err| format!("cannot read worksheet: {err}"))?;
            let mut rows_iter = range.rows();
            let headers: Vec<String> = rows_iter
                .next()
                .ok_or_else(|| "the worksheet is empty".to_string())?
                .iter()
                .map(|cell| cell.to_string())
                .collect();
            let mut rows = Vec::new();
            for row in rows_iter {
                let mut values = HashMap::new();
                for (header, cell) in headers.iter().zip(row.iter()) {
                    values.insert(header.clone(), cell.to_string());
                }
                rows.push(values);
            }
            Ok((headers, rows))
        }
        _ => Err(format!(
            "unsupported file type: {}",
            if ext.is_empty() {
                "(none)"
            } else {
                ext.as_str()
            }
        )),
    }
}

impl eframe::App for LabelApp {
    /// eframe's default clear colour is an opaque dark veil that would cover
    /// the DWM acrylic completely; Tier-1 needs a transparent surface.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.glass.os_backdrop(self.glass_mode) {
            egui::Color32::TRANSPARENT.to_normalized_gamma_f32()
        } else {
            egui::Color32::from_rgba_unmultiplied(12, 12, 12, 180).to_normalized_gamma_f32()
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }
}

impl LabelApp {
    /// Draws the whole window. Split from [`eframe::App::ui`] so the layout
    /// can be exercised without a window.
    fn draw(&mut self, ui: &mut egui::Ui) {
        paint_glass_background(ui, &self.glass, self.glass_mode);
        let before = self.doc.clone();
        if self.dirty {
            self.rebuild(ui.ctx());
        }
        let frost = if self.glass.opaque(self.glass_mode)
            || self.frost_on_hold(ui.ctx(), ui.ctx().content_rect().size())
        {
            None
        } else {
            match &self.canvas {
                Some(canvas) => self.frost.texture(ui.ctx(), canvas),
                None => None,
            }
        };
        if ui.input(|i| i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(egui::Key::S)) {
            self.save_as();
        } else if ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::S)) {
            self.save();
        }
        if ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::O)) {
            self.open_file();
        }
        let editing = ui.ctx().egui_wants_keyboard_input();
        let dialog_open = self.batch.open || self.export.open || self.print.open;
        if dialog_open && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.batch.open = false;
            self.export.open = false;
            self.print.open = false;
        }
        if !editing && !dialog_open {
            if ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Z)) {
                self.undo();
            }
            if ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Y)) {
                self.redo();
            }
            if ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::A)) {
                self.select_all();
            }
            if ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::P)) {
                self.print.open = true;
                self.print.status.clear();
            }
            if ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::G)) {
                if ui.input(|i| i.modifiers.shift) {
                    self.ungroup_selection();
                } else {
                    self.group_selection();
                }
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.selected.clear();
            }
            if ui.input(|i| i.key_pressed(egui::Key::Delete)) {
                self.delete_selection();
            }
            let step = ui.input(|i| if i.modifiers.shift { 1.0 } else { 0.1 });
            let (left, right, up, down) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::ArrowDown),
                )
            });
            let mut dx = 0.0;
            let mut dy = 0.0;
            if left {
                dx -= step;
            }
            if right {
                dx += step;
            }
            if up {
                dy -= step;
            }
            if down {
                dy += step;
            }
            if dx != 0.0 || dy != 0.0 {
                self.nudge_selection(dx, dy);
            }
        }

        egui::Panel::top("menu")
            .frame(glass_bar_frame())
            .show(ui, |ui| {
                paint_docked_glass(ui, BAR_MARGIN, DockEdge::Bottom);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("LabelForge")
                            .size(TOKENS.title_large)
                            .strong()
                            .color(TOKENS.primary),
                    );
                    ui.add_space(TOKENS.group_gap);
                    egui::MenuBar::new().ui(ui, |ui| {
                        ui.menu_button("File", |ui| {
                            if menu_item(ui, "Open…  (Ctrl+O)").clicked() {
                                self.open_file();
                                ui.close();
                            }
                            if menu_item(ui, "Import BTW preview…").clicked() {
                                self.import_btw(false);
                                ui.close();
                            }
                            if menu_item(ui, "Import BTW objects…").clicked() {
                                self.import_btw(true);
                                ui.close();
                            }
                            if menu_item(ui, "Save  (Ctrl+S)").clicked() {
                                self.save();
                                ui.close();
                            }
                            if menu_item(ui, "Save As…  (Ctrl+Shift+S)").clicked() {
                                self.save_as();
                                ui.close();
                            }
                            ui.separator();
                            if menu_item(ui, "Export…").clicked() {
                                self.export.open = true;
                                ui.close();
                            }
                            if menu_item(ui, "Print…  (Ctrl+P)").clicked() {
                                self.print.open = true;
                                self.print.status.clear();
                                ui.close();
                            }
                            if menu_item(ui, "Batch print…").clicked() {
                                self.batch.open = true;
                                ui.close();
                            }
                            ui.separator();
                            if menu_item(ui, "Recover autosave").clicked() {
                                self.recover_autosave();
                                ui.close();
                            }
                        });
                        ui.menu_button("Help", |ui| {
                            ui.label("LabelForge — pure Rust label studio");
                            ui.label("BarTender feature parity: in progress");
                        });
                    });
                    ui.add_space(TOKENS.group_gap);
                    ui.label(
                        egui::RichText::new(&self.path)
                            .size(TOKENS.body_small)
                            .color(TOKENS.on_surface_variant),
                    );
                });
            });

        egui::Panel::top("toolbar")
            .frame(glass_bar_frame())
            .show(ui, |ui| {
                paint_docked_glass(ui, BAR_MARGIN, DockEdge::Bottom);
                self.show_toolbar(ui);
            });

        egui::Panel::bottom("status")
            .frame(glass_bar_frame().inner_margin(STATUS_MARGIN))
            .exact_size(TOKENS.status_bar_height)
            .show(ui, |ui| {
                paint_docked_glass(ui, STATUS_MARGIN, DockEdge::Top);
                ui.spacing_mut().item_spacing = egui::vec2(TOKENS.item_gap, 0.0);
                let path = std::path::Path::new(&self.path);
                let file_name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(&self.path)
                    .to_string();
                let file_tooltip = path.display().to_string();
                let status_color = status_kind(&self.status).color();
                let density = status_density(ui.available_width());
                let segment = |ui: &mut egui::Ui, text: String| {
                    ui.add_space(TOKENS.group_gap);
                    v_divider(ui, 16.0);
                    ui.add_space(TOKENS.group_gap);
                    ui.label(
                        egui::RichText::new(text)
                            .size(TOKENS.body_small)
                            .color(TOKENS.on_surface_variant),
                    );
                };
                let status = self.status.clone();
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), TOKENS.status_bar_height),
                    // The right group is laid out first, so the status message
                    // on the left truncates into whatever space is left.
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        // Zoom cluster, right to left: Fit, the level, then
                        // the steppers and the slider when there is room.
                        if m3_icon_button(
                            ui,
                            Icon::Fit,
                            TOKENS.surface_container,
                            self.zoom_mode == ZoomMode::Fit,
                            "Fit the label to the canvas",
                        )
                        .clicked()
                        {
                            self.zoom_mode = ZoomMode::Fit;
                            self.fit_viewport = egui::Vec2::ZERO;
                        }
                        ui.allocate_ui_with_layout(
                            egui::vec2(46.0, TOKENS.status_bar_height),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.label(
                                    egui::RichText::new(format!("{:.0}%", self.zoom * 100.0))
                                        .size(TOKENS.body_small)
                                        .color(TOKENS.on_surface),
                                );
                            },
                        );
                        if m3_icon_button(
                            ui,
                            Icon::Plus,
                            TOKENS.surface_container,
                            false,
                            "Zoom in",
                        )
                        .clicked()
                        {
                            self.step_zoom(1.25);
                        }
                        if m3_icon_button(
                            ui,
                            Icon::Minus,
                            TOKENS.surface_container,
                            false,
                            "Zoom out",
                        )
                        .clicked()
                        {
                            self.step_zoom(0.8);
                        }
                        if density == StatusDensity::Full {
                            ui.scope(|ui| {
                                ui.spacing_mut().interact_size.y = 20.0;
                                let zoom = ui.add(
                                    egui::Slider::new(&mut self.zoom, 0.25..=4.0)
                                        .logarithmic(true)
                                        .show_value(false),
                                );
                                if zoom.changed() {
                                    self.zoom_mode = ZoomMode::Manual;
                                }
                                focus_ring(ui, &zoom, TOKENS.radius_full);
                            });
                            ui.label(
                                egui::RichText::new("Zoom")
                                    .size(TOKENS.body_small)
                                    .color(TOKENS.on_surface_variant),
                            );
                            // A fixed-width cursor field: the readout comes
                            // and goes without moving the other segments.
                            ui.add_space(TOKENS.group_gap);
                            v_divider(ui, 16.0);
                            ui.add_space(TOKENS.group_gap);
                            ui.allocate_ui_with_layout(
                                egui::vec2(112.0, TOKENS.status_bar_height),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if let Some((x, y)) = self.cursor_mm {
                                        ui.label(
                                            egui::RichText::new(format!("{x:.1}, {y:.1} mm"))
                                                .size(TOKENS.body_small)
                                                .monospace()
                                                .color(TOKENS.on_surface_variant),
                                        );
                                    }
                                },
                            );
                            segment(ui, format!("{} selected", self.selected.len()));
                        }
                        segment(ui, format!("{} objects", self.doc.elements.len()));
                        if density == StatusDensity::Full {
                            segment(
                                ui,
                                format!("{:.1} x {:.1} mm", self.doc.page.w, self.doc.page.h),
                            );
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new("●")
                                    .size(TOKENS.body_small)
                                    .color(status_color),
                            );
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&status)
                                        .size(TOKENS.body_small)
                                        .color(status_color),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&status);
                            ui.add_space(TOKENS.group_gap);
                            v_divider(ui, 16.0);
                            ui.add_space(TOKENS.group_gap);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&file_name)
                                        .size(TOKENS.body_small)
                                        .strong()
                                        .color(TOKENS.on_surface),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&file_tooltip);
                        });
                    },
                );
            });

        // Both side panels start from a share of the window width, so a small
        // window keeps a usable canvas and a wide one gets roomier panels.
        let window_width = ui.ctx().viewport_rect().width();
        let left_width = (window_width * 0.2).clamp(220.0, 280.0);
        let right_width = (window_width * 0.25).clamp(260.0, 360.0);

        egui::Panel::left("elements")
            .default_size(left_width)
            .min_size(220.0)
            .max_size(400.0)
            .frame(panel_frame(TOKENS.glass_panel_fill))
            .show(ui, |ui| {
                paint_docked_glass(ui, panel_margin(), DockEdge::Right);
                ui.spacing_mut().item_spacing = egui::vec2(TOKENS.item_gap, TOKENS.item_gap);
                if let Some(tab) = left_nav(ui, self.left_tab) {
                    self.left_tab = tab;
                }
                ui.add_space(TOKENS.item_gap);
                let scroll_id = match self.left_tab {
                    LeftTab::Objects => "left-panel-objects",
                    LeftTab::Library => "left-panel-library",
                    LeftTab::Templates => "left-panel-templates",
                    LeftTab::Products => "left-panel-products",
                };
                egui::ScrollArea::vertical()
                    .id_salt(scroll_id)
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.left_tab {
                        LeftTab::Objects => {
                            let count = self.doc.elements.len();
                            section_header(
                                ui,
                                TOKENS.surface_container,
                                Icon::Objects,
                                "Objects",
                                HeaderSlot::count(count),
                            );
                            if count == 0
                                && empty_state(
                                    ui,
                                    Icon::Objects,
                                    "No objects yet",
                                    "Add text, a barcode or a shape from the toolbar to start the label.",
                                    Some("Add text"),
                                )
                            {
                                self.add_element(Tool::Text);
                            }
                            for index in 0..count {
                                let (hidden, locked, id, grouped) = {
                                    let base = self.doc.elements[index].base();
                                    (
                                        base.hidden,
                                        base.locked,
                                        base.id.clone(),
                                        !base.group.is_empty(),
                                    )
                                };
                                let selected = self.selected.contains(&index);
                                let kind = Self::element_kind(&self.doc.elements[index]);
                                let icon = element_icon(&self.doc.elements[index]);
                                let (row, _) = list_row(ui, selected, |ui| {
                                    let on = if selected {
                                        TOKENS.on_secondary_container
                                    } else {
                                        TOKENS.on_surface_variant
                                    };
                                    icon_slot_sized(ui, icon, on, TOKENS.list_icon_size);
                                    ui.add_space(TOKENS.group_gap);
                                    ui.label(
                                        egui::RichText::new(format!("{index:02}"))
                                            .size(TOKENS.body_small)
                                            .monospace()
                                            .color(on),
                                    );
                                    ui.add_space(TOKENS.item_gap);
                                    let mut name = egui::RichText::new(kind)
                                        .size(TOKENS.body_medium)
                                        .color(if selected {
                                            TOKENS.on_secondary_container
                                        } else if hidden || locked {
                                            TOKENS.on_surface_variant
                                        } else {
                                            TOKENS.on_surface
                                        });
                                    if selected {
                                        name = name.strong();
                                    }
                                    if hidden {
                                        name = name.strikethrough();
                                    }
                                    ui.label(name);
                                    // The id sits between the type and the
                                    // toggles and is the first thing to go
                                    // when the panel gets narrow.
                                    let toggles = 2.0 * TOKENS.toggle_hit + TOKENS.item_gap;
                                    let caption_width =
                                        (ui.available_width() - toggles - TOKENS.group_gap)
                                            .max(0.0);
                                    if caption_width >= 24.0 {
                                        let caption = if grouped {
                                            format!("{id} [G]")
                                        } else {
                                            id
                                        };
                                        let text_width = ui
                                            .painter()
                                            .layout_no_wrap(
                                                caption.clone(),
                                                egui::FontId::proportional(TOKENS.body_small),
                                                on,
                                            )
                                            .size()
                                            .x;
                                        ui.add_space(TOKENS.group_gap);
                                        ui.add_sized(
                                            egui::vec2(
                                                caption_width.min(text_width),
                                                TOKENS.list_row_height,
                                            ),
                                            egui::Label::new(
                                                egui::RichText::new(caption)
                                                    .size(TOKENS.body_small)
                                                    .color(on),
                                            )
                                            .truncate(),
                                        );
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing =
                                                egui::vec2(TOKENS.item_gap, TOKENS.item_gap);
                                            let lock_hint = if locked {
                                                "Locked — click to unlock"
                                            } else {
                                                "Lock this object"
                                            };
                                            if m3_toggle_icon(
                                                ui,
                                                Icon::Lock,
                                                Icon::LockOpen,
                                                locked,
                                                lock_hint,
                                            )
                                            .clicked()
                                            {
                                                self.doc.elements[index].base_mut().locked =
                                                    !locked;
                                                if !locked {
                                                    self.selected
                                                        .retain(|selected| *selected != index);
                                                }
                                                self.dirty = true;
                                            }
                                            let eye_hint = if hidden {
                                                "Hidden — click to show"
                                            } else {
                                                "Hide this object"
                                            };
                                            if m3_toggle_icon(
                                                ui,
                                                Icon::EyeOff,
                                                Icon::Eye,
                                                hidden,
                                                eye_hint,
                                            )
                                            .clicked()
                                            {
                                                self.doc.elements[index].base_mut().hidden =
                                                    !hidden;
                                                self.dirty = true;
                                            }
                                        },
                                    );
                                });
                                if row.clicked() {
                                    let add =
                                        ui.input(|i| i.modifiers.shift || i.modifiers.ctrl);
                                    if add {
                                        self.toggle_select(index);
                                    } else {
                                        self.select_only(index);
                                    }
                                }
                            }
                        }
                        LeftTab::Library => {
                            let save = ("Save", "Save the current label to the library");
                            if section_header(
                                ui,
                                TOKENS.surface_container,
                                Icon::Library,
                                "Library",
                                HeaderSlot::count_action(self.library.len(), save),
                            ) {
                                self.save_to_library();
                            }
                            let entries = self.library.clone();
                            if entries.is_empty()
                                && empty_state(
                                    ui,
                                    Icon::Library,
                                    "The library is empty",
                                    "Save the label you are working on to reuse it later.",
                                    Some("Save current label"),
                                )
                            {
                                self.save_to_library();
                            }
                            for (index, entry) in entries.iter().enumerate() {
                                let caption = file_stem(&entry.path);
                                let (row, _) = list_row(ui, false, |ui| {
                                    row_text_with_caption(ui, &entry.name, &caption);
                                });
                                if row.clicked() {
                                    self.load_from_library(index);
                                }
                            }

                            ui.add_space(TOKENS.group_gap);
                            h_divider(ui);
                            ui.add_space(TOKENS.group_gap);
                            let save = ("Save", "Save the selected objects as a component");
                            if section_header(
                                ui,
                                TOKENS.surface_container,
                                Icon::Components,
                                "Components",
                                HeaderSlot::count_action(self.components.len(), save),
                            ) {
                                self.save_component();
                            }
                            let entries = self.components.clone();
                            if entries.is_empty()
                                && empty_state(
                                    ui,
                                    Icon::Components,
                                    "No components",
                                    "Select objects on the canvas, then save them as one reusable component.",
                                    Some("Save selection"),
                                )
                            {
                                self.save_component();
                            }
                            for (index, entry) in entries.iter().enumerate() {
                                let caption = format!("{} objects", entry.elements);
                                let (row, _) = list_row(ui, false, |ui| {
                                    row_text_with_caption(ui, &entry.name, &caption);
                                });
                                if row.clicked() {
                                    self.insert_component(index);
                                }
                            }
                        }
                        LeftTab::Templates => {
                            let save = ("Save", "Save this label as a template");
                            if section_header(
                                ui,
                                TOKENS.surface_container,
                                Icon::Templates,
                                "Templates",
                                HeaderSlot::count_action(self.templates.len(), save),
                            ) {
                                self.save_template();
                            }
                            let entries = self.templates.clone();
                            if entries.is_empty()
                                && empty_state(
                                    ui,
                                    Icon::Templates,
                                    "No templates",
                                    "Save this label as a template to reuse its layout on other labels.",
                                    Some("Save as template"),
                                )
                            {
                                self.save_template();
                            }
                            for (index, entry) in entries.iter().enumerate() {
                                let caption = file_stem(&entry.path);
                                let (row, _) = list_row(ui, false, |ui| {
                                    row_text_with_caption(ui, &entry.name, &caption);
                                });
                                if row.clicked() {
                                    self.insert_template(index);
                                }
                            }
                        }
                        LeftTab::Products => {
                            let load = ("Load…", "Load products from a CSV file");
                            if section_header(
                                ui,
                                TOKENS.surface_container,
                                Icon::Products,
                                "Products",
                                HeaderSlot::count_action(self.products.len(), load),
                            ) {
                                self.load_products_csv();
                            }
                            let count = self.products.len();
                            if count == 0
                                && empty_state(
                                    ui,
                                    Icon::Products,
                                    "No products loaded",
                                    "Load a CSV with one row per product to fill the label variables.",
                                    Some("Load CSV…"),
                                )
                            {
                                self.load_products_csv();
                            }
                            for index in 0..count {
                                let label = self.product_display(index);
                                let caption = self.product_caption(index);
                                let (row, _) = list_row(ui, false, |ui| {
                                    row_text_with_caption(ui, &label, &caption);
                                });
                                if row.clicked() {
                                    self.apply_product(index);
                                }
                            }
                        }
                    });
            });

        egui::Panel::right("properties")
            .default_size(right_width)
            .min_size(260.0)
            .max_size(420.0)
            // One tone above the left panel: the property editor is the
            // detail layer of the master/detail pair.
            .frame(panel_frame(TOKENS.glass_panel_strong_fill))
            .show(ui, |ui| {
                paint_docked_glass(ui, panel_margin(), DockEdge::Left);
                ui.spacing_mut().item_spacing = egui::vec2(TOKENS.group_gap, TOKENS.group_gap);
                egui::ScrollArea::vertical()
                    .id_salt("properties-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        input_visuals(ui);
                        ui.label(
                            egui::RichText::new("Properties")
                                .size(TOKENS.title_small)
                                .strong()
                                .color(TOKENS.on_surface),
                        );
                        if self.selected.is_empty() {
                            ui.label(empty_hint("Nothing selected: editing the document."));
                        }
                        ui.add_space(TOKENS.item_gap);

                        if !self.selected.is_empty() {
                            self.arrange_ui(ui);
                            prop_section_gap(ui);
                        }
                        if self.selected.len() == 1 {
                            let index = self.selected[0];
                            if let Some(element) = self.doc.elements.get_mut(index) {
                                let icon = element_icon(element);
                                {
                                    let base = element.base_mut();
                                    section_header(
                                        ui,
                                        TOKENS.surface_container_high,
                                        Icon::Position,
                                        "Position & size",
                                        HeaderSlot::NONE,
                                    );
                                    if prop_row(ui, "X", |ui| {
                                        prop_drag_value(
                                            ui,
                                            egui::DragValue::new(&mut base.x)
                                                .speed(0.1)
                                                .suffix(" mm"),
                                        )
                                        .changed()
                                    }) {
                                        self.dirty = true;
                                    }
                                    if prop_row(ui, "Y", |ui| {
                                        prop_drag_value(
                                            ui,
                                            egui::DragValue::new(&mut base.y)
                                                .speed(0.1)
                                                .suffix(" mm"),
                                        )
                                        .changed()
                                    }) {
                                        self.dirty = true;
                                    }
                                    if prop_row(ui, "W", |ui| {
                                        prop_drag_value(
                                            ui,
                                            egui::DragValue::new(&mut base.w)
                                                .speed(0.1)
                                                .suffix(" mm"),
                                        )
                                        .changed()
                                    }) {
                                        self.dirty = true;
                                    }
                                    if prop_row(ui, "H", |ui| {
                                        prop_drag_value(
                                            ui,
                                            egui::DragValue::new(&mut base.h)
                                                .speed(0.1)
                                                .suffix(" mm"),
                                        )
                                        .changed()
                                    }) {
                                        self.dirty = true;
                                    }
                                }
                                prop_section_gap(ui);
                                match element {
                                    Element::Text(text) => {
                                        section_header(
                                            ui,
                                            TOKENS.surface_container_high,
                                            icon,
                                            "Text",
                                            HeaderSlot::NONE,
                                        );
                                        if prop_row(ui, "Content", |ui| {
                                            prop_multiline(ui, &mut text.html, 3).changed()
                                        }) {
                                            self.dirty = true;
                                        }
                                        if prop_row(ui, "Size", |ui| {
                                            prop_drag_value(
                                                ui,
                                                egui::DragValue::new(&mut text.size)
                                                    .speed(0.1)
                                                    .suffix(" pt"),
                                            )
                                            .changed()
                                        }) {
                                            self.dirty = true;
                                        }
                                        prop_block(ui, "Style", |ui| {
                                            m3_checkbox(ui, &mut text.bold, "Bold");
                                            m3_checkbox(ui, &mut text.fit, "Fit");
                                            m3_checkbox(ui, &mut text.wrap, "Wrap");
                                        });
                                        prop_block(ui, "Align", |ui| {
                                            if m3_chip(ui, "Left", text.align == "left").clicked() {
                                                text.align = "left".to_string();
                                                self.dirty = true;
                                            }
                                            if m3_chip(ui, "Center", text.align == "center")
                                                .clicked()
                                            {
                                                text.align = "center".to_string();
                                                self.dirty = true;
                                            }
                                            if m3_chip(ui, "Right", text.align == "right").clicked()
                                            {
                                                text.align = "right".to_string();
                                                self.dirty = true;
                                            }
                                        });
                                    }
                                    Element::Barcode(barcode) => {
                                        section_header(
                                            ui,
                                            TOKENS.surface_container_high,
                                            icon,
                                            "Barcode",
                                            HeaderSlot::NONE,
                                        );
                                        prop_row(ui, "Format", |ui| {
                                            let width = prop_combo_width(ui);
                                            egui::ComboBox::from_id_salt("barcode-format")
                                                .width(width)
                                                .height(TOKENS.input_height)
                                                .selected_text(&barcode.format)
                                                .show_ui(ui, |ui| {
                                                    for format in [
                                                        "CODE128",
                                                        "GS1-128",
                                                        "CODE39",
                                                        "CODE93",
                                                        "CODABAR",
                                                        "EAN13",
                                                        "EAN8",
                                                        "UPC",
                                                        "ITF",
                                                        "DATAMATRIX",
                                                        "PDF417",
                                                        "AZTEC",
                                                        "DATABAR",
                                                        "DATABAR-LIMITED",
                                                        "DATABAR-EXPANDED",
                                                        "MAXICODE",
                                                    ] {
                                                        if ui
                                                            .selectable_value(
                                                                &mut barcode.format,
                                                                format.to_string(),
                                                                format,
                                                            )
                                                            .clicked()
                                                        {
                                                            self.dirty = true;
                                                        }
                                                    }
                                                });
                                            focus_ring_by_id(ui, "barcode-format", TOKENS.radius_xs);
                                        });
                                        if prop_row(ui, "Value", |ui| {
                                            prop_text(ui, &mut barcode.value).changed()
                                        }) {
                                            self.dirty = true;
                                        }
                                        prop_row(ui, "Text", |ui| {
                                            m3_checkbox(ui, &mut barcode.show_text, "Show text");
                                        });
                                    }
                                    Element::Qr(qr) => {
                                        section_header(
                                            ui,
                                            TOKENS.surface_container_high,
                                            icon,
                                            "QR code",
                                            HeaderSlot::NONE,
                                        );
                                        if prop_row(ui, "Value", |ui| {
                                            prop_multiline(ui, &mut qr.value, 3).changed()
                                        }) {
                                            self.dirty = true;
                                        }
                                        prop_row(ui, "ECC", |ui| {
                                            let width = prop_combo_width(ui);
                                            egui::ComboBox::from_id_salt("qr-ecc")
                                                .width(width)
                                                .height(TOKENS.input_height)
                                                .selected_text(&qr.ecc)
                                                .show_ui(ui, |ui| {
                                                    for ecc in ["L", "M", "Q", "H"] {
                                                        if ui
                                                            .selectable_value(
                                                                &mut qr.ecc,
                                                                ecc.to_string(),
                                                                ecc,
                                                            )
                                                            .clicked()
                                                        {
                                                            self.dirty = true;
                                                        }
                                                    }
                                                });
                                            focus_ring_by_id(ui, "qr-ecc", TOKENS.radius_xs);
                                        });
                                    }
                                    Element::Image(image) => {
                                        section_header(
                                            ui,
                                            TOKENS.surface_container_high,
                                            icon,
                                            "Image",
                                            HeaderSlot::NONE,
                                        );
                                        prop_row(ui, "Fit", |ui| {
                                            let width = prop_combo_width(ui);
                                            egui::ComboBox::from_id_salt("image-fit")
                                                .width(width)
                                                .height(TOKENS.input_height)
                                                .selected_text(
                                                    image.fit.as_deref().unwrap_or("fill"),
                                                )
                                                .show_ui(ui, |ui| {
                                                    for mode in ["fill", "contain", "cover"] {
                                                        if ui
                                                            .selectable_value(
                                                                &mut image.fit,
                                                                Some(mode.to_string()),
                                                                mode,
                                                            )
                                                            .clicked()
                                                        {
                                                            self.dirty = true;
                                                        }
                                                    }
                                                });
                                            focus_ring_by_id(ui, "image-fit", TOKENS.radius_xs);
                                        });
                                        if prop_row(ui, "Opacity", |ui| {
                                            let mut opacity = image.opacity.unwrap_or(1.0);
                                            let changed = prop_drag_value(
                                                ui,
                                                egui::DragValue::new(&mut opacity)
                                                    .speed(0.05)
                                                    .range(0.0..=1.0),
                                            )
                                            .changed();
                                            if changed {
                                                image.opacity = Some(opacity);
                                            }
                                            changed
                                        }) {
                                            self.dirty = true;
                                        }
                                    }
                                    Element::Shape(shape) => {
                                        section_header(
                                            ui,
                                            TOKENS.surface_container_high,
                                            icon,
                                            "Shape",
                                            HeaderSlot::NONE,
                                        );
                                        prop_row(ui, "Type", |ui| {
                                            let width = prop_combo_width(ui);
                                            egui::ComboBox::from_id_salt("shape-type")
                                                .width(width)
                                                .height(TOKENS.input_height)
                                                .selected_text(&shape.shape)
                                                .show_ui(ui, |ui| {
                                                    for kind in
                                                        ["rect", "ellipse", "triangle", "diamond"]
                                                    {
                                                        if ui
                                                            .selectable_value(
                                                                &mut shape.shape,
                                                                kind.to_string(),
                                                                kind,
                                                            )
                                                            .clicked()
                                                        {
                                                            self.dirty = true;
                                                        }
                                                    }
                                                });
                                            focus_ring_by_id(ui, "shape-type", TOKENS.radius_xs);

                                        });
                                        if prop_row(ui, "Fill", |ui| {
                                            m3_checkbox(ui, &mut shape.fill.is_some(), "Fill")
                                                .changed()
                                        }) {
                                            shape.fill = if shape.fill.is_some() {
                                                Some("#E5E7EB".to_string())
                                            } else {
                                                None
                                            };
                                            self.dirty = true;
                                        }
                                    }
                                    Element::Table(table) => {
                                        egui::ScrollArea::vertical()
                                            .id_salt("table-editor-scroll")
                                            .max_height(420.0)
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                section_header(
                                                    ui,
                                                    TOKENS.surface_container_high,
                                                    icon,
                                                    "Table",
                                                    HeaderSlot::NONE,
                                                );
                                                ui.add_space(TOKENS.item_gap);

                                                if prop_row(ui, "Font", |ui| {
                                                    let width = ui.available_width();
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut table.font,
                                                        )
                                                        .desired_width(f32::INFINITY)
                                                        .hint_text("Font family")
                                                        .min_size(egui::vec2(
                                                            width,
                                                            TOKENS.input_height,
                                                        ))
                                                        .align(egui::Align2::LEFT_CENTER),
                                                    )
                                                    .changed()
                                                }) {
                                                    self.dirty = true;
                                                }
                                                if prop_row(ui, "Size", |ui| {
                                                    prop_drag_value(
                                                        ui,
                                                        egui::DragValue::new(&mut table.size)
                                                            .speed(0.1)
                                                            .range(1.0..=400.0)
                                                            .suffix(" pt"),
                                                    )
                                                    .changed()
                                                }) {
                                                    self.dirty = true;
                                                }
                                                if prop_row(ui, "Color", |ui| {
                                                    let width = ui.available_width();
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut table.color,
                                                        )
                                                        .desired_width(f32::INFINITY)
                                                        .hint_text("#000000")
                                                        .min_size(egui::vec2(
                                                            width,
                                                            TOKENS.input_height,
                                                        ))
                                                        .align(egui::Align2::LEFT_CENTER),
                                                    )
                                                    .changed()
                                                }) {
                                                    self.dirty = true;
                                                }

                                                prop_block(ui, "Header", |ui| {
                                                    if m3_checkbox(ui, &mut table.header, "Header")
                                                        .changed()
                                                    {
                                                        self.dirty = true;
                                                    }
                                                    let bold_header = ui.add_enabled(
                                                        table.header,
                                                        egui::Checkbox::new(
                                                            &mut table.header_bold,
                                                            "Bold header",
                                                        ),
                                                    );
                                                    focus_ring(ui, &bold_header, TOKENS.radius_xs);
                                                    if bold_header.changed() {
                                                        self.dirty = true;
                                                    }
                                                });
                                                prop_row(ui, "Header fill", |ui| {
                                                    let mut fill_on = table.header_fill.is_some();
                                                    if m3_checkbox(ui, &mut fill_on, "Fill")
                                                        .changed()
                                                    {
                                                        table.header_fill = fill_on
                                                            .then(|| "#E8EEF5".to_string());
                                                        self.dirty = true;
                                                    }
                                                    if let Some(fill) = table.header_fill.as_mut()
                                                    {
                                                        let width = ui.available_width();
                                                        if ui
                                                            .add(
                                                                egui::TextEdit::singleline(fill)
                                                                    .desired_width(f32::INFINITY)
                                                                    .min_size(egui::vec2(
                                                                        width,
                                                                        TOKENS.input_height,
                                                                    ))
                                                                    .align(
                                                                        egui::Align2::LEFT_CENTER,
                                                                    ),
                                                            )
                                                            .changed()
                                                        {
                                                            self.dirty = true;
                                                        }
                                                    }
                                                });
                                                prop_row(ui, "Grid lines", |ui| {
                                                    let mut grid_on = table.grid.is_some();
                                                    if m3_checkbox(ui, &mut grid_on, "Lines")
                                                        .changed()
                                                    {
                                                        table.grid =
                                                            grid_on.then(|| "#9AA4B2".to_string());
                                                        self.dirty = true;
                                                    }
                                                    if let Some(grid) = table.grid.as_mut() {
                                                        let width = ui.available_width();
                                                        if ui
                                                            .add(
                                                                egui::TextEdit::singleline(grid)
                                                                    .desired_width(f32::INFINITY)
                                                                    .min_size(egui::vec2(
                                                                        width,
                                                                        TOKENS.input_height,
                                                                    ))
                                                                    .align(
                                                                        egui::Align2::LEFT_CENTER,
                                                                    ),
                                                            )
                                                            .changed()
                                                        {
                                                            self.dirty = true;
                                                        }
                                                    }
                                                });
                                                if prop_row(ui, "Row height", |ui| {
                                                    prop_drag_value(
                                                        ui,
                                                        egui::DragValue::new(&mut table.row_height)
                                                            .speed(0.1)
                                                            .range(0.0..=100.0)
                                                            .suffix(" mm"),
                                                    )
                                                    .changed()
                                                }) {
                                                    self.dirty = true;
                                                }
                                                if prop_row(ui, "Padding", |ui| {
                                                    prop_drag_value(
                                                        ui,
                                                        egui::DragValue::new(&mut table.pad)
                                                            .speed(0.1)
                                                            .range(0.0..=20.0)
                                                            .suffix(" mm"),
                                                    )
                                                    .changed()
                                                }) {
                                                    self.dirty = true;
                                                }

                                                prop_section_gap(ui);
                                                if section_header(
                                                    ui,
                                                    TOKENS.surface_container_high,
                                                    icon,
                                                    "Columns",
                                                    HeaderSlot::count_action(
                                                        table.columns.len(),
                                                        ("Add", "Add a column"),
                                                    ),
                                                ) {
                                                    table.columns.push(TableColumn {
                                                        title: format!(
                                                            "Column {}",
                                                            table.columns.len() + 1
                                                        ),
                                                        width: 0.0,
                                                        field: String::new(),
                                                    });
                                                    for row in &mut table.rows {
                                                        row.push(String::new());
                                                    }
                                                    self.dirty = true;
                                                }
                                                let mut remove_column = None;
                                                let column_count = table.columns.len();
                                                egui::ScrollArea::horizontal()
                                                    .id_salt("table-column-scroll")
                                                    .show(ui, |ui| {
                                                        egui::Grid::new("table-column-grid")
                                                            .num_columns(4)
                                                            .spacing([
                                                                TOKENS.group_gap,
                                                                TOKENS.group_gap,
                                                            ])
                                                            .show(ui, |ui| {
                                                                for header in
                                                                    ["Title", "Width", "Field", ""]
                                                                {
                                                                    ui.label(
                                                                        egui::RichText::new(header)
                                                                            .size(
                                                                                TOKENS.body_small,
                                                                            )
                                                                            .strong()
                                                                            .color(
                                                                                TOKENS.on_surface_variant,
                                                                            ),
                                                                    );
                                                                }
                                                                ui.end_row();
                                                                for (index, column) in table
                                                                    .columns
                                                                    .iter_mut()
                                                                    .enumerate()
                                                                {
                                                                    if ui
                                                                        .add(
                                                                            egui::TextEdit::singleline(
                                                                                &mut column.title,
                                                                            )
                                                                            .desired_width(110.0)
                                                                            .min_size(egui::vec2(
                                                                                110.0,
                                                                                TOKENS.input_height,
                                                                            ))
                                                                            .align(
                                                                                egui::Align2::LEFT_CENTER,
                                                                            ),
                                                                        )
                                                                        .changed()
                                                                    {
                                                                        self.dirty = true;
                                                                    }
                                                                    if ui
                                                                        .add(
                                                                            egui::DragValue::new(
                                                                                &mut column.width,
                                                                            )
                                                                            .speed(0.5)
                                                                            .range(0.0..=1000.0)
                                                                            .suffix(" mm")
                                                                            .min_size(egui::vec2(
                                                                                90.0,
                                                                                TOKENS.input_height,
                                                                            )),
                                                                        )
                                                                        .changed()
                                                                    {
                                                                        self.dirty = true;
                                                                    }
                                                                    if ui
                                                                        .add(
                                                                            egui::TextEdit::singleline(
                                                                                &mut column.field,
                                                                            )
                                                                            .desired_width(80.0)
                                                                            .min_size(egui::vec2(
                                                                                80.0,
                                                                                TOKENS.input_height,
                                                                            ))
                                                                            .align(
                                                                                egui::Align2::LEFT_CENTER,
                                                                            ),
                                                                        )
                                                                        .changed()
                                                                    {
                                                                        self.dirty = true;
                                                                    }
                                                                    ui.add_enabled_ui(
                                                                        column_count > 1,
                                                                        |ui| {
                                                                            if panel_button(
                                                                                ui, "Delete",
                                                                            )
                                                                            .on_hover_text(
                                                                                "Delete column",
                                                                            )
                                                                            .clicked()
                                                                            {
                                                                                remove_column =
                                                                                    Some(index);
                                                                            }
                                                                        },
                                                                    );
                                                                    ui.end_row();
                                                                }
                                                            });
                                                    });
                                                if let Some(index) = remove_column {
                                                    table.columns.remove(index);
                                                    for row in &mut table.rows {
                                                        if index < row.len() {
                                                            row.remove(index);
                                                        }
                                                    }
                                                    self.dirty = true;
                                                }

                                                prop_section_gap(ui);
                                                if section_header(
                                                    ui,
                                                    TOKENS.surface_container_high,
                                                    icon,
                                                    "Rows",
                                                    HeaderSlot::count_action(
                                                        table.rows.len(),
                                                        ("Add", "Add a row"),
                                                    ),
                                                ) {
                                                    table.rows.push(vec![
                                                        String::new();
                                                        table.columns.len()
                                                    ]);
                                                    self.dirty = true;
                                                }
                                                let mut remove_row = None;
                                                egui::ScrollArea::horizontal()
                                                    .id_salt("table-row-scroll")
                                                    .max_height(220.0)
                                                    .show(ui, |ui| {
                                                        egui::Grid::new("table-row-grid")
                                                            .num_columns(table.columns.len() + 2)
                                                            .spacing([
                                                                TOKENS.group_gap,
                                                                TOKENS.group_gap,
                                                            ])
                                                            .show(ui, |ui| {
                                                                ui.label(
                                                                    egui::RichText::new("#")
                                                                        .size(TOKENS.body_small)
                                                                        .strong()
                                                                        .color(
                                                                            TOKENS
                                                                                .on_surface_variant,
                                                                        ),
                                                                );
                                                                for column in &table.columns {
                                                                    ui.label(
                                                                        egui::RichText::new(
                                                                            &column.title,
                                                                        )
                                                                        .size(TOKENS.body_small)
                                                                        .strong()
                                                                        .color(
                                                                            TOKENS
                                                                                .on_surface_variant,
                                                                        ),
                                                                    );
                                                                }
                                                                ui.label("");
                                                                ui.end_row();
                                                                for row_index in
                                                                    0..table.rows.len()
                                                                {
                                                                    ui.label(
                                                                        egui::RichText::new(
                                                                            (row_index + 1)
                                                                                .to_string(),
                                                                        )
                                                                        .size(TOKENS.body_small)
                                                                        .monospace()
                                                                        .color(
                                                                            TOKENS
                                                                                .on_surface_variant,
                                                                        ),
                                                                    );
                                                                    for column_index in
                                                                        0..table.columns.len()
                                                                    {
                                                                        if let Some(cell) = table
                                                                            .rows[row_index]
                                                                            .get_mut(column_index)
                                                                        {
                                                                            if ui
                                                                                .add(
                                                                                    egui::TextEdit::singleline(cell)
                                                                                        .desired_width(76.0)
                                                                                        .min_size(egui::vec2(76.0, TOKENS.input_height))
                                                                                        .align(egui::Align2::LEFT_CENTER),
                                                                                )
                                                                                .changed()
                                                                            {
                                                                                self.dirty = true;
                                                                            }
                                                                        } else {
                                                                            ui.label("");
                                                                        }
                                                                    }
                                                                    if panel_button(ui, "Delete")
                                                                        .on_hover_text("Delete row")
                                                                        .clicked()
                                                                    {
                                                                        remove_row = Some(row_index);
                                                                    }
                                                                    ui.end_row();
                                                                }
                                                            });
                                                    });
                                                if let Some(index) = remove_row {
                                                    table.rows.remove(index);
                                                    self.dirty = true;
                                                }
                                            });
                                    }
                                    _ => {
                                        ui.label(empty_hint(
                                            "No editable properties in this milestone.",
                                        ));
                                    }
                                }
                            }
                        } else if self.selected.is_empty() {
                            section_header(
                                ui,
                                TOKENS.surface_container_high,
                                Icon::Document,
                                "Document",
                                HeaderSlot::NONE,
                            );
                            if prop_row(ui, "Width", |ui| {
                                prop_drag_value(
                                    ui,
                                    egui::DragValue::new(&mut self.doc.page.w)
                                        .speed(0.5)
                                        .suffix(" mm"),
                                )
                                .changed()
                            }) {
                                self.dirty = true;
                            }
                            if prop_row(ui, "Height", |ui| {
                                prop_drag_value(
                                    ui,
                                    egui::DragValue::new(&mut self.doc.page.h)
                                        .speed(0.5)
                                        .suffix(" mm"),
                                )
                                .changed()
                            }) {
                                self.dirty = true;
                            }
                            if prop_row(ui, "Background", |ui| {
                                prop_text(ui, &mut self.doc.page.bg).changed()
                            }) {
                                self.dirty = true;
                            }

                            prop_section_gap(ui);
                            section_header(
                                ui,
                                TOKENS.surface_container_high,
                                Icon::Master,
                                "Master page",
                                HeaderSlot::NONE,
                            );
                            let master_path = self
                                .master_path
                                .clone()
                                .unwrap_or_else(|| "(none)".to_string());
                            ui.label(
                                egui::RichText::new(master_path)
                                    .size(TOKENS.body_small)
                                    .color(TOKENS.on_surface_variant),
                            );
                            ui.horizontal(|ui| {
                                if panel_tonal_button(ui, "Set master…").clicked() {
                                    self.set_master_dialog();
                                }
                                ui.add_enabled_ui(self.master.is_some(), |ui| {
                                    if panel_button(ui, "Clear").clicked() {
                                        self.master = None;
                                        self.master_path = None;
                                        self.dirty = true;
                                        self.status = "Master cleared".to_string();
                                    }
                                });
                            });

                            prop_section_gap(ui);
                            section_header(
                                ui,
                                TOKENS.surface_container_high,
                                Icon::Variables,
                                "Variables",
                                HeaderSlot::count(self.doc.variables.len()),
                            );
                            let mut changed = false;
                            let mut remove = None;
                            for (index, variable) in self.doc.variables.iter_mut().enumerate() {
                                let gap = TOKENS.group_gap;
                                let remove_width = TOKENS.icon_hit;

                                let available = ui.available_width();
                                // The name column lines up with the property
                                // grid and shrinks first; the value column
                                // takes the rest, so the row never overflows.
                                let name_width = TOKENS
                                    .prop_label_width
                                    .min(available - remove_width - gap * 2.0 - 96.0)
                                    .max(48.0);
                                let value_width =
                                    (available - name_width - remove_width - gap * 2.0).max(40.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                                    changed |= ui
                                        .add(
                                            egui::TextEdit::singleline(&mut variable.name)
                                                .desired_width(name_width)
                                                .min_size(egui::vec2(
                                                    name_width,
                                                    TOKENS.input_height,
                                                ))
                                                .align(egui::Align2::LEFT_CENTER),
                                        )
                                        .changed();
                                    changed |= ui
                                        .add(
                                            egui::TextEdit::singleline(&mut variable.value)
                                                .desired_width(value_width)
                                                .min_size(egui::vec2(
                                                    value_width,
                                                    TOKENS.input_height,
                                                ))
                                                .align(egui::Align2::LEFT_CENTER),
                                        )
                                        .changed();
                                    if m3_icon_button(
                                        ui,
                                        Icon::Close,
                                        TOKENS.surface_container_high,
                                        false,
                                        "Remove this variable",
                                    )
                                    .clicked()
                                    {
                                        remove = Some(index);
                                    }
                                });
                            }
                            if let Some(index) = remove {
                                self.doc.variables.remove(index);
                                changed = true;
                            }
                            if panel_tonal_button(ui, "+ Variable").clicked() {
                                self.doc.variables.push(Variable {
                                    name: "NAME".to_string(),
                                    value: "value".to_string(),
                                });
                                changed = true;
                            }
                            if changed {
                                self.dirty = true;
                            }
                            ui.label(empty_hint("Use {NAME} in text, barcode or QR values."));
                        } else {
                            ui.label(empty_hint(
                                "Group the selection, align, distribute or reorder it above.",
                            ));
                        }
                    });
            });

        let canvas_clip = egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(TOKENS.canvas_pasteboard)
                    .inner_margin(egui::Margin::same(0)),
            )
            .show(ui, |ui| {
                let outer = ui.available_rect_before_wrap();
                // Where the canvas is visible; popup frost is clipped to it.
                let mut canvas_clip = egui::Rect::NOTHING;
                self.cursor_mm = None;
                if let Some(err) = self.error.clone() {
                    empty_state(
                        ui,
                        Icon::Error,
                        "This label could not be rendered",
                        &err,
                        None,
                    );
                } else if let Some(texture) = self.texture.clone() {
                    // The rulers are pinned to the canvas edges, so the scroll
                    // viewport starts below and right of the ruler strips.
                    let ruler = if self.show_rulers {
                        TOKENS.ruler_thickness
                    } else {
                        0.0
                    };
                    let viewport =
                        egui::Rect::from_min_max(outer.min + egui::vec2(ruler, ruler), outer.max);
                    canvas_clip = viewport;
                    let selection_mm = self.resizable_bounds();
                    let page_rect = ui
                        .scope_builder(
                            egui::UiBuilder::new()
                                .id_salt("canvas-viewport")
                                .max_rect(viewport),
                            |ui| {
                                let canvas = ui.available_size();
                                if self.zoom_mode == ZoomMode::Fit
                                    && (self.fit_viewport - canvas).length() > 0.5
                                {
                                    // Leave room for the scroll bars so a
                                    // fitted label never scrolls.
                                    let bar = ui.style().spacing.scroll.bar_width;
                                    self.zoom = fit_zoom(
                                        canvas,
                                        self.texture_size,
                                        TOKENS.canvas_padding * 2.0 + bar,
                                    );
                                    self.fit_viewport = canvas;
                                }
                                let size = self.texture_size * self.zoom;
                                let pad = TOKENS.canvas_padding;
                                // A label smaller than the canvas sits in the
                                // middle of it instead of in the corner.
                                let offset =
                                    center_offset(canvas, size + egui::vec2(2.0 * pad, 2.0 * pad));
                                egui::ScrollArea::both()
                                    .id_salt("canvas-scroll")
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        let page_rect = egui::Rect::from_min_size(
                                            ui.cursor().min + egui::vec2(pad, pad) + offset,
                                            size,
                                        );
                                        self.canvas_page_rect = page_rect;
                                        ui.painter().add(TOKENS.shadow_page.as_shape(
                                            page_rect,
                                            egui::CornerRadius::same(TOKENS.radius_none),
                                        ));
                                        ui.painter().rect_filled(
                                            page_rect,
                                            egui::CornerRadius::same(TOKENS.radius_none),
                                            TOKENS.page_fill,
                                        );
                                        ui.add_space(pad + offset.y);
                                        ui.horizontal(|ui| {
                                            ui.add_space(pad + offset.x);
                                            let response = ui.add(
                                                egui::Image::new((texture.id(), size))
                                                    .sense(egui::Sense::click_and_drag()),
                                            );
                                            let mm_per_px_x = self.doc.page.w / size.x as f64;
                                            let mm_per_px_y = self.doc.page.h / size.y as f64;
                                            let px_per_mm_x = mm_per_px_x.recip();
                                            let px_per_mm_y = mm_per_px_y.recip();
                                            if response.drag_started() {
                                                let pointer = response.interact_pointer_pos();
                                                let pointer_mm = pointer.map(|pointer| {
                                                    let local = pointer - response.rect.min;
                                                    (
                                                        local.x as f64 * mm_per_px_x,
                                                        local.y as f64 * mm_per_px_y,
                                                    )
                                                });
                                                let resize_handle =
                                                    pointer_mm.and_then(|(x, y)| {
                                                        self.resizable_bounds().and_then(|bounds| {
                                                            let tolerance =
                                                                8.0 * mm_per_px_x.max(mm_per_px_y);
                                                            Self::handle_at(bounds, x, y, tolerance)
                                                        })
                                                    });
                                                if let Some(handle) = resize_handle {
                                                    let bounds = self.resizable_bounds().unwrap();
                                                    let origins = self
                                                        .movable_selection()
                                                        .into_iter()
                                                        .filter_map(|index| {
                                                            let base = self
                                                                .doc
                                                                .elements
                                                                .get(index)?
                                                                .base();
                                                            Some((
                                                                index, base.x, base.y, base.w,
                                                                base.h,
                                                            ))
                                                        })
                                                        .collect();
                                                    self.undo.push(before.clone());
                                                    if self.undo.len() > 100 {
                                                        self.undo.remove(0);
                                                    }
                                                    self.redo.clear();
                                                    self.resize = Some(ResizeState {
                                                        handle,
                                                        bounds,
                                                        origins,
                                                    });
                                                    self.dragging = true;
                                                } else {
                                                    let hit = pointer_mm.and_then(|(x, y)| {
                                                        Self::hit_test(&self.doc, x, y)
                                                    });
                                                    match hit {
                                                        Some(index) => {
                                                            if !self.selected.contains(&index) {
                                                                self.select_only(index);
                                                            }
                                                            if !self.movable_selection().is_empty()
                                                            {
                                                                self.undo.push(before.clone());
                                                                if self.undo.len() > 100 {
                                                                    self.undo.remove(0);
                                                                }
                                                                self.redo.clear();
                                                            }
                                                        }
                                                        None => {
                                                            if let Some((x, y)) = pointer_mm {
                                                                let add = ui.input(|i| {
                                                                    i.modifiers.shift
                                                                        || i.modifiers.ctrl
                                                                });
                                                                if x >= 0.0
                                                                    && y >= 0.0
                                                                    && x <= self.doc.page.w
                                                                    && y <= self.doc.page.h
                                                                {
                                                                    if !add {
                                                                        self.selected.clear();
                                                                    }
                                                                    self.marquee = Some(Marquee {
                                                                        start: (x, y),
                                                                        current: (x, y),
                                                                        add,
                                                                        base: self.selected.clone(),
                                                                    });
                                                                } else if !add {
                                                                    self.selected.clear();
                                                                }
                                                            }
                                                        }
                                                    }
                                                    self.dragging = true;
                                                }
                                            }
                                            if response.dragged() {
                                                if let Some(resize) = &self.resize {
                                                    let (handle, bounds, origins) = (
                                                        resize.handle,
                                                        resize.bounds,
                                                        resize.origins.clone(),
                                                    );
                                                    if let Some(pointer) =
                                                        response.interact_pointer_pos()
                                                    {
                                                        let local = pointer - response.rect.min;
                                                        self.apply_resize(
                                                            handle,
                                                            bounds,
                                                            &origins,
                                                            local.x as f64 * mm_per_px_x,
                                                            local.y as f64 * mm_per_px_y,
                                                        );
                                                    }
                                                } else if let Some(marquee) = &mut self.marquee
                                                    && let Some(pointer) =
                                                        response.interact_pointer_pos()
                                                {
                                                    let local = pointer - response.rect.min;
                                                    marquee.current = (
                                                        local.x as f64 * mm_per_px_x,
                                                        local.y as f64 * mm_per_px_y,
                                                    );
                                                }
                                                if self.resize.is_some() {
                                                    // Resize is applied above.
                                                } else if let Some(marquee) = &self.marquee {
                                                    let (start, current, add, base) = (
                                                        marquee.start,
                                                        marquee.current,
                                                        marquee.add,
                                                        marquee.base.clone(),
                                                    );
                                                    let x0 = start.0.min(current.0);
                                                    let y0 = start.1.min(current.1);
                                                    let x1 = start.0.max(current.0);
                                                    let y1 = start.1.max(current.1);
                                                    let mut selection =
                                                        if add { base } else { Vec::new() };
                                                    if (x1 - x0).abs() > 0.01
                                                        || (y1 - y0).abs() > 0.01
                                                    {
                                                        for (index, element) in
                                                            self.doc.elements.iter().enumerate()
                                                        {
                                                            let b = element.base();
                                                            if b.hidden || b.locked {
                                                                continue;
                                                            }
                                                            if x0 < b.x + b.w
                                                                && x1 > b.x
                                                                && y0 < b.y + b.h
                                                                && y1 > b.y
                                                            {
                                                                for member in Self::group_members(
                                                                    &self.doc, index,
                                                                ) {
                                                                    if !selection.contains(&member)
                                                                    {
                                                                        selection.push(member);
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                    self.selected = selection;
                                                    self.normalize_selection();
                                                } else {
                                                    let delta = response.drag_delta();
                                                    let dx = delta.x as f64 * mm_per_px_x;
                                                    let dy = delta.y as f64 * mm_per_px_y;
                                                    let moving = self.movable_selection();
                                                    if !moving.is_empty() {
                                                        let (dx, dy) = if self.snap {
                                                            Self::snap_delta(
                                                                &self.doc,
                                                                &moving,
                                                                dx,
                                                                dy,
                                                                self.grid_mm,
                                                            )
                                                        } else {
                                                            (dx, dy)
                                                        };
                                                        for index in moving {
                                                            let base =
                                                                self.doc.elements[index].base_mut();
                                                            base.x += dx;
                                                            base.y += dy;
                                                        }
                                                        self.dirty = true;
                                                    }
                                                }
                                            }
                                            if response.drag_stopped() {
                                                self.dragging = false;
                                                self.marquee = None;
                                                self.resize = None;
                                                // The picture has stopped moving; the
                                                // frost catches up once it has been
                                                // still for FROST_HOLD.
                                                self.frost_resume_at =
                                                    Some(std::time::Instant::now() + FROST_HOLD);
                                                ui.ctx().request_repaint_after(FROST_HOLD);
                                            }
                                            if response.clicked()
                                                && let Some(pointer) =
                                                    response.interact_pointer_pos()
                                            {
                                                let local = pointer - response.rect.min;
                                                let x = local.x as f64 * mm_per_px_x;
                                                let y = local.y as f64 * mm_per_px_y;
                                                let add = ui.input(|i| {
                                                    i.modifiers.shift || i.modifiers.ctrl
                                                });
                                                match Self::hit_test(&self.doc, x, y) {
                                                    Some(index) => {
                                                        if add {
                                                            self.toggle_select(index);
                                                        } else {
                                                            self.select_only(index);
                                                        }
                                                    }
                                                    None => {
                                                        if !add {
                                                            self.selected.clear();
                                                        }
                                                    }
                                                }
                                            }

                                            let painter = ui.painter();
                                            let rect = response.rect;
                                            let px_x = px_per_mm_x as f32;
                                            let px_y = px_per_mm_y as f32;
                                            self.cursor_mm = response.hover_pos().map(|pointer| {
                                                let local = pointer - rect.min;
                                                (
                                                    local.x as f64 * mm_per_px_x,
                                                    local.y as f64 * mm_per_px_y,
                                                )
                                            });
                                            // Hover: outline the object a click
                                            // would select.
                                            if !self.dragging
                                                && self.marquee.is_none()
                                                && self.resize.is_none()
                                                && let Some(pointer) = response.hover_pos()
                                            {
                                                let local = pointer - rect.min;
                                                let hit = Self::hit_test(
                                                    &self.doc,
                                                    local.x as f64 * mm_per_px_x,
                                                    local.y as f64 * mm_per_px_y,
                                                );
                                                if let Some(index) = hit
                                                    .filter(|index| !self.selected.contains(index))
                                                {
                                                    let base = self.doc.elements[index].base();
                                                    let hover = egui::Rect::from_min_max(
                                                        egui::pos2(
                                                            rect.left() + base.x as f32 * px_x,
                                                            rect.top() + base.y as f32 * px_y,
                                                        ),
                                                        egui::pos2(
                                                            rect.left()
                                                                + (base.x + base.w) as f32 * px_x,
                                                            rect.top()
                                                                + (base.y + base.h) as f32 * px_y,
                                                        ),
                                                    );
                                                    painter.rect_stroke(
                                                        hover,
                                                        egui::CornerRadius::same(
                                                            TOKENS.radius_none,
                                                        ),
                                                        egui::Stroke::new(1.0, TOKENS.hover_stroke),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                }
                                            }
                                            painter.rect_stroke(
                                                rect,
                                                egui::CornerRadius::same(TOKENS.radius_none),
                                                egui::Stroke::new(1.0, TOKENS.outline_variant),
                                                egui::StrokeKind::Inside,
                                            );
                                            if self.show_grid && self.grid_mm > 0.0 {
                                                let step_x = self.grid_mm * px_per_mm_x;
                                                let step_y = self.grid_mm * px_per_mm_y;
                                                let px_x = px_per_mm_x as f32;
                                                let px_y = px_per_mm_y as f32;
                                                // Grid lines stop at every
                                                // object they would cross, so
                                                // the grid never sits on top
                                                // of label content.
                                                let objects: Vec<egui::Rect> = self
                                                    .doc
                                                    .elements
                                                    .iter()
                                                    .filter(|element| !element.base().hidden)
                                                    .filter_map(|element| {
                                                        let base = element.base();
                                                        (base.w > 0.0 && base.h > 0.0).then(|| {
                                                            egui::Rect::from_min_max(
                                                                egui::pos2(
                                                                    rect.left()
                                                                        + base.x as f32 * px_x,
                                                                    rect.top()
                                                                        + base.y as f32 * px_y,
                                                                ),
                                                                egui::pos2(
                                                                    rect.left()
                                                                        + (base.x + base.w) as f32
                                                                            * px_x,
                                                                    rect.top()
                                                                        + (base.y + base.h) as f32
                                                                            * px_y,
                                                                ),
                                                            )
                                                        })
                                                    })
                                                    .collect();
                                                let mut covered: Vec<(f32, f32)> =
                                                    Vec::with_capacity(objects.len());
                                                let mut spans: Vec<(f32, f32)> =
                                                    Vec::with_capacity(objects.len() + 1);
                                                if step_x >= 4.0 {
                                                    let mut mm = 0.0;
                                                    let mut line = 0usize;
                                                    while mm <= self.doc.page.w + 1e-6 {
                                                        let x = rect.left() + mm as f32 * px_x;
                                                        let color = if line.is_multiple_of(5) {
                                                            TOKENS.grid_major
                                                        } else {
                                                            TOKENS.grid_minor
                                                        };
                                                        let stroke = egui::Stroke::new(0.5, color);
                                                        covered.clear();
                                                        for object in &objects {
                                                            if x >= object.left() - 1.0
                                                                && x <= object.right() + 1.0
                                                            {
                                                                covered.push((
                                                                    object.top() - 1.0,
                                                                    object.bottom() + 1.0,
                                                                ));
                                                            }
                                                        }
                                                        uncovered_spans(
                                                            &mut covered,
                                                            rect.top(),
                                                            rect.bottom(),
                                                            &mut spans,
                                                        );
                                                        for &(from, to) in &spans {
                                                            painter.line_segment(
                                                                [
                                                                    egui::pos2(x, from),
                                                                    egui::pos2(x, to),
                                                                ],
                                                                stroke,
                                                            );
                                                        }
                                                        mm += self.grid_mm;
                                                        line += 1;
                                                    }
                                                }
                                                if step_y >= 4.0 {
                                                    let mut mm = 0.0;
                                                    let mut line = 0usize;
                                                    while mm <= self.doc.page.h + 1e-6 {
                                                        let y = rect.top() + mm as f32 * px_y;
                                                        let color = if line.is_multiple_of(5) {
                                                            TOKENS.grid_major
                                                        } else {
                                                            TOKENS.grid_minor
                                                        };
                                                        let stroke = egui::Stroke::new(0.5, color);
                                                        covered.clear();
                                                        for object in &objects {
                                                            if y >= object.top() - 1.0
                                                                && y <= object.bottom() + 1.0
                                                            {
                                                                covered.push((
                                                                    object.left() - 1.0,
                                                                    object.right() + 1.0,
                                                                ));
                                                            }
                                                        }
                                                        uncovered_spans(
                                                            &mut covered,
                                                            rect.left(),
                                                            rect.right(),
                                                            &mut spans,
                                                        );
                                                        for &(from, to) in &spans {
                                                            painter.line_segment(
                                                                [
                                                                    egui::pos2(from, y),
                                                                    egui::pos2(to, y),
                                                                ],
                                                                stroke,
                                                            );
                                                        }
                                                        mm += self.grid_mm;
                                                        line += 1;
                                                    }
                                                }
                                            }
                                            if let Some(marquee) = &self.marquee {
                                                let to_screen = |(x, y): (f64, f64)| {
                                                    egui::pos2(
                                                        rect.left() + x as f32 * px_per_mm_x as f32,
                                                        rect.top() + y as f32 * px_per_mm_y as f32,
                                                    )
                                                };
                                                let area = egui::Rect::from_two_pos(
                                                    to_screen(marquee.start),
                                                    to_screen(marquee.current),
                                                );
                                                painter.rect_filled(
                                                    area,
                                                    egui::CornerRadius::same(TOKENS.radius_none),
                                                    TOKENS.marquee_fill,
                                                );
                                                painter.rect_stroke(
                                                    area,
                                                    egui::CornerRadius::same(TOKENS.radius_none),
                                                    egui::Stroke::new(1.0, TOKENS.marquee_stroke),
                                                    egui::StrokeKind::Inside,
                                                );
                                            }
                                            if let Some(bounds) = self.resizable_bounds() {
                                                let to_screen = |(x, y): (f64, f64)| {
                                                    egui::pos2(
                                                        rect.left() + x as f32 * px_per_mm_x as f32,
                                                        rect.top() + y as f32 * px_per_mm_y as f32,
                                                    )
                                                };
                                                let (x0, y0, x1, y1) = bounds;
                                                let selection = egui::Rect::from_min_max(
                                                    to_screen((x0, y0)),
                                                    to_screen((x1, y1)),
                                                );
                                                painter.rect_filled(
                                                    selection,
                                                    egui::CornerRadius::same(TOKENS.radius_none),
                                                    TOKENS.selection_fill,
                                                );
                                                painter.rect_stroke(
                                                    selection,
                                                    egui::CornerRadius::same(TOKENS.radius_none),
                                                    egui::Stroke::new(2.0, TOKENS.selection_stroke),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let mx = (x0 + x1) / 2.0;
                                                let my = (y0 + y1) / 2.0;
                                                for point in [
                                                    (x0, y0),
                                                    (mx, y0),
                                                    (x1, y0),
                                                    (x1, my),
                                                    (x1, y1),
                                                    (mx, y1),
                                                    (x0, y1),
                                                    (x0, my),
                                                ] {
                                                    let handle = egui::Rect::from_center_size(
                                                        to_screen(point),
                                                        egui::vec2(
                                                            TOKENS.selection_handle,
                                                            TOKENS.selection_handle,
                                                        ),
                                                    );
                                                    painter.rect_filled(
                                                        handle,
                                                        egui::CornerRadius::same(TOKENS.radius_xs),
                                                        TOKENS.selection_handle_fill,
                                                    );
                                                    painter.rect_stroke(
                                                        handle,
                                                        egui::CornerRadius::same(TOKENS.radius_xs),
                                                        egui::Stroke::new(
                                                            1.5,
                                                            TOKENS.selection_stroke,
                                                        ),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                }
                                                // Size badge: the selection's
                                                // extent in mm, kept inside
                                                // the viewport.
                                                let galley = painter.layout_no_wrap(
                                                    format!("{:.1} × {:.1} mm", x1 - x0, y1 - y0),
                                                    egui::FontId::proportional(TOKENS.body_small),
                                                    TOKENS.on_primary,
                                                );
                                                let badge_size =
                                                    galley.size() + egui::vec2(12.0, 6.0);
                                                let clip = ui.clip_rect();
                                                let left = selection.left().clamp(
                                                    clip.left() + 4.0,
                                                    (clip.right() - badge_size.x - 4.0)
                                                        .max(clip.left() + 4.0),
                                                );
                                                let above = selection.top() - badge_size.y - 4.0;
                                                let top = if above >= clip.top() + 4.0 {
                                                    above
                                                } else {
                                                    selection.bottom() + 4.0
                                                };
                                                let badge = egui::Rect::from_min_size(
                                                    egui::pos2(left, top),
                                                    badge_size,
                                                );
                                                painter.rect_filled(
                                                    badge,
                                                    egui::CornerRadius::same(TOKENS.radius_xs),
                                                    TOKENS.primary,
                                                );
                                                painter.galley(
                                                    badge.min + egui::vec2(6.0, 3.0),
                                                    galley,
                                                    TOKENS.on_primary,
                                                );
                                            }
                                            rect
                                        })
                                        .inner
                                    })
                                    .inner
                            },
                        )
                        .inner;
                    if self.show_rulers {
                        draw_rulers(
                            ui,
                            outer,
                            viewport,
                            page_rect,
                            (self.doc.page.w, self.doc.page.h),
                            selection_mm,
                        );
                    }
                }
                // Snackbars float over the canvas; a finished or failed job
                // says so without the user watching the status bar.
                let mut dismiss = false;
                if let Some(toast) = &self.toast {
                    if toast.expired() {
                        dismiss = true;
                    } else {
                        let remaining =
                            TOKENS.toast_duration - toast.shown_at.elapsed().as_secs_f32();
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_secs_f32(
                                remaining.max(0.05),
                            ));
                        dismiss = show_toast(ui, outer, toast, frost, self.canvas_page_rect);
                    }
                }
                if dismiss {
                    self.toast = None;
                }
                canvas_clip
            })
            .inner;

        if self.status != self.last_status {
            if toastable(&self.status) {
                self.toast = Some(Toast::new(&self.status));
            }
            self.last_status.clone_from(&self.status);
        }
        let ctx = ui.ctx().clone();
        // The scrim is painted before the dialogs, so it stays under them.
        let opacity = dialog_scrim(
            &ctx,
            self.batch.open || self.export.open || self.print.open,
            frost,
            self.canvas_page_rect,
        );
        self.show_batch_window(&ctx, opacity);
        self.show_export_window(&ctx, opacity);
        self.show_print_window(&ctx, opacity);
        paint_popup_frost(&ctx, frost, self.canvas_page_rect, canvas_clip);
        if self.dirty && !self.in_history && !self.dragging {
            self.undo.push(before);
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        if self.dirty {
            self.autosave();
            ui.ctx().request_repaint();
        }
        self.in_history = false;
    }
}

#[cfg(test)]
mod batch_tests {
    use super::read_batch_table;

    #[test]
    fn reads_csv_and_xlsx_batch_sources() {
        let csv_path = std::env::temp_dir().join("labelforge-batch-test.csv");
        std::fs::write(&csv_path, "MODEL,NAME\nA,Alpha\nB,Beta\n").unwrap();
        let (headers, rows) = read_batch_table(&csv_path).unwrap();
        assert_eq!(headers, ["MODEL", "NAME"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].get("NAME").map(String::as_str), Some("Beta"));
        let _ = std::fs::remove_file(&csv_path);

        let xlsx_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/multisheet.xlsx");
        let (headers, rows) = read_batch_table(&xlsx_path).unwrap();
        assert!(!headers.is_empty());
        assert!(!rows.is_empty());
    }
}

#[cfg(test)]
mod layout_tests {
    use super::{
        StatusDensity, StatusKind, TOKENS, TabMode, ToolbarLayout, center_offset, fit_zoom,
        nearest_dpi, status_density, status_kind, tab_mode, toastable, toolbar_layout,
        uncovered_spans,
    };
    use eframe::egui;

    fn relative_luminance(color: egui::Color32) -> f32 {
        let channel = |value: u8| {
            let value = value as f32 / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    fn contrast_ratio(a: egui::Color32, b: egui::Color32) -> f32 {
        let (first, second) = (relative_luminance(a), relative_luminance(b));
        (first.max(second) + 0.05) / (first.min(second) + 0.05)
    }

    /// Composites a translucent `front` over an opaque `back`, the way the
    /// painter lays a glass fill over what is behind it. `Color32` is
    /// premultiplied, so `front` already carries its own alpha in its
    /// channels and only the backdrop is scaled.
    fn over(front: egui::Color32, back: egui::Color32) -> egui::Color32 {
        let inverse = 255 - front.a() as u32;
        let mix = |front: u8, back: u8| -> u8 {
            (front as u32 + (back as u32 * inverse + 127) / 255).min(255) as u8
        };
        egui::Color32::from_rgb(
            mix(front.r(), back.r()),
            mix(front.g(), back.g()),
            mix(front.b(), back.b()),
        )
    }

    #[test]
    fn status_colors_meet_text_contrast() {
        for color in [
            StatusKind::Info.color(),
            StatusKind::Success.color(),
            StatusKind::Warning.color(),
            StatusKind::Error.color(),
        ] {
            for surface in [TOKENS.surface_container, TOKENS.surface_container_high] {
                let ratio = contrast_ratio(color, surface);
                assert!(
                    ratio >= 4.5,
                    "status color {color:?} on {surface:?} is {ratio:.2}:1"
                );
            }
        }
    }

    #[test]
    fn status_kind_classifies_messages() {
        assert_eq!(status_kind("Ready"), StatusKind::Info);
        assert_eq!(status_kind("Saved samples/a.json"), StatusKind::Success);
        assert_eq!(
            status_kind("Recovered out/autosave.json"),
            StatusKind::Success
        );
        assert_eq!(
            status_kind("Autosave available: File → Recover autosave"),
            StatusKind::Warning
        );
        assert_eq!(status_kind("Object is locked"), StatusKind::Warning);
        assert_eq!(status_kind("Print failed: offline"), StatusKind::Error);
        assert_eq!(status_kind("Library unavailable"), StatusKind::Error);
    }

    #[test]
    fn toast_status_colors_meet_text_contrast() {
        // The toast floats over the opaque pasteboard, so that is its backdrop.
        let surface = over(TOKENS.glass_float_fill, TOKENS.canvas_pasteboard);
        for color in [
            StatusKind::Info.color(),
            StatusKind::Success.color(),
            StatusKind::Warning.color(),
            StatusKind::Error.color(),
            TOKENS.on_surface,
        ] {
            let ratio = contrast_ratio(color, surface);
            assert!(
                ratio >= 4.5,
                "toast color {color:?} on {surface:?} is {ratio:.2}:1"
            );
        }
    }

    #[test]
    fn glass_text_meets_contrast_over_any_backdrop() {
        // The alpha of every glass fill is a contrast floor: text on it has
        // to clear 4.5:1 over the worst backdrop it can sit on.
        for fill in [
            TOKENS.glass_chrome_fill,
            TOKENS.glass_panel_fill,
            TOKENS.glass_panel_strong_fill,
            TOKENS.glass_float_fill,
            TOKENS.glass_menu_fill,
            TOKENS.glass_dialog_fill,
            TOKENS.glass_input_fill,
        ] {
            for backdrop in [
                egui::Color32::BLACK,
                egui::Color32::WHITE,
                TOKENS.canvas_pasteboard,
                TOKENS.primary,
            ] {
                let surface = over(fill, backdrop);
                for text in [TOKENS.on_surface, TOKENS.on_surface_variant] {
                    let ratio = contrast_ratio(text, surface);
                    assert!(
                        ratio >= 4.5,
                        "{text:?} on {fill:?} over {backdrop:?} is {ratio:.2}:1"
                    );
                }
            }
        }
    }

    #[test]
    fn only_finished_jobs_raise_a_snackbar() {
        assert!(toastable("Saved samples/a.json"));
        assert!(toastable("Exported C:/labels/a.png"));
        assert!(toastable("Sent 812 bytes TSPL to Xprinter"));
        assert!(toastable("Print failed: offline"));
        assert!(!toastable("Ready"));
        assert!(!toastable("Aligned 2 object(s)"));
        assert!(!toastable("Resized"));
        assert!(!toastable("Element added"));
        assert!(!toastable("Autosave available: File → Recover autosave"));
    }

    #[test]
    fn status_bar_drops_to_compact_on_narrow_windows() {
        assert_eq!(status_density(1256.0), StatusDensity::Full);
        assert_eq!(status_density(853.0), StatusDensity::Compact);
    }

    #[test]
    fn center_offset_centres_only_what_fits() {
        assert_eq!(
            center_offset(egui::vec2(900.0, 500.0), egui::vec2(300.0, 200.0)),
            egui::vec2(300.0, 150.0)
        );
        assert_eq!(
            center_offset(egui::vec2(300.0, 200.0), egui::vec2(900.0, 500.0)),
            egui::Vec2::ZERO
        );
        assert_eq!(
            center_offset(egui::vec2(900.0, 200.0), egui::vec2(300.0, 500.0)),
            egui::vec2(300.0, 0.0)
        );
    }

    #[test]
    fn export_resolution_snaps_to_the_offered_values() {
        assert_eq!(nearest_dpi(300.0, &[203.0, 300.0, 600.0]), 300.0);
        assert_eq!(nearest_dpi(600.0, &[203.0, 300.0]), 300.0);
        assert_eq!(nearest_dpi(203.0, &[203.0, 300.0]), 203.0);
    }

    #[test]
    fn toolbar_layout_follows_available_width() {
        // FILE, TOOLS, INSERT, CANVAS, HISTORY, PRINT at 14px.
        let groups = [249.0, 72.0, 364.0, 358.0, 120.0, 462.0];
        assert_eq!(
            toolbar_layout(1800.0, &groups),
            (ToolbarLayout::Single, true)
        );
        assert_eq!(
            toolbar_layout(1256.0, &groups),
            (ToolbarLayout::Double, true)
        );
        assert_eq!(
            toolbar_layout(800.0, &groups),
            (ToolbarLayout::Double, false)
        );
    }
    #[test]
    fn left_navigation_keeps_labels_when_they_fit() {
        // Objects, Library, Templates, Products at 12px.
        let widths = [44.0, 40.0, 58.0, 50.0];
        assert_eq!(tab_mode(360.0, &widths), TabMode::IconLabel);
        // Default 260px panel: 244px inside the panel padding.
        assert_eq!(tab_mode(244.0, &widths), TabMode::Text);
        assert_eq!(tab_mode(200.0, &widths), TabMode::Icon);
    }

    #[test]
    fn grid_spans_never_cross_covered_intervals() {
        let mut covered = vec![(20.0, 40.0), (10.0, 15.0), (30.0, 50.0), (90.0, 95.0)];
        let mut spans = Vec::new();
        uncovered_spans(&mut covered, 0.0, 100.0, &mut spans);
        assert_eq!(
            spans,
            [(0.0, 10.0), (15.0, 20.0), (50.0, 90.0), (95.0, 100.0)]
        );
        for (from, to) in spans {
            assert!(to > from);
        }
    }

    #[test]
    fn fit_zoom_uses_the_tighter_axis() {
        // Wide viewport, tall label: height decides.
        let zoom = fit_zoom(egui::vec2(900.0, 500.0), egui::vec2(460.0, 768.0), 60.0);
        assert!((zoom - 440.0 / 768.0).abs() < 1e-4);
        // Small label: fit scales up to the zoom ceiling.
        assert_eq!(
            fit_zoom(egui::vec2(900.0, 500.0), egui::vec2(100.0, 50.0), 60.0),
            4.0
        );
        // Label larger than the viewport: clamped at the floor.
        assert_eq!(
            fit_zoom(egui::vec2(200.0, 200.0), egui::vec2(4000.0, 4000.0), 60.0),
            0.25
        );
    }
}

#[cfg(test)]
mod draw_tests {
    use super::{Document, LabelApp, LeftTab, ToolbarLayout, ZoomMode, toolbar_layout};
    use eframe::egui;

    fn sample_path() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/product-label.json")
    }

    fn sample_app(ctx: &egui::Context) -> LabelApp {
        let path = sample_path();
        let doc = Document::load(&path).unwrap();
        LabelApp::with_context(ctx, doc, path.to_string_lossy().into_owned(), None)
    }

    /// Runs `frames` frames of the whole window at the given size.
    fn run(app: &mut LabelApp, ctx: &egui::Context, width: f32, height: f32, frames: usize) {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
        for _ in 0..frames {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ui| app.draw(ui),
            );
            // No renderer is attached, so the texture deltas are dropped.
            output.textures_delta.clear();
        }
    }

    /// Draws the whole window headlessly at the given size and scale.
    fn draw_at(width: f32, height: f32, pixels_per_point: f32) -> LabelApp {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(pixels_per_point);
        let mut app = sample_app(&ctx);
        run(&mut app, &ctx, width, height, 3);
        app
    }

    #[test]
    fn draws_at_the_minimum_window_size() {
        for pixels_per_point in [1.0, 1.5] {
            let app = draw_at(1280.0, 720.0, pixels_per_point);
            // The first frame fits the label into the canvas; this label is
            // taller than the canvas at 720px, so the fit scales it down.
            assert!(
                (0.25..1.0).contains(&app.zoom),
                "zoom {} at {pixels_per_point}x",
                app.zoom
            );
            // 1280 wide cannot hold all six toolbar groups in one row; the
            // docked bars take 16px on each side.
            let (_, widths) = app.toolbar_probe.expect("toolbar groups measured");
            assert_eq!(
                toolbar_layout(1248.0, &widths).0,
                ToolbarLayout::Double,
                "widths {widths:?} at {pixels_per_point}x"
            );
        }
    }

    #[test]
    fn wide_windows_get_a_single_toolbar_row() {
        let app = draw_at(2200.0, 1200.0, 1.0);
        let (_, widths) = app.toolbar_probe.expect("toolbar groups measured");
        assert_eq!(
            toolbar_layout(2168.0, &widths),
            (ToolbarLayout::Single, true),
            "widths {widths:?}"
        );
    }

    #[test]
    fn fit_zoom_follows_the_window_size() {
        let ctx = egui::Context::default();
        let mut app = sample_app(&ctx);
        run(&mut app, &ctx, 1400.0, 900.0, 3);
        let tall = app.zoom;
        let tall_viewport = app.fit_viewport;
        run(&mut app, &ctx, 1280.0, 720.0, 3);
        assert_eq!(app.zoom_mode, ZoomMode::Fit);
        assert!(app.fit_viewport.y < tall_viewport.y);
        assert!(
            app.zoom < tall,
            "zoom {} was not re-fitted from {tall}",
            app.zoom
        );
        // The fitted page fits the canvas on both axes.
        let page = app.texture_size * app.zoom;
        assert!(
            page.x <= app.fit_viewport.x,
            "{page:?} vs {:?}",
            app.fit_viewport
        );
        assert!(
            page.y <= app.fit_viewport.y,
            "{page:?} vs {:?}",
            app.fit_viewport
        );
    }

    #[test]
    fn manual_zoom_survives_a_resize() {
        let ctx = egui::Context::default();
        let mut app = sample_app(&ctx);
        run(&mut app, &ctx, 1400.0, 900.0, 3);
        app.step_zoom(1.25);
        let zoom = app.zoom;
        run(&mut app, &ctx, 1280.0, 720.0, 3);
        assert_eq!(app.zoom_mode, ZoomMode::Manual);
        assert_eq!(app.zoom, zoom);
    }

    #[test]
    fn a_selected_object_draws_its_overlays() {
        let ctx = egui::Context::default();
        let mut app = sample_app(&ctx);
        app.select_only(1);
        run(&mut app, &ctx, 1280.0, 720.0, 3);
        assert_eq!(app.selected, [1]);
    }

    #[test]
    fn an_empty_label_draws_every_left_panel() {
        let ctx = egui::Context::default();
        let doc = Document::from_json_str(
            r#"{"name":"Empty","page":{"w":50,"h":30},"elements":[],"variables":[]}"#,
        )
        .unwrap();
        let mut app = LabelApp::with_context(&ctx, doc, "empty.json".to_string(), None);
        for tab in LeftTab::ALL {
            app.left_tab = tab;
            run(&mut app, &ctx, 1280.0, 720.0, 2);
        }
        assert!(app.doc.elements.is_empty());
    }

    #[test]
    fn dialogs_draw_without_a_window() {
        let ctx = egui::Context::default();
        let mut app = sample_app(&ctx);
        for dialog in ["batch", "export", "print"] {
            app.open_dialog(dialog);
            run(&mut app, &ctx, 1280.0, 720.0, 3);
        }
        assert!(app.batch.open && app.export.open && app.print.open);
    }
}
