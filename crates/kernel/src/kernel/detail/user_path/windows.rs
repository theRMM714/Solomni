//! 目的：用户级 PATH 的真实实现——读写 HKCU\Environment 的 `Path`，并广播 WM_SETTINGCHANGE。
//! 管：注册表类型（REG_SZ / REG_EXPAND_SZ）的原样保持、UTF-16 编解码与一次尽力广播。
//! 不管：PATH 该不该改、怎么分段去重（在 system 能力便携维护的 path 纯函数里）；测试不碰真实 HKCU（替身实现 UserPath）。
//! 联动：system 能力的便携维护只依赖端口；本文件是端口在 Windows 上的唯一实现。

use crate::kernel::ports::{PathValue, UserPath};
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ, REG_SZ, RegCloseKey,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};

/// 目的：环境变量所在的键与值名（用户级，不改系统级 PATH）。
const ENV_KEY: &str = "Environment";
const PATH_VALUE: &str = "Path";

/// 目的：HKCU\Environment 的实现（不需要管理员）。
pub struct WindowsUserPath;

impl WindowsUserPath {
    pub fn new() -> Self {
        Self
    }
}

impl Default for WindowsUserPath {
    fn default() -> Self {
        Self::new()
    }
}

/// 目的：Rust 字符串 → 以 NUL 结尾的 UTF-16（Win32 的 LPCWSTR）。
fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// 目的：裸缓冲区 → Rust 字符串；注册表里可能多的尾部 NUL 一并去掉。
fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

impl UserPath for WindowsUserPath {
    fn read(&self) -> Result<PathValue, String> {
        let key = wide(ENV_KEY);
        let mut hkey = std::ptr::null_mut();
        // SAFETY: key 是 NUL 结尾宽串且调用期间存活；HKEY_CURRENT_USER 是系统预定义键，
        // 恒有效且无需关闭；&mut hkey 指向本栈上已置 null 的局部，成功时由 API 写入新键句柄，
        // rc 检查通过后才使用它。
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                0,
                KEY_QUERY_VALUE,
                &mut hkey,
            )
        };
        if rc != 0 {
            return Err(format!("打开 HKCU\\Environment 失败（错误码 {rc}）"));
        }
        let name = wide(PATH_VALUE);
        let mut ty: u32 = 0;
        let mut size: u32 = 0;
        // SAFETY: hkey 是上一步成功打开的键；name 是存活的 NUL 结尾宽串；lpReserved 传 null
        // 为契约允许；&mut ty / &mut size 指向本栈局部。lpData=null 配非空 lpcbData 是
        // RegQueryValueExW 文档规定的「只查长度」用法，API 不写数据缓冲。
        let rc = unsafe {
            RegQueryValueExW(
                hkey,
                name.as_ptr(),
                std::ptr::null(),
                &mut ty,
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if rc != 0 {
            // SAFETY: hkey 已成功打开且尚未关闭，此出口之后不再使用。
            unsafe { RegCloseKey(hkey) };
            // 值不存在 = 空 PATH（调用方会在末尾追加我们那段）。
            if rc == 2 {
                return Ok(PathValue {
                    text: String::new(),
                    expand: false,
                });
            }
            return Err(format!("读用户 PATH 长度失败（错误码 {rc}）"));
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2).max(1)];
        let mut got = size;
        // SAFETY: hkey 有效、name 是存活的 NUL 结尾宽串；buf 按首查 size 向上取整分配
        // (size+1)/2 个 u16（至少 1 个），容量字节数恒 ≥ size；got=size 告知 API 缓冲字节数，
        // 写入不超过 got 字节，故无论值类型与奇偶都不会越界。
        let rc = unsafe {
            RegQueryValueExW(
                hkey,
                name.as_ptr(),
                std::ptr::null(),
                &mut ty,
                buf.as_mut_ptr() as *mut u8,
                &mut got,
            )
        };
        // SAFETY: hkey 已成功打开且尚未关闭；无论读取成败都在此关闭恰好一次，此后不再使用。
        unsafe { RegCloseKey(hkey) };
        if rc != 0 {
            return Err(format!("读用户 PATH 失败（错误码 {rc}）"));
        }
        let expand = match ty {
            REG_EXPAND_SZ => true,
            REG_SZ => false,
            other => {
                return Err(format!(
                    "用户 PATH 的类型不是 REG_SZ/REG_EXPAND_SZ（收到 {other}），不敢改写"
                ));
            }
        };
        buf.truncate(got as usize / 2);
        Ok(PathValue {
            text: from_wide(&buf),
            expand,
        })
    }

    fn write(&self, value: &PathValue) -> Result<(), String> {
        let key = wide(ENV_KEY);
        let mut hkey = std::ptr::null_mut();
        // SAFETY: key 是存活的 NUL 结尾宽串；HKEY_CURRENT_USER 是预定义键恒有效；
        // &mut hkey 指向本栈已置 null 的局部，rc 检查通过后才使用 API 写入的句柄。
        let rc =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) };
        if rc != 0 {
            return Err(format!("打开 HKCU\\Environment 失败（错误码 {rc}）"));
        }
        let name = wide(PATH_VALUE);
        let data = wide(&value.text);
        let ty = if value.expand { REG_EXPAND_SZ } else { REG_SZ };
        // SAFETY: hkey 以 KEY_SET_VALUE 成功打开；name 与 data 都是存活的 NUL 结尾宽串，
        // data 指针按字节长度 data.len()*2 传入（含尾部 NUL，REG_SZ/REG_EXPAND_SZ 的写法要求），
        // 指针与长度在同步调用期间匹配且有效。
        let rc = unsafe {
            RegSetValueExW(
                hkey,
                name.as_ptr(),
                0,
                ty,
                data.as_ptr() as *const u8,
                (data.len() * 2) as u32,
            )
        };
        // SAFETY: hkey 已成功打开且尚未关闭，此处关闭恰好一次，此后不再使用。
        unsafe { RegCloseKey(hkey) };
        if rc != 0 {
            return Err(format!("写用户 PATH 失败（错误码 {rc}）"));
        }
        Ok(())
    }

    fn broadcast(&self) -> Result<(), String> {
        // 目的：让资源管理器与之后新起的进程重新读环境块；没有窗口回应不算失败（改变量本身已生效）。
        let param = wide("Environment");
        let mut result: usize = 0;
        // SAFETY: param 是存活的 NUL 结尾宽串 "Environment"；WM_SETTINGCHANGE 契约要求
        // wParam=0 时 lParam 指向该串，指针在同步调用期间有效；HWND_BROADCAST 是系统预定义
        // 广播伪句柄；SMTO_ABORTIFHUNG 加 5000ms 超时保证调用必然返回，&mut result 指向本栈局部。
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST as HWND,
                WM_SETTINGCHANGE,
                0 as WPARAM,
                param.as_ptr() as LPARAM,
                SMTO_ABORTIFHUNG,
                5000,
                &mut result,
            );
        }
        Ok(())
    }
}
