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
            if SetupDiGetDeviceInterfaceDetailW(
                set,
                &mut did,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                &mut needed,
                ptr::null_mut(),
            ) == 0
            {
                continue;
            }
            // 路径紧跟 cbSize 之后（偏移 4）
            let p = buf[4..].as_ptr() as *const u16;
            let mut len = 0usize;
            while len * 2 < 2044 && *p.add(len) != 0 {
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

/// 发送一帧命令并等待符合预期的应答。
/// 键盘休眠时首帧常被丢弃，因此在 deadline_ms 窗口内周期性重发。
pub fn exchange(path: &[u16], frame: &[u8], accept: &dyn Fn(&[u8]) -> bool, deadline_ms: u32) -> Option<Vec<u8>> {
    unsafe {
        let h = open_path(path, GENERIC_READ | GENERIC_WRITE, FILE_FLAG_OVERLAPPED);
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        let ev = CreateEventW(ptr::null_mut(), 1, 0, ptr::null());
        let mut rx = vec![0u8; 256];
        let start = GetTickCount64();
        let mut result = None;

        loop {
            let mut ro: OVERLAPPED = std::mem::zeroed();
            ro.hEvent = ev;
            let rb = ReadFile(h, rx.as_mut_ptr(), rx.len() as u32, ptr::null_mut(), &mut ro);

            let mut wo: OVERLAPPED = std::mem::zeroed();
            let wev = CreateEventW(ptr::null_mut(), 1, 0, ptr::null());
            wo.hEvent = wev;
            WriteFile(h, frame.as_ptr(), frame.len() as u32, ptr::null_mut(), &mut wo);
            WaitForSingleObject(wev, 300);
            CloseHandle(wev);

            let elapsed = (GetTickCount64() - start) as u32;
            if elapsed >= deadline_ms {
                CancelIo(h);
                break;
            }
            let budget = (deadline_ms - elapsed).min(1400);
            let w = if rb != 0 { 0 } else { WaitForSingleObject(ev, budget) };

            let mut got = 0u32;
            let mut done = false;
            if w == 0 {
                GetOverlappedResult(h, &mut ro, &mut got, 0);
            } else {
                CancelIo(h);
                GetOverlappedResult(h, &mut ro, &mut got, 1);
            }
            if got > 0 {
                let slice = &rx[..got as usize];
                if accept(slice) {
                    result = Some(slice.to_vec());
                    done = true;
                }
            }
            if done {
                break;
            }
            Sleep(380);
        }
        CloseHandle(ev);
        CloseHandle(h);
        result
    }
}

/// 逐步诊断一次 0x13/0x4A 事务，结果写入 trace.txt。
pub fn diagnose(path: &[u16]) {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open("trace.txt").unwrap();
    unsafe {
        let h = open_path(path, GENERIC_READ | GENERIC_WRITE, FILE_FLAG_OVERLAPPED);
        writeln!(f, "diag: handle={:?} err={}", h, GetLastError()).ok();
        if h == INVALID_HANDLE_VALUE {
            return;
        }
        let ev = CreateEventW(ptr::null_mut(), 1, 0, ptr::null());
        let mut rx = vec![0u8; 256];
        for round in 0..3 {
            let mut ro: OVERLAPPED = std::mem::zeroed();
            ro.hEvent = ev;
            let rr = ReadFile(h, rx.as_mut_ptr(), rx.len() as u32, ptr::null_mut(), &mut ro);
            writeln!(f, "diag{round}: readfile={} err={}", rr, GetLastError()).ok();

            let mut f20 = [0u8; 20];
            f20[0] = 0x13;
            f20[1] = 0x4A;
            let mut sum: u32 = 0;
            for b in f20.iter().take(19) {
                sum += *b as u32;
            }
            f20[19] = 0x55u32.wrapping_sub(sum & 0xFF) as u8;
            let mut wo: OVERLAPPED = std::mem::zeroed();
            let wev = CreateEventW(ptr::null_mut(), 1, 0, ptr::null());
            wo.hEvent = wev;
            let wr = WriteFile(h, f20.as_ptr(), 20, ptr::null_mut(), &mut wo);
            writeln!(f, "diag{round}: writefile={} err={} wev={}", wr, GetLastError(), WaitForSingleObject(wev, 500)).ok();
            CloseHandle(wev);

            let w1 = WaitForSingleObject(ev, 900);
            let mut got = 0u32;
            let ok = GetOverlappedResult(h, &mut ro, &mut got, 0);
            writeln!(f, "diag{round}: wait={} getov={} got={} first={:02X?}", w1, ok, got, &rx[..got.min(8) as usize]).ok();
            if got > 0 {
                break;
            }
            CancelIo(h);
        }
        CloseHandle(ev);
        CloseHandle(h);
    }
}

/// 读取一次 feature report（只读，不会改动设备状态）。
pub fn get_feature(path: &[u16], id: u8, len: usize) -> Option<Vec<u8>> {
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
    unsafe {
        let h = open_path(path, GENERIC_READ | GENERIC_WRITE, FILE_FLAG_OVERLAPPED);
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        let ev = CreateEventW(ptr::null_mut(), 1, 0, ptr::null());
        let mut rx = vec![0u8; 256];
        let mut result = None;

        let mut wo: OVERLAPPED = std::mem::zeroed();
        let wev = CreateEventW(ptr::null_mut(), 1, 0, ptr::null());
        wo.hEvent = wev;
        // 异步句柄上 WriteFile 返回 0 只表示「已排队」（ERROR_IO_PENDING=997），不是失败：
        // 必须等事件再取 GetOverlappedResult，否则每次都会在 0ms 直接放弃。
        WriteFile(h, frame.as_ptr(), frame.len() as u32, ptr::null_mut(), &mut wo);
        WaitForSingleObject(wev, 300);
        let mut wrote = 0u32;
        let write_ok = GetOverlappedResult(h, &mut wo, &mut wrote, 0) != 0;
        CloseHandle(wev);

        let start = GetTickCount64();
        if write_ok {
            loop {
                let elapsed = (GetTickCount64() - start) as u32;
                if elapsed >= deadline_ms {
                    break;
                }
                let mut ro: OVERLAPPED = std::mem::zeroed();
                ro.hEvent = ev;
                let rb = ReadFile(h, rx.as_mut_ptr(), rx.len() as u32, ptr::null_mut(), &mut ro);
                let budget = deadline_ms - elapsed;
                let w = if rb != 0 { 0 } else { WaitForSingleObject(ev, budget) };
                let mut got = 0u32;
                if w == 0 {
                    GetOverlappedResult(h, &mut ro, &mut got, 0);
                } else {
                    CancelIo(h);
                    GetOverlappedResult(h, &mut ro, &mut got, 1);
                }
                if got > 0 {
                    let slice = &rx[..got as usize];
                    if accept(slice) {
                        result = Some(slice.to_vec());
                        break;
                    }
                } else if w != 0 {
                    break;
                }
            }
        }
        CloseHandle(ev);
        CloseHandle(h);
        result
    }
}

/// 被动监听 input report：不改设备状态，只看接收器主动上报了什么。
/// 用于寻找「电量就在数据包里」的型号——动一下鼠标/敲一下键盘，包里字段会变。
pub fn sniff(path: &[u16], seconds: u32) -> Vec<(u32, Vec<u8>)> {
    let mut out = Vec::new();
    unsafe {
        let h = open_path(path, GENERIC_READ, FILE_FLAG_OVERLAPPED);
        if h == INVALID_HANDLE_VALUE {
            return out;
        }
        let ev = CreateEventW(ptr::null_mut(), 1, 0, ptr::null());
        let mut rx = vec![0u8; 512];
        let start = GetTickCount64();
        while (GetTickCount64() - start) < seconds as u64 * 1000 {
            let mut ro: OVERLAPPED = std::mem::zeroed();
            ro.hEvent = ev;
            let rb = ReadFile(h, rx.as_mut_ptr(), rx.len() as u32, ptr::null_mut(), &mut ro);
            let w = if rb != 0 { 0 } else { WaitForSingleObject(ev, 900) };
            let mut got = 0u32;
            if w == 0 {
                GetOverlappedResult(h, &mut ro, &mut got, 0);
            } else {
                CancelIo(h);
                GetOverlappedResult(h, &mut ro, &mut got, 1);
            }
            if got > 0 {
                let t = (GetTickCount64() - start) as u32;
                out.push((t, rx[..got as usize].to_vec()));
                if out.len() >= 40 {
                    break;
                }
            }
        }
        CloseHandle(ev);
        CloseHandle(h);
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
