use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub fn detect_main_classes(project_dir: &Path) -> Vec<String> {
    let mut source_mains = BTreeSet::new();
    let mut spring_boot = BTreeSet::new();
    scan_sources(
        &project_dir.join("src").join("main").join("java"),
        &mut source_mains,
        &mut spring_boot,
    );

    let mut compiled_mains = BTreeSet::new();
    let classes_dir = project_dir.join("target").join("classes");
    scan_class_files(&classes_dir, &classes_dir, &mut compiled_mains);

    let mut candidates = source_mains
        .union(&compiled_mains)
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();

    candidates.sort_by_key(|name| {
        (
            !spring_boot.contains(name),
            !compiled_mains.contains(name),
            !name.ends_with("Application"),
            name.contains('$'),
            name.len(),
            name.to_lowercase(),
        )
    });
    candidates
}

pub fn detect_primary_main_class(project_dir: &Path) -> Option<String> {
    detect_main_classes(project_dir).into_iter().next()
}

fn scan_sources(
    directory: &Path,
    mains: &mut BTreeSet<String>,
    spring_boot: &mut BTreeSet<String>,
) {
    let mut java_files = Vec::new();
    collect_files(directory, "java", &mut java_files);

    for file in java_files {
        let Ok(source) = fs::read_to_string(&file) else {
            continue;
        };
        let source = source.trim_start_matches('\u{feff}');

        let has_main = source.contains("static void main")
            && (source.contains("String[]") || source.contains("String ..."));
        let is_spring_boot = source.contains("@SpringBootApplication");
        if !has_main && !is_spring_boot {
            continue;
        }

        let class_name = source_class_name(&file, source);
        if class_name.is_empty() {
            continue;
        }
        if is_spring_boot {
            spring_boot.insert(class_name.clone());
        }
        if has_main {
            mains.insert(class_name);
        }
    }
}

fn source_class_name(file: &Path, source: &str) -> String {
    let stem = file
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    if stem.is_empty() {
        return String::new();
    }

    let package = source
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("package "))
        .and_then(|line| line.strip_prefix("package "))
        .and_then(|line| line.split(';').next())
        .map(str::trim)
        .filter(|value| !value.is_empty());

    match package {
        Some(package) => format!("{package}.{stem}"),
        None => stem.to_owned(),
    }
}

fn scan_class_files(root: &Path, directory: &Path, mains: &mut BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_class_files(root, &path, mains);
            continue;
        }
        if path.extension().and_then(|value| value.to_str()) != Some("class") {
            continue;
        }
        if path
            .file_stem()
            .and_then(|value| value.to_str())
            .is_some_and(|name| name == "module-info")
        {
            continue;
        }

        let Some(relative) = path.strip_prefix(root).ok() else {
            continue;
        };
        let class_name = relative
            .with_extension("")
            .components()
            .filter_map(|component| component.as_os_str().to_str())
            .collect::<Vec<_>>()
            .join(".");

        if !class_name.is_empty() && class_file_has_main(&path) {
            mains.insert(class_name);
        }
    }
}

fn collect_files(directory: &Path, extension: &str, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, extension, files);
        } else if path.extension().and_then(|value| value.to_str()) == Some(extension) {
            files.push(path);
        }
    }
}

fn class_file_has_main(path: &Path) -> bool {
    let Ok(data) = fs::read(path) else {
        return false;
    };
    parse_class_for_main(&data).unwrap_or(false)
}

