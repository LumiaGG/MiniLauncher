//! Windows path input and native Shell boundary handling.
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};

fn has_device_prefix(path: &str) -> bool {
    path.starts_with(r"\\?\") || path.starts_with(r"\\.\")
}

/// Keep verbatim and device paths in the form supplied by their caller.
fn native_separators(path: &str) -> Cow<'_, str> {
    if path.contains('/') && !has_device_prefix(path) {
        Cow::Owned(path.replace('/', "\\"))
    } else {
        Cow::Borrowed(path)
    }
}

/// Shell filesystem targets need Windows separators. URI and namespace identities
/// retain their original bytes.
pub fn shell_target(target: &str) -> Cow<'_, str> {
    if uri_scheme(target).is_some() || target.starts_with("::{") {
        Cow::Borrowed(target)
    } else {
        native_separators(target)
    }
}

/// Resolve a filesystem path supplied by a plugin against its directory.
pub(crate) fn resolve_plugin_path(directory: &Path, path: &Path) -> PathBuf {
    #[cfg(windows)]
    if let Some(text) = path.to_str() {
        return directory.join(native_separators(text).as_ref());
    }
    directory.join(path)
}

pub fn uri_scheme(target: &str) -> Option<&str> {
    let (scheme, _) = target.split_once(':')?;
    let mut bytes = scheme.bytes();
    if scheme.len() < 2
        || !bytes.next()?.is_ascii_alphabetic()
        || !bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
    {
        return None;
    }
    Some(scheme)
}

pub(crate) fn looks_like_input(text: &str) -> bool {
    let text = unquote(text);
    let bytes = text.as_bytes();
    (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || text.starts_with(['/', '\\'])
        || text == "~"
        || ["~/", "~\\", "./", ".\\", "../", "..\\"]
            .iter()
            .any(|prefix| text.starts_with(prefix))
        || text
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
        || text
            .strip_prefix('%')
            .and_then(|rest| rest.find('%'))
            .is_some_and(|end| end > 0)
}

fn unquote(mut text: &str) -> &str {
    text = text.trim();
    loop {
        let pair = [('"', '"'), ('\'', '\''), ('“', '”'), ('‘', '’')]
            .into_iter()
            .find(|&(left, right)| {
                text.starts_with(left)
                    && text.ends_with(right)
                    && text.len() >= left.len_utf8() + right.len_utf8()
            });
        let Some((left, right)) = pair else {
            return text;
        };
        text = &text[left.len_utf8()..text.len() - right.len_utf8()];
    }
}

fn decode_uri(text: &str) -> Result<String, String> {
    let mut bytes = Vec::new();
    let mut source = text.as_bytes().iter().copied();
    while let Some(byte) = source.next() {
        if byte == b'%' {
            let high = source.next().and_then(|b| (b as char).to_digit(16));
            let low = source.next().and_then(|b| (b as char).to_digit(16));
            let (Some(high), Some(low)) = (high, low) else {
                return Err("file:// 地址包含无效的百分号编码".into());
            };
            bytes.push((high * 16 + low) as u8);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).map_err(|_| "file:// 地址不是有效的 UTF-8".into())
}

pub fn parse_input(query: &str, home: &Path) -> Result<PathBuf, String> {
    let mut text = unquote(query).to_owned();
    if text
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
    {
        let uri = text[7..].replace('\\', "/");
        text = if uri.starts_with('/') {
            decode_uri(uri.trim_start_matches('/'))?
        } else if uri.as_bytes().get(1) == Some(&b':') {
            decode_uri(&uri)?
        } else if uri
            .get(..10)
            .is_some_and(|s| s.eq_ignore_ascii_case("localhost/"))
        {
            decode_uri(&uri[10..])?
        } else {
            format!("\\\\{}", decode_uri(&uri)?)
        };
    } else {
        let mut expanded = String::new();
        let mut rest = text.as_str();
        while let Some(start) = rest.find('%') {
            expanded.push_str(&rest[..start]);
            let Some(end) = rest[start + 1..].find('%') else {
                rest = &rest[start..];
                break;
            };
            let name = &rest[start + 1..start + 1 + end];
            expanded.push_str(&std::env::var(name).unwrap_or_else(|_| format!("%{name}%")));
            rest = &rest[start + end + 2..];
        }
        expanded.push_str(rest);
        text = expanded;
    }
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err("请输入有效的文件或文件夹路径".into());
    }
    let text = native_separators(&text);
    let normalized = if has_device_prefix(&text) {
        text.into_owned()
    } else {
        collapse_separators(&text)
    };
    if normalized == "~" {
        return Ok(home.to_path_buf());
    }
    let path = if let Some(relative) = normalized.strip_prefix("~\\") {
        home.join(relative)
    } else {
        let path = PathBuf::from(normalized);
        if path.is_absolute() {
            path
        } else {
            home.join(path)
        }
    };
    let path = std::path::absolute(path).map_err(|error| error.to_string())?;
    if path.to_string_lossy().len() > 32768 {
        return Err("路径超出插件协议的长度限制".into());
    }
    Ok(path)
}

fn collapse_separators(text: &str) -> String {
    // Collapse pasted or escaped separators while retaining the UNC prefix.
    let unc = text.starts_with("\\\\");
    let mut normalized = String::new();
    for character in text.chars() {
        if character != '\\' || !normalized.ends_with('\\') {
            normalized.push(character);
        }
    }
    if unc {
        normalized.insert(0, '\\');
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_targets_normalize_only_filesystem_separators() {
        for (input, expected) in [
            ("D:/Some Folder/中文.exe", r"D:\Some Folder\中文.exe"),
            ("//server/share/file", r"\\server\share\file"),
            ("../file", r"..\file"),
            ("https://example.com/a/b", "https://example.com/a/b"),
            ("shell:AppsFolder/a", "shell:AppsFolder/a"),
            ("file:///D:/some/file", "file:///D:/some/file"),
            (r"\\?\D:\a/b", r"\\?\D:\a/b"),
        ] {
            assert_eq!(shell_target(input), expected, "{input}");
        }
    }
}
