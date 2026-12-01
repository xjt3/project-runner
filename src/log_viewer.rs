use std::borrow::Cow;
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Local, Timelike};
use eframe::egui::{
    self, Align, Color32, Frame, Id, Label, Layout, Margin, RichText, Rounding, ScrollArea, Sense,
    Stroke, TextEdit, Ui, Vec2,
};

use crate::theme;

pub const MAX_LOG_LINES: usize = 8_000;
const ROW_HEIGHT: f32 = 22.0;
const TOOLBAR_HEIGHT: f32 = 32.0;
const FOOTER_HEIGHT: f32 = 34.0;

const TERMINAL_BG: Color32 = Color32::from_rgb(20, 23, 29);
const TOOLBAR_BG: Color32 = Color32::from_rgb(27, 31, 39);
const FOOTER_BG: Color32 = Color32::from_rgb(24, 28, 35);
const BORDER: Color32 = Color32::from_rgb(43, 49, 60);
const TEXT: Color32 = Color32::from_rgb(218, 222, 230);
const TEXT_MUTED: Color32 = Color32::from_rgb(145, 153, 166);
const TEXT_DIM: Color32 = Color32::from_rgb(100, 109, 123);
const INFO: Color32 = Color32::from_rgb(126, 201, 154);
const WARN: Color32 = Color32::from_rgb(221, 174, 99);
const ERROR: Color32 = Color32::from_rgb(229, 119, 126);
const DEBUG: Color32 = Color32::from_rgb(126, 166, 207);
const TRACE: Color32 = Color32::from_rgb(166, 148, 214);
const ERROR_ROW_BG: Color32 = Color32::from_rgb(43, 27, 31);
const WARN_ROW_BG: Color32 = Color32::from_rgb(42, 36, 25);
const SELECTED_CHIP_BG: Color32 = Color32::from_rgb(40, 47, 59);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    const ALL: [Self; 5] = [
        Self::Trace,
        Self::Debug,
        Self::Info,
        Self::Warn,
        Self::Error,
    ];

    fn index(self) -> usize {
        match self {
            Self::Trace => 0,
            Self::Debug => 1,
            Self::Info => 2,
            Self::Warn => 3,
            Self::Error => 4,
        }
    }

    fn bit(self) -> u8 {
        1 << self.index()
    }

    fn label(self) -> &'static str {
        match self {
            Self::Trace => "TRACE",
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }

    fn color(self) -> Color32 {
        match self {
            Self::Trace => TRACE,
            Self::Debug => DEBUG,
            Self::Info => INFO,
            Self::Warn => WARN,
            Self::Error => ERROR,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LogTimestamp([u8; 12]);

impl LogTimestamp {
    fn now() -> Self {
        let now = Local::now();
        let mut bytes = *b"00:00:00.000";
        write_two_digits(&mut bytes[0..2], now.hour() as u8);
        write_two_digits(&mut bytes[3..5], now.minute() as u8);
        write_two_digits(&mut bytes[6..8], now.second() as u8);
        write_three_digits(&mut bytes[9..12], now.nanosecond() / 1_000_000);
        Self(bytes)
    }

    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or("00:00:00.000")
    }
}

fn write_two_digits(target: &mut [u8], value: u8) {
    target[0] = b'0' + value / 10;
    target[1] = b'0' + value % 10;
}

fn write_three_digits(target: &mut [u8], value: u32) {
    target[0] = b'0' + (value / 100) as u8;
    target[1] = b'0' + ((value / 10) % 10) as u8;
    target[2] = b'0' + (value % 10) as u8;
}

#[derive(Clone, Debug)]
pub struct LogLine {
    at: LogTimestamp,
    pub text: String,
    pub stream: crate::process::LogStream,
    pub level: LogLevel,
    pub sequence: u64,
    pub is_continuation: bool,
}

#[derive(Clone, Copy, Debug)]
enum LogDisplayRow {
    Line {
        source_index: usize,
        stack_member: bool,
    },
    StackHeader {
        group_id: u64,
        first_source_index: usize,
        count: usize,
    },
}

pub struct LogViewer {
    logs: VecDeque<LogLine>,
    next_sequence: u64,
    search: String,
    level_mask: u8,
    filter_dirty: bool,
    filtered_indices: Vec<usize>,
    display_rows: Vec<LogDisplayRow>,
    expanded_stack_groups: HashSet<u64>,
    counts: [usize; 5],
    max_chars: usize,
    auto_scroll: bool,
    scroll_to_bottom_requested: bool,
    last_offset_y: f32,
    unseen_logs: usize,
    last_seen_sequence: u64,
    last_level: LogLevel,
    fullscreen: bool,
    confirm_clear: bool,
    feedback: Option<(String, Instant)>,
    dark_style: Option<Arc<egui::Style>>,
}

impl Default for LogViewer {
    fn default() -> Self {
        Self {
            logs: VecDeque::new(),
            next_sequence: 0,
            search: String::new(),
            level_mask: 0b1_1111,
            filter_dirty: true,
            filtered_indices: Vec::new(),
            display_rows: Vec::new(),
            expanded_stack_groups: HashSet::new(),
            counts: [0; 5],
            max_chars: 0,
            auto_scroll: true,
            scroll_to_bottom_requested: true,
            last_offset_y: 0.0,
            unseen_logs: 0,
            last_seen_sequence: 0,
            last_level: LogLevel::Info,
            fullscreen: false,
            confirm_clear: false,
            feedback: None,
            dark_style: None,
        }
    }
}

impl LogViewer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.logs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.logs.is_empty()
    }

    pub fn fullscreen(&self) -> bool {
        self.fullscreen
    }

    pub fn push(&mut self, stream: crate::process::LogStream, text: impl Into<String>) {
        let text = text.into();
        if self.logs.len() >= MAX_LOG_LINES {
            if let Some(removed) = self.logs.pop_front() {
                self.counts[removed.level.index()] =
                    self.counts[removed.level.index()].saturating_sub(1);
                if removed.text.chars().count() >= self.max_chars {
                    self.max_chars = self
                        .logs
                        .iter()
                        .map(|line| line.text.chars().count())
                        .max()
                        .unwrap_or(0);
                }
            }
        }

        let is_continuation = is_stack_trace_continuation(&text);
        let level = detect_level_with_context(&text, stream, self.last_level);
        self.last_level = level;
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.saturating_add(1);
        self.max_chars = self.max_chars.max(text.chars().count());
        self.counts[level.index()] += 1;
        self.logs.push_back(LogLine {
            at: LogTimestamp::now(),
            text,
            stream,
            level,
            sequence,
            is_continuation,
        });
        self.filter_dirty = true;
        if self.auto_scroll {
            self.scroll_to_bottom_requested = true;
        } else {
            self.unseen_logs = self.unseen_logs.saturating_add(1);
        }
    }

    pub fn clear(&mut self) {
        self.logs.clear();
        self.counts = [0; 5];
        self.filtered_indices.clear();
        self.display_rows.clear();
        self.expanded_stack_groups.clear();
        self.max_chars = 0;
        self.next_sequence = 0;
        self.last_seen_sequence = 0;
        self.last_level = LogLevel::Info;
        self.unseen_logs = 0;
        self.scroll_to_bottom_requested = true;
        self.last_offset_y = 0.0;
        self.filter_dirty = true;
        self.confirm_clear = false;
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        process_name: &str,
        process_status: &str,
        status_color: Color32,
    ) {
        let style = self
            .dark_style
            .get_or_insert_with(|| Arc::new(log_dark_style(ui.style().as_ref())))
            .clone();

        ui.scope(|ui| {
            ui.set_style(style);
            Frame::none()
                .fill(TERMINAL_BG)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .rounding(Rounding::same(theme::RADIUS_MD))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    self.toolbar(ui, process_name, process_status, status_color);
                    self.filter_cache();
                    self.log_area(ui);
                    self.footer(ui, process_name);
                });
        });

        self.clear_confirmation(ui, process_name);
    }

    fn toolbar(
        &mut self,
        ui: &mut Ui,
        process_name: &str,
        process_status: &str,
        status_color: Color32,
    ) {
        Frame::none()
            .fill(TOOLBAR_BG)
            .inner_margin(Margin::symmetric(10.0, 5.0))
            .show(ui, |ui| {
                ui.set_min_height(TOOLBAR_HEIGHT - 10.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("运行日志")
                            .size(theme::FONT_SUBTITLE)
                            .strong()
                            .color(TEXT),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(process_name)
                            .size(theme::FONT_META)
                            .monospace()
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(4.0);
                    status_pill(ui, process_status, status_color);

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut auto_scroll = self.auto_scroll;
                        if ui
                            .checkbox(
                                &mut auto_scroll,
                                RichText::new("自动滚动")
                                    .size(theme::FONT_META)
                                    .color(TEXT_MUTED),
                            )
                            .changed()
                        {
                            self.auto_scroll = auto_scroll;
                            if auto_scroll {
                                self.unseen_logs = 0;
                                self.scroll_to_bottom_requested = true;
                            }
                        }
                        let search = ui.add_sized(
                            [190.0, 27.0],
                            TextEdit::singleline(&mut self.search)
                                .hint_text("搜索日志…")
                                .font(egui::TextStyle::Small)
                                .text_color(TEXT)
                                .margin(Margin::symmetric(8.0, 5.0)),
                        );
                        if search.changed() {
                            self.filter_dirty = true;
                        }
                    });
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    for level in LogLevel::ALL {
                        if level_filter_chip(ui, level, self.counts[level.index()], self.level_mask)
                        {
                            self.level_mask ^= level.bit();
                            self.filter_dirty = true;
                        }
                    }
                    if self.unseen_logs > 0 {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_action_button(ui, LogIcon::BackToBottom, "回到底部").clicked()
                            {
                                self.auto_scroll = true;
                                self.unseen_logs = 0;
                                self.scroll_to_bottom_requested = true;
                            }
                            ui.label(
                                RichText::new(format!("{} 条新日志", self.unseen_logs))
                                    .size(theme::FONT_CAPTION)
                                    .color(INFO),
                            );
                        });
                    }
                });
            });
        ui.add_space(1.0);
    }

    fn filter_cache(&mut self) {
        if !self.filter_dirty {
            return;
        }
        let needle = self.search.trim().to_lowercase();
        let level_mask = self.level_mask;
        self.filtered_indices.clear();
        self.filtered_indices.extend(
            self.logs
                .iter()
                .enumerate()
                .filter(|(_, line)| {
                    level_mask & line.level.bit() != 0
                        && (needle.is_empty()
                            || line.text.to_lowercase().contains(&needle)
                            || line.level.label().to_lowercase().contains(&needle))
                })
                .map(|(index, _)| index),
        );

        self.display_rows.clear();
        let mut position = 0;
        while position < self.filtered_indices.len() {
            let source_index = self.filtered_indices[position];
            let Some(line) = self.logs.get(source_index) else {
                position += 1;
                continue;
            };
            if line.is_continuation {
                let mut end = position + 1;
                while end < self.filtered_indices.len() {
                    let next_index = self.filtered_indices[end];
                    let Some(next_line) = self.logs.get(next_index) else {
                        break;
                    };
                    if !next_line.is_continuation {
                        break;
                    }
                    end += 1;
                }
                let count = end - position;
                if count > 1 {
                    let group_id = line.sequence;
                    let expanded = self.expanded_stack_groups.contains(&group_id);
                    self.display_rows.push(LogDisplayRow::StackHeader {
                        group_id,
                        first_source_index: source_index,
                        count,
                    });
                    if expanded {
                        self.display_rows
                            .extend(self.filtered_indices[position..end].iter().map(|index| {
                                LogDisplayRow::Line {
                                    source_index: *index,
                                    stack_member: true,
                                }
                            }));
                    }
                    position = end;
                    continue;
                }
            }
            self.display_rows.push(LogDisplayRow::Line {
                source_index,
                stack_member: false,
            });
            position += 1;
        }
        self.filter_dirty = false;
    }

    fn log_area(&mut self, ui: &mut Ui) {
        let height = (ui.available_height() - FOOTER_HEIGHT).max(140.0);
        if self.filtered_indices.is_empty() {
            Frame::none()
                .fill(TERMINAL_BG)
                .inner_margin(Margin::symmetric(12.0, 12.0))
                .show(ui, |ui| {
                    ui.set_min_height(height);
                    ui.vertical_centered(|ui| {
                        ui.add_space(24.0);
                        ui.label(
                            RichText::new(if self.is_empty() {
                                "尚无日志"
                            } else {
                                "没有匹配的日志"
                            })
                            .size(theme::FONT_BODY)
                            .color(TEXT_MUTED),
                        );
                    });
                });
            return;
        }

        let total_rows = self.display_rows.len();
        let content_width = (self.max_chars as f32 * 7.4 + 150.0)
            .max(ui.available_width())
            .max(420.0);
        let latest_sequence = self.logs.back().map(|line| line.sequence).unwrap_or(0);
        let new_since_seen = latest_sequence.saturating_sub(self.last_seen_sequence) as usize;
        if !self.auto_scroll && new_since_seen > 0 {
            self.unseen_logs = self.unseen_logs.max(new_since_seen);
        }
        self.last_seen_sequence = latest_sequence;

        ui.spacing_mut().item_spacing.y = 0.0;
        let content_height = total_rows as f32 * ROW_HEIGHT;
        let mut scroll_area = ScrollArea::both()
            .id_salt("terminal_logs")
            .auto_shrink([false, false])
            .max_height(height)
            .stick_to_bottom(self.auto_scroll);
        if self.scroll_to_bottom_requested {
            let bottom_offset = (content_height - height - 1.0).max(0.0);
            scroll_area = scroll_area.vertical_scroll_offset(bottom_offset);
            self.scroll_to_bottom_requested = false;
        }
        let mut toggle_group = None;
        let output = scroll_area.show_rows(ui, ROW_HEIGHT, total_rows, |ui, range| {
            ui.set_min_width(content_width);
            for index in range {
                let Some(row) = self.display_rows.get(index) else {
                    continue;
                };
                match *row {
                    LogDisplayRow::Line {
                        source_index,
                        stack_member,
                    } => {
                        if let Some(line) = self.logs.get(source_index) {
                            render_log_row(ui, line, stack_member);
                        }
                    }
                    LogDisplayRow::StackHeader {
                        group_id,
                        first_source_index,
                        count,
                    } => {
                        if let Some(first_line) = self.logs.get(first_source_index) {
                            let expanded = self.expanded_stack_groups.contains(&group_id);
                            if render_stack_header(ui, first_line, count, expanded).clicked() {
                                toggle_group = Some(group_id);
                            }
                        }
                    }
                }
            }
        });
        if let Some(group_id) = toggle_group {
            if !self.expanded_stack_groups.remove(&group_id) {
                self.expanded_stack_groups.insert(group_id);
            }
            self.filter_dirty = true;
        }

        let max_offset = (output.content_size.y - output.inner_rect.height()).max(0.0);
        let at_bottom = output.state.offset.y >= max_offset - 4.0;
        let pointer_over_logs = ui.input(|input| {
            input
                .pointer
                .hover_pos()
                .is_some_and(|position| output.inner_rect.expand(12.0).contains(position))
        });
        let input_scrolled_up = ui.input(|input| {
            pointer_over_logs
                && (input.raw_scroll_delta.y > 0.5 || input.smooth_scroll_delta.y > 0.5)
        });
        let offset_moved_up = pointer_over_logs && output.state.offset.y + 1.0 < self.last_offset_y;
        if self.auto_scroll && (input_scrolled_up || offset_moved_up) {
            self.auto_scroll = false;
            self.unseen_logs = 0;
        }
        self.last_offset_y = output.state.offset.y;
        if at_bottom && self.auto_scroll {
            self.unseen_logs = 0;
        }
    }

    fn footer(&mut self, ui: &mut Ui, process_name: &str) {
        Frame::none()
            .fill(FOOTER_BG)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .inner_margin(Margin::symmetric(10.0, 4.0))
            .show(ui, |ui| {
                ui.set_min_height(FOOTER_HEIGHT - 8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "显示 {} / {} 行",
                            self.filtered_indices.len(),
                            self.len()
                        ))
                        .size(theme::FONT_CAPTION)
                        .monospace()
                        .color(TEXT_DIM),
                    );
                    if let Some((message, born)) = &self.feedback {
                        if born.elapsed() < Duration::from_secs(3) {
                            ui.add_space(6.0);
                            ui.label(RichText::new(message).size(theme::FONT_CAPTION).color(INFO));
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_action_button(
                            ui,
                            LogIcon::Fullscreen,
                            if self.fullscreen {
                                "退出全屏日志"
                            } else {
                                "展开日志面板"
                            },
                        )
                        .clicked()
                        {
                            self.fullscreen = !self.fullscreen;
                        }
                        if icon_action_button(ui, LogIcon::Clear, "清空日志").clicked() {
                            self.confirm_clear = true;
                        }
                        if icon_action_button(ui, LogIcon::Export, "导出日志 TXT").clicked() {
                            self.export_logs(process_name);
                        }
                        if icon_action_button(ui, LogIcon::Copy, "复制全部日志").clicked() {
                            let text = self.export_text();
                            ui.output_mut(|output| output.copied_text = text);
                            self.feedback = Some(("已复制全部日志".to_owned(), Instant::now()));
                        }
                        if !self.auto_scroll
                            && icon_action_button(ui, LogIcon::BackToBottom, "回到底部").clicked()
                        {
                            self.auto_scroll = true;
                            self.unseen_logs = 0;
                            self.scroll_to_bottom_requested = true;
                        }
                    });
                });
            });
    }

    fn export_text(&self) -> String {
        let mut output = String::new();
        for line in &self.logs {
            output.push_str(line.at.as_str());
            output.push('\t');
            output.push_str(line.level.label());
            output.push('\t');
            output.push_str(&line.text);
            output.push('\n');
        }
        output
    }

    fn export_logs(&mut self, process_name: &str) {
        let safe_name = process_name
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                    character
                } else {
                    '_'
                }
            })
            .collect::<String>();
        let file_name = format!(
            "{}-{}.txt",
            if safe_name.is_empty() {
                "terminal"
            } else {
                &safe_name
            },
            Local::now().format("%Y%m%d-%H%M%S")
        );
        let Some(path) = rfd::FileDialog::new()
            .set_title("导出运行日志")
            .set_file_name(file_name)
            .add_filter("Text", &["txt"])
            .save_file()
        else {
            return;
        };
        match std::fs::write(&path, self.export_text()) {
            Ok(()) => {
                self.feedback = Some((format!("已导出到 {}", path.display()), Instant::now()));
            }
            Err(error) => {
                self.feedback = Some((format!("导出失败：{error}"), Instant::now()));
            }
        }
    }

    fn clear_confirmation(&mut self, ui: &mut Ui, process_name: &str) {
        if !self.confirm_clear {
            return;
        }
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new("清空运行日志")
            .id(Id::new("clear_log_confirmation"))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.set_width(360.0);
                ui.label(
                    RichText::new(format!("确定清空“{process_name}”的全部日志吗？"))
                        .size(theme::FONT_SUBTITLE)
                        .strong(),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new("此操作只清空界面日志缓存，不会影响子进程运行。")
                        .size(theme::FONT_META)
                        .color(theme::text_muted()),
                );
                ui.add_space(theme::SPACE_MD);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(components_dark_primary("清空")).clicked() {
                            confirm = true;
                        }
                        if ui.add(components_dark_secondary("取消")).clicked() {
                            cancel = true;
                        }
                    });
                });
            });
        if confirm {
            self.clear();
        } else if cancel {
            self.confirm_clear = false;
        }
    }
}

