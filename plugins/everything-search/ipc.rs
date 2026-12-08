//! Everything's documented Unicode IPC v1, without a bundled SDK DLL.
use std::{
    mem::zeroed,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver, Sender},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{DataExchange::COPYDATASTRUCT, LibraryLoader::*},
    UI::WindowsAndMessaging::*,
};

const WORK: u32 = WM_APP + 1;
const TIMER: usize = 1;
struct Query {
    pub text: String,
    pub max_results: usize,
    pub timeout_ms: u32,
    reply: Sender<Result<(Vec<Hit>, usize), String>>,
}
pub struct Client {
    sender: Sender<Query>,
    window: usize,
}
impl Client {
    pub fn start() -> Self {
        let (sender, receiver) = mpsc::channel();
        let (ready, window) = mpsc::sync_channel(1);
        std::thread::spawn(move || unsafe {
            let class_name = wide("MiniLauncher.Everything.IPC");
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: class_name.as_ptr(),
                ..zeroed()
            };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            let mut host = Box::new(Host {
                receiver,
                current: None,
                reply_id: 1,
            });
            if hwnd.is_null() {
                let _ = ready.send(0);
                return;
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut *host as *mut Host as isize);
            let _ = ready.send(hwnd as usize);
            let mut message: MSG = zeroed();
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if IsWindow(hwnd) != 0 {
                DestroyWindow(hwnd);
            }
        });
        Self {
            sender,
            window: window.recv().unwrap_or(0),
        }
    }
    pub fn query(&self, text: &str, max_results: usize) -> Result<(Vec<Hit>, usize), String> {
        let (reply, result) = mpsc::channel();
        if self.window == 0
            || self
                .sender
                .send(Query {
                    text: text.into(),
                    max_results,
                    timeout_ms: 1000,
                    reply,
                })
                .is_err()
            || unsafe { PostMessageW(self.window as HWND, WORK, 0, 0) } == 0
        {
            return Err("无法初始化 Everything IPC".into());
        }
        result
            .recv_timeout(std::time::Duration::from_millis(1400))
            .map_err(|_| "Everything 查询超时")?
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        if self.window != 0 {
            unsafe {
                PostMessageW(self.window as HWND, WM_CLOSE, 0, 0);
            }
        }
    }
}

