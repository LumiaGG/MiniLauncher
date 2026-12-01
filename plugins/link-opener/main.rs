use mini_launcher::{plugin_rpc, result::uri_scheme};
use serde_json::{json, Value};
use std::{collections::HashSet, fs, io};
use url::{Host, Url};

const BLOCKED: [&str; 7] = [
    "javascript",
    "vbscript",
    "data",
    "blob",
    "file",
    "shell",
    "about",
];
const MAX_TARGET: usize = 4096;

fn load_schemes(params: &Value) -> Result<HashSet<String>, String> {
    let Some(path) = params["settings_path"].as_str() else {
        return Ok(HashSet::new());
    };
    let text = fs::read_to_string(path).map_err(|error| format!("读取插件设置失败：{error}"))?;
    let config = toml::from_str::<toml::Value>(&text)
        .map_err(|error| format!("解析插件设置失败：{error}"))?;
    let key = params["config_key"].as_str().unwrap_or("link_opener");
    let Some(schemes) = config
        .get("plugins")
        .and_then(|plugins| plugins.get(key))
        .and_then(|settings| settings.get("allowed_schemes"))
    else {
        return Ok(HashSet::new());
    };
    schemes
        .as_array()
        .ok_or("允许的应用链接协议必须为字符串列表")?
        .iter()
        .map(|value| {
            let scheme = value.as_str().unwrap_or("").trim().to_ascii_lowercase();
            if uri_scheme(&format!("{scheme}:")) != Some(scheme.as_str())
                || BLOCKED.contains(&scheme.as_str())
            {
                return Err("允许的应用链接协议含无效或保留的协议名".into());
            }
            Ok(scheme)
        })
        .collect()
}

fn web_url(text: &str) -> Result<Url, &'static str> {
    let (_, address) = text.split_once("://").ok_or("网页链接需要包含 ://")?;
    if address.starts_with('/') {
        return Err("网页链接缺少主机名");
    }
    let url = Url::parse(text).map_err(|_| "网页链接格式无效")?;
    if url.host().is_none() {
        return Err("网页链接缺少主机名");
    }
    Ok(url)
}

fn bare_domain(text: &str) -> Result<Url, &'static str> {
    let url = web_url(&format!("https://{text}"))?;
    if !matches!(url.host(), Some(Host::Domain(domain))
        if domain.trim_end_matches('.').split_once('.').is_some()
            && domain.trim_end_matches('.').split('.').all(|label|
                !label.is_empty()
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')))
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("请输入完整链接或有效域名");
    }
    Ok(url)
}

fn target(text: &str, global: bool, allowed: &HashSet<String>) -> Result<String, &'static str> {
    let text = text.trim();
    if text.is_empty()
        || text.len() > MAX_TARGET
        || text
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '\\')
    {
        return Err("请输入一条有效链接，空格请使用百分号编码");
    }

    let scheme = uri_scheme(text).map(str::to_ascii_lowercase);
    let payload = text.split_once(':').map_or("", |(_, payload)| payload);
    let url = match scheme.as_deref() {
        Some("http" | "https") => web_url(text)?,
        Some(scheme) if BLOCKED.contains(&scheme) => return Err("此协议不支持打开"),
        Some("mailto") if payload.starts_with(['/', '#']) => {
            return Err("邮件链接格式无效");
        }
        Some("tel") if payload.starts_with('/') || !payload.bytes().any(|b| b.is_ascii_digit()) => {
            return Err("通话链接缺少有效的号码");
        }
        Some(scheme)
            if matches!(scheme, "mailto" | "tel") || (!global && allowed.contains(scheme)) =>
        {
            if payload.trim_matches('/').is_empty() {
                return Err("链接缺少有效的目标");
            }
            Url::parse(text).map_err(|_| "链接格式无效")?
        }
        Some(scheme)
            if !global
                && scheme.contains('.')
                && payload.starts_with(|c: char| c.is_ascii_digit()) =>
        {
            bare_domain(text)?
        }
        Some(_) => return Err("此协议未启用，可在插件设置中添加应用链接协议"),
        None if !global => bare_domain(text)?,
        None => return Err("请输入完整链接"),
    };
    if url.as_str().len() > MAX_TARGET {
        return Err("链接编码后超出长度限制");
    }
    Ok(url.into())
}

fn query(params: &Value, allowed: &HashSet<String>) -> Result<Value, String> {
    let global = params["is_global"].as_bool() == Some(true);
    if params["max_results"].as_u64() == Some(0) {
        return Ok(json!({"items":[]}));
    }
    let text = params["query"].as_str().unwrap_or("");
    match target(text, global, allowed) {
        Ok(target) => Ok(json!({"items":[{
            "title": "打开链接",
            "subtitle": &target,
            "action": {"type":"open", "target":&target},
            "context_actions": [{"title":"复制链接", "action":{"type":"copy", "text":&target}}]
        }]})),
        Err(_) if global => Ok(json!({"items":[]})),
        Err(error) => Err(error.into()),
    }
}

fn main() {
    let mut allowed = HashSet::new();
    let _ = plugin_rpc::serve(
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        |request| {
            let params = &request["params"];
            match request["method"].as_str() {
                Some("initialize") => {
                    allowed = load_schemes(params)?;
                    Ok(json!({"protocol_version":2}))
                }
                Some("query") => query(params, &allowed),
                _ => Err("不支持的方法".into()),
            }
        },
    );
}
