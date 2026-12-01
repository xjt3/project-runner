use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const CONFIG_VERSION: u32 = 7;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaunchMode {
    #[default]
    Maven,
    #[serde(alias = "node")]
    Shell,
}

impl LaunchMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Maven => "Maven",
            Self::Shell => "Shell",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServiceConfig {
    pub id: u64,
    #[serde(default)]
    pub project_id: Option<u64>,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub launch_mode: LaunchMode,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub main_class: String,
    #[serde(default)]
    pub vm_args: String,
    #[serde(default)]
    pub program_args: String,
}

impl ServiceConfig {
    pub fn new(id: u64, name: String, path: String, main_class: String) -> Self {
        Self {
            id,
            project_id: None,
            name,
            path,
            launch_mode: LaunchMode::Maven,
            command: String::new(),
            main_class,
            vm_args: String::new(),
            program_args: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JdkConfig {
    pub id: u64,
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MavenConfig {
    pub id: u64,
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NodeConfig {
    pub id: u64,
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectConfig {
    pub id: u64,
    pub name: String,
    pub root_path: String,
    #[serde(default)]
    pub selected_service_id: Option<u64>,
    #[serde(default)]
    pub last_opened_at: u64,
    #[serde(default)]
    pub services: Vec<ServiceConfig>,
    #[serde(default)]
    pub jdk_id: Option<u64>,
    #[serde(default)]
    pub maven_id: Option<u64>,
    #[serde(default)]
    pub node_id: Option<u64>,
}

impl ProjectConfig {
    pub fn new(id: u64, name: String, root_path: String) -> Self {
        Self {
            id,
            name,
            root_path,
            selected_service_id: None,
            last_opened_at: 0,
            services: Vec::new(),
            jdk_id: None,
            maven_id: None,
            node_id: None,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SavedConfig {
    #[serde(default = "config_version")]
    pub version: u32,
    #[serde(default)]
    pub projects: Vec<ProjectConfig>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<ServiceConfig>,
    #[serde(default)]
    pub active_project_id: Option<u64>,
    #[serde(default)]
    pub always_on_top: bool,
    #[serde(default)]
    pub jdks: Vec<JdkConfig>,
    #[serde(default)]
    pub mavens: Vec<MavenConfig>,
    #[serde(default)]
    pub nodes: Vec<NodeConfig>,
    #[serde(default)]
    pub default_jdk_id: Option<u64>,
    #[serde(default)]
    pub default_maven_id: Option<u64>,
    #[serde(default)]
    pub default_node_id: Option<u64>,
    #[serde(default)]
    pub dark_mode: bool,
}

fn config_version() -> u32 {
    CONFIG_VERSION
}

pub fn config_path() -> PathBuf {
    if let Some(home) =
        std::env::var_os("PROJECT_RUNNER_HOME").or_else(|| std::env::var_os("MAVEN_RUNNER_HOME"))
    {
        return PathBuf::from(home).join("services.json");
    }

    #[cfg(debug_assertions)]
    {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("services.json")
    }

    #[cfg(not(debug_assertions))]
    {
        let executable_dir = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        let base = if executable_dir
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("dist"))
        {
            executable_dir
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or(executable_dir)
        } else {
            executable_dir
        };
        base.join("services.json")
    }
}

pub fn migrate_legacy_config(target: &Path) -> Result<bool, String> {
    if target.exists() {
        return Ok(false);
    }
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return Ok(false);
    };
    let appdata = PathBuf::from(appdata);
    for app_name in ["ProjectRunner", "MavenRunner"] {
        let legacy = appdata.join(app_name).join("services.json");
        if !legacy.is_file() {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("创建配置目录失败：{error}"))?;
        }
        fs::copy(&legacy, target).map_err(|error| format!("迁移旧配置失败：{error}"))?;
        fs::remove_file(&legacy).map_err(|error| format!("删除旧配置失败：{error}"))?;
        if let Some(parent) = legacy.parent() {
            let _ = fs::remove_dir(parent);
        }
        return Ok(true);
    }
    Ok(false)
}

pub fn load_config(path: &Path) -> Result<Option<SavedConfig>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let content = fs::read_to_string(path).map_err(|error| format!("读取配置失败：{error}"))?;
    let mut config: SavedConfig =
        serde_json::from_str(&content).map_err(|error| format!("配置文件格式错误：{error}"))?;
    if config.version < CONFIG_VERSION {
        config.version = CONFIG_VERSION;
    }
    if config.projects.is_empty() && !config.services.is_empty() {
        migrate_legacy_services(&mut config);
    }
    nest_services_into_projects(&mut config);
    Ok(Some(config))
}

pub fn save_config(path: &Path, config: &SavedConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("创建配置目录失败：{error}"))?;
    }
    let content =
        serde_json::to_string_pretty(config).map_err(|error| format!("序列化配置失败：{error}"))?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, content).map_err(|error| format!("写入配置失败：{error}"))?;
    fs::rename(&temporary, path).map_err(|error| format!("保存配置失败：{error}"))?;
    Ok(())
}

fn nest_services_into_projects(config: &mut SavedConfig) {
    use std::collections::BTreeMap;

    if config.services.is_empty() {
        return;
    }
    let fallback_project_id = config
        .active_project_id
        .or_else(|| config.projects.first().map(|project| project.id));
    let mut grouped = BTreeMap::<u64, Vec<ServiceConfig>>::new();
    for mut service in config.services.drain(..) {
        let project_id = service
            .project_id
            .filter(|id| config.projects.iter().any(|project| project.id == *id))
            .or(fallback_project_id);
        if let Some(project_id) = project_id {
            service.project_id = Some(project_id);
            grouped.entry(project_id).or_default().push(service);
        }
    }
    for (project_id, services) in grouped {
        if let Some(project) = config
            .projects
            .iter_mut()
            .find(|project| project.id == project_id)
        {
            project.services.extend(services);
        }
    }
}

fn migrate_legacy_services(config: &mut SavedConfig) {
    use std::collections::BTreeMap;

    let valid_projects = config
        .projects
        .iter()
        .map(|project| project.id)
        .collect::<std::collections::BTreeSet<_>>();
    let mut groups = BTreeMap::<String, Vec<usize>>::new();
    for (index, service) in config.services.iter_mut().enumerate() {
        if service
            .project_id
            .is_some_and(|id| valid_projects.contains(&id))
        {
            continue;
        }
        let root = infer_project_root(Path::new(&service.path));
        let key = root.to_string_lossy().replace('/', "\\").to_lowercase();
        groups.entry(key).or_default().push(index);
    }
    for indices in groups.into_values() {
        let root = infer_project_root(Path::new(&config.services[indices[0]].path));
        let name = project_name(&root);
        let id = next_project_id(&config.projects);
        let selected_service_id = Some(config.services[indices[0]].id);
        let mut project = ProjectConfig::new(id, name, root.display().to_string());
        project.selected_service_id = selected_service_id;
        for index in indices {
            config.services[index].project_id = Some(id);
        }
        config.projects.push(project);
    }
    if config.active_project_id.is_none()
        || !config
            .projects
            .iter()
            .any(|project| Some(project.id) == config.active_project_id)
    {
        config.active_project_id = config.projects.first().map(|project| project.id);
    }
}

fn infer_project_root(service_path: &Path) -> PathBuf {
    for ancestor in service_path.ancestors() {
        if ancestor.join(".git").exists() {
            return ancestor.to_path_buf();
        }
    }
    service_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| service_path.to_path_buf())
}

pub fn next_project_id(projects: &[ProjectConfig]) -> u64 {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(1);
    let max_existing = projects.iter().map(|project| project.id).max().unwrap_or(0);
    timestamp.max(max_existing.saturating_add(1))
}

pub fn next_service_id(services: &[ServiceConfig]) -> u64 {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(1);
    let max_existing = services.iter().map(|service| service.id).max().unwrap_or(0);
    timestamp.max(max_existing.saturating_add(1))
}

pub fn project_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("Maven Service")
        .to_owned()
}

