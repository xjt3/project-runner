use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, Frame, Id, Label, Layout, Margin, RichText, Rounding, ScrollArea,
    Sense, Stroke, Vec2,
};

use crate::components;
use crate::detect::{
    detect_main_classes, detect_primary_main_class, discover_maven_modules, MavenModule,
};
use crate::log_viewer::LogViewer;
use crate::model::{
    config_path, load_config, migrate_legacy_config, next_project_id, next_service_id,
    project_name, save_config, validate_any_dir, validate_main_class, validate_project_dir,
    JdkConfig, LaunchMode, MavenConfig, NodeConfig, ProjectConfig, SavedConfig, ServiceConfig,
    CONFIG_VERSION,
};
use crate::process::{
    describe_exit, start_command_process, start_java_process, stop_process_tree, JavaLaunchSpec,
    LogEvent, LogStream, RunningProcess,
};
use crate::theme::{self, apply_theme, configure_fonts, ThemeMode};

#[derive(Clone, Copy, Debug)]
struct ExitInfo {
    code: Option<i32>,
    success: bool,
    manual_stop: bool,
}

struct ServiceState {
    config: ServiceConfig,
    log_viewer: LogViewer,
    running: Option<RunningProcess>,
    last_exit: Option<ExitInfo>,
    manual_stop_requested: bool,
}

impl ServiceState {
    fn new(config: ServiceConfig) -> Self {
        Self {
            config,
            log_viewer: LogViewer::new(),
            running: None,
            last_exit: None,
            manual_stop_requested: false,
        }
    }

    fn push_log(&mut self, stream: LogStream, text: impl Into<String>) {
        self.log_viewer.push(stream, text);
    }

    fn push_system(&mut self, text: impl Into<String>) {
        self.push_log(LogStream::System, text);
    }
}

#[derive(Clone)]
struct ProjectRenameEditor {
    project_id: u64,
    name: String,
    error: Option<String>,
}

#[derive(Clone)]
struct ProjectEnvironmentEditor {
    project_id: u64,
    jdk_id: Option<u64>,
    maven_id: Option<u64>,
    node_id: Option<u64>,
}

#[derive(Clone)]
struct ServiceEditor {
    editing_id: Option<u64>,
    name: String,
    path: String,
    launch_mode: LaunchMode,
    command: String,
    main_class: String,
    vm_args: String,
    program_args: String,
    error: Option<String>,
}

struct Toast {
    message: String,
    error: bool,
    born: Instant,
}

#[derive(Clone, Copy)]
enum ListAction {
    Select(u64),
    Start(u64),
    Stop(u64),
    Edit(u64),
    Delete(u64),
    ClearLogs(u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AppView {
    ProjectList,
    Services,
    Settings,
}

#[derive(Clone, Copy)]
enum ProjectAction {
    Open(u64),
    Rename(u64),
    Environment(u64),
    Delete(u64),
}

#[derive(Clone, Copy)]
enum DetailAction {
    Start,
    Stop,
}

pub struct RunnerApp {
    projects: Vec<ProjectConfig>,
    services: Vec<ServiceState>,
    active_project_id: Option<u64>,
    selected_id: Option<u64>,
    view_mode: AppView,
    editor: Option<ServiceEditor>,
    project_rename_editor: Option<ProjectRenameEditor>,
    project_environment_editor: Option<ProjectEnvironmentEditor>,
    delete_target: Option<u64>,
    project_delete_target: Option<u64>,
    event_tx: Sender<LogEvent>,
    event_rx: Receiver<LogEvent>,
    settings_path: std::path::PathBuf,
    toast: Option<Toast>,
    always_on_top: bool,
    shutdown_complete: bool,
    jdks: Vec<JdkConfig>,
    mavens: Vec<MavenConfig>,
    nodes: Vec<NodeConfig>,
    default_jdk_id: Option<u64>,
    default_maven_id: Option<u64>,
    default_node_id: Option<u64>,
    theme_mode: ThemeMode,
}

impl RunnerApp {
    pub fn new(context: &eframe::CreationContext<'_>) -> Self {
        configure_fonts(&context.egui_ctx);

        let (event_tx, event_rx) = mpsc::channel();
        let settings_path = config_path();
        let migration_result = migrate_legacy_config(&settings_path);
        let mut app = Self {
            projects: Vec::new(),
            services: Vec::new(),
            active_project_id: None,
            selected_id: None,
            view_mode: AppView::ProjectList,
            editor: None,
            project_rename_editor: None,
            project_environment_editor: None,
            delete_target: None,
            project_delete_target: None,
            event_tx,
            event_rx,
            settings_path,
            toast: None,
            always_on_top: false,
            shutdown_complete: false,
            jdks: Vec::new(),
            mavens: Vec::new(),
            nodes: Vec::new(),
            default_jdk_id: None,
            default_maven_id: None,
            default_node_id: None,
            theme_mode: ThemeMode::Light,
        };
        app.load_settings();
        apply_theme(&context.egui_ctx, app.theme_mode);
        match migration_result {
            Ok(true) => app.show_toast("配置已迁移到项目根目录", false),
            Ok(false) => {}
            Err(error) => app.show_toast(error, true),
        }
        if app.always_on_top {
            context
                .egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                    egui::WindowLevel::AlwaysOnTop,
                ));
        }
        app
    }

    fn load_settings(&mut self) {
        match load_config(&self.settings_path) {
            Ok(Some(saved)) => {
                self.projects = saved.projects;
                self.services = self
                    .projects
                    .iter()
                    .flat_map(|project| {
                        project.services.iter().cloned().map(move |mut service| {
                            service.project_id = Some(project.id);
                            ServiceState::new(service)
                        })
                    })
                    .collect();
                self.active_project_id = saved
                    .active_project_id
                    .filter(|id| self.projects.iter().any(|project| project.id == *id))
                    .or_else(|| self.projects.first().map(|project| project.id));
                self.always_on_top = saved.always_on_top;
                self.jdks = saved.jdks;
                self.mavens = saved.mavens;
                self.nodes = saved.nodes;
                self.default_jdk_id = saved
                    .default_jdk_id
                    .filter(|id| self.jdks.iter().any(|jdk| jdk.id == *id));
                self.default_maven_id = saved
                    .default_maven_id
                    .filter(|id| self.mavens.iter().any(|maven| maven.id == *id));
                self.default_node_id = saved
                    .default_node_id
                    .filter(|id| self.nodes.iter().any(|node| node.id == *id));
                self.selected_id = self.restore_selected_service_id();
            }
            Ok(None) => {}
            Err(error) => self.show_toast(error, true),
        }
    }

    fn persist(&mut self) {
        let projects = self
            .projects
            .iter()
            .map(|project| {
                let mut cached = project.clone();
                cached.services = self
                    .services
                    .iter()
                    .filter(|service| service.config.project_id == Some(project.id))
                    .map(|service| service.config.clone())
                    .collect();
                cached
            })
            .collect();
        let saved = SavedConfig {
            version: CONFIG_VERSION,
            projects,
            services: Vec::new(),
            active_project_id: self.active_project_id,
            always_on_top: self.always_on_top,
            jdks: self.jdks.clone(),
            mavens: self.mavens.clone(),
            nodes: self.nodes.clone(),
            default_jdk_id: self.default_jdk_id,
            default_maven_id: self.default_maven_id,
            default_node_id: self.default_node_id,
            dark_mode: false,
        };

        if let Err(error) = save_config(&self.settings_path, &saved) {
            self.show_toast(error, true);
        }
    }

    fn active_project(&self) -> Option<&ProjectConfig> {
        self.active_project_id
            .and_then(|id| self.projects.iter().find(|project| project.id == id))
    }

    fn active_project_mut(&mut self) -> Option<&mut ProjectConfig> {
        self.active_project_id
            .and_then(|id| self.projects.iter_mut().find(|project| project.id == id))
    }

    fn restore_selected_service_id(&self) -> Option<u64> {
        let project = self.active_project()?;
        if project.selected_service_id.is_some_and(|service_id| {
            self.services.iter().any(|service| {
                service.config.id == service_id && service.config.project_id == Some(project.id)
            })
        }) {
            return project.selected_service_id;
        }
        self.services
            .iter()
            .find(|service| service.config.project_id == Some(project.id))
            .map(|service| service.config.id)
    }

    fn open_project(&mut self, project_id: u64) {
        if !self.projects.iter().any(|project| project.id == project_id) {
            return;
        }
        self.active_project_id = Some(project_id);
        if let Some(project) = self.active_project_mut() {
            project.last_opened_at = unix_timestamp_millis();
        }
        self.selected_id = self.restore_selected_service_id();
        self.view_mode = AppView::Services;
        self.persist();
    }

    fn show_project_list(&mut self) {
        self.view_mode = AppView::ProjectList;
    }

    fn active_service_indices(&self) -> Vec<usize> {
        let Some(project_id) = self.active_project_id else {
            return Vec::new();
        };
        self.services
            .iter()
            .enumerate()
            .filter_map(|(index, service)| {
                (service.config.project_id == Some(project_id)).then_some(index)
            })
            .collect()
    }

    fn project_service_count(&self, project_id: u64) -> usize {
        self.services
            .iter()
            .filter(|service| service.config.project_id == Some(project_id))
            .count()
    }

    fn show_toast(&mut self, message: impl Into<String>, error: bool) {
        self.toast = Some(Toast {
            message: message.into(),
            error,
            born: Instant::now(),
        });
    }

    fn add_project_from_dialog(&mut self) {
        let Some(folder) = rfd::FileDialog::new()
            .set_title("选择 Maven 项目根目录")
            .pick_folder()
        else {
            return;
        };

        let normalized_root = normalize_path(&folder);
        if let Some(existing_id) = self
            .projects
            .iter()
            .find(|project| normalize_path(Path::new(&project.root_path)) == normalized_root)
            .map(|project| project.id)
        {
            self.refresh_project(existing_id);
            self.open_project(existing_id);
            self.show_toast("项目已存在，已打开并刷新。", false);
            return;
        }

        let modules = discover_maven_modules(&folder);
        if modules.is_empty() {
            self.show_toast("该目录下未发现可运行的 Maven 服务模块。", true);
            return;
        }

        let id = next_project_id(&self.projects);
        let name = self.unique_project_name(&project_name(&folder));
        let mut project = ProjectConfig::new(id, name, folder.display().to_string());
        project.last_opened_at = unix_timestamp_millis();
        self.projects.push(project);
        self.active_project_id = Some(id);
        let imported = self.import_maven_modules(id, modules);
        self.selected_id = self.restore_selected_service_id();
        self.view_mode = AppView::Services;
        self.persist();
        self.show_toast(format!("已添加项目并导入 {imported} 个服务"), false);
    }

    fn refresh_project(&mut self, project_id: u64) {
        let Some(project) = self
            .projects
            .iter()
            .find(|project| project.id == project_id)
            .cloned()
        else {
            return;
        };
        let root = Path::new(&project.root_path);
        if !root.is_dir() {
            self.show_toast("项目根目录不存在，无法刷新。", true);
            return;
        }

        let modules = discover_maven_modules(root);
        if modules.is_empty() {
            self.show_toast("未发现可运行的 Maven 服务模块。", true);
            return;
        }

        let added = self.import_maven_modules(project_id, modules);
        self.persist();
        self.show_toast(format!("项目已刷新，新增 {added} 个服务"), false);
    }

    fn delete_project(&mut self, project_id: u64) {
        if self.services.iter().any(|service| {
            service.config.project_id == Some(project_id) && service.running.is_some()
        }) {
            self.show_toast("项目中有服务正在运行，停止后才能删除项目。", true);
            self.project_delete_target = None;
            return;
        }

        let Some(index) = self
            .projects
            .iter()
            .position(|project| project.id == project_id)
        else {
            self.project_delete_target = None;
            return;
        };
        let name = self.projects[index].name.clone();
        self.projects.remove(index);
        self.services
            .retain(|service| service.config.project_id != Some(project_id));

        if self.active_project_id == Some(project_id) {
            self.active_project_id = self
                .projects
                .iter()
                .max_by_key(|project| project.last_opened_at)
                .map(|project| project.id);
            self.selected_id = self.restore_selected_service_id();
        }
        self.project_delete_target = None;
        if self.projects.is_empty() {
            self.view_mode = AppView::ProjectList;
        }
        self.persist();
        self.show_toast(format!("已删除项目“{name}”"), false);
    }