fn log_dark_style(base: &egui::Style) -> egui::Style {
    let mut style = base.clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.panel_fill = TERMINAL_BG;
    style.visuals.extreme_bg_color = TERMINAL_BG;
    style.visuals.faint_bg_color = TOOLBAR_BG;
    style.visuals.selection.bg_fill = Color32::from_rgb(47, 67, 95);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(92, 141, 206));
    style.spacing.item_spacing = Vec2::new(6.0, 5.0);
    style.spacing.button_padding = Vec2::new(8.0, 3.0);
    style
}

fn render_stack_header(
    ui: &mut Ui,
    first_line: &LogLine,
    count: usize,
    expanded: bool,
) -> egui::Response {
    let marker = if expanded { "[-]" } else { "[+]" };
    let preview = stack_preview(&first_line.text);
    Frame::none()
        .fill(Color32::from_rgb(34, 39, 48))
        .inner_margin(Margin::symmetric(8.0, 1.0))
        .show(ui, |ui| {
            ui.set_min_height(ROW_HEIGHT - 2.0);
            ui.horizontal(|ui| {
                ui.add_sized(
                    [72.0, ROW_HEIGHT - 2.0],
                    Label::new(
                        RichText::new(first_line.at.as_str())
                            .size(theme::FONT_META)
                            .monospace()
                            .color(TEXT_DIM),
                    ),
                );
                ui.add_sized(
                    [48.0, ROW_HEIGHT - 2.0],
                    Label::new(
                        RichText::new("ERROR")
                            .size(theme::FONT_TINY)
                            .strong()
                            .monospace()
                            .color(ERROR),
                    ),
                );
                ui.label(
                    RichText::new(format!("{marker} 异常堆栈 · {count} 行"))
                        .size(theme::FONT_META)
                        .strong()
                        .color(ERROR),
                );
                ui.label(
                    RichText::new(preview)
                        .size(theme::FONT_META)
                        .monospace()
                        .color(TEXT_MUTED),
                );
            });
        })
        .response
        .interact(Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if expanded {
            "点击折叠异常堆栈"
        } else {
            "点击展开完整异常堆栈"
        })
}

