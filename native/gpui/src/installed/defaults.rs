//! Ordinary desktop startup. Packaging supplies only names; resolve the user's paths at launch.
use super::{Configuration, Deserialize, BTreeMap, Path, PathBuf, env, fs};
use oneiron_native_dev::native_paths::normalize_cwd;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Defaults {
    agent_env: String,
    config_dir: String,
    tools: BTreeMap<String, String>,
}

pub(super) struct Profile {
    pub path: PathBuf,
    home: PathBuf,
    custom: bool,
}

fn absolute(path: &Path) -> Result<PathBuf, String> {
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    normalize_cwd(&path.to_string_lossy()).map(PathBuf::from).ok_or_else(|| format!("无效的安装配置路径：{}", path.display()))
}

fn sdk_dir(value: &str, home: &Path, config: &str) -> Result<PathBuf, String> {
    if value.is_empty() { return Ok(home.join(config).join("agent")); }
    if value.starts_with("file://") {
        return url::Url::parse(value).ok().and_then(|url| url.to_file_path().ok())
            .ok_or_else(|| "无效的 SDK 文件路径".to_owned());
    }
    if let Ok(rest) = Path::new(value).strip_prefix("~") { return absolute(&home.join(rest)); }
    // The SDK also accepts /c/..., /mnt/c/... and /cygdrive/c/... from Windows shells.
    #[cfg(windows)]
    if let Some(path) = value.strip_prefix('/') && !value.contains('\\') {
        let path = path.strip_prefix("mnt/").or_else(|| path.strip_prefix("cygdrive/")).unwrap_or(path);
        let (drive, tail) = path.split_once('/').unwrap_or((path, ""));
        if drive.len() == 1 && drive.as_bytes()[0].is_ascii_alphabetic() {
            return Ok(format!("{}:\\{}", drive.to_ascii_uppercase(), tail.replace('/', "\\")).into());
        }
    }
    let path = Path::new(value);
    if path.is_absolute() { Ok(path.to_owned()) } else { absolute(path) }
}

impl Profile {
    pub fn resolve() -> Result<Self, String> {
        let home = env::home_dir().ok_or("找不到用户主目录")?;
        let custom = env::var("ONEIRON_USER_DATA_DIR").unwrap_or_default();
        let custom = custom.trim();
        #[cfg(windows)]
        let base = env::var_os("APPDATA").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join("AppData/Roaming"));
        #[cfg(target_os = "macos")]
        let base = home.join("Library/Application Support");
        #[cfg(target_os = "linux")]
        let base = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".config"));
        let path = if custom.is_empty() { base.join("oneiron") } else { absolute(Path::new(custom))? };
        Ok(Self { home, path, custom: !custom.is_empty() })
    }

    pub fn migration_requested(&self) -> bool {
        !self.custom && self.path.join(".migrate-legacy-profile.json").exists()
    }

    pub fn configuration(&self, root: &Path) -> Result<Configuration, String> {
        let manifest = root.join("scripts/desktop.json");
        let bytes = fs::read(&manifest).map_err(|error| format!("{}: {error}", manifest.display()))?;
        let defaults: Defaults = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
        let sdk = sdk_dir(&env::var(defaults.agent_env).unwrap_or_default(), &self.home, &defaults.config_dir)?;
        let mut argv = vec!["--interactive".into()];
        for (flag, path) in [
            ("--read-only-entry", root.join("service/agent-sidecar.mjs")),
            ("--read-only-user-data", self.path.clone()),
            ("--read-only-sdk-agent-dir", sdk),
            ("--read-only-runtime-entry", root.join("service/agent-runtime.mjs")),
            ("--ui-preferences", self.path.join("ui-preferences.local.json")),
        ] {
            argv.extend([flag.into(), path.to_string_lossy().into_owned()]);
        }
        for (flag, key) in [("--node-pty-root", "ONEIRON_NATIVE_NODE_PTY_ROOT"),
            ("--notification-executable", "ONEIRON_NATIVE_NOTIFICATION_EXECUTABLE"),
            ("--external-opener", "ONEIRON_NATIVE_EXTERNAL_OPENER")] {
            if let Ok(path) = env::var(key) { argv.extend([flag.into(), path]); }
        }
        let mut changes = BTreeMap::new();
        let migration = (!self.custom).then(|| if self.path.with_file_name("pion").exists() { "ready" } else { "missing" }.to_owned());
        changes.insert("ONEIRON_NATIVE_PROFILE_MIGRATION".into(), migration);
        let runtime = match env::var_os("ONEIRON_BOT_RUNTIME_ROOT").filter(|p| !p.is_empty()) {
            Some(value) => Some(absolute(Path::new(&value))?),
            None => [root.to_owned(), root.join(".oneiron-worktrees/Oneiron-feature-bot")].into_iter()
                .find(|p| p.join("runtime-assets/stage2/postgres/bin").join(if cfg!(windows) { "initdb.exe" } else { "initdb" }).exists()),
        };
        if let Some(runtime) = runtime { changes.insert("ONEIRON_BOT_RUNTIME_ROOT".into(), Some(runtime.to_string_lossy().into_owned())); }
        apply_tools(&self.path, defaults.tools, &mut changes)?;
        Ok(Configuration { argv, changes, defaults: true })
    }
}

// Keep the original search paths for Settings → External tools → Reset.
fn apply_tools(profile: &Path, names: BTreeMap<String, String>, changes: &mut BTreeMap<String, Option<String>>) -> Result<(), String> {
    let mut dirs: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect();
    #[cfg(target_os = "macos")]
    dirs.extend([PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin")]);
    #[cfg(windows)]
    for (key, subdir) in [("ProgramFiles", "Git/cmd"), ("LOCALAPPDATA", "Programs/Git/cmd")] {
        if let Some(base) = env::var_os(key) { dirs.push(PathBuf::from(base).join(subdir)); }
    }
    let saved = fs::read(profile.join("oneiron-external-tools.json")).ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok()).unwrap_or_default();
    let join = |dirs: &[PathBuf]| env::join_paths(dirs).map(|s| s.to_string_lossy().into_owned()).map_err(|e| e.to_string());
    for (tool, key) in names {
        let Some(file) = saved[&tool].as_str().filter(|s| !s.contains('\0') && Path::new(s).is_absolute()) else { continue; };
        changes.insert(format!("ONEIRON_DEFAULT_{key}"), Some(env::var(&key).unwrap_or_default()));
        changes.insert(key, Some(file.to_owned()));
        if tool == "python" && let Some(parent) = Path::new(file).parent() {
            changes.insert("ONEIRON_DEFAULT_TOOL_PATH".into(), Some(join(&dirs)?));
            dirs.insert(0, parent.to_owned());
        }
    }
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|path| seen.insert(path.clone()));
    changes.insert("PATH".into(), Some(join(&dirs)?));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sdk_root_matches_pi_home_tilde_and_file_urls() {
        let home = env::temp_dir().join("Oneiron 数据");
        assert_eq!(sdk_dir("", &home, ".pi").unwrap(), home.join(".pi/agent"));
        assert_eq!(sdk_dir("~/agents/../Pi", &home, ".pi").unwrap(), home.join("Pi"));
        let url = url::Url::from_file_path(&home).unwrap();
        assert_eq!(sdk_dir(url.as_str(), &home, ".pi").unwrap(), home);
    }
}
