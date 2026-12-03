use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug)]
pub enum LogStream {
    Stdout,
    Stderr,
    System,
}

#[derive(Debug)]
pub struct LogEvent {
    pub service_id: u64,
    pub stream: LogStream,
    pub line: String,
}

pub struct RunningProcess {
    pub child: Child,
    pub pid: u32,
    pub started_at: Instant,
    script_path: Option<PathBuf>,
    classpath_path: Option<PathBuf>,
    argfile_path: Option<PathBuf>,
    launcher_jar_path: Option<PathBuf>,
    manifest_path: Option<PathBuf>,
}

impl RunningProcess {
    pub fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }

    pub fn uptime_seconds(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }
}

impl Drop for RunningProcess {
    fn drop(&mut self) {
        if let Some(path) = &self.script_path {
            let _ = fs::remove_file(path);
        }
        if let Some(path) = &self.classpath_path {
            let _ = fs::remove_file(path);
        }
        if let Some(path) = &self.argfile_path {
            let _ = fs::remove_file(path);
        }
        if let Some(path) = &self.launcher_jar_path {
            let _ = fs::remove_file(path);
        }
        if let Some(path) = &self.manifest_path {
            let _ = fs::remove_file(path);
        }
    }
}

pub struct JavaLaunchSpec<'a> {
    pub service_id: u64,
    pub directory: &'a Path,
    pub project_root: Option<&'a Path>,
    pub jdk_home: Option<&'a Path>,
    pub maven_home: Option<&'a Path>,
    pub main_class: &'a str,
    pub vm_args: &'a str,
    pub program_args: &'a str,
}

pub fn start_java_process(
    spec: JavaLaunchSpec<'_>,
    event_tx: Sender<LogEvent>,
) -> Result<RunningProcess, String> {
    let JavaLaunchSpec {
        service_id,
        directory,
        project_root,
        jdk_home,
        maven_home,
        main_class,
        vm_args,
        program_args,
    } = spec;
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let temp_dir = std::env::temp_dir().join("ProjectRunner");
    fs::create_dir_all(&temp_dir).map_err(|error| format!("创建临时目录失败：{error}"))?;

    let script_path = temp_dir.join(format!("run-{service_id}-{unique}.ps1"));
    let classpath_path = temp_dir.join(format!("classpath-{service_id}-{unique}.txt"));
    let argfile_path = temp_dir.join(format!("java-{service_id}-{unique}.args"));
    let launcher_jar_path = temp_dir.join(format!("java-launcher-{service_id}-{unique}.jar"));
    let manifest_path = temp_dir.join(format!("java-manifest-{service_id}-{unique}.mf"));
    fs::write(&script_path, launch_script())
        .map_err(|error| format!("生成启动脚本失败：{error}"))?;

    let reactor_root = find_maven_reactor_root(directory, project_root);
    let module_path = if same_path(&reactor_root, directory) {
        ".".to_owned()
    } else {
        directory
            .strip_prefix(&reactor_root)
            .unwrap_or(directory)
            .to_string_lossy()
            .replace('\\', "/")
    };
    let module_classes = reactor_classpath(&reactor_root, directory).join(";");
    let maven = if let Some(maven_home) = maven_home {
        resolve_maven_executable(maven_home)
    } else if reactor_root.join("mvnw.cmd").is_file() {
        reactor_root.join("mvnw.cmd")
    } else if directory.join("mvnw.cmd").is_file() {
        directory.join("mvnw.cmd")
    } else {
        PathBuf::from("mvn")
    };

    let mut command = build_shell_command(&script_path);
    command
        .current_dir(&reactor_root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.env("MR_CP_FILE", &classpath_path);
    command.env("MR_ARGFILE", &argfile_path);
    command.env("MR_LAUNCHER_JAR", &launcher_jar_path);
    command.env("MR_MANIFEST_FILE", &manifest_path);
    command.env("MR_MAVEN", &maven);
    command.env("MR_MODULE_PATH", module_path);
    command.env("MR_MODULE_CLASSES", module_classes);
    command.env("MR_MAIN_CLASS", main_class);
    command.env("MR_VM_ARGS", vm_args);
    command.env("MR_PROGRAM_ARGS", program_args);
    if let Some(jdk_home) = jdk_home {
        command.env("JAVA_HOME", jdk_home);
    }
    command.env("NO_COLOR", "1");
    command.env("CLICOLOR", "0");

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = fs::remove_file(&script_path);
            let _ = fs::remove_file(&classpath_path);
            let _ = fs::remove_file(&argfile_path);
            let _ = fs::remove_file(&launcher_jar_path);
            let _ = fs::remove_file(&manifest_path);
            return Err(format!("启动 Java 进程失败：{error}"));
        }
    };
    let pid = child.id();

    if let Some(stdout) = child.stdout.take() {
        pump_reader(stdout, event_tx.clone(), service_id, LogStream::Stdout);
    }
    if let Some(stderr) = child.stderr.take() {
        pump_reader(stderr, event_tx, service_id, LogStream::Stderr);
    }

    Ok(RunningProcess {
        child,
        pid,
        started_at: Instant::now(),
        script_path: Some(script_path),
        classpath_path: Some(classpath_path),
        argfile_path: Some(argfile_path),
        launcher_jar_path: Some(launcher_jar_path),
        manifest_path: Some(manifest_path),
    })
}