fn parse_class_for_main(data: &[u8]) -> Option<bool> {
    let mut cursor = Cursor::new(data);
    if cursor.u4()? != 0xCAFE_BABE {
        return None;
    }
    cursor.skip(4)?;

    let constant_pool_count = cursor.u2()? as usize;
    let mut utf8_values = vec![None; constant_pool_count];
    let mut index = 1;
    while index < constant_pool_count {
        let tag = cursor.u1()?;
        match tag {
            1 => {
                let length = cursor.u2()? as usize;
                let bytes = cursor.bytes(length)?;
                utf8_values[index] = Some(String::from_utf8_lossy(bytes).into_owned());
            }
            3 | 4 => cursor.skip(4)?,
            5 | 6 => {
                cursor.skip(8)?;
                index += 1;
            }
            7 | 8 | 16 | 19 | 20 => cursor.skip(2)?,
            9 | 10 | 11 | 12 | 17 | 18 => cursor.skip(4)?,
            15 => cursor.skip(3)?,
            _ => return None,
        }
        index += 1;
    }

    cursor.skip(2)?;
    cursor.skip(2)?;
    cursor.skip(2)?;

    let interfaces = cursor.u2()? as usize;
    cursor.skip(interfaces.checked_mul(2)?)?;

    let fields = cursor.u2()? as usize;
    for _ in 0..fields {
        skip_member(&mut cursor)?;
    }

    let methods = cursor.u2()? as usize;
    for _ in 0..methods {
        let access = cursor.u2()?;
        let name_index = cursor.u2()? as usize;
        let descriptor_index = cursor.u2()? as usize;

        let attributes = cursor.u2()? as usize;
        for _ in 0..attributes {
            cursor.skip(2)?;
            let length = cursor.u4()? as usize;
            cursor.skip(length)?;
        }

        let name = utf8_values.get(name_index).and_then(Option::as_deref);
        let descriptor = utf8_values.get(descriptor_index).and_then(Option::as_deref);
        if name == Some("main")
            && descriptor == Some("([Ljava/lang/String;)V")
            && access & 0x0001 != 0
            && access & 0x0008 != 0
        {
            return Some(true);
        }
    }

    Some(false)
}

fn skip_member(cursor: &mut Cursor<'_>) -> Option<()> {
    cursor.skip(2)?;
    cursor.skip(2)?;
    cursor.skip(2)?;
    let attributes = cursor.u2()? as usize;
    for _ in 0..attributes {
        cursor.skip(2)?;
        let length = cursor.u4()? as usize;
        cursor.skip(length)?;
    }
    Some(())
}

struct Cursor<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, position: 0 }
    }

    fn u1(&mut self) -> Option<u8> {
        let value = *self.data.get(self.position)?;
        self.position += 1;
        Some(value)
    }

    fn u2(&mut self) -> Option<u16> {
        let bytes = self.bytes(2)?;
        Some(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn u4(&mut self) -> Option<u32> {
        let bytes = self.bytes(4)?;
        Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn bytes(&mut self, length: usize) -> Option<&'a [u8]> {
        let end = self.position.checked_add(length)?;
        let bytes = self.data.get(self.position..end)?;
        self.position = end;
        Some(bytes)
    }

    fn skip(&mut self, length: usize) -> Option<()> {
        self.bytes(length)?;
        Some(())
    }
}

#[derive(Clone, Debug)]
pub struct MavenModule {
    pub path: PathBuf,
    pub name: String,
    pub main_class: Option<String>,
    pub packaging: String,
}

pub fn discover_maven_modules(root: &Path) -> Vec<MavenModule> {
    if !root.is_dir() {
        return Vec::new();
    }

    let mut project_dirs = Vec::new();
    collect_pom_dirs(root, 0, &mut project_dirs);

    let mut modules = project_dirs
        .into_iter()
        .filter_map(|directory| {
            let (artifact_id, packaging) = read_pom_info(&directory)?;
            let main_class = detect_primary_main_class(&directory);
            let name = if artifact_id.is_empty() {
                project_dir_name(&directory)
            } else {
                artifact_id
            };
            Some(MavenModule {
                path: directory,
                name,
                main_class,
                packaging,
            })
        })
        .collect::<Vec<_>>();

    let has_runnable_module = modules.iter().any(|module| module.main_class.is_some());
    if has_runnable_module {
        modules.retain(|module| module.main_class.is_some());
    } else {
        modules.retain(|module| module.packaging != "pom");
    }

    modules.sort_by(|left, right| {
        left.path
            .components()
            .count()
            .cmp(&right.path.components().count())
            .then_with(|| left.path.cmp(&right.path))
    });
    disambiguate_module_names(&mut modules);
    modules
}

fn collect_pom_dirs(directory: &Path, depth: usize, project_dirs: &mut Vec<PathBuf>) {
    if depth > 12 {
        return;
    }
    if directory.join("pom.xml").is_file() {
        project_dirs.push(directory.to_path_buf());
    }

    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() || should_skip_directory(&path) {
            continue;
        }
        collect_pom_dirs(&path, depth + 1, project_dirs);
    }
}

