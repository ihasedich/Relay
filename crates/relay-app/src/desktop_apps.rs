use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug, Clone)]
pub struct InstalledApp {
    pub name: String,
    pub binary_name: String,
    pub exec: String,
    pub is_running: bool,
}

/// Scans installed desktop applications and currently running processes across
/// Linux (XDG `.desktop` + `/proc`), macOS (`/Applications` + `ps`), and
/// Windows (`Program Files` + `tasklist`) for 1-click Split Tunneling.
pub fn scan_installed_apps() -> Vec<InstalledApp> {
    #[cfg(target_os = "linux")]
    let mut apps = scan_linux_apps();

    #[cfg(target_os = "macos")]
    let mut apps = scan_macos_apps();

    #[cfg(target_os = "windows")]
    let mut apps = scan_windows_apps();

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    let mut apps: Vec<InstalledApp> = Vec::new();

    // Put currently running apps first, then alphabetical by display name
    apps.sort_by(|a, b| {
        b.is_running
            .cmp(&a.is_running)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    apps
}

/// Splits an `Exec=` or shell command line into tokens while honoring single/double
/// quotes and backslash escapes inside double quotes.
fn split_exec_tokens(exec: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut had_token = false;

    for ch in exec.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            had_token = true;
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
            had_token = true;
            continue;
        }
        if in_double {
            match ch {
                '\\' => escaped = true,
                '"' => in_double = false,
                _ => current.push(ch),
            }
            had_token = true;
            continue;
        }
        match ch {
            '\\' => {
                escaped = true;
                had_token = true;
            }
            '\'' => {
                in_single = true;
                had_token = true;
            }
            '"' => {
                in_double = true;
                had_token = true;
            }
            c if c.is_whitespace() => {
                if had_token {
                    tokens.push(std::mem::take(&mut current));
                    had_token = false;
                }
            }
            _ => {
                current.push(ch);
                had_token = true;
            }
        }
    }
    if had_token {
        tokens.push(current);
    }
    tokens
}

#[cfg(target_os = "linux")]
#[derive(Debug, Clone)]
struct DesktopCandidate {
    app: InstalledApp,
    extra_args: usize,
    stem_matches: bool,
    has_paren_suffix: bool,
    dir_priority: usize,
    file_name: String,
}

#[cfg(target_os = "linux")]
fn is_better_candidate(new: &DesktopCandidate, existing: &DesktopCandidate) -> bool {
    fn rank(c: &DesktopCandidate) -> (bool, bool, bool, usize, usize, usize, &str) {
        (
            c.extra_args > 0,
            c.has_paren_suffix,
            !c.stem_matches,
            c.extra_args,
            c.app.name.len(),
            c.dir_priority,
            c.file_name.as_str(),
        )
    }
    rank(new) < rank(existing)
}

#[cfg(target_os = "linux")]
fn linux_desktop_dirs() -> Vec<std::path::PathBuf> {
    use std::path::PathBuf;

    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !dirs.iter().any(|existing| existing == &p) {
            dirs.push(p);
        }
    };

    // XDG priority order: user-local first, then XDG_DATA_DIRS, then standard system fallbacks.
    if let Ok(xdg_home) = std::env::var("XDG_DATA_HOME") {
        let trimmed = xdg_home.trim();
        if !trimmed.is_empty() {
            push_unique(PathBuf::from(trimmed).join("applications"));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        push_unique(PathBuf::from(&home).join(".local/share/applications"));
        push_unique(PathBuf::from(home).join(".local/share/flatpak/exports/share/applications"));
    }
    if let Ok(xdg_dirs) = std::env::var("XDG_DATA_DIRS") {
        for raw in xdg_dirs.split(':') {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                push_unique(PathBuf::from(trimmed).join("applications"));
            }
        }
    }
    for fallback in [
        "/usr/local/share/applications",
        "/usr/share/applications",
        "/var/lib/flatpak/exports/share/applications",
        "/var/lib/snapd/desktop/applications",
    ] {
        push_unique(PathBuf::from(fallback));
    }
    dirs
}

#[cfg(target_os = "linux")]
fn scan_linux_apps() -> Vec<InstalledApp> {
    let running = scan_linux_running_binaries();
    let dirs = linux_desktop_dirs();
    scan_linux_apps_in_dirs(&dirs, &running)
}