pub fn start_command_process(
    service_id: u64,
    directory: &Path,
    command_line: &str,
    node_home: Option<&Path>,
    event_tx: Sender<LogEvent>,
) -> Result<RunningProcess, String> {
    let mut command = build_command_line_process(command_line);
    command
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.env("NO_COLOR", "1");
    command.env("CLICOLOR", "0");
    if let Some(node_home) = node_home {
        configure_node_environment(&mut command, node_home);
    }

    let mut child = command
        .spawn()
        .map_err(|error| format!("启动命令失败：{error}"))?;
    let pid = child.id();
    if let Some(stdout) = child.stdout.take() {
        pump_reader(stdout, event_tx.clone(), service_id, LogStream::Stdout);
    }
    if let Some(stderr) = child.stderr.take() {
        pump_reader(stderr, event_tx, service_id, LogStream::Stderr);
    }

    Ok(RunningProcess {
        child,
        pid,
        started_at: Instant::now(),
        script_path: None,
        classpath_path: None,
        argfile_path: None,
        launcher_jar_path: None,
        manifest_path: None,
    })
}
pub fn stop_process_tree(pid: u32) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let output = Command::new("taskkill.exe")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|error| format!("调用 taskkill 失败：{error}"))?;

        if output.status.success() {
            return Ok(());
        }

        let message = decode_output(&output.stderr);
        let message = message.trim();
        if message.is_empty() {
            Err("停止进程失败：进程可能已经退出。".to_owned())
        } else {
            Err(format!("停止进程失败：{message}"))
        }
    }

    #[cfg(not(windows))]
    {
        let status = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .map_err(|error| format!("调用 kill 失败：{error}"))?;
        if status.success() {
            Ok(())
        } else {
            Err("停止进程失败：进程可能已经退出。".to_owned())
        }
    }
}

pub fn describe_exit(status: ExitStatus) -> String {
    match status.code() {
        Some(0) => "进程已正常退出（退出码 0）".to_owned(),
        Some(code) => format!("进程已退出（退出码 {code}）"),
        None => "进程已退出（无退出码）".to_owned(),
    }
}

fn resolve_maven_executable(maven_home: &Path) -> PathBuf {
    if maven_home.is_file() {
        return maven_home.to_path_buf();
    }
    let executable = maven_home.join("bin").join("mvn.cmd");
    if executable.is_file() {
        executable
    } else {
        PathBuf::from("mvn")
    }
}
fn find_maven_reactor_root(service_dir: &Path, project_root: Option<&Path>) -> PathBuf {
    let mut root = service_dir.to_path_buf();
    for ancestor in service_dir.ancestors() {
        if ancestor.join("pom.xml").is_file() {
            root = ancestor.to_path_buf();
        }
        if project_root.is_some_and(|project_root| same_path(ancestor, project_root)) {
            break;
        }
    }
    root
}

