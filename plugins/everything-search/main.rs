mod ipc;

use serde::Deserialize;
use serde_json::json;
use std::io;

#[derive(Deserialize)]
#[serde(default)]
struct Settings {
    max_results: usize,
    timeout_ms: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_results: 200,
            timeout_ms: 1000,
        }
    }
}

fn main() {
    let mut client = None;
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
                let limit = params["max_results"].as_u64().unwrap_or(100).clamp(1, 1000) as usize;
                let hits = client.get_or_insert_with(ipc::Client::start).query(
                    text,
                    settings.max_results.clamp(1, 1000).min(limit),
                    settings.timeout_ms.clamp(100, 5000),
                );
                match hits {
                    Ok(hits) => {
                        let items = hits
                            .into_iter()
                            .map(|hit| {
                                let title = &hit.title[..hit.title.floor_char_boundary(1024)];
                                let subtitle = &hit.path[..hit.path.floor_char_boundary(4096)];
                                json!({
                                    "title": title,
                                    "subtitle": subtitle,
                                    "action": {"type": "open", "target": hit.path}
                                })
                            })
                            .collect();
                        Ok(bounded_items(items))
                    }
                    Err(_) if params["is_global"].as_bool() == Some(true) => {
                        Ok(json!({"items": []}))
                    }
                    Err(error) => Err(error),
                }
            }
            _ => Err("不支持的方法".into()),
        },
    );
}

fn bounded_items(items: Vec<serde_json::Value>) -> serde_json::Value {
    let mut remaining = mini_launcher::plugin_rpc::MAX_FRAME - 1024;
    let items = items
        .into_iter()
        .take_while(|item| {
            let bytes = item.to_string().len() + 1;
            if bytes > remaining {
                return false;
            }
            remaining -= bytes;
            true
        })
        .collect::<Vec<_>>();
    json!({"items": items})
}