#[cfg(target_os = "linux")]
fn scan_linux_apps_in_dirs(
    dirs: &[std::path::PathBuf],
    running: &HashSet<String>,
) -> Vec<InstalledApp> {
    use std::fs;

    let mut seen_desktop_files: HashSet<String> = HashSet::new();
    let mut by_bin: BTreeMap<String, DesktopCandidate> = BTreeMap::new();

    for (dir_priority, dir) in dirs.iter().enumerate() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        let mut paths: Vec<std::path::PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("desktop"))
            .collect();
        paths.sort();

        for path in paths {
            let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            // Per XDG Desktop Entry spec, higher-priority directories shadow identically
            // named `.desktop` files in lower-priority directories (including `Hidden=true`).
            if !seen_desktop_files.insert(file_name.to_ascii_lowercase()) {
                continue;
            }
            if let Some(candidate) = parse_desktop_file(&path, running, dir_priority) {
                let key = candidate.app.binary_name.to_ascii_lowercase();
                match by_bin.get(&key) {
                    Some(existing) if !is_better_candidate(&candidate, existing) => {}
                    _ => {
                        by_bin.insert(key, candidate);
                    }
                }
            }
        }
    }
    by_bin.into_values().map(|c| c.app).collect()
}

#[cfg(target_os = "linux")]
fn scan_linux_running_binaries() -> HashSet<String> {
    use std::fs;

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

#[cfg(target_os = "linux")]
fn parse_desktop_file(
    path: &Path,
    running: &HashSet<String>,
    dir_priority: usize,
) -> Option<DesktopCandidate> {
    let content = std::fs::read_to_string(path).ok()?;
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
    let cleaned_tokens = strip_field_code_tokens(&split_exec_tokens(&exec_raw));
    if cleaned_tokens.is_empty() {
        return None;
    }
    let cleaned_exec = join_exec_tokens(&cleaned_tokens);
    let exec_info = extract_exec_info(&cleaned_tokens)?;

    if matches!(
        exec_info.binary_name.to_ascii_lowercase().as_str(),
        "sh" | "bash" | "dash" | "zsh" | "fish" | "env" | "xdg-open" | "relay" | "multivpn"
    ) {
        return None;
    }

    let lower = exec_info.binary_name.to_ascii_lowercase();
    let is_running = running.contains(&lower)
        || running.iter().any(|r| {
            (lower.len() >= 4 && r.starts_with(&lower))
                || (r.len() >= 15 && lower.starts_with(r.as_str()))
        });

    let file_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let stem_matches = !file_stem.is_empty()
        && (file_stem == lower
            || file_stem == exec_info.raw_basename.to_ascii_lowercase()
            || file_stem.ends_with(&format!(".{lower}"))
            || file_stem.ends_with(&format!(".{}", exec_info.raw_basename.to_ascii_lowercase())));
    let has_paren_suffix = name.contains('(') && name.contains(')');
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    Some(DesktopCandidate {
        app: InstalledApp {
            name,
            binary_name: exec_info.binary_name,
            exec: cleaned_exec,
            is_running,
        },
        extra_args: exec_info.extra_args,
        stem_matches,
        has_paren_suffix,
        dir_priority,
        file_name,
    })
}

#[cfg(target_os = "linux")]
fn strip_field_code_tokens(tokens: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut stripped_any = false;
    for tok in tokens {
        if tok.starts_with('%') && tok.len() == 2 {
            stripped_any = true;
            continue;
        }
        out.push(tok.clone());
    }
    // Clean up empty Flatpak file-forwarding wrappers left behind after stripping `%u`/`%f`
    if stripped_any {
        out.retain(|t| t != "@@" && t != "@@u");
    }
    out
}

#[cfg(target_os = "linux")]
fn join_exec_tokens(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|tok| {
            if tok.is_empty()
                || tok
                    .chars()
                    .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\'))
            {
                format!("\"{}\"", tok.replace('\\', "\\\\").replace('"', "\\\""))
            } else {
                tok.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(target_os = "linux")]
struct ExecInfo {
    binary_name: String,
    raw_basename: String,
    extra_args: usize,
}

#[cfg(target_os = "linux")]
fn is_generic_runtime(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "sh" | "bash"
            | "dash"
            | "ash"
            | "zsh"
            | "fish"
            | "ksh"
            | "env"
            | "python"
            | "python2"
            | "python3"
            | "node"
            | "nodejs"
            | "java"
            | "javaw"
            | "dotnet"
            | "mono"
            | "electron"
            | "flatpak"
            | "snap"
            | "xdg-open"
            | "wine"
            | "wine64"
            | "proton"
            | "busybox"
            | "coreutils"
            | "gamemoderun"
            | "mangohud"
            | "prime-run"
            | "optirun"
            | "primusrun"
            | "sudo"
            | "pkexec"
            | "doas"
            | "cat"
            | "true"
            | "false"
            | "exec"
            | "eval"
            | "command"
            | "nohup"
            | "setsid"
            | "dbus-launch"
            | "dbus-run-session"
    )
}

#[cfg(target_os = "linux")]
fn extract_exec_info(tokens: &[String]) -> Option<ExecInfo> {
    let mut idx = 0;
    while idx < tokens.len() {
        let base = Path::new(&tokens[idx])
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&tokens[idx]);
        if base == "env" {
            idx += 1;
            while idx < tokens.len() {
                let t = &tokens[idx];
                if t == "-u" || t == "--unset" || t == "-C" || t == "--chdir" {
                    idx += 2;
                } else if t.starts_with('-') || t.contains('=') {
                    idx += 1;
                } else {
                    break;
                }
            }
            continue;
        }
        if matches!(base, "gamemoderun" | "mangohud" | "prime-run") {
            idx += 1;
            continue;
        }
        break;
    }

    let program = tokens.get(idx)?;
    let rest = &tokens[idx + 1..];
    let raw_basename = Path::new(program)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(program)
        .to_string();
    if raw_basename.is_empty() {
        return None;
    }

    // Handle `flatpak run --command=<bin> <app-id>` so Flatpak apps don't all collide under "flatpak"
    if raw_basename.eq_ignore_ascii_case("flatpak")
        && rest.first().map(|s| s.as_str()) == Some("run")
    {
        return extract_flatpak_exec_info(&rest[1..]);
    }

    let binary_name = resolve_linux_binary(program, &raw_basename);
    Some(ExecInfo {
        binary_name,
        raw_basename,
        extra_args: rest.len(),
    })
}

#[cfg(target_os = "linux")]
fn extract_flatpak_exec_info(run_args: &[String]) -> Option<ExecInfo> {
    let mut command_bin: Option<String> = None;
    let mut app_id: Option<String> = None;
    let mut extra_args = 0usize;
    let mut i = 0;

    while i < run_args.len() {
        let arg = &run_args[i];
        if app_id.is_some() {
            extra_args += 1;
            i += 1;
            continue;
        }
        if let Some(cmd) = arg.strip_prefix("--command=") {
            if let Some(base) = Path::new(cmd).file_name().and_then(|s| s.to_str()) {
                if !base.is_empty() && !is_generic_runtime(base) {
                    command_bin = Some(base.to_string());
                }
            }
            i += 1;
        } else if arg == "--command" {
            if let Some(cmd) = run_args.get(i + 1) {
                if let Some(base) = Path::new(cmd).file_name().and_then(|s| s.to_str()) {
                    if !base.is_empty() && !is_generic_runtime(base) {
                        command_bin = Some(base.to_string());
                    }
                }
            }
            i += 2;
        } else if arg.starts_with('-') {
            i += 1;
        } else {
            app_id = Some(arg.clone());
            i += 1;
        }
    }

    let app_short = app_id
        .as_deref()
        .and_then(|id| id.rsplit('.').next())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let binary_name = command_bin.or(app_short)?;
    let raw_basename = app_id.unwrap_or_else(|| binary_name.clone());
    Some(ExecInfo {
        binary_name,
        raw_basename,
        extra_args,
    })
}

#[cfg(target_os = "linux")]
fn find_executable_on_path(program: &str) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;

    if program.contains('/') {
        let p = PathBuf::from(program);
        return p.is_file().then_some(p);
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(program);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Resolves a Linux desktop executable to the real runtime process basename:
/// - If it is a POSIX shell wrapper script (e.g. `sunbird` -> `exec "$discord"`),
///   extracts the final `exec` target binary (`discord-phoenix`).
/// - If it is a symlink to a native ELF executable (e.g. `zen-browser` -> `zen`),
///   uses the canonical ELF basename (matching `/proc/<pid>/exe`).
/// - Leaves interpreters/generic runtimes (`python3`, `dotnet`, `java`, `electron`, etc.)
///   untouched so unrelated apps never collide.
#[cfg(target_os = "linux")]
fn resolve_linux_binary(program: &str, raw_basename: &str) -> String {
    use std::io::Read;

    let Some(resolved_path) = find_executable_on_path(program) else {
        return raw_basename.to_string();
    };
    let canonical = std::fs::canonicalize(&resolved_path).unwrap_or(resolved_path);
    let Ok(mut file) = std::fs::File::open(&canonical) else {
        return raw_basename.to_string();
    };

    let mut header = [0u8; 128];
    let n = file.read(&mut header).unwrap_or(0);
    if n < 2 {
        return raw_basename.to_string();
    }

    // Native ELF binary: follow symlinks (e.g. `zen-browser` -> `zen`, `termius` -> `termius-app`)
    if n >= 4 && &header[..4] == b"\x7fELF" {
        if let Some(canon_name) = canonical.file_name().and_then(|s| s.to_str()) {
            if !canon_name.is_empty() && !is_generic_runtime(canon_name) {
                return canon_name.to_string();
            }
        }
        return raw_basename.to_string();
    }

    // POSIX shell wrapper script: inspect final `exec` target
    if &header[..2] == b"#!" {
        let first_line = String::from_utf8_lossy(&header[..n]);
        let shebang = first_line.lines().next().unwrap_or("");
        if is_posix_shell_shebang(shebang) {
            if let Ok(mut f) = std::fs::File::open(&canonical) {
                let mut buf = Vec::new();
                let _ = f.by_ref().take(65_536).read_to_end(&mut buf);
                let script = String::from_utf8_lossy(&buf);
                if let Some(target) = extract_shell_wrapper_exec_binary(&script, raw_basename) {
                    return target;
                }
            }
        }
    }

    raw_basename.to_string()
}

#[cfg(target_os = "linux")]
fn is_posix_shell_shebang(shebang: &str) -> bool {
    let body = shebang.trim_start_matches("#!").trim();
    let mut parts = body.split_whitespace();
    let Some(first) = parts.next() else {
        return false;
    };
    let interp = Path::new(first)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(first);
    let shell = if interp == "env" {
        parts
            .find(|p| !p.starts_with('-'))
            .and_then(|p| Path::new(p).file_name().and_then(|s| s.to_str()))
            .unwrap_or("")
    } else {
        interp
    };
    matches!(shell, "sh" | "bash" | "dash" | "ash" | "zsh" | "ksh")
}

#[cfg(target_os = "linux")]
fn extract_shell_wrapper_exec_binary(script: &str, wrapper_basename: &str) -> Option<String> {
    use std::collections::HashMap;

    // Pass 1: collect simple static variable assignments (e.g. `discord='/path/to/discord-phoenix'`).
    let mut vars: HashMap<String, String> = HashMap::new();
    for raw_line in script.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let assign = line
            .strip_prefix("export ")
            .or_else(|| line.strip_prefix("readonly "))
            .unwrap_or(line)
            .trim();
        let Some((lhs, rhs)) = assign.split_once('=') else {
            continue;
        };
        if lhs.is_empty()
            || !lhs
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
            || lhs.chars().next().is_some_and(|c| c.is_ascii_digit())
        {
            continue;
        }
        let rhs_trim = rhs.trim();
        if rhs_trim.contains("$(") || rhs_trim.contains('`') || rhs_trim.contains(';') {
            continue;
        }
        let val = if let Some(inner) = rhs_trim.strip_prefix('\'').and_then(|s| s.strip_suffix('\''))
        {
            inner.to_string()
        } else if let Some(inner) = rhs_trim.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            expand_simple_vars(inner, &vars)
        } else if !rhs_trim.chars().any(|c| c.is_whitespace()) {
            expand_simple_vars(rhs_trim, &vars)
        } else {
            continue;
        };
        if !val.is_empty() {
            vars.insert(lhs.to_string(), val);
        }
    }

    // Pass 2: inspect `exec ...` lines from bottom to top (final exec is the launched app).
    let wrapper_lower = wrapper_basename.to_ascii_lowercase();
    for raw_line in script.lines().rev() {
        let line = raw_line.trim();
        let Some(after_exec) = line.strip_prefix("exec").filter(|rest| {
            rest.chars()
                .next()
                .is_some_and(|c| c.is_whitespace())
        }) else {
            continue;
        };
        let tokens = split_exec_tokens(after_exec.trim());
        let mut i = 0;
        // Skip exec flags (`-a name`, `-c`, `-l`, `--`)
        while i < tokens.len() {
            match tokens[i].as_str() {
                "-a" => i += 2,
                "-c" | "-l" => i += 1,
                "--" => {
                    i += 1;
                    break;
                }
                _ => break,
            }
        }
        // Skip FD redirections like `exec 2> ...` or `exec >/dev/null`
        let Some(first_tok) = tokens.get(i) else {
            continue;
        };
        if first_tok.contains('>') || first_tok.contains('<') {
            continue;
        }

        // Skip `env` and its flags/KEY=VAL arguments
        while i < tokens.len() {
            let base = Path::new(&tokens[i])
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&tokens[i]);
            if base == "env" {
                i += 1;
                while i < tokens.len() {
                    let t = &tokens[i];
                    if t == "-u" || t == "--unset" || t == "-C" || t == "--chdir" {
                        i += 2;
                    } else if t.starts_with('-') || t.contains('=') {
                        i += 1;
                    } else {
                        break;
                    }
                }
                continue;
            }
            if matches!(base, "gamemoderun" | "mangohud" | "prime-run") {
                i += 1;
                continue;
            }
            break;
        }

        let Some(cmd_tok) = tokens.get(i) else {
            continue;
        };
        let expanded = expand_simple_vars(cmd_tok, &vars);
        let Some(basename) = Path::new(&expanded)
            .file_name()
            .and_then(|s| s.to_str())
        else {
            continue;
        };
        if !is_valid_resolved_binary_name(basename) {
            continue;
        }
        if is_generic_runtime(basename) {
            // Wrapper explicitly delegates to a generic runtime (e.g. `exec dotnet ...`);
            // stop searching so we don't mistakenly match an unrelated earlier `exec`.
            return None;
        }
        if basename.to_ascii_lowercase() == wrapper_lower {
            continue;
        }
        return Some(basename.to_string());
    }
    None
}

