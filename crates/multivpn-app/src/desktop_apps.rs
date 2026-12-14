use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone)]
pub struct InstalledApp {
    pub name: String,
    pub binary_name: String,
    pub exec: String,
    pub is_running: bool,
}

/// Scans standard XDG `.desktop` directories and `/proc` to return a clean, searchable list
/// of installed desktop applications for 1-click Split Tunneling.
pub fn scan_installed_apps() -> Vec<InstalledApp> {
    let running = scan_running_binaries();

    let mut dirs = vec![PathBuf::from("/usr/share/applications")];
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/applications"));
    }

    let mut by_bin: BTreeMap<String, InstalledApp> = BTreeMap::new();

    for dir in dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("desktop") {
                continue;
            }
            if let Some(app) = parse_desktop_file(&path, &running) {
                let key = app.binary_name.to_ascii_lowercase();
                by_bin.entry(key).or_insert(app);
            }
        }
    }

    let mut apps: Vec<InstalledApp> = by_bin.into_values().collect();
    // Put currently running apps first, then alphabetical by display name
    apps.sort_by(|a, b| {
        b.is_running
            .cmp(&a.is_running)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    apps
}

fn scan_running_binaries() -> HashSet<String> {
    let mut set = HashSet::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return set;
    };
    for entry in entries.flatten() {
        let fname = entry.file_name();
        if !fname.to_string_lossy().chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let p = entry.path();
        if let Ok(comm) = fs::read_to_string(p.join("comm")) {
            let c = comm.trim().to_ascii_lowercase();
            if !c.is_empty() {
                set.insert(c);
            }
        }
        if let Ok(exe) = fs::read_link(p.join("exe")) {
            if let Some(name) = exe.file_name() {
                set.insert(name.to_string_lossy().to_ascii_lowercase());
            }
        }
    }
    set
}

fn parse_desktop_file(path: &Path, running: &HashSet<String>) -> Option<InstalledApp> {
    let content = fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut name: Option<String> = None;
    let mut exec_raw: Option<String> = None;
    let mut no_display = false;
    let mut hidden = false;
    let mut app_type = String::new();

    for line in content.lines() {
        let l = line.trim();
        if l.starts_with('[') && l.ends_with(']') {
            in_entry = l == "[Desktop Entry]";
            continue;
        }
        if !in_entry || l.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            match k.trim() {
                "Type" => app_type = v.trim().to_string(),
                "Name" if name.is_none() => name = Some(v.trim().to_string()),
                "Exec" if exec_raw.is_none() => exec_raw = Some(v.trim().to_string()),
                "NoDisplay" => no_display = v.trim().eq_ignore_ascii_case("true"),
                "Hidden" => hidden = v.trim().eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
    }

    if app_type != "Application" || no_display || hidden {
        return None;
    }

    let name = name?;
    let exec_raw = exec_raw?;
    let cleaned_exec = strip_field_codes(&exec_raw);
    let binary_name = extract_binary_name(&cleaned_exec)?;

    // Filter out shell wrappers or self
    if matches!(
        binary_name.to_ascii_lowercase().as_str(),
        "sh" | "bash" | "zsh" | "fish" | "env" | "xdg-open" | "multivpn"
    ) {
        return None;
    }

    let lower = binary_name.to_ascii_lowercase();
    let is_running = running.contains(&lower)
        || running
            .iter()
            .any(|r| r.starts_with(&lower) || lower.starts_with(r.as_str()));

    Some(InstalledApp {
        name,
        binary_name,
        exec: cleaned_exec,
        is_running,
    })
}

fn strip_field_codes(exec: &str) -> String {
    let mut parts = Vec::new();
    for tok in exec.split_whitespace() {
        if tok.starts_with('%') && tok.len() == 2 {
            continue;
        }
        parts.push(tok);
    }
    parts.join(" ")
}

fn extract_binary_name(exec: &str) -> Option<String> {
    let mut iter = exec.split_whitespace();
    let mut first = iter.next()?.trim_matches('"').trim_matches('\'');
    // Skip `env KEY=VAL` prefix commonly used in Flatpak/Electron desktop files
    if first == "env" || first.ends_with("/env") {
        for tok in iter {
            let t = tok.trim_matches('"').trim_matches('\'');
            if !t.contains('=') {
                first = t;
                break;
            }
        }
    }
    let basename = Path::new(first)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(first);
    if basename.is_empty() {
        None
    } else {
        Some(basename.to_string())
    }
}

/// Spawns a desktop application detached in the current user session and returns its PID
/// so the privileged daemon can immediately place it into the split-tunnel bypass cgroup.
pub fn spawn_user_app(exec: &str) -> anyhow::Result<u32> {
    let mut parts = exec.split_whitespace();
    let prog = parts
        .next()
        .ok_or_else(|| anyhow::anyhow!("Empty launch command"))?
        .trim_matches('"')
        .trim_matches('\'');
    let args: Vec<&str> = parts.map(|p| p.trim_matches('"').trim_matches('\'')).collect();

    let child = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(child.id())
}
