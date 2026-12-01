use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, FontId, Rounding, Stroke, TextStyle, Vec2,
};

pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const SPACE_XL: f32 = 20.0;
pub const BORDER_WIDTH: f32 = 1.0;
pub const FONT_CAPTION: f32 = 10.0;
pub const FONT_META: f32 = 11.0;
pub const FONT_BODY: f32 = 12.0;
pub const FONT_SUBTITLE: f32 = 14.0;
pub const FONT_SUBSECTION: f32 = 13.0;
pub const FONT_TINY: f32 = 9.5;
pub const FONT_SECTION: f32 = 16.0;
pub const FONT_PAGE_TITLE: f32 = 26.0;
pub const PAGE_X: f32 = 28.0;
pub const PAGE_Y: f32 = 24.0;
pub const SECTION_GAP: f32 = 16.0;
pub const CARD_PADDING: f32 = 16.0;
pub const PANEL_PADDING: f32 = 14.0;
pub const CONTROL_HEIGHT: f32 = 30.0;
pub const COMPACT_HEIGHT: f32 = 24.0;
pub const SIDEBAR_WIDTH: f32 = 272.0;
pub const NAV_RAIL_WIDTH: f32 = 78.0;
pub const STATUS_BAR_HEIGHT: f32 = 28.0;
pub const RADIUS_SM: f32 = 6.0;
pub const RADIUS_MD: f32 = 9.0;
pub const RADIUS_LG: f32 = 12.0;
pub const RADIUS_PILL: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
}

#[derive(Clone, Copy)]
pub struct ThemeColors {
    pub bg_app: Color32,
    pub bg_panel: Color32,
    pub bg_card: Color32,
    pub bg_card_hover: Color32,
    pub bg_log: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub text_dim: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub success: Color32,
    pub success_soft: Color32,
    pub warning: Color32,
    pub warning_soft: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
}

const LIGHT: ThemeColors = ThemeColors {
    bg_app: Color32::from_rgb(245, 247, 251),
    bg_panel: Color32::from_rgb(255, 255, 255),
    bg_card: Color32::from_rgb(248, 250, 252),
    bg_card_hover: Color32::from_rgb(239, 245, 253),
    bg_log: Color32::from_rgb(250, 251, 253),
    border: Color32::from_rgb(226, 232, 240),
    border_strong: Color32::from_rgb(203, 213, 225),
    text: Color32::from_rgb(30, 41, 59),
    text_muted: Color32::from_rgb(71, 85, 105),
    text_dim: Color32::from_rgb(148, 163, 184),
    accent: Color32::from_rgb(37, 99, 235),
    accent_hover: Color32::from_rgb(59, 130, 246),
    accent_soft: Color32::from_rgb(235, 243, 255),
    success: Color32::from_rgb(22, 163, 74),
    success_soft: Color32::from_rgb(236, 253, 245),
    warning: Color32::from_rgb(217, 119, 6),
    warning_soft: Color32::from_rgb(255, 247, 237),
    danger: Color32::from_rgb(220, 38, 38),
    danger_soft: Color32::from_rgb(254, 242, 242),
};

pub fn colors() -> ThemeColors {
    LIGHT
}

pub fn bg_app() -> Color32 {
    colors().bg_app
}
pub fn bg_panel() -> Color32 {
    colors().bg_panel
}
pub fn bg_card() -> Color32 {
    colors().bg_card
}
pub fn bg_log() -> Color32 {
    colors().bg_log
}
pub fn border() -> Color32 {
    colors().border
}
pub fn border_strong() -> Color32 {
    colors().border_strong
}
pub fn text() -> Color32 {
    colors().text
}
pub fn text_muted() -> Color32 {
    colors().text_muted
}
pub fn text_dim() -> Color32 {
    colors().text_dim
}
pub fn accent() -> Color32 {
    colors().accent
}
pub fn accent_hover() -> Color32 {
    colors().accent_hover
}
pub fn accent_soft() -> Color32 {
    colors().accent_soft
}
pub fn success() -> Color32 {
    colors().success
}
pub fn success_soft() -> Color32 {
    colors().success_soft
}
pub fn warning() -> Color32 {
    colors().warning
}
pub fn warning_soft() -> Color32 {
    colors().warning_soft
}
pub fn danger() -> Color32 {
    colors().danger
}
pub fn danger_soft() -> Color32 {
    colors().danger_soft
}

pub fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let candidates = [
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\simsun.ttc",
    ];
    let mut cjk_font = None;
    for candidate in candidates {
        let Ok(file) = std::fs::File::open(candidate) else {
            continue;
        };
        // Windows font files are read-only while in use. Keep the mapping alive for the
        // lifetime of the application so egui can access glyph data without a heap copy.
        let Ok(mapping) = (unsafe { memmap2::Mmap::map(&file) }) else {
            continue;
        };
        let mapping: &'static memmap2::Mmap = Box::leak(Box::new(mapping));
        cjk_font = Some(&mapping[..]);
        break;
    }
    if let Some(bytes) = cjk_font {
        fonts
            .font_data
            .insert("cjk".to_owned(), FontData::from_static(bytes));
    }
    if fonts.font_data.contains_key("cjk") {
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            family.push("cjk".to_owned());
        }
        if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
            family.push("cjk".to_owned());
        }
    }
    ctx.set_fonts(fonts);
}

pub fn apply_theme(ctx: &egui::Context, _next_mode: ThemeMode) {
    let colors = colors();
    let mut style = (*ctx.style()).clone();

    style.spacing.item_spacing = Vec2::new(SPACE_SM, SPACE_SM);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.interact_size.y = CONTROL_HEIGHT;
    style.spacing.menu_margin = egui::Margin::same(8.0);
    style.spacing.window_margin = egui::Margin::same(16.0);
    style.visuals = egui::Visuals::light();
    style.visuals.override_text_color = Some(colors.text);
    style.visuals.panel_fill = colors.bg_app;
    style.visuals.window_fill = colors.bg_panel;
    style.visuals.extreme_bg_color = colors.bg_log;
    style.visuals.faint_bg_color = colors.bg_card;
    style.visuals.code_bg_color = colors.bg_log;
    style.visuals.selection.bg_fill = colors.accent_soft;
    style.visuals.selection.stroke = Stroke::new(1.0_f32, colors.accent);
    style.visuals.hyperlink_color = colors.accent;
    style.visuals.widgets.noninteractive.bg_fill = colors.bg_panel;
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, colors.border);
    style.visuals.widgets.noninteractive.fg_stroke.color = colors.text_muted;
    style.visuals.widgets.inactive.weak_bg_fill = colors.bg_card;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, colors.border);
    style.visuals.widgets.inactive.fg_stroke.color = colors.text;
    style.visuals.widgets.hovered.weak_bg_fill = colors.bg_card_hover;
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, colors.border_strong);
    style.visuals.widgets.hovered.fg_stroke.color = colors.text;
    style.visuals.widgets.active.weak_bg_fill = colors.accent_soft;
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, colors.accent);
    style.visuals.widgets.active.fg_stroke.color = colors.text;
    for widget in [
        &mut style.visuals.widgets.noninteractive,
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        widget.rounding = Rounding::same(RADIUS_SM);
    }

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(24.0, FontFamily::Proportional),
    );
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(14.0, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(14.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(12.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(13.0, FontFamily::Monospace),
    );
    ctx.set_style(style);
}
