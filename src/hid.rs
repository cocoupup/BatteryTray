// HID 枚举与同步式「写命令 / 收应答」事务。
use crate::ffi::*;
use std::ffi::c_void;
use std::ptr;

pub struct HidPath {
    pub path: Vec<u16>,
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub in_len: u16,
    /// 输出报表长度（0 表示只读接口，无法写命令）
    pub out_len: u16,
    /// Feature 报表长度（0 表示该接口不支持 feature report）
    pub feat_len: u16,
    /// 设备产品名（HidD_GetProductString），用于按型号识别新设备
    pub product: String,
}

impl HidPath {
    /// 归一化产品名，便于关键字匹配
    pub fn product_lower(&self) -> String {
        self.product.to_lowercase()
    }
}

fn product_of(h: HANDLE) -> String {
    let mut buf = [0u16; 128];
    let ok = unsafe { HidD_GetProductString(h, buf.as_mut_ptr() as *mut c_void, (buf.len() * 2) as u32) };
    if ok == 0 {
        return String::new();
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

fn open_path(path: &[u16], access: u32, flags: u32) -> HANDLE {
    unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null_mut(),
            OPEN_EXISTING,
            flags,
            ptr::null_mut(),
        )
    }
}

fn query_caps(path: &[u16]) -> Option<(u16, u16, u16, u16, u16)> {
    let h = open_path(path, 0, 0);
    if h == INVALID_HANDLE_VALUE {
        return None;
    }
    unsafe {
        let mut caps: HIDP_CAPS = std::mem::zeroed();
        let mut pp: *mut c_void = ptr::null_mut();
        let ok = HidD_GetPreparsedData(h, &mut pp) != 0 && HidP_GetCaps(pp, &mut caps) >= 0;
        if !pp.is_null() {
            HidD_FreePreparsedData(pp);
        }
        CloseHandle(h);
        if ok {
            Some((
                caps.UsagePage,
                caps.Usage,
                caps.InputReportByteLength,
                caps.OutputReportByteLength,
                caps.FeatureReportByteLength,
            ))
        } else {
            None
        }
    }
}