    fn open_project_rename(&mut self, project_id: u64) {
        let Some(project) = self
            .projects
            .iter()
            .find(|project| project.id == project_id)
        else {
            return;
        };
        self.project_rename_editor = Some(ProjectRenameEditor {
            project_id,
            name: project.name.clone(),
            error: None,
        });
    }

    fn save_project_rename(&mut self, editor: ProjectRenameEditor) {
        let name = editor.name.trim().to_owned();
        if name.is_empty() {
            self.project_rename_editor = Some(ProjectRenameEditor {
                error: Some("请输入项目名称。".to_owned()),
                ..editor
            });
            return;
        }
        if self
            .projects
            .iter()
            .any(|project| project.id != editor.project_id && project.name == name)
        {
            self.project_rename_editor = Some(ProjectRenameEditor {
                error: Some("已存在同名项目，请换一个名称。".to_owned()),
                ..editor
            });
            return;
        }

        if let Some(project) = self
            .projects
            .iter_mut()
            .find(|project| project.id == editor.project_id)
        {
            project.name = name.clone();
        }
        self.project_rename_editor = None;
        self.persist();
        self.show_toast(format!("项目已重命名为“{name}”"), false);
    }
    fn unique_project_name(&self, base: &str) -> String {
        if !self.projects.iter().any(|project| project.name == base) {
            return base.to_owned();
        }
        for suffix in 2..=9999 {
            let candidate = format!("{base} ({suffix})");
            if !self
                .projects
                .iter()
                .any(|project| project.name == candidate)
            {
                return candidate;
            }
        }
        base.to_owned()
    }
    fn select_service(&mut self, id: u64) {
        self.selected_id = Some(id);
        if let Some(project) = self.active_project_mut() {
            project.selected_service_id = Some(id);
        }
        self.persist();
    }
    fn add_jdk_from_dialog(&mut self) {
        let Some(folder) = rfd::FileDialog::new()
            .set_title("选择 JDK 主目录")
            .pick_folder()
        else {
            return;
        };
        if !folder.join("bin").join("java.exe").is_file() {
            self.show_toast("所选目录不是有效 JDK：未找到 bin\\java.exe。", true);
            return;
        }
        let normalized = normalize_path(&folder);
        if self
            .jdks
            .iter()
            .any(|jdk| normalize_path(Path::new(&jdk.path)) == normalized)
        {
            self.show_toast("该 JDK 已经添加。", false);
            return;
        }

        let id = self.next_jdk_id();
        let name = self.unique_tool_name(
            &detect_jdk_name(&folder),
            self.jdks.iter().map(|jdk| jdk.name.as_str()),
        );
        self.jdks.push(JdkConfig {
            id,
            name,
            path: folder.display().to_string(),
        });
        if self.default_jdk_id.is_none() {
            self.default_jdk_id = Some(id);
        }
        self.persist();
        self.show_toast("已添加 JDK", false);
    }

    fn add_maven_from_dialog(&mut self) {
        let Some(folder) = rfd::FileDialog::new()
            .set_title("选择 Maven 主目录或 bin 目录")
            .pick_folder()
        else {
            return;
        };
        let Some(home) = normalize_maven_home(&folder) else {
            self.show_toast("所选目录不是有效 Maven：未找到 bin\\mvn.cmd。", true);
            return;
        };
        let normalized = normalize_path(&home);
        if self
            .mavens
            .iter()
            .any(|maven| normalize_path(Path::new(&maven.path)) == normalized)
        {
            self.show_toast("该 Maven 已经添加。", false);
            return;
        }

        let id = self.next_maven_id();
        let name = self.unique_tool_name(
            &detect_maven_name(&home),
            self.mavens.iter().map(|maven| maven.name.as_str()),
        );
        self.mavens.push(MavenConfig {
            id,
            name,
            path: home.display().to_string(),
        });
        if self.default_maven_id.is_none() {
            self.default_maven_id = Some(id);
        }
        self.persist();
        self.show_toast("已添加 Maven", false);
    }

    fn add_node_from_dialog(&mut self) {
        let Some(folder) = rfd::FileDialog::new()
            .set_title("选择 Node.js 安装目录")
            .pick_folder()
        else {
            return;
        };
        let Some(home) = normalize_node_home(&folder) else {
            self.show_toast("所选目录不是有效 Node.js：未找到 node.exe。", true);
            return;
        };
        let normalized = normalize_path(&home);
        if self
            .nodes
            .iter()
            .any(|node| normalize_path(Path::new(&node.path)) == normalized)
        {
            self.show_toast("该 Node.js 已经添加。", false);
            return;
        }

        let id = self.next_node_id();
        let name = self.unique_tool_name(
            &detect_node_name(&home),
            self.nodes.iter().map(|node| node.name.as_str()),
        );
        self.nodes.push(NodeConfig {
            id,
            name,
            path: home.display().to_string(),
        });
        if self.default_node_id.is_none() {
            self.default_node_id = Some(id);
        }
        self.persist();
        self.show_toast("已添加 Node.js", false);
    }

    fn remove_node(&mut self, id: u64) {
        self.nodes.retain(|node| node.id != id);
        if self.default_node_id == Some(id) {
            self.default_node_id = None;
        }
        for project in &mut self.projects {
            if project.node_id == Some(id) {
                project.node_id = None;
            }
        }
        self.persist();
    }
    fn remove_jdk(&mut self, id: u64) {
        self.jdks.retain(|jdk| jdk.id != id);
        if self.default_jdk_id == Some(id) {
            self.default_jdk_id = None;
        }
        for project in &mut self.projects {
            if project.jdk_id == Some(id) {
                project.jdk_id = None;
            }
        }
        self.persist();
    }

    fn remove_maven(&mut self, id: u64) {
        self.mavens.retain(|maven| maven.id != id);
        if self.default_maven_id == Some(id) {
            self.default_maven_id = None;
        }
        for project in &mut self.projects {
            if project.maven_id == Some(id) {
                project.maven_id = None;
            }
        }
        self.persist();
    }

    fn next_jdk_id(&self) -> u64 {
        let timestamp = unix_timestamp_millis();
        let max_existing = self.jdks.iter().map(|jdk| jdk.id).max().unwrap_or(0);
        timestamp.max(max_existing.saturating_add(1))
    }

    fn next_node_id(&self) -> u64 {
        let timestamp = unix_timestamp_millis();
        let max_existing = self.nodes.iter().map(|node| node.id).max().unwrap_or(0);
        timestamp.max(max_existing.saturating_add(1))
    }
    fn next_maven_id(&self) -> u64 {
        let timestamp = unix_timestamp_millis();
        let max_existing = self.mavens.iter().map(|maven| maven.id).max().unwrap_or(0);
        timestamp.max(max_existing.saturating_add(1))
    }