fn stack_preview(text: &str) -> String {
    let mut content = text.trim_start();
    for prefix in ["TRACE", "DEBUG", "INFO", "WARN", "ERROR", "FATAL"] {
        if let Some(rest) = content.strip_prefix(prefix) {
            content = rest.trim_start();
            break;
        }
    }
    let content = content.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut preview = content.chars().take(110).collect::<String>();
    if content.chars().count() > 110 {
        preview.push('…');
    }
    preview
}

fn render_log_row(ui: &mut Ui, line: &LogLine, stack_member: bool) {
    let background = match line.level {
        LogLevel::Error => ERROR_ROW_BG,
        LogLevel::Warn => WARN_ROW_BG,
        _ => Color32::TRANSPARENT,
    };
    Frame::none()
        .fill(background)
        .inner_margin(Margin::symmetric(8.0, 1.0))
        .show(ui, |ui| {
            ui.set_min_height(ROW_HEIGHT - 2.0);
            ui.horizontal(|ui| {
                ui.add_sized(
                    [72.0, ROW_HEIGHT - 2.0],
                    Label::new(
                        RichText::new(line.at.as_str())
                            .size(theme::FONT_META)
                            .monospace()
                            .color(TEXT_DIM),
                    ),
                );
                ui.add_sized(
                    [48.0, ROW_HEIGHT - 2.0],
                    Label::new(
                        RichText::new(line.level.label())
                            .size(theme::FONT_TINY)
                            .strong()
                            .monospace()
                            .color(line.level.color()),
                    ),
                );
                let body: Cow<'_, str> = if stack_member {
                    Cow::Owned(format!("│ {}", line.text.trim_start()))
                } else {
                    Cow::Borrowed(line.text.as_str())
                };
                ui.add(
                    Label::new(
                        RichText::new(body.as_ref())
                            .size(theme::FONT_BODY)
                            .monospace()
                            .color(
                                if matches!(line.stream, crate::process::LogStream::System) {
                                    TEXT_MUTED
                                } else {
                                    TEXT
                                },
                            ),
                    )
                    .selectable(true)
                    .extend(),
                )
                .on_hover_text(&line.text);
            });
        });
}