pub fn enumerate() -> Vec<HidPath> {
    let mut out = Vec::new();
    unsafe {
        let mut guid: GUID = std::mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        let set = SetupDiGetClassDevsW(&guid, ptr::null(), ptr::null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut buf = vec![0u8; 2048];
        let mut idx = 0u32;
        loop {
            let mut did: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            did.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(set, ptr::null_mut(), &guid, idx, &mut did) == 0 {
                break;
            }
            idx += 1;
            let cb = if std::mem::size_of::<usize>() == 8 { 8u32 } else { 6u32 };
            ptr::write_unaligned(buf.as_mut_ptr() as *mut u32, cb);
            let mut needed = 0u32;
            let mut ok = SetupDiGetDeviceInterfaceDetailW(
                set,
                &mut did,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                &mut needed,
                ptr::null_mut(),
            ) != 0;
            // 超长接口路径会先返回 ERROR_INSUFFICIENT_BUFFER 并给出所需大小：扩容重试一次，
            // 不再像以前那样静默跳过。上限 64 KiB，防御异常大的 needed。
            if !ok && needed as usize > buf.len() && needed as usize <= 64 * 1024 {
                buf.resize(needed as usize, 0);
                ptr::write_unaligned(buf.as_mut_ptr() as *mut u32, cb);
                needed = 0;
                ok = SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &mut did,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32,
                    &mut needed,
                    ptr::null_mut(),
                ) != 0;
            }
            if !ok {
                continue;
            }
            // 路径紧跟 cbSize 之后（偏移 4）
            let p = buf[4..].as_ptr() as *const u16;
            let max_units = (buf.len() - 4) / 2;
            let mut len = 0usize;
            while len < max_units && *p.add(len) != 0 {
                len += 1;
            }
            let mut path: Vec<u16> = std::slice::from_raw_parts(p, len).to_vec();
            path.push(0); // 必须补上结尾 0

            let h = open_path(&path, 0, 0);
            if h == INVALID_HANDLE_VALUE {
                continue;
            }
            let mut attrs: HIDD_ATTRIBUTES = std::mem::zeroed();
            attrs.Size = std::mem::size_of::<HIDD_ATTRIBUTES>() as u32;
            let ok = HidD_GetAttributes(h, &mut attrs) != 0;
            let product = if ok { product_of(h) } else { String::new() };
            CloseHandle(h);
            if !ok {
                continue;
            }
            let (page, usage, in_len, out_len, feat_len) = query_caps(&path).unwrap_or((0, 0, 0, 0, 0));
            out.push(HidPath {
                path: path.clone(),
                vid: attrs.VendorID,
                pid: attrs.ProductID,
                usage_page: page,
                usage,
                in_len,
                out_len,
                feat_len,
                product,
            });
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    out
}

// ---------------- 重叠 I/O 事务 ----------------

/// 一次打开句柄 + 配套事件。`read` / `write` 都在返回前把本次 OVERLAPPED 收尾
/// （正常完成，或取消并等到内核确认完成），所以 Drop 关句柄时不会有未完成的 I/O。
struct Io {
    h: HANDLE,
    ev: HANDLE,
}

impl Io {
    fn open(path: &[u16], access: u32) -> Option<Io> {
        let h = open_path(path, access, FILE_FLAG_OVERLAPPED);
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        let ev = unsafe { CreateEventW(ptr::null_mut(), 1, 0, ptr::null()) };
        if ev.is_null() {
            unsafe { CloseHandle(h) };
            return None;
        }
        Some(Io { h, ev })
    }

    /// 放弃本次操作：只取消本线程、本 OVERLAPPED 的 I/O，并等到它真正完成。
    /// 不等的话 OVERLAPPED 离开作用域后内核仍可能回写。
    unsafe fn abandon(&self, ov: *mut OVERLAPPED, got: &mut u32) {
        CancelIoEx(self.h, ov);
        GetOverlappedResult(self.h, ov, got, 1);
    }

    fn write(&self, buf: &[u8], wait_ms: u32) -> bool {
        unsafe {
            let mut ov: OVERLAPPED = std::mem::zeroed();
            ResetEvent(self.ev);
            ov.hEvent = self.ev;
            let started = WriteFile(self.h, buf.as_ptr(), buf.len() as u32, ptr::null_mut(), &mut ov);
            let mut wrote = 0u32;
            if started != 0 {
                return GetOverlappedResult(self.h, &mut ov, &mut wrote, 0) != 0
                    && wrote as usize == buf.len();
            }
            if GetLastError() != ERROR_IO_PENDING as u32 {
                return false;
            }
            if WaitForSingleObject(self.ev, wait_ms) == WAIT_OBJECT_0
                && GetOverlappedResult(self.h, &mut ov, &mut wrote, 0) != 0
            {
                return wrote as usize == buf.len();
            }
            self.abandon(&mut ov, &mut wrote);
            false
        }
    }

    /// 读一条 input report：Some(n) 成功；None 表示超时、出错或本次读未完成（均已收尾）。
    fn read(&self, buf: &mut [u8], wait_ms: u32) -> Option<usize> {
        unsafe {
            let mut ov: OVERLAPPED = std::mem::zeroed();
            ResetEvent(self.ev);
            ov.hEvent = self.ev;
            let started = ReadFile(self.h, buf.as_mut_ptr(), buf.len() as u32, ptr::null_mut(), &mut ov);
            let mut got = 0u32;
            if started != 0 {
                if GetOverlappedResult(self.h, &mut ov, &mut got, 0) == 0 {
                    return None;
                }
                return Some((got as usize).min(buf.len()));
            }
            if GetLastError() != ERROR_IO_PENDING as u32 {
                return None;
            }
            if WaitForSingleObject(self.ev, wait_ms) == WAIT_OBJECT_0 {
                if GetOverlappedResult(self.h, &mut ov, &mut got, 0) != 0 {
                    return Some((got as usize).min(buf.len()));
                }
                // 事件有信号但本次读没有成功拿到结果（被取消/出错）：不能直接重发，先收尾
            }
            self.abandon(&mut ov, &mut got);
            None
        }
    }
}

impl Drop for Io {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.ev);
            CloseHandle(self.h);
        }
    }
}