fn reactor_classpath(reactor_root: &Path, service_dir: &Path) -> Vec<String> {
    let mut directories = vec![service_dir.join("target").join("classes")];
    let mut modules = Vec::new();
    collect_reactor_class_dirs(reactor_root, &mut modules);
    modules.sort();
    for module in modules {
        if !directories
            .iter()
            .any(|directory| same_path(directory, &module))
        {
            directories.push(module);
        }
    }
    directories
        .into_iter()
        .map(|directory| directory.to_string_lossy().replace('\\', "/"))
        .collect()
}

fn collect_reactor_class_dirs(directory: &Path, modules: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() || should_skip_reactor_dir(&path) {
            continue;
        }
        let classes = path.join("target").join("classes");
        if path.join("pom.xml").is_file() && classes.is_dir() {
            modules.push(classes);
        }
        collect_reactor_class_dirs(&path, modules);
    }
}

fn should_skip_reactor_dir(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
        return true;
    };
    name.starts_with('.')
        || matches!(
            name.to_ascii_lowercase().as_str(),
            "target" | "node_modules" | "build" | "out" | "meta-inf"
        )
}

fn same_path(left: &Path, right: &Path) -> bool {
    left.to_string_lossy()
        .replace('/', "\\")
        .eq_ignore_ascii_case(&right.to_string_lossy().replace('/', "\\"))
}
fn launch_script() -> &'static str {
    r#"
$ErrorActionPreference = 'Continue'
[Console]::OutputEncoding = New-Object Text.UTF8Encoding($false)

$projectArgs = @()
if (![string]::IsNullOrWhiteSpace($env:MR_MODULE_PATH) -and $env:MR_MODULE_PATH -ne '.') {
    $projectArgs = @('-pl', $env:MR_MODULE_PATH, '-am')
}

Write-Output "[ProjectRunner] Reactor build root: $(Get-Location)"
Write-Output "[ProjectRunner] Cleaning and compiling module $env:MR_MODULE_PATH and required reactor modules..."
& $env:MR_MAVEN -q '-Dstyle.color=never' '-DskipTests' @projectArgs clean compile
$exitCode = $LASTEXITCODE
if ($null -eq $exitCode -or $exitCode -ne 0) {
    if ($null -eq $exitCode) { $exitCode = 1 }
    [Console]::Error.WriteLine('[ProjectRunner] Compile failed.')
    exit $exitCode
}

Write-Output '[ProjectRunner] Resolving Maven runtime classpath...'
if (Test-Path -LiteralPath $env:MR_CP_FILE) {
    Remove-Item -LiteralPath $env:MR_CP_FILE -Force
}
& $env:MR_MAVEN -q '-Dstyle.color=never' @projectArgs dependency:build-classpath "-Dmdep.outputFile=$env:MR_CP_FILE" '-Dmdep.includeScope=runtime'
$exitCode = $LASTEXITCODE
if ($null -eq $exitCode -or $exitCode -ne 0) {
    if ($null -eq $exitCode) { $exitCode = 1 }
    [Console]::Error.WriteLine('[ProjectRunner] Dependency resolution failed.')
    exit $exitCode
}

$classpathText = ''
if (Test-Path -LiteralPath $env:MR_CP_FILE) {
    $bytes = [IO.File]::ReadAllBytes($env:MR_CP_FILE)
    try {
        $classpathText = (New-Object Text.UTF8Encoding($false, $true)).GetString($bytes)
    } catch {
        $classpathText = [Text.Encoding]::Default.GetString($bytes)
    }
    $classpathText = $classpathText.Trim()
}