fn detect_level_with_context(
    text: &str,
    stream: crate::process::LogStream,
    previous: LogLevel,
) -> LogLevel {
    if is_stack_trace_continuation(text) && matches!(previous, LogLevel::Error | LogLevel::Warn) {
        return previous;
    }
    detect_level(text, stream)
}

fn is_stack_trace_continuation(text: &str) -> bool {
    let mut content = text.trim_start();
    for prefix in ["TRACE", "DEBUG", "INFO", "WARN", "ERROR", "FATAL"] {
        if let Some(rest) = content.strip_prefix(prefix) {
            content = rest.trim_start();
            break;
        }
    }
    content.starts_with("at ")
        || content.starts_with("at\t")
        || content.starts_with("Caused by:")
        || content.starts_with("Suppressed:")
        || content.starts_with("... ")
}
fn detect_level(text: &str, stream: crate::process::LogStream) -> LogLevel {
    let upper = text.to_ascii_uppercase();
    if upper.contains("ERROR")
        || upper.contains("FATAL")
        || upper.contains("EXCEPTION")
        || upper.contains("FAILED")
    {
        LogLevel::Error
    } else if upper.contains("WARN") {
        LogLevel::Warn
    } else if upper.contains("TRACE") {
        LogLevel::Trace
    } else if upper.contains("DEBUG") {
        LogLevel::Debug
    } else if matches!(stream, crate::process::LogStream::Stderr) {
        LogLevel::Error
    } else {
        LogLevel::Info
    }
}