/// 发送一帧命令并等待符合预期的应答。
/// 键盘休眠时首帧常被丢弃，因此在 deadline_ms 窗口内周期性重发。
pub fn exchange(path: &[u16], frame: &[u8], accept: &dyn Fn(&[u8]) -> bool, deadline_ms: u32) -> Option<Vec<u8>> {
    let io = Io::open(path, GENERIC_READ | GENERIC_WRITE)?;
    let mut rx = vec![0u8; 256];
    let start = unsafe { GetTickCount64() };
    let elapsed = || (unsafe { GetTickCount64() } - start) as u32;
    loop {
        if elapsed() >= deadline_ms {
            return None;
        }
        io.write(frame, 300);
        let left = deadline_ms.saturating_sub(elapsed());
        if left == 0 {
            return None;
        }
        let until = unsafe { GetTickCount64() } + left.min(1400) as u64;
        loop {
            let now = unsafe { GetTickCount64() };
            if now >= until {
                break;
            }
            let wait = (until - now).min(u32::MAX as u64) as u32;
            match io.read(&mut rx, wait.max(1)) {
                Some(n) if n > 0 => {
                    let slice = &rx[..n];
                    if accept(slice) {
                        return Some(slice.to_vec());
                    }
                }
                _ => break,
            }
        }
        if elapsed() >= deadline_ms {
            return None;
        }
        unsafe { Sleep(380) };
    }
}

/// 逐步诊断一次 0x13/0x4A 事务，结果写入用户数据目录的 trace.txt（仅开发构建）。
#[cfg(debug_assertions)]
pub fn diagnose(path: &[u16]) {
    use std::io::Write;
    let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(crate::diag::debug_file("trace.txt"))
    else {
        return;
    };
    let Some(io) = Io::open(path, GENERIC_READ | GENERIC_WRITE) else {
        writeln!(f, "diag: open failed err={}", unsafe { GetLastError() }).ok();
        return;
    };
    writeln!(f, "diag: handle={:?}", io.h).ok();
    let mut rx = vec![0u8; 256];
    for round in 0..3 {
        let mut f20 = [0u8; 20];
        f20[0] = 0x13;
        f20[1] = 0x4A;
        let mut sum: u32 = 0;
        for b in f20.iter().take(19) {
            sum += *b as u32;
        }
        f20[19] = 0x55u32.wrapping_sub(sum & 0xFF) as u8;
        let wr = io.write(&f20, 500);
        writeln!(f, "diag{round}: writefile={} err={}", wr, unsafe { GetLastError() }).ok();
        match io.read(&mut rx, 900) {
            Some(n) if n > 0 => {
                writeln!(f, "diag{round}: got={} first={:02X?}", n, &rx[..n.min(8)]).ok();
                break;
            }
            _ => {
                writeln!(f, "diag{round}: timeout err={}", unsafe { GetLastError() }).ok();
            }
        }
    }
}

/// 读取一次 feature report（只读，不会改动设备状态）。
pub fn get_feature(path: &[u16], id: u8, len: usize) -> Option<Vec<u8>> {
    // 长度即 HID 报表上限：0 会让 buf[0] 越界，超过 512 不是合法报表
    if len == 0 || len > 512 {
        return None;
    }
    unsafe {
        let h = open_path(path, GENERIC_READ, 0);
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut buf = vec![0u8; len];
        buf[0] = id;
        let ok = HidD_GetFeature(h, buf.as_mut_ptr() as *mut c_void, len as u32);
        CloseHandle(h);
        if ok != 0 {
            Some(buf)
        } else {
            None
        }
    }
}