#[cfg(target_os = "linux")]
fn expand_simple_vars(input: &str, vars: &std::collections::HashMap<String, String>) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'{' {
                if let Some(rel_end) = input[i + 2..].find('}') {
                    let key = &input[i + 2..i + 2 + rel_end];
                    if let Some(val) = vars.get(key) {
                        out.push_str(val);
                    } else {
                        out.push_str(&input[i..=i + 2 + rel_end]);
                    }
                    i += 3 + rel_end;
                    continue;
                }
            } else if bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'_' {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
                {
                    end += 1;
                }
                let key = &input[start..end];
                if let Some(val) = vars.get(key) {
                    out.push_str(val);
                } else {
                    out.push_str(&input[i..end]);
                }
                i = end;
                continue;
            }
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(target_os = "linux")]
fn is_valid_resolved_binary_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.chars().any(|c| {
            c.is_whitespace()
                || matches!(
                    c,
                    '$' | '*' | '?' | '{' | '}' | ';' | '|' | '&' | '<' | '>' | '(' | ')' | '"' | '\''
                )
        })
}

#[cfg(target_os = "macos")]
fn scan_macos_apps() -> Vec<InstalledApp> {
    use std::fs;
    use std::path::PathBuf;

    let mut running = HashSet::new();
    if let Ok(out) = Command::new("ps").args(["-eo", "comm="]).output() {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if let Some(base) = Path::new(line.trim()).file_name().and_then(|s| s.to_str()) {
                running.insert(base.to_ascii_lowercase());
            }
        }
    }

    let mut dirs = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
    ];
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(PathBuf::from(home).join("Applications"));
    }

    let mut by_bin: BTreeMap<String, InstalledApp> = BTreeMap::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("app") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if stem.eq_ignore_ascii_case("Relay") {
                continue;
            }
            let lower = stem.to_ascii_lowercase();
            let is_running = running.iter().any(|r| r == &lower || r.contains(&lower));
            by_bin.entry(lower).or_insert(InstalledApp {
                name: stem.to_string(),
                binary_name: stem.to_string(),
                exec: path.to_string_lossy().to_string(),
                is_running,
            });
        }
    }
    by_bin.into_values().collect()
}

