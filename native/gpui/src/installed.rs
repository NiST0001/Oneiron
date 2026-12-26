//! Installed desktop entry. The executable anchors the bundle even when reached via a symlink.
mod defaults;
mod activation;
pub(crate) use activation::Inbox;
use super::{DevArguments, parse_arguments};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Instant,
};

fn bundle_root(executable: &Path) -> Result<PathBuf, String> {
    let base = executable.parent().and_then(Path::parent).ok_or("找不到 Oneiron 安装目录")?;
    // Contents/MacOS/Oneiron and Contents/Resources/oneiron live side by side.
    Ok(if cfg!(target_os = "macos") { base.join("Resources/oneiron") } else { base.to_owned() })
}

#[derive(Deserialize)]
struct Configuration {
    argv: Vec<String>,
    changes: BTreeMap<String, Option<String>>,
    defaults: bool,
}

fn settings(root: &Path, node: &Path, args: &[String]) -> Result<Configuration, String> {
    // Resolve relative profile overrides in the invoker's directory, as in development.
    let result = oneiron_native_dev::background_command(node)
        .arg(root.join("scripts/desktop-config.mjs")).args(args).output()
        .map_err(|error| format!("启动随附的 Node 失败 ({}): {error}", node.display()))?;
    let detail = String::from_utf8_lossy(&result.stderr);
    if !result.status.success() {
        return Err(format!("读取启动配置失败 ({}): {}", result.status, detail.trim()));
    }
    if !detail.is_empty() { eprint!("{detail}"); }
    serde_json::from_slice(&result.stdout).map_err(|error| format!("解析启动配置失败: {error}"))
}

/// Called on the initial thread, before starting GPUI, the sidecars or any worker threads.
pub fn arguments(args: &[String], started: Instant) -> Result<Option<DevArguments>, String> {
    if args.iter().any(|arg| matches!(arg.as_str(), "--node" | "--sidecar")) {
        return parse_arguments(args.iter().cloned()).map(Some);
    }
    let root = bundle_root(&env::current_exe().map_err(|error| error.to_string())?)?;
    if matches!(args, [arg] if matches!(arg.as_str(), "--version" | "-v")) {
        #[derive(Deserialize)]
        struct Manifest { version: String }
        let bytes = fs::read(root.join("package.json")).map_err(|error| error.to_string())?;
        let app: Manifest = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
        println!("Oneiron {}", app.version);
        return Ok(None);
    }
    let node = root.join(if cfg!(windows) { "node/node.exe" } else { "node/bin/node" });
    #[cfg(target_os = "linux")]
    if args == ["--install-desktop"] {
        let status = oneiron_native_dev::background_command(&node)
            .arg(root.join("scripts/linux-desktop.mjs")).status().map_err(|error| error.to_string())?;
        if !status.success() { return Err(format!("添加应用菜单失败: {status}")); }
        return Ok(None);
    }
    let diagnostic = root.join("service/diagnostic-sidecar.mjs");
    let mut inbox = None;
    let config = if args.is_empty() {
        let profile = defaults::Profile::resolve()?;
        match activation::register(&profile.path) {
            Ok(Some(receiver)) => inbox = Some(receiver),
            Ok(None) => return Ok(None),
            Err(error) => eprintln!("[oneiron-native] desktop activation: {error}"),
        }
        if profile.migration_requested() {
            // The existing explicit migration owns its copy, rename and rollback.
            settings(&root, &node, args)?
        } else {
            start_log(&profile.path, started);
            stage("reading desktop settings");
            profile.configuration(&root)?
        }
    } else if args == ["--probe-only"] {
        Configuration { argv: args.to_vec(), changes: BTreeMap::new(), defaults: false }
    } else {
        settings(&root, &node, args)?
    };
    let program = ["--node".into(), node.to_string_lossy().into_owned(),
        "--sidecar".into(), diagnostic.to_string_lossy().into_owned()];
    let mut launch = parse_arguments(program.into_iter().chain(config.argv))?;
    launch.inbox = inbox;
    env::set_current_dir(&root).map_err(|error| error.to_string())?;
    for (key, value) in config.changes {
        // SAFETY: startup is still single-threaded; the settings subprocess has exited.
        unsafe {
            match value {
                Some(value) => env::set_var(key, value),
                None => env::remove_var(key),
            }
        }
    }
    if config.defaults && let Some(paths) = &launch.read_only_paths {
        if LOG.get().is_none() { start_log(&paths.user_data, started); }
        stage("configuration ready");
    }
    Ok(Some(launch))
}

// Only ordinary installed launches write a log. The last stage is useful even on a driver stall.
struct Log { file: fs::File, path: PathBuf, start: Instant }
static LOG: OnceLock<Log> = OnceLock::new();

fn start_log(profile: &Path, start: Instant) {
    let path = profile.join("startup.log");
    match fs::create_dir_all(profile).and_then(|_| fs::File::create(&path)) {
        Ok(file) => {
            let _ = LOG.set(Log { file, path, start });
        }
        Err(error) => eprintln!("[oneiron-native] startup.log: {error}"),
    }
}

pub fn stage(message: &str) {
    if let Some(log) = LOG.get() {
        let _ = writeln!(&log.file, "{} ms  {message}", log.start.elapsed().as_millis());
    }
}

#[cfg(windows)]
pub fn attach_console() {
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
    };
    // Leave inherited pipes (including redirected version/probe output) intact.
    unsafe {
        if GetStdHandle(STD_OUTPUT_HANDLE).is_null() && GetStdHandle(STD_ERROR_HANDLE).is_null() {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

pub fn report_error(args: &[String], error: &str) {
    let message = format!("Oneiron: {error}");
    eprintln!("{message}");
    stage(&message);
    // Scripted probes and internal callers report through their original stderr and exit code.
    if LOG.get().is_none() && !args.is_empty() { return; }
    let message = match LOG.get() {
        Some(log) => format!("{}\n\n启动日志：{}", message.lines().next().unwrap_or("Oneiron"), log.path.display()),
        None => message,
    };
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        let body: Vec<_> = message.encode_utf16().chain([0]).collect();
        unsafe { MessageBoxW(std::ptr::null_mut(), body.as_ptr(), windows_sys::w!("Oneiron"), MB_OK | MB_ICONERROR); }
    }
    #[cfg(target_os = "macos")]
    gpui_macos::show_application_error(&message);
    #[cfg(target_os = "linux")]
    if !std::io::IsTerminal::is_terminal(&std::io::stderr()) {
        let _ = std::process::Command::new("notify-send").args(["Oneiron", &message]).status();
    }
}
