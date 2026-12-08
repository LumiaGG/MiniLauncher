use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io::{self, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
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
    is_dir: bool,
}

fn executable(params: &Value) -> Result<PathBuf, String> {
    let path = params["settings_path"]
        .as_str()
        .zip(params["config_key"].as_str())
        .and_then(|(file, key)| {
            let settings: toml::Value =
                toml::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
            Some(
                settings
                    .get("plugins")?
                    .get(key)?
                    .get("executable_path")?
                    .as_str()?
                    .trim()
                    .to_owned(),
            )
        })
        .filter(|value| !value.is_empty())
        .map_or_else(|| PathBuf::from("arke.exe"), PathBuf::from);
    if path != Path::new("arke.exe") && !path.is_absolute() {
        return Err("请选择 Arke 可执行文件的绝对路径".into());
    }
    Ok(path)
}

fn search(executable: &Path, text: &str, limit: u64) -> Result<Value, String> {
    let query =
        json!({"v": 1, "cmd": "search", "query": text, "limit": limit, "scope": "computer"});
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
    let deadline = Instant::now() + Duration::from_secs(2);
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
            "action_label": if hit.is_dir { "打开文件夹" } else { "打开文件" },
            "action": {"type": "open", "target": hit.path},
            "context_actions": [{"title":"复制路径", "action":{"type":"copy", "text":hit.path}}]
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
    let mut path = PathBuf::from("arke.exe");
    let _ = mini_launcher::plugin_rpc::serve(
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        |request| match request["method"].as_str() {
            Some("initialize") => {
                path = executable(&request["params"])?;
                Ok(json!({"protocol_version": 2}))
            }
            Some("query") => {
                let params = &request["params"];
                let text = params["query"].as_str().unwrap_or("").trim();
                if text.is_empty() || text.contains('\0') {
                    return Ok(json!({"items": []}));
                }
                let limit = params["max_results"].as_u64().unwrap_or(100).clamp(1, 100);
                match search(&path, text, limit) {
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
