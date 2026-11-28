use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Visuals};

// Strict monochrome dark palette — zero accent colors.
pub const BG_DEEP: Color32 = Color32::from_rgb(10, 10, 10);       // #0A0A0A
pub const BG_SURFACE: Color32 = Color32::from_rgb(18, 18, 18);    // #121212
pub const BG_ELEVATED: Color32 = Color32::from_rgb(28, 28, 28);   // #1C1C1C
pub const BG_HOVER: Color32 = Color32::from_rgb(40, 40, 40);      // #282828
pub const BG_ACTIVE: Color32 = Color32::from_rgb(54, 54, 54);     // #363636
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(38, 38, 38); // #262626
pub const BORDER_STRONG: Color32 = Color32::from_rgb(72, 72, 72); // #484848
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(238, 238, 238); // #EEEEEE
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(156, 156, 156); // #9C9C9C
pub const TEXT_MUTED: Color32 = Color32::from_rgb(105, 105, 105); // #696969
pub const PURE_WHITE: Color32 = Color32::from_rgb(255, 255, 255); // #FFFFFF
pub const PURE_BLACK: Color32 = Color32::from_rgb(0, 0, 0);       // #000000

pub fn apply_monochrome_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();

    style.text_styles = [
        (TextStyle::Heading, FontId::new(19.0, FontFamily::Proportional)),
        (TextStyle::Name("Section".into()), FontId::new(12.5, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
        (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
    ]
    .into();

    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.slider_width = 180.0;
    style.spacing.interact_size = egui::vec2(32.0, 28.0);

    let mut visuals = Visuals::dark();
    visuals.dark_mode = true;
    visuals.panel_fill = BG_DEEP;
    visuals.window_fill = BG_SURFACE;
    visuals.extreme_bg_color = BG_ELEVATED;
    visuals.faint_bg_color = BG_SURFACE;
    visuals.code_bg_color = BG_ELEVATED;

    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.hyperlink_color = TEXT_PRIMARY;
    visuals.warn_fg_color = TEXT_SECONDARY;
    visuals.error_fg_color = PURE_WHITE;

    // Selection strictly monochrome (white/light gray)
    visuals.selection.bg_fill = Color32::from_rgb(220, 220, 220);
    visuals.selection.stroke = Stroke::new(1.0_f32, PURE_BLACK);

    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.window_corner_radius = CornerRadius::same(8);

    // Widgets
    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, PURE_WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    visuals.widgets.active.bg_fill = BG_ACTIVE;
    visuals.widgets.active.weak_bg_fill = BG_ACTIVE;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, PURE_WHITE);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, PURE_WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    visuals.widgets.open.bg_fill = BG_HOVER;
    visuals.widgets.open.weak_bg_fill = BG_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, PURE_WHITE);
    visuals.widgets.open.corner_radius = CornerRadius::same(6);

    visuals.slider_trailing_fill = true;

    style.visuals = visuals;
    ctx.set_style(style);
}

pub fn card_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(14))
}

pub fn primary_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(
        egui::RichText::new(label)
            .color(PURE_BLACK)
            .strong(),
    )
    .fill(PURE_WHITE)
    .stroke(Stroke::new(1.0_f32, PURE_WHITE))
    .corner_radius(CornerRadius::same(6))
}

pub fn secondary_button(label: &str, selected: bool) -> egui::Button<'_> {
    if selected {
        egui::Button::new(
            egui::RichText::new(label)
                .color(PURE_BLACK)
                .strong(),
        )
        .fill(Color32::from_rgb(230, 230, 230))
        .stroke(Stroke::new(1.0_f32, PURE_WHITE))
        .corner_radius(CornerRadius::same(6))
    } else {
        egui::Button::new(egui::RichText::new(label).color(TEXT_PRIMARY))
            .fill(BG_ELEVATED)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(6))
    }
}