$reactorClassDirs = @()
if (![string]::IsNullOrWhiteSpace($env:MR_MODULE_CLASSES)) {
    $reactorClassDirs = @($env:MR_MODULE_CLASSES -split ';' | Where-Object { $_ })
}
Write-Output "[ProjectRunner] Reactor class output directories: $($reactorClassDirs.Count)"
$classpathParts = @()
if ($reactorClassDirs.Count -gt 0) {
    $classpathParts += ($reactorClassDirs -join ';')
}
if (![string]::IsNullOrWhiteSpace($classpathText)) {
    $classpathParts += $classpathText
}
$classpath = ($classpathParts -join ';').Replace('\', '/')
function ConvertTo-ArgumentList([string]$text) {
    if ([string]::IsNullOrWhiteSpace($text)) {
        return @()
    }

    $result = New-Object 'System.Collections.Generic.List[string]'
    $current = New-Object Text.StringBuilder
    $inQuotes = $false
    $hasContent = $false
    for ($index = 0; $index -lt $text.Length; $index++) {
        $character = $text[$index]
        if ($character -eq '"') {
            $inQuotes = !$inQuotes
            $hasContent = $true
            continue
        }
        if (!$inQuotes -and [char]::IsWhiteSpace($character)) {
            if ($hasContent) {
                $result.Add($current.ToString())
                [void]$current.Clear()
                $hasContent = $false
            }
            continue
        }
        [void]$current.Append($character)
        $hasContent = $true
    }
    if ($hasContent) {
        $result.Add($current.ToString())
    }
    return @($result)
}

function Add-ManifestHeader {
    param(
        [System.Collections.Generic.List[string]]$Lines,
        [string]$Name,
        [string]$Value
    )
    $line = "${Name}: $Value"
    while ($line.Length -gt 70) {
        $Lines.Add($line.Substring(0, 70))
        $line = ' ' + $line.Substring(70)
    }
    $Lines.Add($line)
}

$java = 'java'
if ($env:JAVA_HOME) {
    $javaCandidate = Join-Path $env:JAVA_HOME 'bin\java.exe'
    if (Test-Path -LiteralPath $javaCandidate) {
        $java = $javaCandidate
    }
}

$versionText = (& $java -version 2>&1 | Out-String)
$javaMajor = 8
if ($versionText -match 'version "1\.(\d+)') {
    $javaMajor = [int]$Matches[1]
} elseif ($versionText -match 'version "(\d+)') {
    $javaMajor = [int]$Matches[1]
}

$vmArgsText = ([string]$env:MR_VM_ARGS).Trim()
if ($vmArgsText -notmatch '(?i)-Dfile\.encoding(?:=|$)') {
    $vmArgsText = ("-Dfile.encoding=UTF-8 " + $vmArgsText).Trim()
}
$vmArgs = @(ConvertTo-ArgumentList $vmArgsText)
$programArgs = @(ConvertTo-ArgumentList $env:MR_PROGRAM_ARGS)

Write-Output "[ProjectRunner] Starting Java main class $env:MR_MAIN_CLASS..."
if ($javaMajor -lt 9) {
    Write-Output "[ProjectRunner] JDK $javaMajor detected; creating classpath launcher jar..."

    $classpathEntries = @()
    foreach ($entry in ($classpath -split ';')) {
        $entry = $entry.Trim()
        if ([string]::IsNullOrWhiteSpace($entry)) {
            continue
        }
        $fullPath = [IO.Path]::GetFullPath($entry)
        $uri = ([Uri]::new($fullPath)).AbsoluteUri
        if (Test-Path -LiteralPath $fullPath -PathType Container) {
            $uri = $uri.TrimEnd('/') + '/'
        }
        $classpathEntries += $uri
    }

    $manifestLines = New-Object 'System.Collections.Generic.List[string]'
    $manifestLines.Add('Manifest-Version: 1.0')
    Add-ManifestHeader $manifestLines 'Main-Class' $env:MR_MAIN_CLASS
    Add-ManifestHeader $manifestLines 'Class-Path' ($classpathEntries -join ' ')
    [IO.File]::WriteAllText(
        $env:MR_MANIFEST_FILE,
        (($manifestLines -join "`r`n") + "`r`n"),
        (New-Object Text.UTF8Encoding($false))
    )

    $jar = 'jar'
    $javaDirectory = Split-Path -Parent $java
    if ($javaDirectory) {
        $jarCandidate = Join-Path $javaDirectory 'jar.exe'
        if (Test-Path -LiteralPath $jarCandidate) {
            $jar = $jarCandidate
        }
    }
    & $jar cfm $env:MR_LAUNCHER_JAR $env:MR_MANIFEST_FILE
    $exitCode = $LASTEXITCODE
    if ($null -eq $exitCode -or $exitCode -ne 0) {
        if ($null -eq $exitCode) { $exitCode = 1 }
        [Console]::Error.WriteLine('[ProjectRunner] Launcher jar creation failed.')
        exit $exitCode
    }

    & $java @vmArgs -jar $env:MR_LAUNCHER_JAR @programArgs
} else {
    $argumentLines = New-Object 'System.Collections.Generic.List[string]'
    if (![string]::IsNullOrWhiteSpace($vmArgsText)) {
        $argumentLines.Add($vmArgsText)
    }
    $argumentLines.Add('-cp')
    $argumentLines.Add('"' + $classpath + '"')
    $argumentLines.Add($env:MR_MAIN_CLASS)
    if (![string]::IsNullOrWhiteSpace($env:MR_PROGRAM_ARGS)) {
        $argumentLines.Add($env:MR_PROGRAM_ARGS.Trim())
    }
    [IO.File]::WriteAllText(
        $env:MR_ARGFILE,
        ($argumentLines -join [Environment]::NewLine),
        (New-Object Text.UTF8Encoding($false))
    )
    & $java "@$env:MR_ARGFILE"
}
$exitCode = $LASTEXITCODE
if ($null -eq $exitCode) { $exitCode = 1 }
exit $exitCode
"#
}

