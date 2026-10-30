//! 코드 에이전트(MCP 클라이언트)에 `orvit mcp`를 등록하고 빼기.
//! 각 앱의 설정 파일을 직접 고치되 다른 항목은 건드리지 않고, 고치기 전에 .orvit.bak으로 한 번 남긴다.
//! Claude Code처럼 CLI가 있는 앱은 CLI로 넣는다(앱이 설정 파일을 수시로 다시 쓰기 때문).

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::paths::AppPaths;

const NAME: &str = "orvit";

#[derive(Debug, Clone, Serialize)]
pub struct ClientDto {
    pub id: &'static str,
    pub name: &'static str,
    pub installed: bool,
    pub connected: bool,
    /// 등록은 돼 있는데 다른 orvit.exe를 가리킴 (앱을 옮겼거나 개발 빌드)
    pub outdated: bool,
    /// 고치는 설정 파일, CLI로 넣으면 None
    pub config_path: Option<String>,
    /// 직접 넣을 때 쓰는 설정 조각이나 명령
    pub snippet: String,
    /// 연결 뒤에 할 일
    pub restart_hint: &'static str,
    pub error: Option<String>,
}

#[derive(Clone, Copy)]
enum Format {
    /// { "mcpServers": { name: { command, args } } }
    McpServers,
    /// mcpServers인데 type: "stdio"를 같이 쓰는 앱 (Cursor, Claude Code)
    McpServersTyped,
    /// VS Code mcp.json: { "servers": { name: { type: "stdio", command, args } } }
    VsCode,
    /// Zed settings.json: { "context_servers": { name: { command, args } } }
    Zed,
    /// Codex config.toml: [mcp_servers.name]
    CodexToml,
}

struct Client {
    id: &'static str,
    name: &'static str,
    format: Format,
    /// 설정 파일 후보. 이미 있는 첫 파일을 쓰고, 없으면 첫 번째에 만든다
    files: fn() -> Vec<PathBuf>,
    /// 설치 여부를 볼 폴더나 실행 파일
    detect: fn() -> bool,
    /// CLI로 넣는 앱. 없으면 설정 파일을 고친다
    cli: Option<Cli>,
    /// 설정 파일 후보 중 이미 있는 것 전부에 쓴다 (Claude Desktop 스토어판처럼 읽는 파일이 갈리는 앱)
    write_all: bool,
    restart_hint: &'static str,
}

#[derive(Clone, Copy)]
enum Cli {
    /// claude mcp add --scope user --transport stdio orvit -- exe args
    Claude,
    /// code --add-mcp {json}. 빼는 명령은 없어서 파일을 고친다
    VsCode,
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default()
}

fn appdata() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home().join("AppData").join("Roaming"))
}

fn localappdata() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| home().join("AppData").join("Local"))
}

/// PATH에서 실행 파일 찾기 (.exe, .cmd, .bat)
fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for ext in ["exe", "cmd", "bat"] {
            let p = dir.join(format!("{name}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn claude_desktop_files() -> Vec<PathBuf> {
    let mut v = vec![appdata().join("Claude").join("claude_desktop_config.json")];
    // Microsoft Store 설치판은 패키지 폴더 안에 따로 있다
    if let Ok(rd) = std::fs::read_dir(localappdata().join("Packages")) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with("Claude_") {
                v.push(e.path().join("LocalCache").join("Roaming").join("Claude").join("claude_desktop_config.json"));
            }
        }
    }
    v
}

fn codex_home() -> PathBuf {
    std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".codex"))
}