/// 写一次 feature report（SetFeature）。仅用于「查询类」命令：
/// 各厂商的 feature 通道有读写两类命令，写错一帧可能改掉 DPI / 灯效 / 配对，
/// 因此这里只被各协议的只读查询帧调用。
pub fn set_feature(path: &[u16], data: &[u8]) -> bool {
    unsafe {
        let mut h = open_path(path, GENERIC_READ | GENERIC_WRITE, 0);
        if h == INVALID_HANDLE_VALUE {
            h = open_path(path, GENERIC_WRITE, 0);
        }
        if h == INVALID_HANDLE_VALUE {
            return false;
        }
        let ok = HidD_SetFeature(h, data.as_ptr() as *const c_void, data.len() as u32);
        CloseHandle(h);
        ok != 0
    }
}

/// 只发一帧，然后在 deadline 内等匹配的 input report。
/// 与 `exchange` 的区别：不重发。适合「发一次、设备自己回」的协议（HID++ / Razer / Semico 等），
/// 避免重发把设备的应答节奏打乱（迟到的回包会被当成下一条请求的答案）。
pub fn exchange1(
    path: &[u16],
    frame: &[u8],
    accept: &dyn Fn(&[u8]) -> bool,
    deadline_ms: u32,
) -> Option<Vec<u8>> {
    let io = Io::open(path, GENERIC_READ | GENERIC_WRITE)?;
    // 异步句柄上 WriteFile 返回 0 只表示「已排队」（ERROR_IO_PENDING=997），不是失败，
    // 由 Io::write 负责等完成并区分真正失败。
    if !io.write(frame, 300) {
        return None;
    }
    let mut rx = vec![0u8; 256];
    let start = unsafe { GetTickCount64() };
    loop {
        let elapsed = (unsafe { GetTickCount64() } - start) as u32;
        if elapsed >= deadline_ms {
            return None;
        }
        // 不匹配的回包丢弃后继续在同一截止时间内等下一条；读超时/失败直接结束
        match io.read(&mut rx, deadline_ms - elapsed) {
            Some(n) if n > 0 => {
                let slice = &rx[..n];
                if accept(slice) {
                    return Some(slice.to_vec());
                }
            }
            _ => return None,
        }
    }
}

/// 被动监听 input report：不改设备状态，只看接收器主动上报了什么。
/// 用于寻找「电量就在数据包里」的型号——动一下鼠标/敲一下键盘，包里字段会变。
pub fn sniff(path: &[u16], seconds: u32) -> Vec<(u32, Vec<u8>)> {
    let mut out = Vec::new();
    let Some(io) = Io::open(path, GENERIC_READ) else {
        return out;
    };
    let mut rx = vec![0u8; 512];
    let start = unsafe { GetTickCount64() };
    let until = start + seconds as u64 * 1000;
    loop {
        let now = unsafe { GetTickCount64() };
        if now >= until {
            break;
        }
        let wait = ((until - now).min(900)) as u32;
        if let Some(n) = io.read(&mut rx, wait.max(1)) {
            if n > 0 {
                let t = (unsafe { GetTickCount64() } - start) as u32;
                out.push((t, rx[..n].to_vec()));
                if out.len() >= 40 {
                    break;
                }
            }
        }
    }
    out
}

/// 扫描 feature report：ID 0x00..0xFF，返回非全零的应答。
/// feature 读取是只读操作，不会改动设备状态或配置。
pub fn scan_features(path: &[u16], len: usize) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    if len == 0 || len > 512 {
        return out;
    }
    for id in 0u8..=0xFF {
        if let Some(v) = get_feature(path, id, len) {
            if v.iter().skip(1).any(|x| *x != 0) {
                out.push((id, v));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_feature_rejects_invalid_length_before_opening() {
        // 不应触碰句柄或设备：长度非法在 open_path 之前就返回
        assert!(get_feature(&[0u16], 0, 0).is_none());
        assert!(get_feature(&[0u16], 0, 513).is_none());
        assert!(get_feature(&[0u16], 0, usize::MAX).is_none());
    }
}