#[cfg(target_os = "windows")]
fn scan_windows_apps() -> Vec<InstalledApp> {
    use std::fs;
    use std::path::PathBuf;

    let mut running = HashSet::new();
    if let Ok(out) = Command::new("tasklist").args(["/FO", "CSV", "/NH"]).output() {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if let Some(first) = line.split(',').next() {
                let exe = first.trim_matches('"').trim().to_ascii_lowercase();
                if !exe.is_empty() {
                    running.insert(exe.trim_end_matches(".exe").to_string());
                    running.insert(exe);
                }
            }
        }
    }

    let mut roots = Vec::new();
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(p) = std::env::var(var) {
            roots.push(PathBuf::from(p));
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("Programs"));
    }

    let mut by_bin: BTreeMap<String, InstalledApp> = BTreeMap::new();
    for root in roots {
        let Ok(dirs) = fs::read_dir(&root) else {
            continue;
        };
        for d in dirs.flatten() {
            let dir_path = d.path();
            if !dir_path.is_dir() {
                continue;
            }
            let Ok(files) = fs::read_dir(&dir_path) else {
                continue;
            };
            for f in files.flatten() {
                let p = f.path();
                if p.extension().and_then(|s| s.to_str()).map(|e| e.eq_ignore_ascii_case("exe"))
                    != Some(true)
                {
                    continue;
                }
                let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                let lower = stem.to_ascii_lowercase();
                if lower.contains("unins") || lower.contains("setup") || lower == "relay" {
                    continue;
                }
                let bin = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(stem)
                    .to_string();
                let is_running = running.contains(&lower) || running.contains(&bin.to_ascii_lowercase());
                by_bin.entry(lower).or_insert(InstalledApp {
                    name: stem.to_string(),
                    binary_name: bin,
                    exec: p.to_string_lossy().to_string(),
                    is_running,
                });
            }
        }
    }
    by_bin.into_values().collect()
}