const CLIENTS: &[Client] = &[
    Client {
        id: "claude-code",
        name: "Claude Code",
        format: Format::McpServersTyped,
        files: || vec![home().join(".claude.json")],
        detect: || which("claude").is_some() || home().join(".claude").is_dir(),
        cli: Some(Cli::Claude),
        write_all: false,
        restart_hint: "새로 여는 Claude Code 세션부터 orvit 도구를 쓸 수 있어요.",
    },
    Client {
        id: "claude-desktop",
        name: "Claude Desktop",
        format: Format::McpServers,
        files: claude_desktop_files,
        detect: || claude_desktop_files().iter().any(|p| p.parent().is_some_and(Path::is_dir)),
        cli: None,
        write_all: true,
        restart_hint: "Claude Desktop을 완전히 종료했다가 다시 켜 주세요.",
    },
    Client {
        id: "codex",
        name: "Codex",
        format: Format::CodexToml,
        files: || vec![codex_home().join("config.toml")],
        detect: || which("codex").is_some() || codex_home().is_dir(),
        cli: None,
        write_all: false,
        restart_hint: "Codex를 다시 시작하면 orvit 도구가 보여요.",
    },
    Client {
        id: "cursor",
        name: "Cursor",
        format: Format::McpServersTyped,
        files: || vec![home().join(".cursor").join("mcp.json")],
        detect: || home().join(".cursor").is_dir(),
        cli: None,
        write_all: false,
        restart_hint: "Cursor 설정 > MCP에서 orvit이 켜져 있는지 확인해 주세요.",
    },
    Client {
        id: "vscode",
        name: "VS Code",
        format: Format::VsCode,
        files: || vec![appdata().join("Code").join("User").join("mcp.json")],
        detect: || appdata().join("Code").join("User").is_dir(),
        cli: Some(Cli::VsCode),
        write_all: false,
        restart_hint: "Copilot 채팅을 에이전트 모드로 바꾸면 도구 목록에 orvit이 보여요.",
    },
    Client {
        id: "windsurf",
        name: "Windsurf",
        format: Format::McpServers,
        files: || vec![home().join(".codeium").join("windsurf").join("mcp_config.json")],
        detect: || home().join(".codeium").join("windsurf").is_dir(),
        cli: None,
        write_all: false,
        restart_hint: "Windsurf의 MCP 목록에서 새로 고침을 눌러 주세요.",
    },
    Client {
        id: "gemini",
        name: "Gemini CLI",
        format: Format::McpServers,
        files: || vec![home().join(".gemini").join("settings.json")],
        detect: || which("gemini").is_some() || home().join(".gemini").is_dir(),
        cli: None,
        write_all: false,
        restart_hint: "Gemini CLI를 다시 시작하고 /mcp로 확인해 주세요.",
    },
    Client {
        id: "zed",
        name: "Zed",
        format: Format::Zed,
        files: || vec![appdata().join("Zed").join("settings.json")],
        detect: || appdata().join("Zed").is_dir(),
        cli: None,
        write_all: false,
        restart_hint: "Zed 설정 > AI > MCP Servers에서 orvit 옆 점이 초록색이면 켜진 거예요.",
    },
    Client {
        id: "lmstudio",
        name: "LM Studio",
        format: Format::McpServers,
        files: || vec![home().join(".lmstudio").join("mcp.json")],
        detect: || home().join(".lmstudio").is_dir(),
        cli: None,
        write_all: false,
        restart_hint: "LM Studio의 Program 탭에서 orvit을 켜 주세요.",
    },
];

/// MCP 클라이언트가 실행할 명령. 데이터 폴더가 기본 위치가 아니면 --data-dir을 붙인다.
pub fn server_command(paths: &AppPaths) -> (String, Vec<String>) {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "orvit".into());
    let mut args = Vec::new();
    if AppPaths::resolve(None).data != paths.data {
        args.push("--data-dir".to_string());
        args.push(paths.data.display().to_string());
    }
    args.push("mcp".to_string());
    (exe, args)
}

fn entry(format: Format, exe: &str, args: &[String]) -> Value {
    match format {
        Format::VsCode | Format::McpServersTyped => json!({ "type": "stdio", "command": exe, "args": args }),
        _ => json!({ "command": exe, "args": args }),
    }
}

fn root_key(format: Format) -> &'static str {
    match format {
        Format::VsCode => "servers",
        Format::Zed => "context_servers",
        _ => "mcpServers",
    }
}

