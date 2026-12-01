#![allow(dead_code)]

use crate::theme;
use eframe::egui::{
    self, Button, Color32, Frame, Margin, Response, RichText, Rounding, Stroke, TextEdit, Ui, Vec2,
    WidgetText,
};

pub fn primary_button(text: impl Into<WidgetText>) -> Button<'static> {
    Button::new(
        RichText::new(text.into().text())
            .strong()
            .color(Color32::WHITE),
    )
    .fill(theme::accent())
    .stroke(Stroke::new(theme::BORDER_WIDTH, theme::accent_hover()))
    .rounding(Rounding::same(theme::RADIUS_SM))
    .min_size(Vec2::new(0.0, theme::CONTROL_HEIGHT))
}

pub fn secondary_button(text: impl Into<WidgetText>) -> Button<'static> {
    Button::new(RichText::new(text.into().text()).color(theme::text()))
        .fill(theme::bg_panel())
        .stroke(Stroke::new(theme::BORDER_WIDTH, theme::border()))
        .rounding(Rounding::same(theme::RADIUS_SM))
        .min_size(Vec2::new(0.0, theme::CONTROL_HEIGHT))
}

pub fn danger_button(text: impl Into<WidgetText>) -> Button<'static> {
    Button::new(
        RichText::new(text.into().text())
            .strong()
            .color(Color32::WHITE),
    )
    .fill(theme::danger())
    .stroke(Stroke::NONE)
    .rounding(Rounding::same(theme::RADIUS_SM))
    .min_size(Vec2::new(0.0, theme::CONTROL_HEIGHT))
}

pub fn link_button(text: impl Into<WidgetText>) -> Button<'static> {
    Button::new(
        RichText::new(text.into().text())
            .size(theme::FONT_META)
            .color(theme::accent()),
    )
    .frame(false)
    .rounding(Rounding::same(theme::RADIUS_SM))
    .min_size(Vec2::new(0.0, theme::COMPACT_HEIGHT))
}

pub fn text_button(text: impl Into<WidgetText>) -> Button<'static> {
    Button::new(
        RichText::new(text.into().text())
            .size(theme::FONT_META)
            .color(theme::text_muted()),
    )
    .frame(false)
    .rounding(Rounding::same(theme::RADIUS_SM))
    .min_size(Vec2::new(0.0, theme::COMPACT_HEIGHT))
}

pub fn danger_text_button(text: impl Into<WidgetText>) -> Button<'static> {
    Button::new(
        RichText::new(text.into().text())
            .size(theme::FONT_META)
            .color(theme::danger()),
    )
    .frame(false)
    .rounding(Rounding::same(theme::RADIUS_SM))
    .min_size(Vec2::new(0.0, theme::COMPACT_HEIGHT))
}

pub fn icon_button(text: impl Into<WidgetText>) -> Button<'static> {
    Button::new(
        RichText::new(text.into().text())
            .size(15.0)
            .color(theme::text_muted()),
    )
    .frame(false)
    .min_size(Vec2::splat(theme::CONTROL_HEIGHT))
}

pub fn form_label(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(theme::FONT_META)
            .color(theme::text_muted()),
    );
}

pub fn notice(
    ui: &mut Ui,
    text: impl Into<String>,
    foreground: Color32,
    background: Color32,
) -> Response {
    Frame::none()
        .fill(background)
        .rounding(Rounding::same(theme::RADIUS_SM))
        .inner_margin(Margin::symmetric(theme::SPACE_MD, theme::SPACE_SM))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text.into())
                    .size(theme::FONT_META)
                    .color(foreground),
            );
        })
        .response
}

pub fn inset_frame() -> Frame {
    Frame::none()
        .fill(theme::bg_card())
        .stroke(Stroke::new(theme::BORDER_WIDTH, theme::border()))
        .rounding(Rounding::same(theme::RADIUS_SM))
        .inner_margin(Margin::symmetric(theme::SPACE_MD, theme::SPACE_SM))
}

pub fn log_frame() -> Frame {
    Frame::none()
        .fill(theme::bg_log())
        .stroke(Stroke::new(theme::BORDER_WIDTH, theme::border()))
        .rounding(Rounding::same(theme::RADIUS_SM))
        .inner_margin(Margin::symmetric(10.0, theme::SPACE_SM))
}

#[derive(Default)]
pub struct DialogActions {
    pub confirmed: bool,
    pub cancelled: bool,
}

pub fn dialog_actions(
    ui: &mut Ui,
    confirm_label: &'static str,
    danger: bool,
    enabled: bool,
) -> DialogActions {
    let mut actions = DialogActions::default();
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let confirm = if danger {
                danger_button(confirm_label)
            } else {
                primary_button(confirm_label)
            };
            if ui.add_enabled(enabled, confirm).clicked() {
                actions.confirmed = true;
            }
            if ui.add(text_button("取消")).clicked() {
                actions.cancelled = true;
            }
        });
    });
    actions
}
pub fn card_frame(selected: bool) -> Frame {
    Frame::none()
        .fill(if selected {
            theme::accent_soft()
        } else {
            theme::bg_card()
        })
        .stroke(Stroke::new(
            1.0_f32,
            if selected {
                theme::accent()
            } else {
                theme::border()
            },
        ))
        .rounding(Rounding::same(theme::RADIUS_MD))
        .inner_margin(Margin::same(theme::CARD_PADDING))
}

