#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod components;
mod detect;
mod log_viewer;
mod model;
mod process;
mod theme;

use app::RunnerApp;
use eframe::egui;

fn main() -> eframe::Result<()> {
    if handle_scan_command() {
        return Ok(());
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1220.0, 780.0])
            .with_min_inner_size([900.0, 600.0])
            .with_title("ProjectRunner")
            .with_icon(std::sync::Arc::new(app_icon())),
        ..Default::default()
    };

    eframe::run_native(
        "ProjectRunner",
        options,
        Box::new(|context| Ok(Box::new(RunnerApp::new(context)))),
    )
}

fn handle_scan_command() -> bool {
    let mut arguments = std::env::args().skip(1);
    if arguments.next().as_deref() != Some("--scan") {
        return false;
    }

    let Some(path) = arguments.next() else {
        eprintln!("用法: ProjectRunner.exe --scan <目录>");
        return true;
    };
    let modules = detect::discover_maven_modules(std::path::Path::new(&path));
    if modules.is_empty() {
        println!("未发现可运行的 Maven 模块: {path}");
        return true;
    }

    for module in modules {
        println!(
            "{}\t{}\t{}\t{}",
            module.name,
            module.packaging,
            module.main_class.unwrap_or_else(|| "<未识别>".to_owned()),
            module.path.display()
        );
    }
    true
}
fn app_icon() -> egui::IconData {
    const SIZE: usize = 64;
    let mut rgba = vec![0_u8; SIZE * SIZE * 4];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let radius = 14.0;
            let dx = (px - 32.0).abs() - (32.0 - radius);
            let dy = (py - 32.0).abs() - (32.0 - radius);
            let outside = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
            if outside > 0.0 {
                continue;
            }

            let offset = (y * SIZE + x) * 4;
            let shade = ((px + py) / 128.0 * 24.0) as u8;
            rgba[offset] = 70_u8.saturating_add(shade);
            rgba[offset + 1] = 132_u8.saturating_add(shade);
            rgba[offset + 2] = 255;
            rgba[offset + 3] = 255;

            let in_triangle =
                (24.0..=47.0).contains(&px) && (px - 24.0) * 0.72 >= (py - 32.0).abs();
            if in_triangle {
                rgba[offset] = 255;
                rgba[offset + 1] = 255;
                rgba[offset + 2] = 255;
            }
        }
    }

    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
}