pub struct Hit {
    pub title: String,
    pub path: String,
    pub directory: bool,
}
struct Host {
    receiver: Receiver<Query>,
    current: Option<Query>,
    reply_id: u32,
}
impl Host {
    fn finish(&mut self, result: Result<(Vec<Hit>, usize), String>) {
        if let Some(pending) = self.current.take() {
            let _ = pending.reply.send(result);
        }
    }
    unsafe fn query(&mut self, hwnd: HWND) {
        let Ok(request) = self.receiver.try_recv() else {
            return;
        };
        KillTimer(hwnd, TIMER);
        self.current = Some(request);
        let everything = FindWindowW(wide("EVERYTHING_TASKBAR_NOTIFICATION").as_ptr(), null());
        if everything.is_null() {
            self.finish(Err("未检测到 Everything 客户端，请先启动 Everything".into()));
            return;
        }
        let request = self.current.as_ref().unwrap();
        let timeout_ms = request.timeout_ms;
        self.reply_id = self.reply_id.wrapping_add(1).max(1);
        let mut payload = Vec::new();
        for value in [
            hwnd as usize as u32,
            self.reply_id,
            0,
            0,
            request.max_results as u32,
        ] {
            payload.extend(value.to_le_bytes());
        }
        for unit in request.text.encode_utf16().chain(Some(0)) {
            payload.extend(unit.to_le_bytes());
        }
        let copy = COPYDATASTRUCT {
            dwData: 2,
            cbData: payload.len() as u32,
            lpData: payload.as_mut_ptr() as _,
        };
        let mut result = 0usize;
        if SendMessageTimeoutW(
            everything,
            WM_COPYDATA,
            hwnd as usize,
            &copy as *const _ as isize,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            200,
            &mut result,
        ) == 0
            || result == 0
        {
            self.finish(Err("Everything IPC 不可用或没有响应".into()));
        } else {
            SetTimer(hwnd, TIMER, timeout_ms, None);
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Host;
    if pointer.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let host = &mut *pointer;
    match message {
        WORK => {
            host.query(hwnd);
            0
        }
        WM_COPYDATA if lparam != 0 => {
            let copy = &*(lparam as *const COPYDATASTRUCT);
            if copy.dwData != host.reply_id as usize || host.current.is_none() {
                return 0;
            }
            KillTimer(hwnd, TIMER);
            if copy.lpData.is_null() || copy.cbData > 8 * 1024 * 1024 {
                host.finish(Err("Everything 返回了无效数据".into()));
                return 1;
            }
            let bytes = std::slice::from_raw_parts(copy.lpData as *const u8, copy.cbData as usize);
            let limit = host.current.as_ref().unwrap().max_results;
            host.finish(parse_reply(bytes, limit));
            1
        }
        WM_TIMER => {
            KillTimer(hwnd, TIMER);
            host.finish(Err("Everything 查询超时，请重试".into()));
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
fn dword(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let value = bytes
        .get(offset..offset + 4)
        .ok_or("Everything 返回的数据被截断")?;
    Ok(u32::from_le_bytes(value.try_into().unwrap()))
}
fn string(bytes: &[u8], offset: usize, minimum: usize) -> Result<String, String> {
    if offset < minimum || !offset.is_multiple_of(2) {
        return Err("Everything 返回的字符串偏移无效".into());
    }
    let mut units = Vec::new();
    for chunk in bytes
        .get(offset..)
        .ok_or("Everything 字符串越界")?
        .as_chunks::<2>()
        .0
    {
        let unit = u16::from_le_bytes([chunk[0], chunk[1]]);
        if unit == 0 {
            return String::from_utf16(&units).map_err(|_| "Everything 返回了无效 Unicode".into());
        }
        units.push(unit);
        if units.len() > 32768 {
            break;
        }
    }
    Err("Everything 字符串缺少终止符".into())
}
fn parse_reply(bytes: &[u8], limit: usize) -> Result<(Vec<Hit>, usize), String> {
    let total = dword(bytes, 8)? as usize;
    let count = dword(bytes, 20)? as usize;
    if count > limit || count > 1000 {
        return Err("Everything 返回了过多结果".into());
    }
    let strings_start = 28 + count * 12;
    if bytes.len() < strings_start {
        return Err("Everything 返回的数据被截断".into());
    }
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let item = 28 + index * 12;
        let name = string(bytes, dword(bytes, item + 4)? as usize, strings_start)?;
        let directory = string(bytes, dword(bytes, item + 8)? as usize, strings_start)?;
        let path = PathBuf::from(directory)
            .join(&name)
            .to_string_lossy()
            .into_owned();
        let directory = dword(bytes, item)? & 1 != 0;
        entries.push(Hit {
            title: name,
            path,
            directory,
        });
    }
    Ok((entries, total))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_reply_is_decoded_and_invalid_offsets_are_rejected() {
        let mut bytes = Vec::new();
        let name: Vec<_> = "测试.txt"
            .encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        for value in [0u32, 1, 1, 0, 1, 1, 0, 0, 40, 40 + name.len() as u32] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend(name);
        bytes.extend(
            "C:\\文档"
                .encode_utf16()
                .chain(Some(0))
                .flat_map(u16::to_le_bytes),
        );
        let (items, total) = parse_reply(&bytes, 200).unwrap();
        assert_eq!(total, 1);
        assert_eq!(items[0].title, "测试.txt");
        bytes[32..36].copy_from_slice(&0xfffffff0u32.to_le_bytes());
        assert!(parse_reply(&bytes, 200).is_err());
        assert!(parse_reply(&[0u8; 16], 200).is_err());
    }
}