fn should_skip_directory(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
        return true;
    };
    name.starts_with('.')
        || matches!(
            name.to_ascii_lowercase().as_str(),
            "target" | "node_modules" | "build" | "out" | "bin" | "obj" | "meta-inf"
        )
}

fn read_pom_info(directory: &Path) -> Option<(String, String)> {
    let pom = fs::read_to_string(directory.join("pom.xml")).ok()?;
    let pom = remove_parent_block(&pom);
    let artifact_id = xml_tag_value(&pom, "artifactId").unwrap_or_default();
    let packaging = xml_tag_value(&pom, "packaging").unwrap_or_else(|| "jar".to_owned());
    Some((artifact_id, packaging))
}

fn remove_parent_block(source: &str) -> String {
    let Some(start) = source.find("<parent>") else {
        return source.to_owned();
    };
    let Some(relative_end) = source[start..].find("</parent>") else {
        return source.to_owned();
    };
    let end = start + relative_end + "</parent>".len();
    format!("{}{}", &source[..start], &source[end..])
}

fn xml_tag_value(source: &str, tag: &str) -> Option<String> {
    let start_tag = format!("<{tag}>");
    let end_tag = format!("</{tag}>");
    let start = source.find(&start_tag)? + start_tag.len();
    let end = source[start..].find(&end_tag)? + start;
    let value = source[start..end].trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_owned())
    }
}

fn project_dir_name(path: &Path) -> String {
    path.file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("Maven Service")
        .to_owned()
}

fn disambiguate_module_names(modules: &mut [MavenModule]) {
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    for module in modules.iter() {
        *counts.entry(module.name.clone()).or_default() += 1;
    }

    for module in modules {
        if counts.get(&module.name).copied().unwrap_or(0) > 1 {
            let folder = project_dir_name(&module.path);
            module.name = format!("{} · {}", module.name, folder);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn detects_spring_boot_source_class() {
        let root = std::env::temp_dir().join(format!(
            "project-runner-detect-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let source_dir = root.join("src").join("main").join("java").join("demo");
        fs::create_dir_all(&source_dir).expect("create source dir");
        fs::write(
            source_dir.join("Application.java"),
            "package demo;\n@SpringBootApplication\npublic class Application { public static void main(String[] args) {} }",
        )
        .expect("write source");

        assert_eq!(
            detect_primary_main_class(&root),
            Some("demo.Application".to_owned())
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn discovers_all_runnable_maven_modules_under_root() {
        let root = std::env::temp_dir().join(format!(
            "project-runner-discovery-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        write_module(&root, "parent", "pom", false);
        write_module(&root.join("service-a"), "service-a", "jar", true);
        write_module(&root.join("service-b"), "service-b", "jar", true);
        write_module(&root.join("common-lib"), "common-lib", "jar", false);
        write_module(&root.join("target").join("ignored"), "ignored", "jar", true);

        let modules = discover_maven_modules(&root);
        let mut names = modules
            .iter()
            .map(|module| module.name.as_str())
            .collect::<Vec<_>>();
        names.sort_unstable();

        assert_eq!(names, vec!["service-a", "service-b"]);
        assert!(modules.iter().all(|module| module.main_class.is_some()));
        let _ = fs::remove_dir_all(root);
    }

    fn write_module(path: &Path, artifact_id: &str, packaging: &str, with_main: bool) {
        fs::create_dir_all(path).expect("create module dir");
        fs::write(
            path.join("pom.xml"),
            format!(
                "<project><modelVersion>4.0.0</modelVersion><artifactId>{artifact_id}</artifactId><packaging>{packaging}</packaging></project>"
            ),
        )
        .expect("write pom");

        if with_main {
            let source_dir = path.join("src").join("main").join("java").join("demo");
            fs::create_dir_all(&source_dir).expect("create source dir");
            fs::write(
                source_dir.join("Application.java"),
                "package demo;\n@SpringBootApplication\npublic class Application { public static void main(String[] args) {} }",
            )
            .expect("write source");
        }
    }
}