fn level_filter_chip(ui: &mut Ui, level: LogLevel, count: usize, mask: u8) -> bool {
    let active = mask & level.bit() != 0;
    let text = format!("{} {}", level.label(), count);
    ui.add(
        egui::Button::new(
            RichText::new(text)
                .size(theme::FONT_TINY)
                .monospace()
                .color(if active { level.color() } else { TEXT_DIM }),
        )
        .fill(if active { SELECTED_CHIP_BG } else { TOOLBAR_BG })
        .stroke(Stroke::new(
            1.0_f32,
            if active { BORDER } else { TOOLBAR_BG },
        ))
        .rounding(Rounding::same(theme::RADIUS_PILL))
        .min_size(Vec2::new(68.0, 22.0)),
    )
    .clicked()
}

fn status_pill(ui: &mut Ui, status: &str, color: Color32) {
    Frame::none()
        .fill(Color32::from_rgb(34, 39, 48))
        .rounding(Rounding::same(theme::RADIUS_PILL))
        .inner_margin(Margin::symmetric(7.0, 2.0))
        .show(ui, |ui| {
            ui.label(
                RichText::new(status)
                    .size(theme::FONT_TINY)
                    .strong()
                    .color(color),
            );
        });
}

#[derive(Clone, Copy)]
enum LogIcon {
    Copy,
    Export,
    Clear,
    Fullscreen,
    BackToBottom,
}

