# ProjectRunner

一个面向 Windows 的精简桌面服务启动器，使用 Rust + eframe/egui 编写。

支持三种服务启动模式：

- **Maven**：与 IDEA 的 Java Application 配置一致，编译 Maven 模块、解析运行时依赖 classpath，然后执行 `java -cp ... 主类`。
- **Shell**：将完整命令交给 Windows `cmd.exe` 执行；Node.js 项目通过 Shell 模式运行 `npm run dev`、`node server.js` 等命令。
- Node.js 运行时仍可在全局设置和项目运行环境中单独配置。

自动目录索引**仅针对 Maven 项目**；Shell 服务需要在服务编辑器中手动添加。

## 功能

- 项目列表页，保存并快速切换多个项目
- 项目支持中文显示名称，例如“合同管理”，不会修改实际目录名
- 每个项目独立缓存服务、启动模式、命令、主类、JVM 参数和程序参数
- 打开或切换项目只读取缓存，不重复扫描项目目录
- 添加 Maven 项目或手动刷新时，递归扫描所有 `pom.xml` 子模块并批量导入
- 自动识别 `@SpringBootApplication` 或带 `main` 方法的 Java 主类
- Maven 启动使用 reactor `-pl <module> -am clean compile`，每次启动前清理旧 class 和资源，支持多模块项目
- Shell 服务支持任意工作目录和自定义启动命令，可用于启动普通命令或 Node.js 项目
- 全局设置页可管理多个 JDK、Node.js 与 Maven，并为每个项目单独覆盖；添加时会自动识别版本并生成规范名称
- 一键启动 / 停止，并结束完整子进程树
- 独立终端风格日志面板：级别识别与过滤、搜索、智能自动滚动、新日志提示、复制全部、导出 TXT、清空确认和全屏查看
- 配置自动保存
- 内存优化：中文字体使用内存映射，日志缓冲上限为 8000 行，并复用过滤缓存以减少持续输出时的堆分配
- 固定使用白色主题
- 固定左侧导航与底部状态栏
- 项目和服务卡片支持右键菜单
- 快捷键：`F5` 启动，`F6` 停止
- 全局设置页提供“始终置顶”开关
- 关闭 GUI 时自动结束所有由 Runner 启动的进程树

## 启动模式

### Maven

Maven 服务不依赖 `spring-boot:run`、`exec-maven-plugin` 或 pom.xml 中的任何 run 配置。启动流程如下：

```text
mvn -q -DskipTests -pl <服务模块> -am clean compile
mvn -q dependency:build-classpath -Dmdep.outputFile=... -Dmdep.includeScope=runtime
java @java-args
```

`@java-args` 包含 JVM 参数、完整 classpath、主类和程序参数，避免 Windows 命令行长度限制。JDK 8 不支持这种参数文件语法，因此启动器会自动生成一个临时启动 JAR，把完整 classpath 写入 manifest 后通过 `java -jar` 启动，仍然兼容 JDK 8。 启动器还会在用户未显式指定时自动补充 `-Dfile.encoding=UTF-8`，避免 Windows 下 Nacos 中文 YAML 配置因 GBK 默认编码被转换成非法 UTF-8。

如果项目包含 `mvnw.cmd`，会优先使用 Maven Wrapper。多模块项目会自动定位 reactor 根目录，并在启动前执行 `clean compile`，删除已从源码移除的旧 class 和资源，避免 Flyway 误执行残留迁移脚本；最新 `target/classes` 会放在 classpath 最前面，避免加载本地 Maven 仓库中的旧模块 jar。

### Shell / Node.js

在服务编辑器中选择 `Shell`，填写工作目录和命令，例如：

```text
npm run dev
```

或：

```text
node server.js
```

命令输出会进入右侧运行日志。Shell 服务会使用项目选择的 Node.js 运行时；项目未选择时使用全局默认，未配置全局默认时使用系统 `NODE_HOME / PATH`。自动 Maven 扫描不会创建、修改或覆盖 Shell 服务。

### Shell

在服务编辑器中选择 `Shell`，填写完整命令，例如：

```text
npm install && npm run dev
```

