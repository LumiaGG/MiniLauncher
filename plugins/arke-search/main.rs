use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    io::{self, Read, Write},
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

#[derive(Deserialize)]
struct Response {
    v: u32,
    hits: Option<Vec<Hit>>,
    error: Option<ApiError>,
}

#[derive(Deserialize)]
struct ApiError {
    code: String,
}

#[derive(Deserialize)]
struct Hit {
    path: String,
}

#[derive(Deserialize)]
#[serde(default)]
struct Settings {
    executable_path: String,
    max_results: u64,
    timeout_ms: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            executable_path: String::new(),
            max_results: 200,
            timeout_ms: 2000,
        }
    }
}

fn search_query(text: &str) -> Cow<'_, str> {
    let path = text.trim();
    let drive_path = matches!(
        path.as_bytes(),
        [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic()
    );
    let body = if drive_path { &path[2..] } else { path };
    let path_shaped = drive_path
        || path.starts_with(['/', '\\'])
        || ["./", ".\\", "../", "..\\"]
            .iter()
            .any(|prefix| path.starts_with(prefix));
    if path_shaped && path.contains('/') && !body.contains([':', '"', '<', '>', '|', '?', '*']) {
        mini_launcher::windows_path::shell_target(path)
    } else {
        Cow::Borrowed(text)
    }
}

fn search(settings: &Settings, text: &str, limit: u64) -> Result<Value, String> {
    let path = settings.executable_path.trim();
    let executable = if path.is_empty() {
        Path::new("arke.exe")
    } else {
        Path::new(path)
    };
    if !path.is_empty() && !executable.is_absolute() {
        return Err("请选择 Arke 可执行文件的绝对路径".into());
    }
    let query = json!({
        "v": 1, "cmd": "search", "query": search_query(text), "limit": limit, "scope": "computer"
    });
    let mut child = Command::new(executable)
        .args(["--api", "-"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("无法启动 Arke，请检查插件中的可执行文件路径：{error}"))?;

    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let input = thread::spawn(move || stdin.write_all(query.to_string().as_bytes()));
    let output = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(2 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
        Ok::<_, io::Error>(bytes)
    });
    let deadline = Instant::now() + Duration::from_millis(settings.timeout_ms.clamp(100, 5000));
    let wait = loop {
        match child.try_wait() {
            Ok(Some(_)) if input.is_finished() && output.is_finished() => break Ok(()),
            Ok(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            Ok(_) => break Err("Arke 查询超时".into()),
            Err(error) => break Err(error.to_string()),
        }
    };
    if let Err(error) = wait {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    input
        .join()
        .map_err(|_| "写入 Arke 请求失败")?
        .map_err(|error| error.to_string())?;
    let bytes = output
        .join()
        .map_err(|_| "读取 Arke 响应失败")?
        .map_err(|error| error.to_string())?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err("Arke 响应超过大小限制".into());
    }
    parse_reply(&bytes, limit)
}

fn parse_reply(bytes: &[u8], limit: u64) -> Result<Value, String> {
    let reply: Response = serde_json::from_slice(bytes)
        .map_err(|_| "Arke 未返回有效的搜索响应，请确认版本为 0.12.0 或更新版本")?;
    if reply.v != 1 {
        return Err("Arke 返回了不支持的协议版本".into());
    }
    let hits = match (
        reply.hits,
        reply.error.as_ref().map(|error| error.code.as_str()),
    ) {
        (Some(hits), None) => hits,
        (_, Some("unavailable")) => return Err("请启动 Arke 并等待全盘搜索索引就绪".into()),
        (_, Some(error)) => return Err(format!("Arke 查询失败：{error}")),
        _ => return Err("Arke 响应缺少命中列表".into()),
    };
    let mut remaining = mini_launcher::plugin_rpc::MAX_FRAME - 1024;
    let mut items = Vec::new();
    for hit in hits.into_iter().take(limit as usize) {
        let path = Path::new(&hit.path);
        if !path.is_absolute() || hit.path.contains('\0') || hit.path.len() > 32768 {
            continue;
        }
        let title = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&hit.path);
        let title = &title[..title.floor_char_boundary(1024)];
        let subtitle = hit.path.floor_char_boundary(4096);
        let item = json!({
            "title": title,
            "subtitle": &hit.path[..subtitle],
            "action": {"type": "open", "target": hit.path}
        });
        let size = item.to_string().len() + 1;
        if size > remaining {
            break;
        }
        remaining -= size;
        items.push(item);
    }
    Ok(json!({"items": items}))
}

fn main() {
    let mut settings = Settings::default();
    let _ = mini_launcher::plugin_rpc::serve(
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        |request| match request["method"].as_str() {
            Some("initialize") => {
                settings = mini_launcher::plugin_config::read_options(&request["params"])?;
                Ok(json!({"protocol_version": 2}))
            }
            Some("query") => {
                let params = &request["params"];
                let text = params["query"].as_str().unwrap_or("").trim();
                if text.is_empty() || text.contains('\0') {
                    return Ok(json!({"items": []}));
                }
                let limit = params["max_results"].as_u64().unwrap_or(100).clamp(1, 1000);
                match search(
                    &settings,
                    text,
                    settings.max_results.clamp(1, 1000).min(limit),
                ) {
                    Err(_) if params["is_global"].as_bool() == Some(true) => {
                        Ok(json!({"items": []}))
                    }
                    result => result,
                }
            }
            _ => Err("不支持的方法".into()),
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_windows_paths_without_rewriting_search_expressions() {
        for (input, expected) in [
            (r"/Project\my\MiniLauncher", r"\Project\my\MiniLauncher"),
            ("D:/Project/my/MiniLauncher", r"D:\Project\my\MiniLauncher"),
            ("//server/share/folder", r"\\server\share\folder"),
            ("../folder/file", r"..\folder\file"),
            (r"Project\my\MiniLauncher", r"Project\my\MiniLauncher"),
            ("https://example.com/report", "https://example.com/report"),
            ("report ext:pdf", "report ext:pdf"),
            ("/Project/report ext:pdf", "/Project/report ext:pdf"),
            ("D:/Project/*.pdf", "D:/Project/*.pdf"),
        ] {
            assert_eq!(search_query(input), expected);
        }
    }

    #[test]
    fn maps_documented_hits_and_unavailable_errors() {
        let bytes = serde_json::to_vec(&json!({"v":1,"hits":[
            {"path":r"C:\文档\报告.pdf", "is_dir":false, "size":42},
            {"path":r"C:\文档", "is_dir":true, "size":null},
            {"path":"relative", "is_dir":false, "size":0}
        ]}))
        .unwrap();
        let result = parse_reply(&bytes, 10).unwrap();
        assert_eq!(result["items"].as_array().unwrap().len(), 2);
        assert_eq!(result["items"][0]["action"]["target"], r"C:\文档\报告.pdf");
        let error = br#"{"v":1,"error":{"code":"unavailable","message":"index not ready"}}"#;
        assert!(parse_reply(error, 10).unwrap_err().contains("索引"));
    }
}