fn find(id: &str) -> Result<&'static Client, String> {
    CLIENTS.iter().find(|c| c.id == id).ok_or_else(|| {
        let ids: Vec<&str> = CLIENTS.iter().map(|c| c.id).collect();
        format!("모르는 에이전트예요: {id} (가능: {})", ids.join(", "))
    })
}

fn config_file(c: &Client) -> PathBuf {
    config_files(c).remove(0)
}

/// 고칠 파일들. 보통 하나, write_all이면 이미 있는 파일 전부 (없으면 폴더가 있는 첫 후보)
fn config_files(c: &Client) -> Vec<PathBuf> {
    let files = (c.files)();
    let existing: Vec<PathBuf> = files.iter().filter(|p| p.is_file()).cloned().collect();
    if existing.is_empty() {
        let first = files.iter().find(|p| p.parent().is_some_and(Path::is_dir)).unwrap_or(&files[0]);
        return vec![first.clone()];
    }
    if c.write_all { existing } else { vec![existing[0].clone()] }
}

fn snippet(c: &Client, exe: &str, args: &[String]) -> String {
    if let Some(Cli::Claude) = c.cli {
        return format!("claude mcp add --scope user --transport stdio {NAME} -- \"{exe}\" {}", args.join(" "));
    }
    match c.format {
        Format::CodexToml => {
            // 작은따옴표 문자열은 역슬래시를 그대로 쓴다
            let lit = |x: &str| if x.contains('\'') { format!("{x:?}") } else { format!("'{x}'") };
            let a: Vec<String> = args.iter().map(|x| lit(x)).collect();
            format!("[mcp_servers.{NAME}]\ncommand = {}\nargs = [{}]", lit(exe), a.join(", "))
        }
        f => serde_json::to_string_pretty(&json!({ root_key(f): { NAME: entry(f, exe, args) } })).unwrap_or_default(),
    }
}

/// 설정 파일에 들어 있는 orvit 항목의 command
fn current_command(c: &Client, file: &Path) -> Result<Option<String>, String> {
    let Ok(text) = std::fs::read_to_string(file) else { return Ok(None) };
    match c.format {
        Format::CodexToml => {
            let doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{}을(를) 읽지 못했어요: {e}", file.display()))?;
            Ok(doc.get("mcp_servers").and_then(|t| t.get(NAME)).and_then(|t| t.get("command")).and_then(|v| v.as_str()).map(str::to_string))
        }
        f => {
            if text.trim().is_empty() {
                return Ok(None);
            }
            let v: Value = serde_json::from_str(&text).map_err(|_| json_error(file))?;
            let e = v.get(root_key(f)).and_then(|s| s.get(NAME));
            // Zed 예전 형식은 command가 { path, args }
            Ok(e.and_then(|e| e.get("command")).and_then(|c| c.as_str().or_else(|| c.get("path").and_then(|p| p.as_str()))).map(str::to_string))
        }
    }
}

fn json_error(file: &Path) -> String {
    format!("{}에 주석이나 문법 오류가 있어서 자동으로 고칠 수 없어요. 아래 내용을 직접 넣어 주세요.", file.display())
}

fn same_exe(a: &str, b: &str) -> bool {
    a.replace('/', "\\").eq_ignore_ascii_case(&b.replace('/', "\\"))
}

fn dto(c: &'static Client, paths: &AppPaths) -> ClientDto {
    let (exe, args) = server_command(paths);
    let file = config_file(c);
    let (cmd, error) = match current_command(c, &file) {
        Ok(cmd) => (cmd, None),
        Err(e) => (None, Some(e)),
    };
    ClientDto {
        id: c.id,
        name: c.name,
        installed: (c.detect)(),
        connected: cmd.is_some(),
        outdated: cmd.as_deref().is_some_and(|x| !same_exe(x, &exe)),
        config_path: Some(file.display().to_string()),
        snippet: snippet(c, &exe, &args),
        restart_hint: c.restart_hint,
        error,
    }
}