fn finish_spawned_child(mut child: std::process::Child) -> u32 {
    let pid = child.id();
    #[cfg(unix)]
    {
        // Reap the detached child in a lightweight thread so exited apps never accumulate
        // as `<defunct>` zombie processes for the lifetime of the GUI.
        let _ = std::thread::Builder::new()
            .name("relay-reap".into())
            .spawn(move || {
                let _ = child.wait();
            });
    }
    #[cfg(not(unix))]
    let _ = &mut child;
    pid
}

/// Spawns a desktop application detached in the current user session and returns its PID
/// so the privileged daemon can immediately place it into the split-tunnel bypass group.
pub fn spawn_user_app(exec: &str) -> anyhow::Result<u32> {
    #[cfg(target_os = "macos")]
    if exec.ends_with(".app") && Path::new(exec).exists() {
        let child = Command::new("open")
            .args(["-a", exec])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        return Ok(finish_spawned_child(child));
    }

    #[cfg(target_os = "windows")]
    if Path::new(exec).exists() {
        let child = Command::new(exec)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        return Ok(finish_spawned_child(child));
    }

    let tokens = split_exec_tokens(exec);
    let prog = tokens
        .first()
        .ok_or_else(|| anyhow::anyhow!("Empty launch command"))?;
    let args = &tokens[1..];

    let child = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(finish_spawned_child(child))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "relay_desktop_apps_test_{label}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn prefers_normal_sunbird_over_gate_only_and_resolves_wrapper_binary() {
        let root = temp_dir("sunbird");
        let apps_dir = root.join("applications");
        fs::create_dir_all(&apps_dir).unwrap();

        let wrapper_path = root.join("sunbird");
        fs::write(
            &wrapper_path,
            "#!/bin/sh\n\
             home='/tmp/sunbird'\n\
             discord='/tmp/opt/discord-phoenix/bin/discord-phoenix'\n\
             exec env SUNBIRD_SELF_UPDATED=1 \"$home/sunbird\" \"$@\"\n\
             exec \"$discord\" \"$@\"\n",
        )
        .unwrap();

        fs::write(
            apps_dir.join("sunbird-gate-only.desktop"),
            format!(
                "[Desktop Entry]\nType=Application\nName=Sunbird (access gate only)\nExec=\"{}\" --no-runtime %U\n",
                wrapper_path.display()
            ),
        )
        .unwrap();
        fs::write(
            apps_dir.join("sunbird.desktop"),
            format!(
                "[Desktop Entry]\nType=Application\nName=Sunbird\nExec=\"{}\" %U\n",
                wrapper_path.display()
            ),
        )
        .unwrap();

        let mut running = HashSet::new();
        running.insert("discord-phoenix".to_string());

        let apps = scan_linux_apps_in_dirs(&[apps_dir], &running);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "Sunbird");
        assert_eq!(apps[0].binary_name, "discord-phoenix");
        assert_eq!(apps[0].exec, wrapper_path.to_string_lossy());
        assert!(apps[0].is_running);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn extracts_flatpak_command_binaries_without_colliding() {
        let root = temp_dir("flatpak");
        let apps_dir = root.join("applications");
        fs::create_dir_all(&apps_dir).unwrap();

        fs::write(
            apps_dir.join("gg.dawn.Launcher.desktop"),
            "[Desktop Entry]\nType=Application\nName=Dawn (Feather)\nExec=/usr/bin/flatpak run --branch=stable --arch=x86_64 --command=dawn-launcher gg.dawn.Launcher\n",
        )
        .unwrap();
        fs::write(
            apps_dir.join("io.github.luohoa97.Cordial.desktop"),
            "[Desktop Entry]\nType=Application\nName=Cordial\nExec=/usr/bin/flatpak run --branch=stable --arch=x86_64 --command=cordial-shell --file-forwarding io.github.luohoa97.Cordial @@u %u @@\n",
        )
        .unwrap();

        let apps = scan_linux_apps_in_dirs(&[apps_dir], &HashSet::new());
        let bins: Vec<&str> = apps.iter().map(|a| a.binary_name.as_str()).collect();
        assert_eq!(bins, vec!["cordial-shell", "dawn-launcher"]);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn shell_wrapper_parser_handles_helium_t3code_and_rejects_generic_runtimes() {
        assert_eq!(
            extract_shell_wrapper_exec_binary(
                "#!/bin/bash\nexec 2> >(exec cat >&2)\nexec \"$HERE/helium\" \"${FLAGS[@]}\" \"$@\"\n",
                "helium-browser"
            ),
            Some("helium".to_string())
        );
        assert_eq!(
            extract_shell_wrapper_exec_binary(
                "#!/bin/sh\nexec \"/home/luna/Applications/T3Code-Nightly/t3code\" \"$@\"\n",
                "t3code-nightly"
            ),
            Some("t3code".to_string())
        );
        assert_eq!(
            extract_shell_wrapper_exec_binary(
                "#!/bin/sh\nexec dotnet /opt/bedrockboot/BedrockBoot.dll \"$@\"\n",
                "bedrockboot"
            ),
            None
        );
    }

    #[test]
    fn user_hidden_desktop_override_shadows_system_entry() {
        let root = temp_dir("shadow");
        let user_dir = root.join("user");
        let sys_dir = root.join("sys");
        fs::create_dir_all(&user_dir).unwrap();
        fs::create_dir_all(&sys_dir).unwrap();

        fs::write(
            user_dir.join("bssh.desktop"),
            "[Desktop Entry]\nHidden=true\n",
        )
        .unwrap();
        fs::write(
            sys_dir.join("bssh.desktop"),
            "[Desktop Entry]\nType=Application\nName=Avahi SSH\nExec=/usr/bin/bssh\n",
        )
        .unwrap();

        let apps = scan_linux_apps_in_dirs(&[user_dir, sys_dir], &HashSet::new());
        assert!(apps.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn join_exec_tokens_round_trips_quotes_apostrophes_and_backslashes() {
        let original = vec![
            "/opt/Bob's App/run".to_string(),
            "--flag=a\\b".to_string(),
            "quoted\"arg".to_string(),
            "plain".to_string(),
        ];
        let joined = join_exec_tokens(&original);
        assert_eq!(split_exec_tokens(&joined), original);
    }
}