    fn unique_tool_name<'a>(&self, base: &str, names: impl Iterator<Item = &'a str>) -> String {
        let names = names.collect::<Vec<_>>();
        if !names.contains(&base) {
            return base.to_owned();
        }
        for suffix in 2..=9999 {
            let candidate = format!("{base} ({suffix})");
            if !names.contains(&candidate.as_str()) {
                return candidate;
            }
        }
        base.to_owned()
    }

    fn effective_jdk_path(&self, project: &ProjectConfig) -> Option<std::path::PathBuf> {
        let id = project.jdk_id.or(self.default_jdk_id)?;
        self.jdks
            .iter()
            .find(|jdk| jdk.id == id)
            .map(|jdk| std::path::PathBuf::from(&jdk.path))
    }

    fn effective_maven_path(&self, project: &ProjectConfig) -> Option<std::path::PathBuf> {
        if let Some(id) = project.maven_id.or(self.default_maven_id) {
            return self
                .mavens
                .iter()
                .find(|maven| maven.id == id)
                .map(|maven| std::path::PathBuf::from(&maven.path));
        }
        non_empty_env_path("MAVEN_HOME")
    }

    fn effective_node_path(&self, project: &ProjectConfig) -> Option<std::path::PathBuf> {
        if let Some(id) = project.node_id.or(self.default_node_id) {
            return self
                .nodes
                .iter()
                .find(|node| node.id == id)
                .map(|node| std::path::PathBuf::from(&node.path));
        }
        non_empty_env_path("NODE_HOME")
    }
    fn project_environment_summary(&self, project: &ProjectConfig) -> String {
        let jdk = project
            .jdk_id
            .or(self.default_jdk_id)
            .and_then(|id| self.jdks.iter().find(|jdk| jdk.id == id))
            .map(|jdk| jdk.name.as_str())
            .unwrap_or("系统 JDK");
        let maven = project
            .maven_id
            .or(self.default_maven_id)
            .and_then(|id| self.mavens.iter().find(|maven| maven.id == id))
            .map(|maven| maven.name.as_str())
            .unwrap_or("系统环境");
        let node = project
            .node_id
            .or(self.default_node_id)
            .and_then(|id| self.nodes.iter().find(|node| node.id == id))
            .map(|node| node.name.as_str())
            .unwrap_or("系统环境");
        format!("JDK: {jdk} · Maven: {maven} · Node: {node}")
    }

    fn open_project_environment(&mut self, project_id: u64) {
        let Some(project) = self
            .projects
            .iter()
            .find(|project| project.id == project_id)
        else {
            return;
        };
        self.project_environment_editor = Some(ProjectEnvironmentEditor {
            project_id,
            jdk_id: project.jdk_id,
            maven_id: project.maven_id,
            node_id: project.node_id,
        });
    }

    fn save_project_environment(&mut self, editor: ProjectEnvironmentEditor) {
        if let Some(project) = self
            .projects
            .iter_mut()
            .find(|project| project.id == editor.project_id)
        {
            project.jdk_id = editor.jdk_id;
            project.maven_id = editor.maven_id;
            project.node_id = editor.node_id;
        }
        self.project_environment_editor = None;
        self.persist();
        self.show_toast("项目运行环境已保存", false);
    }
    fn selected_index(&self) -> Option<usize> {
        self.selected_id.and_then(|id| {
            self.services
                .iter()
                .position(|service| service.config.id == id)
        })
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        self.services
            .iter()
            .position(|service| service.config.id == id)
    }

    fn open_add_editor(&mut self) {
        if self.active_project_id.is_none() {
            self.show_toast("请先添加或打开一个项目。", true);
            self.show_project_list();
            return;
        }
        self.editor = Some(ServiceEditor {
            editing_id: None,
            name: String::new(),
            path: String::new(),
            launch_mode: LaunchMode::Maven,
            command: String::new(),
            main_class: String::new(),
            vm_args: String::new(),
            program_args: String::new(),
            error: None,
        });
    }

    fn open_edit_editor(&mut self, index: usize) {
        let service = &self.services[index];
        if service.running.is_some() {
            self.show_toast("服务运行中，停止后才能编辑配置。", true);
            return;
        }
        self.editor = Some(ServiceEditor {
            editing_id: Some(service.config.id),
            name: service.config.name.clone(),
            path: service.config.path.clone(),
            launch_mode: service.config.launch_mode,
            command: service.config.command.clone(),
            main_class: service.config.main_class.clone(),
            vm_args: service.config.vm_args.clone(),
            program_args: service.config.program_args.clone(),
            error: None,
        });
    }

    fn import_maven_modules(&mut self, project_id: u64, modules: Vec<MavenModule>) -> usize {
        let mut existing = self
            .services
            .iter()
            .map(|service| service.config.clone())
            .collect::<Vec<_>>();
        let mut imported = 0;
        let module_count = modules.len();
        let mut first_id = None;

        for module in modules {
            let normalized_path = normalize_path(&module.path);
            if let Some(existing_index) = self.services.iter().position(|service| {
                service.config.project_id == Some(project_id)
                    && service.config.launch_mode == LaunchMode::Maven
                    && normalize_path(Path::new(&service.config.path)) == normalized_path
            }) {
                if self.services[existing_index]
                    .config
                    .main_class
                    .trim()
                    .is_empty()
                {
                    if let Some(main_class) = module.main_class {
                        self.services[existing_index].config.main_class = main_class;
                    }
                }
                continue;
            }

            let id = next_service_id(&existing);
            let name = self.unique_service_name(&module.name);
            let mut config = ServiceConfig::new(
                id,
                name,
                module.path.display().to_string(),
                module.main_class.unwrap_or_default(),
            );
            config.project_id = Some(project_id);
            config.launch_mode = LaunchMode::Maven;
            config.command = String::new();
            config.vm_args = String::new();
            config.program_args = String::new();
            existing.push(config.clone());
            self.services.push(ServiceState::new(config));
            first_id.get_or_insert(id);
            imported += 1;
        }

        if let Some(id) = first_id {
            self.selected_id = Some(id);
            if let Some(project) = self
                .projects
                .iter_mut()
                .find(|project| project.id == project_id)
            {
                project.selected_service_id = Some(id);
            }
            self.persist();
            self.show_toast(format!("已从目录导入 {imported} 个 Maven 服务"), false);
        } else if module_count > 0 {
            self.show_toast("所选目录中的 Maven 服务已全部存在。", false);
        }

        imported
    }

    fn unique_service_name(&self, base: &str) -> String {
        if !self
            .services
            .iter()
            .any(|service| service.config.name == base)
        {
            return base.to_owned();
        }

        for suffix in 2..=9999 {
            let candidate = format!("{base} ({suffix})");
            if !self
                .services
                .iter()
                .any(|service| service.config.name == candidate)
            {
                return candidate;
            }
        }
        base.to_owned()
    }
    fn save_editor(&mut self, editor: ServiceEditor) {
        let name = editor.name.trim().to_owned();
        if name.is_empty() {
            self.editor = Some(ServiceEditor {
                error: Some("请输入服务名称。".to_owned()),
                ..editor
            });
            return;
        }

        let directory_result = if editor.launch_mode == LaunchMode::Maven {
            validate_project_dir(&editor.path)
        } else {
            validate_any_dir(&editor.path)
        };
        let directory = match directory_result {
            Ok(directory) => directory,
            Err(error) => {
                self.editor = Some(ServiceEditor {
                    error: Some(error),
                    ..editor
                });
                return;
            }
        };

        let command = editor.command.trim().to_owned();
        if editor.launch_mode != LaunchMode::Maven && command.is_empty() {
            self.editor = Some(ServiceEditor {
                error: Some("请输入启动命令。".to_owned()),
                ..editor
            });
            return;
        }

        let main_class = if editor.launch_mode == LaunchMode::Maven {
            editor.main_class.trim().to_owned()
        } else {
            String::new()
        };
        if let Err(error) = validate_main_class(&main_class) {
            self.editor = Some(ServiceEditor {
                error: Some(error),
                ..editor
            });
            return;
        }
        let vm_args = editor.vm_args.trim().to_owned();
        let program_args = editor.program_args.trim().to_owned();
        let Some(project_id) = self.active_project_id else {
            self.editor = Some(ServiceEditor {
                error: Some("请先添加或打开一个项目。".to_owned()),
                ..editor
            });
            return;
        };

        let id = if let Some(id) = editor.editing_id {
            if let Some(service) = self
                .services
                .iter_mut()
                .find(|service| service.config.id == id)
            {
                service.config.name = name.clone();
                service.config.path = directory.display().to_string();
                service.config.launch_mode = editor.launch_mode;
                service.config.command = command.clone();
                service.config.main_class = main_class;
                service.config.vm_args = vm_args;
                service.config.program_args = program_args;
            }
            id
        } else {
            let existing = self
                .services
                .iter()
                .map(|service| service.config.clone())
                .collect::<Vec<_>>();
            let id = next_service_id(&existing);
            let mut config = ServiceConfig::new(
                id,
                name.clone(),
                directory.display().to_string(),
                main_class,
            );
            config.project_id = Some(project_id);
            config.launch_mode = editor.launch_mode;
            config.command = command;
            config.vm_args = vm_args;
            config.program_args = program_args;
            self.services.push(ServiceState::new(config));
            id
        };

        self.selected_id = Some(id);
        if let Some(project) = self
            .projects
            .iter_mut()
            .find(|project| project.id == project_id)
        {
            project.selected_service_id = Some(id);
        }
        self.editor = None;
        self.persist();
        self.show_toast(format!("已保存服务“{name}”"), false);
    }

    fn delete_service(&mut self, id: u64) {
        let Some(index) = self.index_of(id) else {
            self.delete_target = None;
            return;
        };
        if self.services[index].running.is_some() {
            self.show_toast("运行中的服务不能删除。", true);
            self.delete_target = None;
            return;
        }

        let name = self.services[index].config.name.clone();
        self.services.remove(index);
        let next_selected = self
            .active_service_indices()
            .first()
            .map(|index| self.services[*index].config.id);
        self.selected_id = next_selected;
        if let Some(project) = self.active_project_mut() {
            project.selected_service_id = next_selected;
        }
        self.delete_target = None;
        self.persist();
        self.show_toast(format!("已删除服务“{name}”"), false);
    }

    fn start_service(&mut self, index: usize) {
        if index >= self.services.len() || self.services[index].running.is_some() {
            return;
        }

        let config = self.services[index].config.clone();
        if config.launch_mode != LaunchMode::Maven {
            self.start_generic_service(index);
            return;
        }
        let project = self.active_project().cloned();
        let project_root = project
            .as_ref()
            .map(|project| std::path::PathBuf::from(&project.root_path));
        let effective_jdk = project
            .as_ref()
            .and_then(|project| self.effective_jdk_path(project));
        let effective_maven = project
            .as_ref()
            .and_then(|project| self.effective_maven_path(project));
        let directory = match validate_project_dir(&config.path) {
            Ok(directory) => directory,
            Err(error) => {
                self.services[index].push_system(format!("启动失败：{error}"));
                self.show_toast(error, true);
                return;
            }
        };

        let mut config = config;
        if config.main_class.trim().is_empty() {
            match detect_primary_main_class(&directory) {
                Some(main_class) => {
                    config.main_class = main_class.clone();
                    self.services[index].config.main_class = main_class.clone();
                    self.persist();
                    self.services[index].push_system(format!("自动识别主类：{main_class}"));
                }
                None => {
                    let error = "未检测到可启动的主类，请在服务配置中手动填写主类。".to_owned();
                    self.services[index].push_log(LogStream::Stderr, error.clone());
                    self.show_toast(error, true);
                    return;
                }
            }
        }

        let main_class = config.main_class.trim().to_owned();
        if let Err(error) = validate_main_class(&main_class) {
            self.services[index].push_log(LogStream::Stderr, error.clone());
            self.show_toast(error, true);
            return;
        }

        self.services[index].push_system("启动方式：Maven 编译 + 依赖 classpath + java 主类");
        self.services[index].push_system(format!("主类：{main_class}"));
        self.services[index].push_system(format!("工作目录：{}", directory.display()));
        self.services[index].push_system(format!(
            "JDK：{}",
            effective_jdk
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "系统 JAVA_HOME / PATH".to_owned())
        ));
        self.services[index].push_system(format!(
            "Maven：{}",
            effective_maven
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "Maven Wrapper / 系统 PATH".to_owned())
        ));
        if !config.vm_args.trim().is_empty() {
            self.services[index].push_system(format!("JVM 参数：{}", config.vm_args.trim()));
        }
        if !config.program_args.trim().is_empty() {
            self.services[index].push_system(format!("程序参数：{}", config.program_args.trim()));
        }

        match start_java_process(
            JavaLaunchSpec {
                service_id: config.id,
                directory: &directory,
                project_root: project_root.as_deref(),
                jdk_home: effective_jdk.as_deref(),
                maven_home: effective_maven.as_deref(),
                main_class: &main_class,
                vm_args: &config.vm_args,
                program_args: &config.program_args,
            },
            self.event_tx.clone(),
        ) {
            Ok(process) => {
                self.services[index].push_system(format!(
                    "启动流水线已开始（PID {}），正在编译 Maven 项目…",
                    process.pid
                ));
                self.services[index].running = Some(process);
                self.services[index].last_exit = None;
                self.services[index].manual_stop_requested = false;
                self.selected_id = Some(config.id);
                if let Some(project) = self.active_project_mut() {
                    project.selected_service_id = Some(config.id);
                }
                self.persist();
                self.show_toast(format!("正在启动“{}”", config.name), false);
            }
            Err(error) => {
                self.services[index].push_log(LogStream::Stderr, error.clone());
                self.show_toast(error, true);
            }
        }
    }

    fn start_generic_service(&mut self, index: usize) {
        let config = self.services[index].config.clone();
        let mode = config.launch_mode;
        let command = config.command.trim().to_owned();
        if command.is_empty() {
            let error = "启动命令为空，请编辑服务配置。".to_owned();
            self.services[index].push_log(LogStream::Stderr, error.clone());
            self.show_toast(error, true);
            return;
        }
        let directory = match validate_any_dir(&config.path) {
            Ok(directory) => directory,
            Err(error) => {
                self.services[index].push_system(format!("启动失败：{error}"));
                self.show_toast(error, true);
                return;
            }
        };
        let project = self.active_project().cloned();
        let effective_node = project
            .as_ref()
            .and_then(|project| self.effective_node_path(project));

        self.services[index].push_system(format!("启动方式：{}", mode.label()));
        self.services[index].push_system(format!("命令：{command}"));
        self.services[index].push_system(format!("工作目录：{}", directory.display()));
        if effective_node.is_some() {
            self.services[index].push_system(format!(
                "Node.js：{}",
                effective_node
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "系统环境（NODE_HOME / PATH）".to_owned())
            ));
        }

        match start_command_process(
            config.id,
            &directory,
            &command,
            effective_node.as_deref(),
            self.event_tx.clone(),
        ) {
            Ok(process) => {
                self.services[index].push_system(format!("进程已启动（PID {}）", process.pid));
                self.services[index].running = Some(process);
                self.services[index].last_exit = None;
                self.services[index].manual_stop_requested = false;
                self.selected_id = Some(config.id);
                if let Some(project) = self.active_project_mut() {
                    project.selected_service_id = Some(config.id);
                }
                self.persist();
                self.show_toast(format!("正在启动“{}”", config.name), false);
            }
            Err(error) => {
                self.services[index].push_log(LogStream::Stderr, error.clone());
                self.show_toast(error, true);
            }
        }
    }
    fn stop_service(&mut self, index: usize) {
        if index >= self.services.len() {
            return;
        }

        let Some(pid) = self.services[index]
            .running
            .as_ref()
            .map(|process| process.pid)
        else {
            return;
        };

        self.services[index].push_system(format!("正在停止进程树（PID {pid}）…"));
        match stop_process_tree(pid) {
            Ok(()) => {
                self.services[index].manual_stop_requested = true;
                self.services[index].push_system("已发送停止命令，等待进程退出…");
            }
            Err(error) => {
                self.services[index].push_log(LogStream::Stderr, error.clone());
                self.show_toast(error, true);
            }
        }
    }

    fn shutdown_all_processes(&mut self) {
        if self.shutdown_complete {
            return;
        }
        self.shutdown_complete = true;

        for service in &mut self.services {
            if let Some(mut process) = service.running.take() {
                let _ = stop_process_tree(process.pid);
                let started = Instant::now();
                while started.elapsed() < Duration::from_secs(2) {
                    if process.child.try_wait().ok().flatten().is_some() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                let _ = process.child.kill();
                let _ = process.child.wait();
            }
        }
    }
    fn poll_processes(&mut self) {
        for service in &mut self.services {
            let mut exit_status = None;
            if let Some(process) = service.running.as_mut() {
                if let Ok(Some(status)) = process.try_wait() {
                    exit_status = Some(status);
                }
            }

            if let Some(status) = exit_status {
                let manual_stop = service.manual_stop_requested;
                let exit = ExitInfo {
                    code: status.code(),
                    success: status.success(),
                    manual_stop,
                };
                service.push_system(if manual_stop {
                    "进程已手动停止".to_owned()
                } else {
                    describe_exit(status)
                });
                service.running = None;
                service.last_exit = Some(exit);
                service.manual_stop_requested = false;
            }
        }
    }

    fn drain_log_events(&mut self) {
        while let Ok(event) = self.event_rx.try_recv() {
            if let Some(index) = self.index_of(event.service_id) {
                self.services[index].push_log(event.stream, event.line);
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.view_mode != AppView::Services
            || self.editor.is_some()
            || ctx.wants_keyboard_input()
        {
            return;
        }

        let start = ctx.input(|input| {
            input.key_pressed(egui::Key::F5)
                || (input.modifiers.command
                    && input.key_pressed(egui::Key::Enter)
                    && !input.modifiers.shift)
        });
        let stop = ctx.input(|input| {
            input.key_pressed(egui::Key::F6)
                || (input.modifiers.command
                    && input.key_pressed(egui::Key::Enter)
                    && input.modifiers.shift)
        });

        if let Some(index) = self.selected_index() {
            if start {
                self.start_service(index);
            } else if stop {
                self.stop_service(index);
            }
        }
    }

    fn nav_rail(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("navigation_rail")
            .resizable(false)
            .exact_width(theme::NAV_RAIL_WIDTH)
            .frame(
                Frame::none()
                    .fill(theme::bg_panel())
                    .stroke(Stroke::new(theme::BORDER_WIDTH, theme::border()))
                    .inner_margin(Margin::symmetric(7.0, 12.0)),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(4.0);
                    if components::nav_button(
                        ui,
                        "项目",
                        self.view_mode == AppView::ProjectList,
                        true,
                    )
                    .on_hover_text("项目列表")
                    .clicked()
                    {
                        self.show_project_list();
                    }
                    ui.add_space(4.0);
                    let has_project = self.active_project_id.is_some();
                    if components::nav_button(
                        ui,
                        "服务",
                        self.view_mode == AppView::Services,
                        has_project,
                    )
                    .on_hover_text("当前项目服务")
                    .clicked()
                    {
                        self.view_mode = AppView::Services;
                        self.selected_id = self.restore_selected_service_id();
                    }
                    ui.add_space(4.0);
                    if components::nav_button(ui, "设置", self.view_mode == AppView::Settings, true)
                        .on_hover_text("全局 JDK / Maven 设置")
                        .clicked()
                    {
                        self.view_mode = AppView::Settings;
                    }
                });

                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .size(theme::FONT_TINY)
                            .color(theme::text_dim()),
                    );
                    ui.add_space(2.0);
                    status_dot(ui, theme::success());
                });
            });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(theme::STATUS_BAR_HEIGHT)
            .frame(
                Frame::none()
                    .fill(theme::bg_panel())
                    .stroke(Stroke::new(theme::BORDER_WIDTH, theme::border()))
                    .inner_margin(Margin::symmetric(12.0, 3.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let running = self
                        .services
                        .iter()
                        .filter(|service| service.running.is_some())
                        .count();
                    components::badge(
                        ui,
                        if running > 0 {
                            format!("{running} 个服务运行中")
                        } else {
                            "就绪".to_owned()
                        },
                        if running > 0 {
                            theme::success()
                        } else {
                            theme::text_muted()
                        },
                        if running > 0 {
                            theme::success_soft()
                        } else {
                            theme::bg_card()
                        },
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let statistics = match self.view_mode {
                            AppView::ProjectList => Some(format!("{} 个项目", self.projects.len())),
                            AppView::Services => {
                                Some(format!("{} 个服务", self.active_service_indices().len()))
                            }
                            AppView::Settings => Some(format!(
                                "{} 个 JDK 选项  ·  {} 个 Maven 选项  ·  {} 个 Node.js 选项",
                                self.jdks.len(),
                                self.mavens.len(),
                                self.nodes.len()
                            )),
                        };
                        if let Some(statistics) = statistics {
                            ui.label(
                                RichText::new(statistics)
                                    .size(theme::FONT_META)
                                    .color(theme::text_muted()),
                            );
                        }
                    });
                });
            });
    }
    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("service_sidebar")
            .resizable(true)
            .default_width(theme::SIDEBAR_WIDTH)
            .width_range(240.0..=410.0)
            .frame(
                Frame::none()
                    .fill(theme::bg_panel())
                    .inner_margin(Margin::same(theme::PANEL_PADDING)),
            )
            .show(ctx, |ui| {
                if self.active_project().is_none() {
                    ui.label(
                        RichText::new("未选择项目")
                            .size(theme::FONT_SUBTITLE)
                            .color(theme::text_muted()),
                    );
                }

                let active_indices = self.active_service_indices();
                let has_services = !active_indices.is_empty();
                let button_width = ((ui.available_width() - 8.0) / 2.0).max(80.0);
                let mut start_all = false;
                let mut stop_all = false;
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            has_services,
                            secondary_button("启动全部")
                                .min_size(Vec2::new(button_width, theme::CONTROL_HEIGHT)),
                        )
                        .clicked()
                    {
                        start_all = true;
                    }
                    if ui
                        .add_enabled(
                            has_services,
                            secondary_button("停止全部")
                                .min_size(Vec2::new(button_width, theme::CONTROL_HEIGHT)),
                        )
                        .clicked()
                    {
                        stop_all = true;
                    }
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);

                let mut list_action = None;
                let footer_height = theme::CONTROL_HEIGHT + theme::SPACE_SM;
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height((ui.available_height() - footer_height).max(120.0))
                    .show(ui, |ui| {
                        if active_indices.is_empty() {
                            ui.add_space(24.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("还没有服务")
                                        .size(theme::FONT_SUBTITLE)
                                        .color(theme::text_muted()),
                                );
                                ui.label(
                                    RichText::new("添加 Maven 或 Shell 服务")
                                        .size(theme::FONT_META)
                                        .color(theme::text_dim()),
                                );
                            });
                        }

                        for &service_index in &active_indices {
                            let service = &self.services[service_index];
                            let id = service.config.id;
                            let selected = self.selected_id == Some(id);
                            let running = service.running.is_some();
                            let status_text = service_status_text(service);
                            let status_color = service_status_color(service);
                            let path_name = Path::new(&service.config.path)
                                .file_name()
                                .and_then(|value| value.to_str())
                                .unwrap_or(&service.config.path);

                            let mut start_clicked = false;
                            let mut stop_clicked = false;
                            let mut edit_clicked = false;
                            let mut delete_clicked = false;
                            let mut clear_clicked = false;
                            let card = components::list_card_frame(selected).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    status_dot(ui, status_color);
                                    ui.add(
                                        Label::new(
                                            RichText::new(&service.config.name)
                                                .size(theme::FONT_SUBTITLE)
                                                .strong(),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&service.config.name);
                                });

                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(path_name)
                                        .size(theme::FONT_META)
                                        .color(theme::text_dim())
                                        .monospace(),
                                )
                                .on_hover_text(&service.config.path);
                                ui.add_space(2.0);
                                ui.horizontal(|ui| {
                                    launch_mode_badge(ui, service.config.launch_mode);
                                    ui.add_space(2.0);
                                    ui.label(
                                        RichText::new(status_text)
                                            .size(theme::FONT_CAPTION)
                                            .color(status_color),
                                    );
                                });
                            });

                            let response = card
                                .response
                                .interact(Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text("单击选择 · 右键更多操作");
                            let service_path = service.config.path.clone();
                            let launch_command = service_launch_command(service);
                            response.context_menu(|ui| {
                                if ui
                                    .button(if running {
                                        "停止服务"
                                    } else {
                                        "启动服务"
                                    })
                                    .clicked()
                                {
                                    if running {
                                        stop_clicked = true;
                                    } else {
                                        start_clicked = true;
                                    }
                                    ui.close_menu();
                                }
                                if ui.button("编辑配置").clicked() {
                                    edit_clicked = true;
                                    ui.close_menu();
                                }
                                if ui.button("清空日志").clicked() {
                                    clear_clicked = true;
                                    ui.close_menu();
                                }
                                if ui.button("复制服务路径").clicked() {
                                    ui.output_mut(|output| {
                                        output.copied_text = service_path.clone()
                                    });
                                    ui.close_menu();
                                }
                                if ui.button("复制启动命令").clicked() {
                                    ui.output_mut(|output| {
                                        output.copied_text = launch_command.clone()
                                    });
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("删除服务").color(theme::danger()),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    delete_clicked = true;
                                    ui.close_menu();
                                }
                            });

                            if edit_clicked {
                                list_action = Some(ListAction::Edit(id));
                            } else if delete_clicked {
                                list_action = Some(ListAction::Delete(id));
                            } else if clear_clicked {
                                list_action = Some(ListAction::ClearLogs(id));
                            } else if start_clicked {
                                list_action = Some(ListAction::Start(id));
                            } else if stop_clicked {
                                list_action = Some(ListAction::Stop(id));
                            } else if response.clicked() {
                                list_action = Some(ListAction::Select(id));
                            }

                            ui.add_space(6.0);
                        }
                    });

                ui.add_space(theme::SPACE_SM);
                if ui
                    .add_sized(
                        [ui.available_width(), theme::CONTROL_HEIGHT],
                        primary_button("＋ 添加服务"),
                    )
                    .clicked()
                {
                    self.open_add_editor();
                }

                if start_all {
                    for index in self.active_service_indices() {
                        self.start_service(index);
                    }
                }
                if stop_all {
                    for index in self.active_service_indices() {
                        self.stop_service(index);
                    }
                }

                match list_action {
                    Some(ListAction::Select(id)) => self.select_service(id),
                    Some(ListAction::Start(id)) => {
                        if let Some(index) = self.index_of(id) {
                            self.select_service(id);
                            self.start_service(index);
                        }
                    }
                    Some(ListAction::Stop(id)) => {
                        if let Some(index) = self.index_of(id) {
                            self.select_service(id);
                            self.stop_service(index);
                        }
                    }
                    Some(ListAction::Edit(id)) => {
                        if let Some(index) = self.index_of(id) {
                            self.select_service(id);
                            self.open_edit_editor(index);
                        }
                    }
                    Some(ListAction::Delete(id)) => {
                        self.select_service(id);
                        self.delete_target = Some(id);
                    }
                    Some(ListAction::ClearLogs(id)) => {
                        if let Some(index) = self.index_of(id) {
                            self.services[index].log_viewer.clear();
                        }
                    }
                    None => {}
                }
            });
    }

    fn settings_panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                Frame::none()
                    .fill(theme::bg_app())
                    .inner_margin(Margin::symmetric(theme::PAGE_X, theme::PAGE_Y)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        components::page_header(
                            ui,
                            "全局设置",
                            "集中管理可用 JDK、Node.js 与 Maven，项目可以单独覆盖",
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(components::secondary_button("＋ 添加 Maven"))
                            .clicked()
                        {
                            self.add_maven_from_dialog();
                        }
                        if ui
                            .add(components::secondary_button("＋ 添加 Node.js"))
                            .clicked()
                        {
                            self.add_node_from_dialog();
                        }
                        if ui.add(primary_button("＋ 添加 JDK")).clicked() {
                            self.add_jdk_from_dialog();
                        }
                    });
                });

                ui.add_space(20.0);
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let jdks = self.jdks.clone();
                        let mavens = self.mavens.clone();
                        let nodes = self.nodes.clone();
                        let default_jdk_id = self.default_jdk_id;
                        let default_maven_id = self.default_maven_id;
                        let default_node_id = self.default_node_id;

                        components::surface_frame().show(ui, |ui| {
                            components::section_header(
                                ui,
                                "JDK",
                                "选择 java.exe 所在 JDK 主目录",
                            );
                            ui.add_space(8.0);
                            let system_selected = default_jdk_id.is_none();
                            ui.horizontal(|ui| {
                                status_dot(
                                    ui,
                                    if system_selected {
                                        theme::success()
                                    } else {
                                        theme::text_dim()
                                    },
                                );
                                ui.vertical(|ui| {
                                    ui.label(RichText::new("系统环境").size(theme::FONT_SUBSECTION).strong());
                                    ui.label(
                                        RichText::new("${JAVA_HOME}")
                                            .size(theme::FONT_CAPTION)
                                            .monospace()
                                            .color(theme::text_dim()),
                                    )
                                    .on_hover_text(
                                        "使用系统 JAVA_HOME；未设置时回退到 PATH 中的 java。",
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !system_selected && ui.add(link_button("设为默认")).clicked() {
                                        self.default_jdk_id = None;
                                        self.persist();
                                    }
                                    if system_selected {
                                        ui.label(
                                            RichText::new("默认")
                                                .size(theme::FONT_CAPTION)
                                                .color(theme::success()),
                                        );
                                    }
                                });
                            });
                            ui.separator();
                            for jdk in jdks {
                                ui.horizontal(|ui| {
                                    status_dot(
                                        ui,
                                        if default_jdk_id == Some(jdk.id) {
                                            theme::success()
                                        } else {
                                            theme::text_dim()
                                        },
                                    );
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(&jdk.name).size(theme::FONT_SUBSECTION).strong());
                                        ui.label(
                                            RichText::new(compact_path(&jdk.path, 92))
                                                .size(theme::FONT_CAPTION)
                                                .monospace()
                                                .color(theme::text_dim()),
                                        )
                                        .on_hover_text(&jdk.path);
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.add(danger_text_button("移除")).clicked()
                                        {
                                            self.remove_jdk(jdk.id);
                                        }
                                        if default_jdk_id != Some(jdk.id)
                                            && ui.add(link_button("设为默认")).clicked()
                                        {
                                            self.default_jdk_id = Some(jdk.id);
                                            self.persist();
                                        }
                                        if default_jdk_id == Some(jdk.id) {
                                            ui.label(
                                                RichText::new("默认")
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::success()),
                                            );
                                        }
                                    });
                                });
                                ui.separator();
                            }
                        });

                        ui.add_space(theme::SECTION_GAP);
                        components::surface_frame().show(ui, |ui| {
                            components::section_header(
                                ui,
                                "Node.js",
                                "选择包含 node.exe 的 Node.js 安装目录",
                            );
                            ui.add_space(8.0);
                            let system_selected = default_node_id.is_none();
                            ui.horizontal(|ui| {
                                status_dot(
                                    ui,
                                    if system_selected {
                                        theme::success()
                                    } else {
                                        theme::text_dim()
                                    },
                                );
                                ui.vertical(|ui| {
                                    ui.label(RichText::new("系统环境").size(theme::FONT_SUBSECTION).strong());
                                    ui.label(
                                        RichText::new("${NODE_HOME}")
                                            .size(theme::FONT_CAPTION)
                                            .monospace()
                                            .color(theme::text_dim()),
                                    )
                                    .on_hover_text(
                                        "使用系统 NODE_HOME；未设置时使用 PATH 中的 node 和 npm。",
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !system_selected && ui.add(link_button("设为默认")).clicked() {
                                        self.default_node_id = None;
                                        self.persist();
                                    }
                                    if system_selected {
                                        ui.label(
                                            RichText::new("默认")
                                                .size(theme::FONT_CAPTION)
                                                .color(theme::success()),
                                        );
                                    }
                                });
                            });
                            ui.separator();
                            for node in nodes {
                                ui.horizontal(|ui| {
                                    status_dot(
                                        ui,
                                        if default_node_id == Some(node.id) {
                                            theme::success()
                                        } else {
                                            theme::text_dim()
                                        },
                                    );
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(&node.name).size(theme::FONT_SUBSECTION).strong());
                                        ui.label(
                                            RichText::new(compact_path(&node.path, 92))
                                                .size(theme::FONT_CAPTION)
                                                .monospace()
                                                .color(theme::text_dim()),
                                        )
                                        .on_hover_text(&node.path);
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.add(danger_text_button("移除")).clicked()
                                        {
                                            self.remove_node(node.id);
                                        }
                                        if default_node_id != Some(node.id)
                                            && ui.add(link_button("设为默认")).clicked()
                                        {
                                            self.default_node_id = Some(node.id);
                                            self.persist();
                                        }
                                        if default_node_id == Some(node.id) {
                                            ui.label(
                                                RichText::new("默认")
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::success()),
                                            );
                                        }
                                    });
                                });
                                ui.separator();
                            }
                        });
                        ui.add_space(theme::SECTION_GAP);
                        components::surface_frame().show(ui, |ui| {
                            components::section_header(
                                ui,
                                "Maven",
                                "选择包含 bin\\mvn.cmd 的 Maven 主目录",
                            );
                            ui.add_space(8.0);
                            let system_selected = default_maven_id.is_none();
                            ui.horizontal(|ui| {
                                status_dot(
                                    ui,
                                    if system_selected {
                                        theme::success()
                                    } else {
                                        theme::text_dim()
                                    },
                                );
                                ui.vertical(|ui| {
                                    ui.label(RichText::new("系统环境").size(theme::FONT_SUBSECTION).strong());
                                    ui.label(
                                        RichText::new("${MAVEN_HOME}")
                                            .size(theme::FONT_CAPTION)
                                            .monospace()
                                            .color(theme::text_dim()),
                                    )
                                    .on_hover_text(
                                        "使用系统 MAVEN_HOME；未设置时回退到 Maven Wrapper 或 PATH 中的 mvn。",
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !system_selected && ui.add(link_button("设为默认")).clicked() {
                                        self.default_maven_id = None;
                                        self.persist();
                                    }
                                    if system_selected {
                                        ui.label(
                                            RichText::new("默认")
                                                .size(theme::FONT_CAPTION)
                                                .color(theme::success()),
                                        );
                                    }
                                });
                            });
                            ui.separator();
                            for maven in mavens {
                                ui.horizontal(|ui| {
                                    status_dot(
                                        ui,
                                        if default_maven_id == Some(maven.id) {
                                            theme::success()
                                        } else {
                                            theme::text_dim()
                                        },
                                    );
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(&maven.name).size(theme::FONT_SUBSECTION).strong());
                                        ui.label(
                                            RichText::new(compact_path(&maven.path, 92))
                                                .size(theme::FONT_CAPTION)
                                                .monospace()
                                                .color(theme::text_dim()),
                                        )
                                        .on_hover_text(&maven.path);
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.add(danger_text_button("移除")).clicked()
                                        {
                                            self.remove_maven(maven.id);
                                        }
                                        if default_maven_id != Some(maven.id)
                                            && ui.add(link_button("设为默认")).clicked()
                                        {
                                            self.default_maven_id = Some(maven.id);
                                            self.persist();
                                        }
                                        if default_maven_id == Some(maven.id) {
                                            ui.label(
                                                RichText::new("默认")
                                                    .size(theme::FONT_CAPTION)
                                                    .color(theme::success()),
                                            );
                                        }
                                    });
                                });
                                ui.separator();
                            }
                        });

                        ui.add_space(theme::SECTION_GAP);
                        components::surface_frame().show(ui, |ui| {
                            components::section_header(ui, "窗口", "窗口显示与行为");
                            ui.add_space(theme::SPACE_SM);
                            let mut always_on_top = self.always_on_top;
                            if ui.checkbox(&mut always_on_top, "始终置顶").changed() {
                                self.always_on_top = always_on_top;
                                let level = if self.always_on_top {
                                    egui::WindowLevel::AlwaysOnTop
                                } else {
                                    egui::WindowLevel::Normal
                                };
                                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
                                self.persist();
                            }
                            ui.label(
                                RichText::new("开启后 ProjectRunner 会保持在其他窗口上方。")
                                    .size(theme::FONT_CAPTION)
                                    .color(theme::text_dim()),
                            );
                        });
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(
                                "项目未单独选择时使用全局默认；未配置全局默认时使用系统环境。",
                            )
                            .size(theme::FONT_CAPTION)
                            .color(theme::text_dim()),
                        );
                    });
            });
    }
    fn project_list_panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                Frame::none()
                    .fill(theme::bg_app())
                    .inner_margin(Margin::symmetric(theme::PAGE_X, theme::PAGE_Y)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        components::page_header(ui, "项目列表", "点击项目打开，右键可管理项目");
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(primary_button("＋ 添加项目")).clicked() {
                            self.add_project_from_dialog();
                        }
                    });
                });

                ui.add_space(22.0);
                if self.projects.is_empty() {
                    ui.add_space(70.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("还没有已打开的项目")
                                .size(theme::FONT_PAGE_TITLE)
                                .strong(),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("选择一个项目根目录，程序会自动扫描其中的 Maven 服务。")
                                .size(theme::FONT_BODY)
                                .color(theme::text_muted()),
                        );
                        ui.add_space(18.0);
                        if ui.add(primary_button("＋ 添加第一个项目")).clicked() {
                            self.add_project_from_dialog();
                        }
                    });
                    return;
                }

                let mut ordered = self.projects.clone();
                ordered.sort_by(|left, right| {
                    right
                        .last_opened_at
                        .cmp(&left.last_opened_at)
                        .then_with(|| left.name.cmp(&right.name))
                });

                let mut action = None;
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for project in ordered {
                            let active = self.active_project_id == Some(project.id);
                            let service_count = self.project_service_count(project.id);
                            let running = self
                                .services
                                .iter()
                                .filter(|service| {
                                    service.config.project_id == Some(project.id)
                                        && service.running.is_some()
                                })
                                .count();

                            let mut open_clicked = false;
                            let mut rename_clicked = false;
                            let mut environment_clicked = false;
                            let mut delete_clicked = false;
                            let project_path = project.root_path.clone();
                            let card = components::card_frame(active).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (rect, _) =
                                        ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                                    let icon_background = if active {
                                        theme::accent()
                                    } else {
                                        theme::accent_soft()
                                    };
                                    let icon_foreground = if active {
                                        Color32::WHITE
                                    } else {
                                        theme::accent()
                                    };
                                    ui.painter().rect_filled(
                                        rect,
                                        Rounding::same(theme::RADIUS_MD),
                                        icon_background,
                                    );
                                    let icon_center = rect.center();
                                    ui.painter().add(egui::Shape::convex_polygon(
                                        vec![
                                            icon_center + Vec2::new(-4.0, -6.0),
                                            icon_center + Vec2::new(6.0, 0.0),
                                            icon_center + Vec2::new(-4.0, 6.0),
                                        ],
                                        icon_foreground,
                                        Stroke::NONE,
                                    ));
                                    ui.add_space(4.0);
                                    ui.vertical(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(&project.name)
                                                    .size(theme::FONT_SECTION)
                                                    .strong(),
                                            );
                                            if active {
                                                components::badge(
                                                    ui,
                                                    "当前",
                                                    theme::success(),
                                                    theme::success_soft(),
                                                );
                                            }
                                        });
                                        ui.label(
                                            RichText::new(compact_path(&project.root_path, 100))
                                                .size(theme::FONT_CAPTION)
                                                .color(theme::text_dim())
                                                .monospace(),
                                        )
                                        .on_hover_text(&project.root_path);
                                        ui.label(
                                            RichText::new(format!(
                                                "{service_count} 个服务 · {running} 个运行中"
                                            ))
                                            .size(theme::FONT_CAPTION)
                                            .color(
                                                if running > 0 {
                                                    theme::success()
                                                } else {
                                                    theme::text_muted()
                                                },
                                            ),
                                        );
                                        ui.label(
                                            RichText::new(
                                                self.project_environment_summary(&project),
                                            )
                                            .size(theme::FONT_CAPTION)
                                            .color(theme::text_dim()),
                                        );
                                    });
                                });
                            });

                            let response = card
                                .response
                                .interact(Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text("单击打开项目 · 右键更多操作");
                            response.context_menu(|ui| {
                                if ui.button("打开项目").clicked() {
                                    open_clicked = true;
                                    ui.close_menu();
                                }
                                if ui.button("重命名项目").clicked() {
                                    rename_clicked = true;
                                    ui.close_menu();
                                }
                                if ui.button("项目运行环境").clicked() {
                                    environment_clicked = true;
                                    ui.close_menu();
                                }

                                if ui.button("复制项目路径").clicked() {
                                    ui.output_mut(|output| {
                                        output.copied_text = project_path.clone()
                                    });
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("删除项目").color(theme::danger()),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    delete_clicked = true;
                                    ui.close_menu();
                                }
                            });

                            if open_clicked {
                                action = Some(ProjectAction::Open(project.id));
                            } else if rename_clicked {
                                action = Some(ProjectAction::Rename(project.id));
                            } else if environment_clicked {
                                action = Some(ProjectAction::Environment(project.id));
                            } else if delete_clicked {
                                action = Some(ProjectAction::Delete(project.id));
                            } else if response.clicked() {
                                action = Some(ProjectAction::Open(project.id));
                            }
                            ui.add_space(10.0);
                        }
                    });

                match action {
                    Some(ProjectAction::Open(id)) => self.open_project(id),
                    Some(ProjectAction::Rename(id)) => self.open_project_rename(id),
                    Some(ProjectAction::Environment(id)) => self.open_project_environment(id),
                    Some(ProjectAction::Delete(id)) => self.project_delete_target = Some(id),
                    None => {}
                }
            });
    }
    fn central_panel(&mut self, ctx: &egui::Context) {
        if self.view_mode == AppView::Settings {
            self.settings_panel(ctx);
            return;
        }
        if self.view_mode == AppView::ProjectList {
            self.project_list_panel(ctx);
            return;
        }

        egui::CentralPanel::default()
            .frame(
                Frame::none()
                    .fill(theme::bg_app())
                    .inner_margin(Margin::symmetric(theme::PAGE_X, theme::PAGE_Y)),
            )
            .show(ctx, |ui| {
                let Some(index) = self.selected_index() else {
                    self.empty_state(ui);
                    return;
                };

                let action = draw_service_detail(ui, &mut self.services[index]);

                match action {
                    Some(DetailAction::Start) => self.start_service(index),
                    Some(DetailAction::Stop) => self.stop_service(index),

                    None => {}
                }
            });
    }

    fn empty_state(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.23).max(40.0));
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(72.0), Sense::hover());
            ui.painter()
                .rect_filled(rect, Rounding::same(theme::RADIUS_PILL), theme::bg_card());
            let center = rect.center();
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    center + Vec2::new(-8.0, -15.0),
                    center + Vec2::new(17.0, 0.0),
                    center + Vec2::new(-8.0, 15.0),
                ],
                theme::accent(),
                Stroke::NONE,
            ));
            ui.add_space(20.0);
            ui.label(
                RichText::new("添加你的第一个服务")
                    .size(theme::FONT_PAGE_TITLE)
                    .strong(),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "添加项目时会自动扫描 Maven 模块；Shell 服务可在服务配置中手动添加。",
                )
                .size(theme::FONT_SUBSECTION)
                .color(theme::text_muted()),
            );
            ui.add_space(20.0);
            if ui.add(primary_button("＋ 添加服务")).clicked() {
                self.open_add_editor();
            }
            ui.add_space(18.0);
            ui.label(
                RichText::new("快捷键：F5 启动  ·  F6 停止")
                    .size(theme::FONT_META)
                    .color(theme::text_dim()),
            );
        });
    }

    fn editor_window(&mut self, ctx: &egui::Context) {
        let Some(mut editor) = self.editor.take() else {
            return;
        };

        let editing = editor.editing_id.is_some();
        let mut save = false;
        let mut cancel = false;
        let mut browse = false;
        let mut detect = false;

        egui::Window::new(if editing { "编辑服务" } else { "添加服务" })
            .id(Id::new("service_editor"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .default_width(620.0)
            .frame(components::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(600.0);
                components::form_label(ui, "服务名称");
                ui.add_sized(
                    [ui.available_width(), theme::CONTROL_HEIGHT],
                    components::text_input(&mut editor.name, "例如：订单服务"),
                );
                ui.add_space(12.0);

                components::form_label(ui, "启动模式");
                let mut mode_index = match editor.launch_mode {
                    LaunchMode::Maven => 0,
                    LaunchMode::Shell => 1,
                };
                if components::tabs(ui, &mut mode_index, &["Maven", "Shell"]) {
                    editor.launch_mode = match mode_index {
                        0 => LaunchMode::Maven,
                        _ => LaunchMode::Shell,
                    };
                    editor.error = None;
                }
                ui.label(
                    RichText::new(match editor.launch_mode {
                        LaunchMode::Maven => {
                            "自动扫描仅适用于 Maven；启动时编译模块并解析运行时依赖 classpath。"
                        }

                        LaunchMode::Shell => {
                            "手动配置完整命令；支持 &&、管道和其他 cmd.exe 语法。"
                        }
                    })
                    .size(theme::FONT_CAPTION)
                    .color(theme::text_dim()),
                );
                ui.add_space(10.0);

                let is_maven = editor.launch_mode == LaunchMode::Maven;
                components::form_label(ui, if is_maven { "项目目录" } else { "工作目录" });
                ui.horizontal(|ui| {
                    let browse_width = if !editing && is_maven { 104.0 } else { 88.0 };
                    let path_hint = match editor.launch_mode {
                        LaunchMode::Maven => "服务模块目录（包含 pom.xml）",

                        LaunchMode::Shell => "命令执行工作目录",
                    };
                    ui.add_sized(
                        [
                            (ui.available_width() - browse_width - 8.0).max(120.0),
                            30.0,
                        ],
                        components::text_input(&mut editor.path, path_hint),
                    );
                    let browse_label = if !editing && is_maven {
                        "扫描导入…"
                    } else {
                        "浏览…"
                    };
                    if ui
                        .add_sized(
                            [browse_width, theme::CONTROL_HEIGHT],
                            secondary_button(browse_label),
                        )
                        .clicked()
                    {
                        browse = true;
                    }
                });
                ui.label(
                    RichText::new(match editor.launch_mode {
                        LaunchMode::Maven if editing => {
                            "请选择服务模块目录（包含 pom.xml）。"
                        }
                        LaunchMode::Maven => {
                            "可以选择聚合根目录；这里会递归扫描并导入所有 Maven 子模块。"
                        }

                        LaunchMode::Shell => {
                            "Shell 服务不会参与 Maven 自动扫描，请选择命令执行目录。"
                        }
                    })
                    .size(theme::FONT_CAPTION)
                    .color(theme::text_dim()),
                );
                ui.add_space(10.0);

                if is_maven {
                    components::form_label(ui, "启动主类");
                    ui.horizontal(|ui| {
                        let detect_width = 84.0;
                        ui.add_sized(
                            [(ui.available_width() - detect_width - 8.0).max(160.0), 30.0],
                            components::text_input(
                                &mut editor.main_class,
                                "例如 com.example.Application",
                            )
                            .font(egui::TextStyle::Monospace),
                        );
                        if ui
                            .add_sized(
                                [detect_width, theme::CONTROL_HEIGHT],
                                secondary_button("自动识别"),
                            )
                            .clicked()
                        {
                            detect = true;
                        }
                    });
                    ui.label(
                        RichText::new(
                            "留空时启动会自动识别。这里使用 java 主类，不需要 pom 中配置 run 插件。",
                        )
                        .size(theme::FONT_CAPTION)
                        .color(theme::text_dim()),
                    );
                    ui.add_space(10.0);

                    components::form_label(ui, "JVM 参数（可选）");
                    ui.add_sized(
                        [ui.available_width(), theme::CONTROL_HEIGHT],
                        components::text_input(
                            &mut editor.vm_args,
                            "-Xmx512m -Dspring.profiles.active=dev",
                        )
                        .font(egui::TextStyle::Monospace),
                    );
                    ui.add_space(10.0);

                    components::form_label(ui, "程序参数（可选）");
                    ui.add_sized(
                        [ui.available_width(), theme::CONTROL_HEIGHT],
                        components::text_input(&mut editor.program_args, "--server.port=8080")
                            .font(egui::TextStyle::Monospace),
                    );
                    ui.label(
                        RichText::new(
                            "启动流程：mvn compile → 解析运行时依赖 classpath → java -cp target\\classes;依赖 主类",
                        )
                        .size(theme::FONT_CAPTION)
                        .color(theme::text_dim()),
                    );
                } else {
                    components::form_label(ui, "启动命令");
                    let (command_hint, command_help) = match editor.launch_mode {

                        LaunchMode::Shell => (
                            "例如：npm run dev 或 node server.js",
                            "整条命令交由 cmd.exe 执行，可使用 &&、管道和批处理命令。",
                        ),
                        LaunchMode::Maven => unreachable!(),
                    };
                    ui.add_sized(
                        [ui.available_width(), 64.0],
                        egui::TextEdit::multiline(&mut editor.command)
                            .font(egui::TextStyle::Monospace)
                            .hint_text(command_hint),
                    );
                    ui.label(
                        RichText::new(command_help)
                            .size(theme::FONT_CAPTION)
                            .color(theme::text_dim()),
                    );
                }

                if let Some(error) = &editor.error {
                    ui.add_space(theme::SPACE_SM);
                    components::notice(ui, error, theme::danger(), theme::danger_soft());
                }

                ui.add_space(16.0);
                ui.separator();
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(primary_button("保存")).clicked() {
                            save = true;
                        }
                        if ui
                            .add(text_button("取消"))
                            .clicked()
                        {
                            cancel = true;
                        }
                    });
                });
            });

        if browse {
            let title = if editor.launch_mode == LaunchMode::Maven {
                "选择 Maven 根目录或服务模块目录"
            } else {
                "选择服务工作目录"
            };
            if let Some(folder) = rfd::FileDialog::new().set_title(title).pick_folder() {
                if editor.launch_mode == LaunchMode::Maven {
                    if editor.editing_id.is_none() {
                        let modules = discover_maven_modules(&folder);
                        let no_modules = modules.is_empty();
                        let imported = if no_modules {
                            0
                        } else if let Some(project_id) = self.active_project_id {
                            self.import_maven_modules(project_id, modules)
                        } else {
                            0
                        };
                        if imported > 0 {
                            self.editor = None;
                            return;
                        }

                        editor.path = folder.display().to_string();
                        if editor.name.trim().is_empty() {
                            editor.name = project_name(&folder);
                        }
                        editor.main_class = detect_primary_main_class(&folder).unwrap_or_default();
                        editor.error = Some(if no_modules {
                            "未发现包含主类的 Maven 子模块，可以手动填写后保存。".to_owned()
                        } else {
                            "目录中的 Maven 服务已全部存在。".to_owned()
                        });
                    } else {
                        editor.path = folder.display().to_string();
                        if editor.name.trim().is_empty() {
                            editor.name = project_name(&folder);
                        }
                        editor.main_class = detect_primary_main_class(&folder).unwrap_or_default();
                        editor.error = None;
                    }
                } else {
                    editor.path = folder.display().to_string();
                    if editor.name.trim().is_empty() {
                        editor.name = project_name(&folder);
                    }
                    editor.error = None;
                }
            }
        }

        if detect && editor.launch_mode == LaunchMode::Maven {
            match validate_project_dir(&editor.path) {
                Ok(directory) => {
                    let candidates = detect_main_classes(&directory);
                    if let Some(main_class) = candidates.first() {
                        editor.main_class = main_class.clone();
                        editor.error = if candidates.len() > 1 {
                            Some(format!(
                                "检测到多个主类，已优先选择 {main_class}。如有误请手动修改。"
                            ))
                        } else {
                            None
                        };
                    } else {
                        editor.error =
                            Some("未检测到主类。请先编译项目，或手动填写完整主类名。".to_owned());
                    }
                }
                Err(error) => editor.error = Some(error),
            }
        }

        if save {
            self.save_editor(editor);
        } else if cancel {
            self.editor = None;
        } else {
            self.editor = Some(editor);
        }
    }
    fn delete_window(&mut self, ctx: &egui::Context) {
        let Some(id) = self.delete_target else {
            return;
        };
        let Some(index) = self.index_of(id) else {
            self.delete_target = None;
            return;
        };

        let name = self.services[index].config.name.clone();
        let running = self.services[index].running.is_some();
        let mut confirm = false;
        let mut cancel = false;

        egui::Window::new("删除服务")
            .id(Id::new("delete_service"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .default_width(400.0)
            .frame(components::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(
                    RichText::new(format!("确定删除服务“{name}”吗？"))
                        .size(theme::FONT_SUBTITLE)
                        .strong(),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new("该操作只删除启动器中的配置，不会删除项目文件。")
                        .size(theme::FONT_META)
                        .color(theme::text_muted()),
                );
                if running {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("服务正在运行，请先停止服务。")
                            .size(theme::FONT_META)
                            .color(theme::warning()),
                    );
                }
                ui.add_space(theme::SECTION_GAP);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add_enabled(!running, danger_button("删除")).clicked() {
                            confirm = true;
                        }
                        if ui.add(text_button("取消")).clicked() {
                            cancel = true;
                        }
                    });
                });
            });

        if confirm {
            self.delete_service(id);
        } else if cancel {
            self.delete_target = None;
        }
    }

    fn project_environment_window(&mut self, ctx: &egui::Context) {
        let Some(mut editor) = self.project_environment_editor.take() else {
            return;
        };
        let project_name = self
            .projects
            .iter()
            .find(|project| project.id == editor.project_id)
            .map(|project| project.name.clone())
            .unwrap_or_else(|| "项目".to_owned());
        let jdks = self.jdks.clone();
        let mavens = self.mavens.clone();
        let nodes = self.nodes.clone();
        let default_jdk_name = self
            .default_jdk_id
            .and_then(|id| self.jdks.iter().find(|jdk| jdk.id == id))
            .map(|jdk| jdk.name.clone())
            .unwrap_or_else(|| "系统环境".to_owned());
        let default_maven_name = self
            .default_maven_id
            .and_then(|id| self.mavens.iter().find(|maven| maven.id == id))
            .map(|maven| maven.name.clone())
            .unwrap_or_else(|| "系统环境".to_owned());
        let default_node_name = self
            .default_node_id
            .and_then(|id| self.nodes.iter().find(|node| node.id == id))
            .map(|node| node.name.clone())
            .unwrap_or_else(|| "系统环境".to_owned());
        let mut save = false;
        let mut cancel = false;

        egui::Window::new("项目运行环境")
            .id(Id::new("project_environment"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .frame(components::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(540.0);
                ui.label(
                    RichText::new(format!("为项目“{project_name}”选择运行环境"))
                        .size(theme::FONT_SUBTITLE)
                        .strong(),
                );
                ui.add_space(12.0);
                components::form_label(ui, "JDK");
                ui.radio_value(
                    &mut editor.jdk_id,
                    None,
                    format!("跟随全局默认（{default_jdk_name}）"),
                );
                for jdk in &jdks {
                    ui.radio_value(
                        &mut editor.jdk_id,
                        Some(jdk.id),
                        format!("{} — {}", jdk.name, compact_path(&jdk.path, 72)),
                    );
                }
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);
                components::form_label(ui, "Maven");
                ui.radio_value(
                    &mut editor.maven_id,
                    None,
                    format!("跟随全局默认（{default_maven_name}）"),
                );
                for maven in &mavens {
                    ui.radio_value(
                        &mut editor.maven_id,
                        Some(maven.id),
                        format!("{} — {}", maven.name, compact_path(&maven.path, 72)),
                    );
                }
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);
                components::form_label(ui, "Node.js");
                ui.radio_value(
                    &mut editor.node_id,
                    None,
                    format!("跟随全局默认（{default_node_name}）"),
                );
                for node in &nodes {
                    ui.radio_value(
                        &mut editor.node_id,
                        Some(node.id),
                        format!("{} — {}", node.name, compact_path(&node.path, 72)),
                    );
                }
                ui.add_space(16.0);
                ui.separator();
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(primary_button("保存环境")).clicked() {
                            save = true;
                        }
                        if ui.add(text_button("取消")).clicked() {
                            cancel = true;
                        }
                    });
                });
            });

        if save {
            self.save_project_environment(editor);
        } else if cancel {
            self.project_environment_editor = None;
        } else {
            self.project_environment_editor = Some(editor);
        }
    }
    fn project_rename_window(&mut self, ctx: &egui::Context) {
        let Some(mut editor) = self.project_rename_editor.take() else {
            return;
        };
        let mut save = false;
        let mut cancel = false;

        egui::Window::new("重命名项目")
            .id(Id::new("rename_project"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .default_width(440.0)
            .frame(components::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(
                    RichText::new("项目显示名称")
                        .size(theme::FONT_META)
                        .color(theme::text_muted()),
                );
                ui.add_sized(
                    [ui.available_width(), 32.0],
                    components::text_input(&mut editor.name, "例如：合同管理"),
                );
                ui.label(
                    RichText::new("这里只修改启动器中的显示名称，不会修改目录名。")
                        .size(theme::FONT_CAPTION)
                        .color(theme::text_dim()),
                );
                if let Some(error) = &editor.error {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(error)
                            .size(theme::FONT_META)
                            .color(theme::danger()),
                    );
                }
                ui.add_space(theme::SECTION_GAP);
                ui.separator();
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(primary_button("保存名称")).clicked() {
                            save = true;
                        }
                        if ui.add(text_button("取消")).clicked() {
                            cancel = true;
                        }
                    });
                });
            });

        if save {
            self.save_project_rename(editor);
        } else if cancel {
            self.project_rename_editor = None;
        } else {
            self.project_rename_editor = Some(editor);
        }
    }
    fn project_delete_window(&mut self, ctx: &egui::Context) {
        let Some(id) = self.project_delete_target else {
            return;
        };
        let Some(project) = self
            .projects
            .iter()
            .find(|project| project.id == id)
            .cloned()
        else {
            self.project_delete_target = None;
            return;
        };
        let running = self
            .services
            .iter()
            .any(|service| service.config.project_id == Some(id) && service.running.is_some());
        let mut confirm = false;
        let mut cancel = false;

        egui::Window::new("删除项目")
            .id(Id::new("delete_project"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .frame(components::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(400.0);
                ui.label(
                    RichText::new(format!("确定删除项目“{}”吗？", project.name))
                        .size(theme::FONT_SUBTITLE)
                        .strong(),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new("项目下的服务配置会一并从启动器中删除，不会删除磁盘文件。")
                        .size(theme::FONT_META)
                        .color(theme::text_muted()),
                );
                if running {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("项目中有服务正在运行，请先停止所有服务。")
                            .size(theme::FONT_META)
                            .color(theme::warning()),
                    );
                }
                ui.add_space(theme::SECTION_GAP);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add_enabled(!running, danger_button("删除")).clicked() {
                            confirm = true;
                        }
                        if ui.add(text_button("取消")).clicked() {
                            cancel = true;
                        }
                    });
                });
            });

        if confirm {
            self.delete_project(id);
        } else if cancel {
            self.project_delete_target = None;
        }
    }
    fn toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = &self.toast else {
            return;
        };
        if toast.born.elapsed() > Duration::from_secs(4) {
            self.toast = None;
            return;
        }

        let color = if toast.error {
            theme::danger()
        } else {
            theme::success()
        };
        egui::Area::new(Id::new("toast_area"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -24.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                components::floating_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        status_dot(ui, color);
                        ui.label(RichText::new(&toast.message).size(theme::FONT_BODY));
                    });
                });
            });

        ctx.request_repaint_after(Duration::from_millis(250));
    }
}