fn icon_action_button(ui: &mut Ui, icon: LogIcon, tooltip: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    let color = if response.hovered() { TEXT } else { TEXT_MUTED };
    let stroke = Stroke::new(1.35_f32, color);
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, Rounding::same(theme::RADIUS_SM), SELECTED_CHIP_BG);
    }
    let c = rect.center();
    let painter = ui.painter();
    match icon {
        LogIcon::Copy => {
            painter.rect_stroke(
                egui::Rect::from_min_size(c + Vec2::new(-6.0, -6.0), Vec2::new(8.0, 9.0)),
                Rounding::same(1.5),
                stroke,
            );
            painter.rect_stroke(
                egui::Rect::from_min_size(c + Vec2::new(-2.0, -2.0), Vec2::new(8.0, 9.0)),
                Rounding::same(1.5),
                stroke,
            );
        }
        LogIcon::Export => {
            painter.line_segment([c + Vec2::new(0.0, -7.0), c + Vec2::new(0.0, 2.0)], stroke);
            painter.line_segment([c + Vec2::new(-4.0, -2.0), c + Vec2::new(0.0, 2.0)], stroke);
            painter.line_segment([c + Vec2::new(4.0, -2.0), c + Vec2::new(0.0, 2.0)], stroke);
            painter.line_segment([c + Vec2::new(-6.0, 5.0), c + Vec2::new(-6.0, 7.0)], stroke);
            painter.line_segment([c + Vec2::new(-6.0, 7.0), c + Vec2::new(6.0, 7.0)], stroke);
            painter.line_segment([c + Vec2::new(6.0, 7.0), c + Vec2::new(6.0, 5.0)], stroke);
        }
        LogIcon::Clear => {
            painter.line_segment(
                [c + Vec2::new(-6.0, -5.0), c + Vec2::new(6.0, -5.0)],
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(-2.0, -7.0), c + Vec2::new(2.0, -7.0)],
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(-5.0, -5.0), c + Vec2::new(-4.0, 7.0)],
                stroke,
            );
            painter.line_segment([c + Vec2::new(5.0, -5.0), c + Vec2::new(4.0, 7.0)], stroke);
            painter.line_segment([c + Vec2::new(-4.0, 7.0), c + Vec2::new(4.0, 7.0)], stroke);
        }
        LogIcon::Fullscreen => {
            painter.line_segment(
                [c + Vec2::new(-6.0, -2.0), c + Vec2::new(-6.0, -6.0)],
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(-6.0, -6.0), c + Vec2::new(-2.0, -6.0)],
                stroke,
            );
            painter.line_segment([c + Vec2::new(6.0, -2.0), c + Vec2::new(6.0, -6.0)], stroke);
            painter.line_segment([c + Vec2::new(6.0, -6.0), c + Vec2::new(2.0, -6.0)], stroke);
            painter.line_segment([c + Vec2::new(-6.0, 2.0), c + Vec2::new(-6.0, 6.0)], stroke);
            painter.line_segment([c + Vec2::new(-6.0, 6.0), c + Vec2::new(-2.0, 6.0)], stroke);
            painter.line_segment([c + Vec2::new(6.0, 2.0), c + Vec2::new(6.0, 6.0)], stroke);
            painter.line_segment([c + Vec2::new(6.0, 6.0), c + Vec2::new(2.0, 6.0)], stroke);
        }
        LogIcon::BackToBottom => {
            painter.line_segment([c + Vec2::new(0.0, -7.0), c + Vec2::new(0.0, 3.0)], stroke);
            painter.line_segment([c + Vec2::new(-4.0, -1.0), c + Vec2::new(0.0, 3.0)], stroke);
            painter.line_segment([c + Vec2::new(4.0, -1.0), c + Vec2::new(0.0, 3.0)], stroke);
            painter.line_segment([c + Vec2::new(-6.0, 7.0), c + Vec2::new(6.0, 7.0)], stroke);
        }
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn components_dark_primary(text: &'static str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).strong().color(Color32::WHITE))
        .fill(Color32::from_rgb(65, 112, 180))
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(theme::RADIUS_SM))
        .min_size(Vec2::new(0.0, theme::CONTROL_HEIGHT))
}