pub fn list(paths: &AppPaths) -> Vec<ClientDto> {
    CLIENTS.iter().map(|c| dto(c, paths)).collect()
}

pub fn connect(id: &str, paths: &AppPaths) -> Result<ClientDto, String> {
    let c = find(id)?;
    let (exe, args) = server_command(paths);
    match c.cli.and_then(|k| Some((k, which(cli_name(k))?))) {
        Some((Cli::Claude, bin)) => {
            // 같은 이름이 있으면 add가 실패하므로 먼저 지운다
            let _ = run(&bin, &["mcp", "remove", "--scope", "user", NAME]);
            let mut a: Vec<&str> = vec!["mcp", "add", "--scope", "user", "--transport", "stdio", NAME, "--", &exe];
            a.extend(args.iter().map(String::as_str));
            run(&bin, &a)?;
        }
        Some((Cli::VsCode, bin)) => {
            let spec = json!({ "name": NAME, "type": "stdio", "command": exe, "args": args }).to_string();
            run(&bin, &["--add-mcp", &spec])?;
        }
        None => {
            for file in config_files(c) {
                edit(c, &file, Some((&exe, &args)))?;
            }
        }
    }
    tracing::info!("{}에 Orvit MCP를 연결했어요", c.name);
    Ok(dto(c, paths))
}

pub fn disconnect(id: &str, paths: &AppPaths) -> Result<ClientDto, String> {
    let c = find(id)?;
    match c.cli.and_then(|k| Some((k, which(cli_name(k))?))) {
        Some((Cli::Claude, bin)) => run(&bin, &["mcp", "remove", "--scope", "user", NAME])?,
        _ => {
            for file in config_files(c) {
                edit(c, &file, None)?;
            }
        }
    }
    tracing::info!("{}에서 Orvit MCP를 뺐어요", c.name);
    Ok(dto(c, paths))
}

fn cli_name(k: Cli) -> &'static str {
    match k {
        Cli::Claude => "claude",
        Cli::VsCode => "code",
    }
}

fn run(exe: &Path, args: &[&str]) -> Result<(), String> {
    let is_script = exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let mut cmd = if is_script {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(exe);
        c
    } else {
        Command::new(exe)
    };
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // 창 없이
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().map_err(|e| format!("{}을(를) 실행하지 못했어요: {e}", exe.display()))?;
    if out.status.success() {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&out.stderr);
        let msg = if msg.trim().is_empty() { String::from_utf8_lossy(&out.stdout) } else { msg };
        Err(format!("{} 실행이 실패했어요: {}", exe.display(), msg.trim()))
    }
}

/// 설정 파일에서 orvit 항목을 넣거나(Some) 뺀다(None).
fn edit(c: &Client, file: &Path, set: Option<(&str, &[String])>) -> Result<(), String> {
    let old = std::fs::read_to_string(file).ok();
    let new = match c.format {
        Format::CodexToml => {
            let mut doc: toml_edit::DocumentMut =
                old.as_deref().unwrap_or("").parse().map_err(|e| format!("{}을(를) 읽지 못했어요: {e}", file.display()))?;
            match set {
                Some((exe, args)) => {
                    let servers = doc.entry("mcp_servers").or_insert(toml_edit::table());
                    let servers = servers.as_table_mut().ok_or("config.toml의 mcp_servers가 표가 아니에요")?;
                    servers.set_implicit(true);
                    let mut t = toml_edit::Table::new();
                    t["command"] = toml_edit::value(exe);
                    let mut arr = toml_edit::Array::new();
                    for a in args {
                        arr.push(a.as_str());
                    }
                    t["args"] = toml_edit::value(arr);
                    servers.insert(NAME, toml_edit::Item::Table(t));
                }
                None => {
                    if let Some(t) = doc.get_mut("mcp_servers").and_then(|t| t.as_table_mut()) {
                        t.remove(NAME);
                    }
                }
            }
            doc.to_string()
        }
        f => {
            let mut root: Value = match old.as_deref().map(str::trim) {
                None | Some("") => Value::Object(Map::new()),
                Some(t) => serde_json::from_str(t).map_err(|_| json_error(file))?,
            };
            let obj = root.as_object_mut().ok_or_else(|| json_error(file))?;
            let key = root_key(f);
            match set {
                Some((exe, args)) => {
                    let servers = obj.entry(key).or_insert_with(|| Value::Object(Map::new()));
                    let servers = servers.as_object_mut().ok_or_else(|| json_error(file))?;
                    servers.insert(NAME.to_string(), entry(f, exe, args));
                }
                None => {
                    if let Some(s) = obj.get_mut(key).and_then(|s| s.as_object_mut()) {
                        s.remove(NAME);
                    }
                }
            }
            serde_json::to_string_pretty(&root).map_err(|e| e.to_string())? + "\n"
        }
    };
    if old.as_deref() == Some(new.as_str()) {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}을(를) 만들지 못했어요: {e}", dir.display()))?;
    }
    if let Some(o) = &old {
        let _ = std::fs::write(file.with_extension(bak_ext(file)), o);
    }
    let tmp = file.with_extension("orvit.tmp");
    std::fs::write(&tmp, &new)
        .and_then(|_| std::fs::rename(&tmp, file))
        .map_err(|e| format!("{}을(를) 쓰지 못했어요: {e}", file.display()))
}