impl eframe::App for RunnerApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutdown_all_processes();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_processes();
        self.drain_log_events();
        self.handle_shortcuts(ctx);

        self.status_bar(ctx);
        self.nav_rail(ctx);
        if self.view_mode == AppView::Services {
            self.sidebar(ctx);
        }
        self.central_panel(ctx);
        self.editor_window(ctx);
        self.delete_window(ctx);
        self.project_environment_window(ctx);
        self.project_rename_window(ctx);
        self.project_delete_window(ctx);
        self.toast(ctx);

        if self
            .services
            .iter()
            .any(|service| service.running.is_some())
        {
            ctx.request_repaint_after(Duration::from_millis(120));
        } else if self.toast.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}

impl Drop for RunnerApp {
    fn drop(&mut self) {
        self.shutdown_all_processes();
    }
}

fn service_launch_command(service: &ServiceState) -> String {
    match service.config.launch_mode {
        LaunchMode::Maven => {
            let main_class = if service.config.main_class.trim().is_empty() {
                "启动时自动识别"
            } else {
                service.config.main_class.trim()
            };
            format!(
                "java {} -cp \"target\\classes;<Maven runtime classpath>\" {} {}",
                service.config.vm_args.trim(),
                main_class,
                service.config.program_args.trim()
            )
            .replace("  ", " ")
        }
        LaunchMode::Shell => service.config.command.trim().to_owned(),
    }
}
fn draw_service_detail(ui: &mut egui::Ui, service: &mut ServiceState) -> Option<DetailAction> {
    let mut action = None;
    if service.log_viewer.fullscreen() {
        let status = service_status_text(service);
        let status_color = service_status_color(service);
        let service_name = service.config.name.clone();
        service
            .log_viewer
            .show(ui, &service_name, &status, status_color);
        return action;
    }
    let running = service.running.is_some();
    let valid_path = match service.config.launch_mode {
        LaunchMode::Maven => validate_project_dir(&service.config.path).is_ok(),
        LaunchMode::Shell => validate_any_dir(&service.config.path).is_ok(),
    };

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(&service.config.name)
                        .size(theme::FONT_PAGE_TITLE)
                        .strong(),
                );
                ui.add_space(4.0);
                status_badge(ui, service);
                ui.add_space(4.0);
                launch_mode_badge(ui, service.config.launch_mode);
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(compact_path(&service.config.path, 92))
                    .size(theme::FONT_META)
                    .color(theme::text_muted()),
            )
            .on_hover_text(&service.config.path);
        });

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if running {
                if ui.add(danger_button("■ 停止服务")).clicked() {
                    action = Some(DetailAction::Stop);
                }
            } else if ui
                .add_enabled(valid_path, primary_button("▶ 启动服务"))
                .clicked()
            {
                action = Some(DetailAction::Start);
            }
        });
    });

    if !valid_path {
        ui.add_space(theme::SPACE_SM);
        components::notice(
            ui,
            match service.config.launch_mode {
                LaunchMode::Maven => "项目目录不可用或缺少 pom.xml，请编辑服务配置。",
                LaunchMode::Shell => "工作目录不可用，请编辑服务配置。",
            },
            theme::warning(),
            theme::warning_soft(),
        );
    }

    ui.add_space(theme::SPACE_MD);
    components::inset_frame().show(ui, |ui| {
        let mode = service.config.launch_mode;
        let main_class = if service.config.main_class.trim().is_empty() {
            "启动时自动识别"
        } else {
            service.config.main_class.trim()
        };
        let vm_args = service.config.vm_args.trim();
        let program_args = service.config.program_args.trim();
        let configured_command = service.config.command.trim();

        match mode {
            LaunchMode::Maven => {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("主类")
                            .size(theme::FONT_CAPTION)
                            .color(theme::text_dim()),
                    );
                    ui.label(
                        RichText::new(main_class)
                            .monospace()
                            .size(theme::FONT_BODY)
                            .color(theme::text()),
                    );
                });
                if !vm_args.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("JVM")
                                .size(theme::FONT_CAPTION)
                                .color(theme::text_dim()),
                        );
                        ui.label(
                            RichText::new(vm_args)
                                .monospace()
                                .size(theme::FONT_META)
                                .color(theme::text_muted()),
                        );
                    });
                }
                if !program_args.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("参数")
                                .size(theme::FONT_CAPTION)
                                .color(theme::text_dim()),
                        );
                        ui.label(
                            RichText::new(program_args)
                                .monospace()
                                .size(theme::FONT_META)
                                .color(theme::text_muted()),
                        );
                    });
                }
            }
            LaunchMode::Shell => {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("命令")
                            .size(theme::FONT_CAPTION)
                            .color(theme::text_dim()),
                    );
                    ui.add(
                        Label::new(
                            RichText::new(if configured_command.is_empty() {
                                "尚未配置启动命令"
                            } else {
                                configured_command
                            })
                            .monospace()
                            .size(theme::FONT_META)
                            .color(theme::text()),
                        )
                        .selectable(true)
                        .wrap(),
                    );
                });
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!(
                        "工作目录：{}",
                        compact_path(&service.config.path, 92)
                    ))
                    .size(theme::FONT_CAPTION)
                    .monospace()
                    .color(theme::text_dim()),
                )
                .on_hover_text(&service.config.path);
            }
        }
    });
    ui.add_space(theme::SPACE_MD);
    let process_status = service_status_text(service);
    let status_color = service_status_color(service);
    let service_name = service.config.name.clone();
    service
        .log_viewer
        .show(ui, &service_name, &process_status, status_color);
    action
}