命令通过 `cmd.exe /D /S /C` 执行。自动 Maven 扫描不会创建、修改或覆盖 Shell 服务。

## 使用

1. 双击 `dist\ProjectRunner.exe`，默认进入项目列表页。
2. 点击“添加项目”，选择 Maven 根目录。程序会递归扫描并导入 Maven 服务。
3. 点击项目卡片切换项目；切换后左侧只显示当前项目下的服务。
4. 点击“添加服务”可手动创建 Maven 或 Shell 服务。
5. Maven 主类通常会自动识别；识别不到时可以手动填写，例如：

```text
com.example.order.OrderApplication
```

6. 按需填写 JVM 参数和程序参数，例如：

```text
-Xmx512m -Dspring.profiles.active=dev
--server.port=8080
```

7. 在“设置”中登记 JDK、Node.js 和 Maven；项目卡片的“更多 → 项目运行环境”可分别覆盖三种运行时。
8. 点击“启动服务”。Maven 启动日志会显示实际使用的 JDK、Maven、构建根目录和 classpath 信息。

## 界面与交互

- 全局固定使用白色主题，不提供深色模式。
- 左侧导航固定提供项目、服务与设置入口。
- 左侧服务卡片显示启动模式、运行状态和项目目录。
- 底部状态栏右侧显示项目数、当前项目服务数，或设置页的 JDK/Maven/Node.js 配置数量。
- 项目卡片：单击打开，右键可重命名、项目运行环境、复制路径或删除项目。
- 服务卡片：单击选中，右键可启动/停止、编辑、清空日志、复制路径或删除。
- 服务详情页右上角仅保留启动/停止按钮；编辑、清空日志、复制路径和删除服务可通过服务卡片右键菜单操作。

Maven 扫描会跳过 `target`、`.git`、`node_modules`、`META-INF/maven` 等目录。已导入的 Maven 模块不会重复添加，且不会与同目录下的 Shell 服务互相覆盖。

## 配置位置

配置保存在 Runner 项目根目录：

```text
C:\Users\jintaox\desktop\runner\services.json
```

release 版程序位于 `dist` 时，配置会自动放在 `dist` 的上一级项目根目录；独立解压运行时则放在 exe 同级目录。

如需强制指定配置目录，可以设置环境变量 `PROJECT_RUNNER_HOME`；旧变量 `MAVEN_RUNNER_HOME` 仍然兼容。删除 `services.json` 即可恢复空配置。

## 环境要求

运行已构建的 `dist\ProjectRunner.exe` 只需要 Windows 10/11：

- Maven 服务：Java，以及 Maven 或项目自带的 `mvnw.cmd`
- Shell / Node.js 项目：Windows `cmd.exe`，使用 npm 时需要 Node.js
- Shell 服务：Windows `cmd.exe`

不需要安装 Rust。

本机已验证：

- Java 21
- Maven 3.9.16
- Node.js 22.20.0 / npm 10.9.3
- Rust 1.100.0

## 从源码构建

构建需要 Rust stable，以及可用的 Windows 链接器。本机使用 Rust GNU 目标，并安装了 MinGW-w64 的 `dlltool`、`as` 等 binutils；也可以在安装 Visual Studio Build Tools 后使用 MSVC 目标。

```powershell
.\build.ps1
```

构建完成后可执行文件位于：

```text
dist\ProjectRunner.exe
```

## 主要依赖

- `eframe` / `egui` 0.29：桌面窗口和即时模式 UI。
- `rfd`：Windows 原生目录选择对话框。
- `serde` / `serde_json`：项目、服务与全局设置的配置持久化。
- `chrono`：日志时间戳。
- `memmap2`：内存映射系统中文字体，避免将完整字体复制进私有堆。
- `encoding_rs`：兼容 Maven、Java 和 Node.js 输出的 UTF-8 / GBK 文本。

## 进程管理

停止服务时会在 Windows 上执行 `taskkill /PID <pid> /T /F`，因此 Maven、Java、Node.js 以及服务启动的子进程都会被结束。关闭 GUI 时也会执行同样的清理流程。