fn components_dark_secondary(text: &'static str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).color(TEXT_MUTED))
        .fill(TOOLBAR_BG)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .rounding(Rounding::same(theme::RADIUS_SM))
        .min_size(Vec2::new(0.0, theme::CONTROL_HEIGHT))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::LogStream;

    #[test]
    fn detects_log_levels_from_content_and_stream() {
        assert_eq!(
            detect_level("ERROR database failed", LogStream::Stdout),
            LogLevel::Error
        );
        assert_eq!(
            detect_level(" WARN slow request ", LogStream::Stdout),
            LogLevel::Warn
        );
        assert_eq!(
            detect_level("DEBUG loading", LogStream::Stdout),
            LogLevel::Debug
        );
        assert_eq!(
            detect_level("plain output", LogStream::Stdout),
            LogLevel::Info
        );
        assert_eq!(
            detect_level("plain output", LogStream::Stderr),
            LogLevel::Error
        );
    }

    #[test]
    fn stack_trace_lines_inherit_error_context() {
        assert_eq!(
            detect_level_with_context(
                "INFO\tat com.example.Service.run(Service.java:10)",
                LogStream::Stdout,
                LogLevel::Error
            ),
            LogLevel::Error
        );
        assert_eq!(
            detect_level_with_context("INFO request completed", LogStream::Stdout, LogLevel::Error),
            LogLevel::Info
        );
        assert_eq!(
            detect_level_with_context(
                "INFO\tCaused by: java.lang.IllegalStateException",
                LogStream::Stdout,
                LogLevel::Error
            ),
            LogLevel::Error
        );
    }
    #[test]
    fn collapses_consecutive_stack_trace_lines() {
        let mut viewer = LogViewer::new();
        viewer.push(LogStream::Stdout, "ERROR ServiceException: failed");
        viewer.push(
            LogStream::Stdout,
            "INFO\tat com.example.One.run(One.java:10)",
        );
        viewer.push(
            LogStream::Stdout,
            "INFO\tat com.example.Two.run(Two.java:20)",
        );
        viewer.push(
            LogStream::Stdout,
            "INFO\tCaused by: java.lang.IllegalStateException",
        );
        viewer.filter_cache();

        assert_eq!(viewer.counts[LogLevel::Error.index()], 4);
        assert_eq!(viewer.display_rows.len(), 2);
        let group_id = viewer
            .display_rows
            .iter()
            .find_map(|row| match row {
                LogDisplayRow::StackHeader { group_id, .. } => Some(*group_id),
                _ => None,
            })
            .expect("stack group");
        viewer.expanded_stack_groups.insert(group_id);
        viewer.filter_dirty = true;
        viewer.filter_cache();
        assert_eq!(viewer.display_rows.len(), 5);
    }
    #[test]
    fn caps_log_buffer_and_tracks_counts() {
        let mut viewer = LogViewer::new();
        for index in 0..(MAX_LOG_LINES + 3) {
            viewer.push(LogStream::Stdout, format!("line {index}"));
        }
        assert_eq!(viewer.len(), MAX_LOG_LINES);
        assert_eq!(viewer.counts[LogLevel::Info.index()], MAX_LOG_LINES);
    }
}
