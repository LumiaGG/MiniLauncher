mod ipc;

use serde_json::json;
use std::io;

fn main() {
    let mut client = None;
    let _ = mini_launcher::plugin_rpc::serve(
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        |request| match request["method"].as_str() {
            Some("initialize") => Ok(json!({"protocol_version": 2})),
            Some("query") => {
                let params = &request["params"];
                let text = params["query"].as_str().unwrap_or("").trim();
                if text.is_empty() || text.contains('\0') {
                    return Ok(json!({"items": []}));
                }
                let limit = params["max_results"].as_u64().unwrap_or(100).clamp(1, 100);
                let hits = client
                    .get_or_insert_with(ipc::Client::start)
                    .query(text, limit as usize);
                match hits {
                    Ok((hits, _)) => {
                        let items = hits.into_iter().map(|hit| {
                            let title = &hit.title[..hit.title.floor_char_boundary(1024)];
                            let subtitle = &hit.path[..hit.path.floor_char_boundary(4096)];
                            json!({
                                "title": title,
                                "subtitle": subtitle,
                                "action_label": if hit.directory { "打开文件夹" } else { "打开文件" },
                                "action": {"type": "open", "target": hit.path},
                                "context_actions": [{"title":"复制路径", "action":{"type":"copy", "text":hit.path}}]
                            })
                        }).collect();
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