/// settings.json -> settings.json.orvit.bak
fn bak_ext(file: &Path) -> String {
    match file.extension() {
        Some(e) => format!("{}.orvit.bak", e.to_string_lossy()),
        None => "orvit.bak".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(id: &str) -> &'static Client {
        find(id).unwrap()
    }

    #[test]
    fn json_keeps_other_servers_and_order() {
        let dir = std::env::temp_dir().join(format!("orvit-agents-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("mcp.json");
        std::fs::write(&file, r#"{"theme":"dark","mcpServers":{"other":{"command":"x"}},"z":1}"#).unwrap();
        let c = client("cursor");
        let args = vec!["mcp".to_string()];
        edit(c, &file, Some(("C:\\Program Files\\Orvit\\orvit.exe", &args))).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert_eq!(v["mcpServers"]["orvit"]["command"], "C:\\Program Files\\Orvit\\orvit.exe");
        assert!(text.find("\"theme\"").unwrap() < text.find("\"z\"").unwrap());
        assert_eq!(current_command(c, &file).unwrap().as_deref(), Some("C:\\Program Files\\Orvit\\orvit.exe"));
        assert!(dir.join("mcp.json.orvit.bak").is_file());
        edit(c, &file, None).unwrap();
        assert_eq!(current_command(c, &file).unwrap(), None);
        // 주석 있는 JSON은 건드리지 않는다
        std::fs::write(&file, "{ // comment\n}").unwrap();
        assert!(edit(c, &file, Some(("a", &args))).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn vscode_and_codex_shapes() {
        let dir = std::env::temp_dir().join(format!("orvit-agents2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let args = vec!["mcp".to_string()];

        let vs = dir.join("vs.json");
        edit(client("vscode"), &vs, Some(("C:\\o\\orvit.exe", &args))).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&vs).unwrap()).unwrap();
        assert_eq!(v["servers"]["orvit"]["type"], "stdio");

        let toml = dir.join("config.toml");
        std::fs::write(&toml, "model = \"gpt-5\"\n# 내 설정\n\n[mcp_servers.other]\ncommand = \"x\"\n").unwrap();
        let codex = client("codex");
        edit(codex, &toml, Some(("C:\\o\\orvit.exe", &args))).unwrap();
        let text = std::fs::read_to_string(&toml).unwrap();
        assert!(text.contains("# 내 설정") && text.contains("[mcp_servers.other]") && text.contains("[mcp_servers.orvit]"), "{text}");
        assert_eq!(current_command(codex, &toml).unwrap().as_deref(), Some("C:\\o\\orvit.exe"));
        edit(codex, &toml, None).unwrap();
        assert!(!std::fs::read_to_string(&toml).unwrap().contains("orvit.exe"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