fn primary_button(text: &'static str) -> egui::Button<'static> {
    components::primary_button(text)
}

fn danger_button(text: &'static str) -> egui::Button<'static> {
    components::danger_button(text)
}
fn secondary_button(text: &'static str) -> egui::Button<'static> {
    components::secondary_button(text)
}

fn link_button(text: &'static str) -> egui::Button<'static> {
    components::link_button(text)
}

fn text_button(text: &'static str) -> egui::Button<'static> {
    components::text_button(text)
}

fn danger_text_button(text: &'static str) -> egui::Button<'static> {
    components::danger_text_button(text)
}

fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

fn launch_mode_badge(ui: &mut egui::Ui, mode: LaunchMode) {
    let (foreground, background) = match mode {
        LaunchMode::Maven => (theme::accent(), theme::accent_soft()),
        LaunchMode::Shell => (theme::warning(), theme::warning_soft()),
    };
    components::badge(ui, mode.label(), foreground, background);
}
fn status_badge(ui: &mut egui::Ui, service: &ServiceState) {
    let color = service_status_color(service);
    let background = if service.running.is_some() {
        theme::success_soft()
    } else if service
        .last_exit
        .is_some_and(|exit| !exit.success && !exit.manual_stop)
    {
        theme::danger_soft()
    } else {
        theme::bg_card()
    };
    Frame::none()
        .fill(background)
        .rounding(Rounding::same(theme::RADIUS_LG))
        .inner_margin(Margin::symmetric(8.0, 3.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                status_dot(ui, color);
                ui.label(
                    RichText::new(service_status_text(service))
                        .size(theme::FONT_CAPTION)
                        .color(color),
                );
            });
        });
}

fn service_status_text(service: &ServiceState) -> String {
    if let Some(process) = &service.running {
        let seconds = process.uptime_seconds();
        if seconds >= 60 {
            format!("运行中 · {}m {:02}s", seconds / 60, seconds % 60)
        } else {
            format!("运行中 · {seconds}s")
        }
    } else if let Some(exit) = service.last_exit {
        if exit.manual_stop {
            "已停止 · 手动停止".to_owned()
        } else if exit.success {
            "已停止 · 上次成功".to_owned()
        } else if let Some(code) = exit.code {
            format!("已停止 · 退出码 {code}")
        } else {
            "已停止 · 异常退出".to_owned()
        }
    } else {
        "未运行".to_owned()
    }
}

fn service_status_color(service: &ServiceState) -> Color32 {
    if service.running.is_some() {
        theme::success()
    } else if service
        .last_exit
        .is_some_and(|exit| !exit.success && !exit.manual_stop)
    {
        theme::danger()
    } else {
        theme::text_dim()
    }
}

fn unix_timestamp_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}
fn detect_jdk_name(home: &Path) -> String {
    let release = std::fs::read_to_string(home.join("release")).unwrap_or_default();
    let file_name = home
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let mut name = jdk_name_from_release(&release, file_name);
    if name == "JDK" {
        let java = node_like_executable(home, "java");
        if let Some(output) = hidden_command_output(java.map(|path| {
            let mut command = std::process::Command::new(path);
            command.arg("-version");
            command
        })) {
            let text = format!(
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            if let Some(version) = first_version(&text) {
                name = format!("JDK {}", jdk_major_version(&version));
            }
        }
    }
    name
}

fn jdk_name_from_release(release: &str, path_name: &str) -> String {
    let implementor = release_property(release, "IMPLEMENTOR").unwrap_or_default();
    let vendor_source = format!("{implementor} {path_name}").to_lowercase();
    let vendor = jdk_vendor_label(&vendor_source);
    let version = release_property(release, "JAVA_VERSION")
        .or_else(|| first_version(path_name))
        .map(|version| jdk_major_version(&version));
    match version {
        Some(version) if !version.is_empty() => format!("{vendor} {version}"),
        _ => vendor.to_owned(),
    }
}

fn jdk_vendor_label(source: &str) -> &'static str {
    if source.contains("azul") || source.contains("zulu") {
        "Azul JDK"
    } else if source.contains("temurin")
        || source.contains("adoptium")
        || source.contains("eclipse")
    {
        "Temurin JDK"
    } else if source.contains("corretto") || source.contains("amazon") {
        "Amazon Corretto JDK"
    } else if source.contains("graal") {
        "GraalVM JDK"
    } else if source.contains("microsoft") {
        "Microsoft JDK"
    } else if source.contains("oracle") {
        "Oracle JDK"
    } else if source.contains("openjdk") {
        "OpenJDK"
    } else {
        "JDK"
    }
}

fn jdk_major_version(version: &str) -> String {
    let version = version.trim().trim_start_matches('v');
    if let Some(rest) = version.strip_prefix("1.") {
        let minor = rest.split(['.', '_', '+', '-']).next().unwrap_or_default();
        if minor.is_empty() {
            "1".to_owned()
        } else {
            format!("1.{minor}")
        }
    } else {
        version
            .split(['.', '_', '+', '-'])
            .next()
            .unwrap_or_default()
            .to_owned()
    }
}

fn detect_maven_name(home: &Path) -> String {
    let version = std::fs::read_dir(home.join("lib"))
        .ok()
        .and_then(|entries| {
            entries.filter_map(Result::ok).find_map(|entry| {
                let name = entry.file_name();
                let name = name.to_str()?;
                name.strip_prefix("maven-core-")
                    .and_then(|value| value.strip_suffix(".jar"))
                    .map(str::to_owned)
            })
        });
    version
        .map(|version| format!("Maven {version}"))
        .unwrap_or_else(|| "Maven".to_owned())
}

fn detect_node_name(home: &Path) -> String {
    let version = node_like_executable(home, "node").and_then(|path| {
        let mut command = std::process::Command::new(path);
        command.arg("--version");
        hidden_command_output(Some(command))
    });
    let output_version = version.and_then(|output| {
        let text = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        first_version(&text)
    });
    let version = output_version.or_else(|| {
        home.file_name()
            .and_then(|name| name.to_str())
            .and_then(first_version)
    });
    version
        .map(|version| format!("Node.js {version}"))
        .unwrap_or_else(|| "Node.js".to_owned())
}

fn node_like_executable(home: &Path, base: &str) -> Option<std::path::PathBuf> {
    let executable = if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_owned()
    };
    [home.join(&executable), home.join("bin").join(&executable)]
        .into_iter()
        .find(|candidate| candidate.is_file())
}

fn hidden_command_output(command: Option<std::process::Command>) -> Option<std::process::Output> {
    let mut command = command?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.output().ok()
}

fn release_property(content: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    content.lines().find_map(|line| {
        line.strip_prefix(&prefix)
            .map(|value| value.trim().trim_matches('"').to_owned())
    })
}

fn first_version(text: &str) -> Option<String> {
    let start = text
        .char_indices()
        .find_map(|(index, character)| character.is_ascii_digit().then_some(index))?;
    let version = text[start..]
        .chars()
        .take_while(|character| {
            character.is_ascii_digit() || matches!(character, '.' | '_' | '+' | '-')
        })
        .collect::<String>()
        .trim_end_matches(['.', '-', '+'])
        .to_owned();
    (!version.is_empty()).then_some(version)
}
fn normalize_maven_home(path: &Path) -> Option<std::path::PathBuf> {
    if path.is_file()
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("mvn.cmd"))
    {
        return path.parent()?.parent().map(Path::to_path_buf);
    }
    if path.join("bin").join("mvn.cmd").is_file() {
        return Some(path.to_path_buf());
    }
    if path.join("mvn.cmd").is_file() {
        return path.parent().map(Path::to_path_buf);
    }
    None
}
fn non_empty_env_path(name: &str) -> Option<std::path::PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
}
fn normalize_node_home(path: &Path) -> Option<std::path::PathBuf> {
    let executable = if cfg!(windows) { "node.exe" } else { "node" };
    if path.is_file() {
        return path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case(executable))
            .then(|| path.parent().map(Path::to_path_buf))
            .flatten();
    }
    if path.join(executable).is_file() {
        return Some(path.to_path_buf());
    }
    if path.join("bin").join(executable).is_file() {
        return Some(path.to_path_buf());
    }
    None
}
fn normalize_path(path: &Path) -> String {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    canonical
        .to_string_lossy()
        .replace('/', "\\")
        .to_lowercase()
}
fn compact_path(path: &str, max_chars: usize) -> String {
    let count = path.chars().count();
    if count <= max_chars {
        return path.to_owned();
    }

    let head_count = max_chars / 3;
    let tail_count = max_chars.saturating_sub(head_count + 3);
    let head = path.chars().take(head_count).collect::<String>();
    let tail = path
        .chars()
        .skip(count.saturating_sub(tail_count))
        .collect::<String>();
    format!("{head}…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_jdk_names_using_release_metadata() {
        let release = "IMPLEMENTOR=\"Azul Systems, Inc.\"\nJAVA_VERSION=\"21.0.12.1\"\n";
        assert_eq!(
            jdk_name_from_release(release, "azul-21.0.12.1"),
            "Azul JDK 21"
        );

        let java8 = "IMPLEMENTOR=\"Azul Systems, Inc.\"\nJAVA_VERSION=\"1.8.0_514\"\n";
        assert_eq!(
            jdk_name_from_release(java8, "azul-1.8.0_514"),
            "Azul JDK 1.8"
        );
    }

    #[test]
    fn extracts_maven_and_node_versions() {
        assert_eq!(first_version("v22.20.0"), Some("22.20.0".to_owned()));
        assert_eq!(
            first_version("maven-core-3.9.16.jar"),
            Some("3.9.16".to_owned())
        );
        assert_eq!(jdk_major_version("1.8.0_514"), "1.8");
        assert_eq!(jdk_major_version("21.0.12.1"), "21");
    }
}