pub fn list_card_frame(selected: bool) -> Frame {
    Frame::none()
        .fill(if selected {
            theme::accent_soft()
        } else {
            theme::bg_card()
        })
        .stroke(Stroke::new(
            theme::BORDER_WIDTH,
            if selected {
                theme::accent()
            } else {
                theme::border()
            },
        ))
        .rounding(Rounding::same(theme::RADIUS_MD))
        .inner_margin(Margin::symmetric(theme::SPACE_MD, 10.0))
}
pub fn surface_frame() -> Frame {
    Frame::none()
        .fill(theme::bg_panel())
        .stroke(Stroke::new(theme::BORDER_WIDTH, theme::border()))
        .rounding(Rounding::same(theme::RADIUS_LG))
        .inner_margin(Margin::same(theme::CARD_PADDING))
}

pub fn floating_frame() -> Frame {
    Frame::none()
        .fill(theme::bg_panel())
        .stroke(Stroke::new(theme::BORDER_WIDTH, theme::border_strong()))
        .rounding(Rounding::same(theme::RADIUS_MD))
        .inner_margin(Margin::symmetric(theme::PANEL_PADDING, theme::SPACE_SM))
}
pub fn dialog_frame(ctx: &egui::Context) -> Frame {
    Frame::window(&ctx.style())
        .fill(theme::bg_panel())
        .stroke(Stroke::new(1.0_f32, theme::border_strong()))
        .rounding(Rounding::same(theme::RADIUS_LG))
        .inner_margin(Margin::same(theme::SPACE_XL))
}

pub fn text_input<'a>(value: &'a mut String, hint: impl Into<WidgetText>) -> TextEdit<'a> {
    TextEdit::singleline(value)
        .hint_text(hint)
        .margin(Margin::symmetric(theme::SPACE_MD, theme::SPACE_SM))
}

pub fn search_input<'a>(value: &'a mut String, hint: impl Into<WidgetText>) -> TextEdit<'a> {
    text_input(value, hint).font(egui::TextStyle::Small)
}

pub fn badge(
    ui: &mut Ui,
    text: impl Into<String>,
    foreground: Color32,
    background: Color32,
) -> Response {
    Frame::none()
        .fill(background)
        .rounding(Rounding::same(theme::RADIUS_PILL))
        .inner_margin(Margin::symmetric(theme::SPACE_SM, 3.0))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text.into())
                    .size(theme::FONT_CAPTION)
                    .color(foreground),
            );
        })
        .response
}

pub fn page_header(ui: &mut Ui, title: &str, description: &str) {
    ui.label(RichText::new(title).size(theme::FONT_PAGE_TITLE).strong());
    ui.add_space(2.0);
    ui.label(
        RichText::new(description)
            .size(theme::FONT_BODY)
            .color(theme::text_muted()),
    );
}

pub fn section_header(ui: &mut Ui, title: &str, description: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(theme::FONT_SECTION).strong());
        ui.label(
            RichText::new(description)
                .size(10.5)
                .color(theme::text_muted()),
        );
    });
}

pub fn tabs(ui: &mut Ui, current: &mut usize, labels: &[&str]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        for (index, label) in labels.iter().enumerate() {
            if ui
                .selectable_label(
                    *current == index,
                    RichText::new(*label).size(theme::FONT_BODY),
                )
                .clicked()
            {
                *current = index;
                changed = true;
            }
        }
    });
    changed
}

pub fn progress_bar(ui: &mut Ui, value: f32, text: &str) -> Response {
    ui.add(
        egui::ProgressBar::new(value.clamp(0.0, 1.0))
            .fill(theme::accent())
            .text(text)
            .desired_height(8.0)
            .rounding(Rounding::same(4.0)),
    )
}

pub fn table_header(ui: &mut Ui, columns: &[(&str, f32)]) {
    Frame::none()
        .fill(theme::bg_card())
        .rounding(Rounding::same(theme::RADIUS_SM))
        .inner_margin(Margin::symmetric(12.0, 7.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (label, width) in columns {
                    ui.add_sized(
                        [*width, 18.0],
                        egui::Label::new(
                            RichText::new(*label)
                                .size(10.5)
                                .strong()
                                .color(theme::text_muted()),
                        ),
                    );
                }
            });
        });
}

pub fn select<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    current: T,
    options: &[(T, &str)],
) -> Option<T> {
    let selected_text = options
        .iter()
        .find(|(value, _)| *value == current)
        .map(|(_, label)| *label)
        .unwrap_or("请选择");
    let mut selected = None;
    egui::ComboBox::from_id_salt(id)
        .selected_text(RichText::new(selected_text).size(theme::FONT_BODY))
        .width(220.0)
        .show_ui(ui, |ui| {
            for (value, label) in options {
                if ui
                    .selectable_label(
                        *value == current,
                        RichText::new(*label).size(theme::FONT_BODY),
                    )
                    .clicked()
                {
                    selected = Some(*value);
                }
            }
        });
    selected
}

pub fn status_row(ui: &mut Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [92.0, 18.0],
            egui::Label::new(
                RichText::new(label)
                    .size(theme::FONT_CAPTION)
                    .color(theme::text_dim()),
            ),
        );
        ui.label(
            RichText::new(value)
                .size(11.0)
                .monospace()
                .color(theme::text_muted()),
        );
    });
}

pub fn nav_button(ui: &mut Ui, label: &str, selected: bool, enabled: bool) -> Response {
    let response = ui.add_enabled(
        enabled,
        Button::new(
            RichText::new(label)
                .size(theme::FONT_BODY)
                .color(if selected {
                    theme::accent()
                } else {
                    theme::text_muted()
                }),
        )
        .fill(if selected {
            theme::accent_soft()
        } else {
            Color32::TRANSPARENT
        })
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(theme::RADIUS_SM))
        .min_size(Vec2::new(64.0, 38.0)),
    );
    if selected {
        ui.painter().rect_stroke(
            response.rect,
            Rounding::same(theme::RADIUS_SM),
            Stroke::new(1.0_f32, theme::accent()),
        );
    }
    response
}