pub fn validate_project_dir(path: &str) -> Result<PathBuf, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("请选择项目目录。".to_owned());
    }
    let directory = PathBuf::from(trimmed);
    if !directory.is_dir() {
        return Err("项目目录不存在或不是文件夹。".to_owned());
    }
    if !directory.join("pom.xml").is_file() {
        return Err("目录中未找到 pom.xml，请选择服务模块目录。".to_owned());
    }
    Ok(directory)
}

pub fn validate_any_dir(path: &str) -> Result<PathBuf, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("请选择工作目录。".to_owned());
    }
    let directory = PathBuf::from(trimmed);
    if !directory.is_dir() {
        return Err("工作目录不存在或不是文件夹。".to_owned());
    }
    Ok(directory)
}

pub fn validate_main_class(main_class: &str) -> Result<(), String> {
    let trimmed = main_class.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let valid = trimmed
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '$'));
    if !valid || trimmed.starts_with('.') || trimmed.ends_with('.') {
        return Err("主类名格式不正确，应类似 com.example.Application。".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trip() {
        let path =
            std::env::temp_dir().join(format!("project-runner-test-{}.json", std::process::id()));
        let mut service = ServiceConfig::new(
            1,
            "demo".to_owned(),
            "C:\\demo".to_owned(),
            "com.example.Application".to_owned(),
        );
        service.project_id = Some(10);
        let mut project = ProjectConfig::new(10, "Demo Project".to_owned(), "C:\\demo".to_owned());
        project.selected_service_id = Some(1);
        project.services = vec![service];
        let config = SavedConfig {
            version: CONFIG_VERSION,
            projects: vec![project],
            services: Vec::new(),
            active_project_id: Some(10),
            always_on_top: true,
            jdks: Vec::new(),
            mavens: Vec::new(),
            nodes: Vec::new(),
            default_jdk_id: None,
            default_maven_id: None,
            default_node_id: None,
            dark_mode: false,
        };
        save_config(&path, &config).expect("save config");
        let loaded = load_config(&path).expect("load config").expect("config");
        assert!(loaded.services.is_empty());
        assert_eq!(loaded.projects[0].services[0].name, "demo");
        assert_eq!(
            loaded.projects[0].services[0].main_class,
            "com.example.Application"
        );
        assert_eq!(loaded.active_project_id, Some(10));
        assert_eq!(loaded.projects[0].selected_service_id, Some(1));
        assert_eq!(
            loaded.projects[0].services[0].launch_mode,
            LaunchMode::Maven
        );
        assert!(loaded.always_on_top);
        assert!(!loaded.dark_mode);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn preserves_shell_mode_and_node_runtime() {
        let path = std::env::temp_dir().join(format!(
            "project-runner-shell-mode-test-{}.json",
            std::process::id()
        ));
        let mut shell =
            ServiceConfig::new(1, "web".to_owned(), "C:\\web".to_owned(), String::new());
        shell.launch_mode = LaunchMode::Shell;
        shell.command = "npm run dev".to_owned();
        let mut project = ProjectConfig::new(10, "Demo".to_owned(), "C:\\demo".to_owned());
        project.services = vec![shell];
        project.node_id = Some(30);
        let config = SavedConfig {
            version: CONFIG_VERSION,
            projects: vec![project],
            nodes: vec![NodeConfig {
                id: 30,
                name: "Node.js 22".to_owned(),
                path: "C:\\nodejs".to_owned(),
            }],
            default_node_id: Some(30),
            ..SavedConfig::default()
        };

        save_config(&path, &config).expect("save config");
        let loaded = load_config(&path).expect("load config").expect("config");
        let services = &loaded.projects[0].services;
        assert_eq!(services[0].launch_mode, LaunchMode::Shell);
        assert_eq!(services[0].command, "npm run dev");
        assert_eq!(loaded.projects[0].node_id, Some(30));
        assert_eq!(loaded.default_node_id, Some(30));
        assert_eq!(loaded.nodes[0].name, "Node.js 22");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn loads_legacy_node_launch_mode_as_shell() {
        let path = std::env::temp_dir().join(format!(
            "project-runner-legacy-node-mode-test-{}.json",
            std::process::id()
        ));
        let config = serde_json::json!({
            "version": 6,
            "projects": [{
                "id": 10,
                "name": "Demo",
                "root_path": "C:\\demo",
                "services": [{
                    "id": 1,
                    "project_id": 10,
                    "name": "web",
                    "path": "C:\\web",
                    "launch_mode": "node",
                    "command": "npm run dev"
                }]
            }]
        });
        fs::write(&path, config.to_string()).expect("write legacy config");

        let loaded = load_config(&path).expect("load config").expect("config");
        assert_eq!(
            loaded.projects[0].services[0].launch_mode,
            LaunchMode::Shell
        );
        assert_eq!(loaded.projects[0].services[0].command, "npm run dev");
        let _ = fs::remove_file(path);
    }
    #[test]
    fn reads_version_one_config_without_main_class() {
        let path = std::env::temp_dir().join(format!(
            "project-runner-v1-test-{}.json",
            std::process::id()
        ));
        fs::write(
            &path,
            r#"{"version":1,"services":[{"id":1,"name":"old","path":"C:\\\\old","command":"mvn spring-boot:run"}]}"#,
        )
        .expect("write old config");
        let loaded = load_config(&path).expect("load config").expect("config");
        assert_eq!(loaded.version, CONFIG_VERSION);
        assert_eq!(loaded.projects.len(), 1);
        assert!(loaded.projects[0].services[0].main_class.is_empty());
        assert_eq!(
            loaded.projects[0].services[0].launch_mode,
            LaunchMode::Maven
        );
        assert_eq!(loaded.active_project_id, Some(loaded.projects[0].id));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn migrates_flat_services_into_the_nearest_git_project() {
        let root = std::env::temp_dir().join(format!(
            "project-runner-project-migration-{}",
            std::process::id()
        ));
        let service_dir = root.join("Server").join("contract-server");
        fs::create_dir_all(root.join(".git")).expect("create git marker");
        fs::create_dir_all(&service_dir).expect("create service dir");
        let path = root.join("services.json");
        let config = serde_json::json!({
            "version": 2,
            "services": [{
                "id": 7,
                "name": "contract-server",
                "path": service_dir,
                "main_class": "demo.Application"
            }]
        });
        fs::write(&path, config.to_string()).expect("write config");
        let loaded = load_config(&path).expect("load config").expect("config");
        assert_eq!(loaded.projects.len(), 1);
        assert_eq!(
            loaded.projects[0].services[0].project_id,
            Some(loaded.projects[0].id)
        );
        assert_eq!(Path::new(&loaded.projects[0].root_path), root);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn validates_main_class_names() {
        assert!(validate_main_class("com.example.Application").is_ok());
        assert!(validate_main_class("com.example.Outer").is_ok());
        assert!(validate_main_class("com.example.Bad Name").is_err());
        assert!(validate_main_class("com..Example").is_ok());
    }
}