fn pump_reader<R: Read + Send + 'static>(
    reader: R,
    event_tx: Sender<LogEvent>,
    service_id: u64,
    stream: LogStream,
) {
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut buffer = Vec::new();

        loop {
            buffer.clear();
            match reader.read_until(b'\n', &mut buffer) {
                Ok(0) => break,
                Ok(_) => {
                    while buffer
                        .last()
                        .is_some_and(|byte| *byte == b'\n' || *byte == b'\r')
                    {
                        buffer.pop();
                    }
                    let decoded = decode_output(&buffer);
                    let line = strip_ansi(&decoded);
                    if event_tx
                        .send(LogEvent {
                            service_id,
                            stream,
                            line,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
}

fn decode_output(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => {
            let (decoded, _, _) = encoding_rs::GBK.decode(bytes);
            decoded.into_owned()
        }
    }
}

pub fn strip_ansi(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();

    while let Some(character) = chars.next() {
        if character != '\u{1b}' {
            if character != '\r' {
                output.push(character);
            }
            continue;
        }

        match chars.peek().copied() {
            Some('[') => {
                chars.next();
                for value in chars.by_ref() {
                    if ('@'..='~').contains(&value) {
                        break;
                    }
                }
            }
            Some(']') => {
                chars.next();
                while let Some(value) = chars.next() {
                    if value == '\u{7}' {
                        break;
                    }
                    if value == '\u{1b}' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            Some(_) => {
                chars.next();
            }
            None => {}
        }
    }

    output
}

fn configure_node_environment(command: &mut Command, node_home: &Path) {
    let bin_dir = if node_home.join(node_executable_name()).is_file() {
        node_home.to_path_buf()
    } else {
        node_home.join("bin")
    };
    command.env("NODE_HOME", node_home);
    let mut paths = vec![bin_dir.to_path_buf()];
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    if let Ok(path) = std::env::join_paths(paths) {
        command.env("PATH", path);
    }
}

#[cfg(windows)]
fn node_executable_name() -> &'static str {
    "node.exe"
}

#[cfg(not(windows))]
fn node_executable_name() -> &'static str {
    "node"
}
#[cfg(windows)]
fn build_command_line_process(command_line: &str) -> Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let mut command = Command::new("cmd.exe");
    command
        .args(["/D", "/S", "/C"])
        .raw_arg(command_line)
        .creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(not(windows))]
fn build_command_line_process(command_line: &str) -> Command {
    let mut command = Command::new("sh");
    command.args(["-lc", command_line]);
    command
}

#[cfg(windows)]
fn build_shell_command(script_path: &Path) -> Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let mut command = Command::new("powershell.exe");
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(script_path)
        .creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(not(windows))]
fn build_shell_command(script_path: &Path) -> Command {
    let mut command = Command::new("pwsh");
    command
        .args(["-NoProfile", "-NonInteractive", "-File"])
        .arg(script_path);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_ansi_color_sequences() {
        let input = "\u{1b}[32mBUILD SUCCESS\u{1b}[0m";
        assert_eq!(strip_ansi(input), "BUILD SUCCESS");
    }

    #[test]
    fn strips_osc_title_sequences() {
        let input = "\u{1b}]0;Maven\u{7}hello";
        assert_eq!(strip_ansi(input), "hello");
    }

    #[test]
    fn launch_script_cleans_build_outputs_before_compiling() {
        let script = launch_script();

        assert!(script.contains("dependency:build-classpath"));
        assert!(script.contains("@projectArgs clean compile"));
        assert!(script.contains("$env:MR_MODULE_CLASSES"));
        assert!(script.contains("$env:MR_ARGFILE"));
        assert!(script.contains("& $java \"@$env:MR_ARGFILE\""));
        assert!(script.contains("ConvertTo-ArgumentList"));
        assert!(script.contains("-Dfile.encoding=UTF-8"));
        assert!(script.contains("& $java @vmArgs -jar $env:MR_LAUNCHER_JAR @programArgs"));
        assert!(!script.contains("spring-boot:run"));
    }

    fn run_capture_command_with_node(
        command_line: &str,
        node_home: Option<&Path>,
    ) -> (bool, String) {
        use std::sync::mpsc::{channel, RecvTimeoutError};
        use std::time::Duration;

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let directory = std::env::temp_dir().join(format!(
            "project-runner-command-test-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&directory).expect("create command test directory");

        let (event_tx, event_rx) = channel();
        let mut process = start_command_process(1, &directory, command_line, node_home, event_tx)
            .expect("start command");
        let status = process.child.wait().expect("wait for command");

        let mut output = String::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match event_rx.recv_timeout(Duration::from_millis(100)) {
                Ok(event) => {
                    output.push_str(&event.line);
                    output.push('\n');
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    if !output.is_empty() {
                        break;
                    }
                }
            }
        }

        let _ = fs::remove_dir_all(directory);
        (status.success(), output)
    }

    #[test]
    fn starts_shell_command_with_chaining_and_captures_output() {
        let (success, output) =
            run_capture_command_with_node("echo SHELL_OK && echo CHAIN_OK", None);

        assert!(success, "command failed: {output}");
        assert!(output.contains("SHELL_OK"), "captured output: {output}");
        assert!(output.contains("CHAIN_OK"), "captured output: {output}");
    }

    #[test]
    fn starts_node_command_and_captures_output() {
        if Command::new("node").arg("--version").output().is_err() {
            return;
        }

        let (success, output) =
            run_capture_command_with_node(r#"node -e "console.log('NODE_OK')""#, None);

        assert!(success, "command failed: {output}");
        assert!(output.contains("NODE_OK"), "captured output: {output}");
    }
    #[test]
    fn injects_selected_node_environment() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let node_home = std::env::temp_dir().join(format!(
            "project-runner-node-home-test-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&node_home).expect("create node home");
        #[cfg(windows)]
        let command_line = "echo NODE_HOME=%NODE_HOME%";
        #[cfg(not(windows))]
        let command_line = r#"printf 'NODE_HOME=%s' "$NODE_HOME""#;

        let (success, output) = run_capture_command_with_node(command_line, Some(&node_home));

        assert!(success, "command failed: {output}");
        assert!(
            output.contains(&node_home.to_string_lossy().to_string()),
            "captured output: {output}"
        );
        let _ = fs::remove_dir_all(node_home);
    }
    #[test]
    fn finds_reactor_root_and_includes_module_outputs() {
        let root = std::env::temp_dir().join(format!(
            "project-runner-reactor-test-{}",
            std::process::id()
        ));
        let server = root.join("Server");
        let service = server.join("contract-server");
        let dependency = server.join("contract-module-biz");
        for module in [&server, &service, &dependency] {
            fs::create_dir_all(module).expect("create module");
            fs::write(module.join("pom.xml"), "<project/>").expect("write pom");
        }
        fs::create_dir_all(service.join("target").join("classes")).expect("service classes");
        fs::create_dir_all(dependency.join("target").join("classes")).expect("dependency classes");

        assert_eq!(find_maven_reactor_root(&service, Some(&root)), server);
        let classpath = reactor_classpath(&server, &service);
        assert_eq!(classpath.len(), 2);
        assert!(classpath[0].ends_with("contract-server/target/classes"));
        assert!(classpath[1].ends_with("contract-module-biz/target/classes"));
        let _ = fs::remove_dir_all(root);
    }
}
