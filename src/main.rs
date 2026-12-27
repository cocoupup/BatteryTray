#![windows_subsystem = "windows"]

mod bt;
mod canvas;
mod diag;
mod ffi;
mod hid;
mod hidpp;
mod profiles;
mod rules;

use canvas::{cov, sdf_round_rect, Surface};
use ffi::*;
use std::ffi::c_void;
use std::ptr;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;

const WM_TRAY: u32 = WM_APP + 1;
const WM_REFRESHED: u32 = WM_APP + 2;
/// 诊断日志生成完毕（后台线程 → UI 线程）
const WM_DIAG_DONE: u32 = WM_APP + 3;

const CARD_FG: (u8, u8, u8) = (20, 20, 20); // #141414

/// 版本号取自 Cargo.toml：右键菜单「当前版本」和诊断日志抬头共用，随发版自动更新
pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 反馈收集表，与 FEEDBACK.md、README 里是同一个链接
const FEEDBACK_URL: &str = "https://docs.qq.com/form/page/DV0tycVFadE14ZXhK";

struct DevState {
    label: String,
    level: Option<u8>,
    charging: bool,
    present: bool,
    updated: u64,
    source: Option<(u16, u16)>,
    low_notified: bool,
    /// 本轮充电在未满时见过充电态：设备充满后可能立刻把充电位清掉，靠它判断「充上来的」。
    charge_seen: bool,
    full_notified: bool,
}

impl DevState {
    fn new(label: &str) -> DevState {
        DevState {
            label: label.to_string(),
            level: None,
            charging: false,
            present: false,
            updated: 0,
            source: None,
            low_notified: false,
            charge_seen: false,
            full_notified: false,
        }
    }
}

struct Snapshot {
    kb: DevState,
    ms: DevState,
}

/// 墙钟毫秒。`updated` 会写进 last.txt，必须跨重启仍然可比；
/// GetTickCount64 每次开机归零，旧值会比新值大，被当成「刚刚更新」。
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 超过这个时间没有成功读数，卡片把百分比标成「?」，不让旧值冒充实时值。
const STALE_MS: u64 = 5 * 60 * 1000;
const LOW_BATTERY_PERCENT: u8 = 20;
const LOW_BATTERY_RESET_PERCENT: u8 = 25;
const FULL_CHARGE_PERCENT: u8 = 100;
/// 电量掉到这条线以下才算开始新一轮充电，避免在 99%/100% 之间抖动时反复提醒。
const FULL_CHARGE_RESET_PERCENT: u8 = 95;

fn is_stale(d: &DevState, now: u64) -> bool {
    d.level.is_some() && now.saturating_sub(d.updated) > STALE_MS
}

struct LowBatteryAlert {
    name: String,
    level: u8,
}

fn device_mut(s: &mut Snapshot, slot: usize) -> &mut DevState {
    if slot == 0 { &mut s.kb } else { &mut s.ms }
}

fn clear_missing_charge_source(d: &mut DevState, present: &[(u16, u16)]) -> bool {
    if !d.charging {
        return false;
    }
    let Some(source) = d.source else {
        return false;
    };
    if present.contains(&source) {
        return false;
    }
    d.charging = false;
    true
}

/// 消费本轮的新低电量事件。状态带滞回：必须充过电、离线或回到 25% 以上才会复位，
/// 避免电量在 19% 和 21% 之间波动时反复提醒。
fn take_low_battery_alerts(s: &mut Snapshot, now: u64) -> Vec<LowBatteryAlert> {
    let mut alerts = Vec::new();
    for (slot, kind) in [(0, "键盘"), (1, "鼠标")] {
        let d = device_mut(s, slot);
        let Some(level) = d.level else {
            d.low_notified = false;
            continue;
        };
        if !d.present || d.charging || level >= LOW_BATTERY_RESET_PERCENT || is_stale(d, now) {
            d.low_notified = false;
            continue;
        }
        if level > LOW_BATTERY_PERCENT || d.low_notified {
            continue;
        }
        let name = device_display_name(d, kind);
        d.low_notified = true;
        alerts.push(LowBatteryAlert { name, level });
    }
    alerts
}

fn device_display_name(d: &DevState, kind: &str) -> String {
    let label = d.label.trim();
    if label.is_empty() || label == kind {
        kind.to_string()
    } else {
        format!("{kind}（{label}）")
    }
}

struct FullChargeAlert {
    name: String,
    level: u8,
}

/// 消费本轮的新充满电事件。一轮充电只提醒一次：设备充满后可能立刻把充电位清掉，
/// 所以只要在未满时见过充电态就认；电量掉到 95% 以下或设备离线后才复位。
fn take_full_charge_alerts(s: &mut Snapshot, now: u64) -> Vec<FullChargeAlert> {
    let mut alerts = Vec::new();
    for (slot, kind) in [(0, "键盘"), (1, "鼠标")] {
        let d = device_mut(s, slot);
        let Some(level) = d.level else {
            d.charge_seen = false;
            d.full_notified = false;
            continue;
        };
        if !d.present
            || is_stale(d, now)
            || level < FULL_CHARGE_RESET_PERCENT
            || (!d.charging && level < FULL_CHARGE_PERCENT)
        {
            d.charge_seen = false;
            d.full_notified = false;
            continue;
        }
        if d.charging && level < FULL_CHARGE_PERCENT {
            d.charge_seen = true;
        }
        if level < FULL_CHARGE_PERCENT || d.full_notified || !d.charge_seen {
            continue;
        }
        let name = device_display_name(d, kind);
        d.full_notified = true;
        d.charge_seen = false;
        alerts.push(FullChargeAlert { name, level });
    }
    alerts
}

fn copy_wide(dst: &mut [u16], value: &str) {
    let src = wide(value);
    let len = src.len().min(dst.len());
    dst[..len].copy_from_slice(&src[..len]);
    if len == dst.len() {
        dst[len - 1] = 0;
    }
}

fn low_battery_message(alerts: &[LowBatteryAlert]) -> String {
    let devices: Vec<String> = alerts
        .iter()
        .map(|a| format!("{}电量仅剩 {}%", a.name, a.level))
        .collect();
    format!("{}，建议尽快充电。", devices.join("，"))
}

fn show_notification(title: &str, message: &str, flags: u32) {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = unsafe { TRAY_HWND };
    nid.uID = 1;
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = flags;
    copy_wide(&mut nid.szInfoTitle, title);
    copy_wide(&mut nid.szInfo, message);
    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &mut nid);
    }
}

/// 被动监听前提示用户动手：不操作设备，接收器不会发包，这一节就白跑。
/// 自动化场景用 `--diag --no-prompt` 跳过弹窗。
pub(crate) fn prompt_operate_devices(seconds: u32) {
    let text = wide(&format!(
        "接下来 {seconds} 秒会监听设备回包。\n\n点「确定」后请立即摇动鼠标、敲几下键盘，否则接收器不会发包。"
    ));
    let title = wide("BatteryTray · 设备检测");
    unsafe {
        MessageBoxW(
            ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONINFORMATION | MB_TOPMOST,
        );
    }
}

fn show_low_battery_notification(message: &str) {
    show_notification("BatteryTray · 低电量提醒", message, NIIF_WARNING);
}

fn full_charge_message(alerts: &[FullChargeAlert]) -> String {
    let devices: Vec<String> = alerts
        .iter()
        .map(|a| format!("{}已充满 {}%", a.name, a.level))
        .collect();
    format!("{}，可以拔掉充电线了。", devices.join("，"))
}

fn maybe_notify_low_battery() {
    let alerts = {
        let mut s = snap().lock().unwrap();
        take_low_battery_alerts(&mut s, now_ms())
    };
    if alerts.is_empty() {
        return;
    }
    let message = low_battery_message(&alerts);
    show_low_battery_notification(&message);
}

fn maybe_notify_full_charge() {
    let alerts = {
        let mut s = snap().lock().unwrap();
        take_full_charge_alerts(&mut s, now_ms())
    };
    if alerts.is_empty() {
        return;
    }
    let message = full_charge_message(&alerts);
    show_notification("BatteryTray · 充满提醒", &message, NIIF_INFO);
}

fn maybe_notify_battery_alerts() {
    maybe_notify_low_battery();
    maybe_notify_full_charge();
}

static SNAP: OnceLock<Mutex<Snapshot>> = OnceLock::new();
/// 后台线程的任务。诊断日志排在刷新线程里做：两边若同时向设备发帧，会互相抢应答。
enum Job {
    Refresh,
    Diagnose,
}

static TX: OnceLock<Mutex<Option<Sender<Job>>>> = OnceLock::new();

static mut TRAY_HWND: HWND = ptr::null_mut();
static mut CARD_HWND: HWND = ptr::null_mut();
static mut ICON: HICON = ptr::null_mut();
/// 托盘图标是否已加入通知栏；NIM_ADD 失败时由 WM_TIMER 重试，不把静默失败变成无图标常驻
static mut TRAY_ADDED: bool = false;
static mut CARD_VISIBLE: bool = false;
static mut ICON_RECT: [i32; 4] = [0; 4];
static mut CARD_ANCHOR: (i32, i32) = (0, 0);
static mut MENU_OPEN: bool = false; // 右键菜单打开中，禁止弹卡片
static mut SUPPRESS: bool = false; // 菜单关闭后，需先离开图标才恢复
static mut DPI: f32 = 1.0;

fn snap() -> &'static Mutex<Snapshot> {
    SNAP.get_or_init(|| Mutex::new(Snapshot { kb: DevState::new("键盘"), ms: DevState::new("鼠标") }))
}

// ---------------- 设备读数 ----------------

/// 蓝牙通道兜底：HID 私有报表读不到时（例如设备直接走蓝牙），
/// 读系统缓存的蓝牙电量属性。20 秒一次，避免频繁枚举设备树。
fn bt_devices() -> Vec<bt::BtDev> {
    static CACHE: OnceLock<Mutex<(u64, Vec<bt::BtDev>)>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new((0, Vec::new())));
    let mut g = cache.lock().unwrap();
    let now = unsafe { GetTickCount64() };
    if now.saturating_sub(g.0) > 20_000 {
        g.1 = bt::list();
        g.0 = now;
    }
    g.1.clone()
}

/// 从同一份蓝牙快照里给两个槽位分配兜底电量：先给键盘挑，挑中的设备对鼠标不可再选，
/// 避免同一台蓝牙设备同时被填进键盘和鼠标两个槽位（`kb_needs`/`ms_needs` 表示该槽位需要兜底）。
fn bt_fallback_pair(
    devs: &[bt::BtDev],
    kb_hints: &[&str],
    ms_hints: &[&str],
    kb_needs: bool,
    ms_needs: bool,
) -> (Option<(u8, bool)>, Option<(u8, bool)>) {
    let find = |hints: &[&str], taken: &[usize]| -> Option<usize> {
        devs.iter().enumerate().find_map(|(i, d)| {
            if taken.contains(&i) {
                return None;
            }
            let n = d.name.to_lowercase();
            if hints.iter().any(|h| n.contains(h)) {
                Some(i)
            } else {
                None
            }
        })
    };
    let mut taken: Vec<usize> = Vec::new();
    let mut kb = None;
    let mut ms = None;
    if kb_needs {
        if let Some(i) = find(kb_hints, &taken) {
            kb = Some((devs[i].level, false));
            taken.push(i);
        }
    }
    if ms_needs {
        if let Some(i) = find(ms_hints, &taken) {
            ms = Some((devs[i].level, false));
            taken.push(i);
        }
    }
    (kb, ms)
}

const KB_BT_HINTS: &[&str] = &["mini60", "mini 60", "aula", "狼蛛"];
const MS_BT_HINTS: &[&str] = &["atk", "dragonfly", "蜻蜓"];

fn refresh_once() {
    let devices = hid::enumerate();
    let (kb_b, ms_b) = profiles::resolve(&devices);
    let now = now_ms();

    let mut kb_res = kb_b.as_ref().and_then(|b| profiles::read(b.proto, &b.path, b.alt.as_deref(), b.slot, b.sub, b.feat_len));
    let mut ms_res = ms_b.as_ref().and_then(|b| profiles::read(b.proto, &b.path, b.alt.as_deref(), b.slot, b.sub, b.feat_len));
    let mut kb_bt = false;
    let mut ms_bt = false;

    let kb_needs_bt = kb_res.is_none();
    let ms_needs_bt = ms_res.is_none();
    if kb_needs_bt || ms_needs_bt {
        let devs = bt_devices();
        let (kb_fb, ms_fb) = bt_fallback_pair(&devs, KB_BT_HINTS, MS_BT_HINTS, kb_needs_bt, ms_needs_bt);
        if let Some((lvl, chg)) = kb_fb {
            kb_res = Some((lvl, chg));
            kb_bt = true;
        }
        if let Some((lvl, chg)) = ms_fb {
            ms_res = Some((lvl, chg));
            ms_bt = true;
        }
    }

    let kb_present = kb_b.is_some() || kb_bt;
    let ms_present = ms_b.is_some() || ms_bt;

    if let Ok(mut s) = snap().lock() {
        if let Some(b) = &kb_b {
            s.kb.label = b.name.to_string();
            s.kb.source = Some((b.vid, b.pid));
        }
        if let Some(b) = &ms_b {
            s.ms.label = b.name.to_string();
            s.ms.source = Some((b.vid, b.pid));
        }
        s.kb.present = kb_present;
        if let Some((lvl, chg)) = kb_res {
            s.kb.level = Some(lvl);
            s.kb.charging = chg;
            s.kb.updated = now;
        } else if !kb_present {
            s.kb.level = None;
            s.kb.charging = false;
            s.kb.source = None;
        }
        s.ms.present = ms_present;
        if let Some((lvl, chg)) = ms_res {
            s.ms.level = Some(lvl);
            s.ms.charging = chg;
            s.ms.updated = now;
        } else if !ms_present {
            s.ms.level = None;
            s.ms.charging = false;
            s.ms.source = None;
        }
    }
}




/// 向键盘接收器发送指定命令字节并打印原始应答：开发者调试入口，可发送任意命令字节，
/// 并非只读。只在 debug 构建（cargo run）中编译；发布构建由 DEV_ONLY_ARGS 直接拒绝。
#[cfg(debug_assertions)]
fn kb_cmd(cmd: u8) {
    let mut out = String::new();
    let devices = hid::enumerate();
    match profiles::resolve(&devices).0 {
        Some(kb) => {
            out.push_str(&format!("device: {} {:04X}:{:04X} proto={}\n", kb.name, kb.vid, kb.pid, kb.proto.tag()));
            for round in 0..3 {
                let f = profiles::compx_frame(cmd);
                match hid::exchange(&kb.path, &f, &|_: &[u8]| true, 900) {
                    Some(v) => out.push_str(&format!("cmd {:02X} round {}: {:02X?}\n", cmd, round, &v[..])),
                    None => out.push_str(&format!("cmd {:02X} round {}: timeout\n", cmd, round)),
                }
                thread::sleep(std::time::Duration::from_millis(600));
            }
        }
        None => out.push_str("no keyboard path\n"),
    }
    let _ = std::fs::write("kbcmd.txt", out);
}

/// 扫描 feature report，寻找比 0x4A 更细的电量数据（只读，仅 debug 构建）。
#[cfg(debug_assertions)]
fn kb_feat() {
    let mut out = String::new();
    let devices = hid::enumerate();
    if let Some(kb) = profiles::resolve(&devices).0 {
        for d in devices.iter().filter(|d| d.vid == kb.vid && d.pid == kb.pid) {
            out.push_str(&format!("\n== page={:04X} usage={:04X} in={}\n", d.usage_page, d.usage, d.in_len));
            for id in 0u8..0x20 {
                if let Some(v) = hid::get_feature(&d.path, id, 24) {
                    if v.iter().skip(1).any(|x| *x != 0) {
                        out.push_str(&format!("  id {:02X}: {:02X?}\n", id, &v[..]));
                    }
                }
            }
        }
    } else {
        out.push_str("no keyboard path\n");
    }
    let _ = std::fs::write("kbfeat.txt", out);
}

/// 连续读取键盘原始应答，用于核对电量字段是否可信（仅 debug 构建）。
#[cfg(debug_assertions)]
fn kb_raw() {
    let mut out = String::new();
    let devices = hid::enumerate();
    let kb = profiles::resolve(&devices).0;
    match &kb {
        Some(b) => out.push_str(&format!("device: {} {:04X}:{:04X} proto={}\n", b.name, b.vid, b.pid, b.proto.tag())),
        None => out.push_str("no keyboard path\n"),
    }
    for round in 0..8 {
        if let Some(b) = &kb {
            let f = profiles::compx_frame(0x4A);
            let t0 = unsafe { GetTickCount64() };
            let r = hid::exchange(&b.path, &f, &|_: &[u8]| true, 4200);
            let ms = unsafe { GetTickCount64() } - t0;
            match r {
                Some(v) => {
                    let n = v.len().min(24);
                    out.push_str(&format!("round {round} {ms}ms len={} {:02X?}\n", v.len(), &v[..n]));
                }
                None => out.push_str(&format!("round {round} {ms}ms timeout\n")),
            }
        }
        thread::sleep(std::time::Duration::from_millis(900));
    }
    let _ = std::fs::write("kbraw.txt", out);
}



// ---------------- 读写上次结果 ----------------

fn state_path() -> std::path::PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    let dir = std::path::PathBuf::from(base).join("BatteryTray");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("last.txt")
}

fn save_state() {
    let body = {
        let s = snap().lock().unwrap();
        let fmt = |d: &DevState| match d.level {
            Some(l) => format!("{}|{}|{}", l, d.charging as u8, d.updated),
            None => "-".to_string(),
        };
        format!("{}\n{}\n", fmt(&s.kb), fmt(&s.ms))
    };
    // 原子写：写到一半断电也不会留下半截的 last.txt
    let _ = crate::diag::write_atomic(&state_path(), body.as_bytes());
}

/// 解析 last.txt 的一行：`电量|充电|时间戳`；电量超出 0..=100 的脏数据按缺失处理。
fn parse_state_line(line: &str) -> Option<(u8, bool, u64)> {
    let f: Vec<&str> = line.split('|').collect();
    if f.len() != 3 || f[0] == "-" {
        return None;
    }
    let (Ok(l), Ok(c), Ok(t)) = (f[0].parse::<u8>(), f[1].parse::<u8>(), f[2].parse::<u64>()) else {
        return None;
    };
    if l > 100 {
        return None;
    }
    Some((l, c != 0, t))
}

fn load_state() {
    let text = std::fs::read_to_string(state_path()).unwrap_or_default();
    let parts: Vec<&str> = text.lines().collect();
    if parts.len() < 2 {
        return;
    }
    let mut s = snap().lock().unwrap();
    let mut parsed: [(Option<u8>, bool, u64); 2] = [(None, false, 0), (None, false, 0)];
    for i in 0..2 {
        if let Some((l, c, t)) = parse_state_line(parts[i]) {
            parsed[i] = (Some(l), c, t);
        }
    }
    if let Some(l) = parsed[0].0 {
        s.kb.level = Some(l);
        s.kb.charging = parsed[0].1;
        s.kb.updated = parsed[0].2;
    }
    if let Some(l) = parsed[1].0 {
        s.ms.level = Some(l);
        s.ms.charging = parsed[1].1;
        s.ms.updated = parsed[1].2;
    }
}

// ---------------- 调试输出 ----------------

#[cfg(debug_assertions)]
fn write_bmp(path: &str, bg: (u8, u8, u8), surf: &Surface, scale: i32) {
    let w = surf.w * scale;
    let h = surf.h * scale;
    let row = ((w * 3 + 3) / 4) * 4;
    let mut data = vec![0u8; (row * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let p = surf.px[((y / scale) * surf.w + (x / scale)) as usize];
            let a = ((p >> 24) & 0xFF) as f32 / 255.0;
            let r = ((p >> 16) & 0xFF) as f32;
            let g = ((p >> 8) & 0xFF) as f32;
            let b = (p & 0xFF) as f32;
            let cr = (r * a + bg.0 as f32 * (1.0 - a)) as u8;
            let cg = (g * a + bg.1 as f32 * (1.0 - a)) as u8;
            let cb = (b * a + bg.2 as f32 * (1.0 - a)) as u8;
            let o = (h - 1 - y) * row + x * 3;
            data[o as usize] = cb;
            data[o as usize + 1] = cg;
            data[o as usize + 2] = cr;
        }
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"BM");
    let size = 54 + data.len() as u32;
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    out.extend_from_slice(&data);
    let _ = std::fs::write(path, out);
}

#[cfg(debug_assertions)]
fn trace(m: &str) {
    use std::io::Write;
    let path = crate::diag::debug_file("trace.txt");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{}", m);
    }
}

#[cfg(debug_assertions)]
fn debug_dump() {
    let _ = std::fs::write(crate::diag::debug_file("trace.txt"), "");
    trace("start");
    let mut txt = String::new();
    for d in hid::enumerate() {
        txt.push_str(&format!(
            "{:04X}:{:04X} page={:04X} usage={:04X} in={} {}\n",
            d.vid,
            d.pid,
            d.usage_page,
            d.usage,
            d.in_len,
            String::from_utf16_lossy(&d.path[..d.path.len().min(90)])
        ));
    }
    trace(&format!("enumerated {}", txt.len()));
    // 键盘事务逐步诊断（按档案识别，不再依赖固定 VID/PID）
    let devices = hid::enumerate();
    if let Some(kb) = profiles::resolve(&devices).0 {
        hid::diagnose(&kb.path);
    }
    refresh_once();
    trace("refreshed");
    {
        trace("locking snap");
        let s = snap().lock().unwrap();
        trace("locked snap");
        txt.push_str(&format!(
            "KB present={} level={:?} chg={} | MS present={} level={:?} chg={}\n",
            s.kb.present, s.kb.level, s.kb.charging, s.ms.present, s.ms.level, s.ms.charging
        ));
    }
    trace(&format!("face={:?}", String::from_utf16_lossy(face_wide())));
    trace("card building");
    let lines = {
        let s = snap().lock().unwrap();
        vec![line_text(&s.kb), line_text(&s.ms)]
    };
    let geo = measure_card_with(lines);
    let bd = synthetic_backdrop(geo.w, geo.h);
    let m = 0;
    let card = build_card_at(&geo, &bd, m);
    write_bmp("card_debug.bmp", (250, 250, 252), &card, 3);
    write_bmp("card_1x.bmp", (250, 250, 252), &card, 1);
    trace("card written");
    let (kb, ms, kb_charging, ms_charging) = {
        let s = snap().lock().unwrap();
        (
            s.kb.level.or(Some(100)),
            s.ms.level.or(Some(80)),
            s.kb.charging,
            s.ms.charging,
        )
    };
    let icon_surf = icon_surface([(kb, false, kb_charging), (ms, false, ms_charging)]);
    write_bmp("icon_debug.bmp", (236, 240, 246), &icon_surf, 12);
    trace("icon written");
    let _ = std::fs::write(crate::diag::debug_file("probe_debug.txt"), txt);
}

// ---------------- 图标 ----------------

pub(crate) fn taskbar_is_light() -> bool {
    unsafe {
        let sub = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let mut key: usize = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_QUERY_VALUE, &mut key) != ERROR_SUCCESS {
            return true;
        }
        let name = wide("SystemUsesLightTheme");
        let mut val: u32 = 1;
        let mut size: u32 = 4;
        let mut ty: u32 = 0;
        let rc = RegQueryValueExW(key, name.as_ptr(), ptr::null_mut(), &mut ty, &mut val as *mut u32 as *mut u8, &mut size);
        RegCloseKey(key);
        if rc == ERROR_SUCCESS {
            val != 0
        } else {
            true
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn battery_glyph(
    c: &mut Surface,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    level: Option<u8>,
    stale: bool,
    charging: bool,
    base: (u8, u8, u8),
    fill: (u8, u8, u8),
) {
    let r = h * 0.28;
    c.fill_round_rect(x, y, w, h, r, base, 1.0, f32::MAX);
    if let Some(lv) = level {
        // 数据过期时把填充调灰，避免「一半电量」的旧值看起来仍然可靠
        let charge_fill = (255, 154, 42);
        let fill = if charging && !stale {
            charge_fill
        } else if stale {
            (
                ((fill.0 as u16 * 55 + base.0 as u16 * 45) / 100) as u8,
                ((fill.1 as u16 * 55 + base.1 as u16 * 45) / 100) as u8,
                ((fill.2 as u16 * 55 + base.2 as u16 * 45) / 100) as u8,
            )
        } else {
            fill
        };
        let inner_x = x + h * 0.13;
        let inner_w = w - h * 0.26;
        let px = inner_x + inner_w * (lv as f32 / 100.0);
        c.fill_round_rect(x + h * 0.055, y + h * 0.055, w - h * 0.11, h - h * 0.11, r * 0.75, fill, 1.0, px);
    }
    if charging {
        lightning_glyph(c, x, y, w, h, (57, 39, 18));
    }
}

fn lightning_glyph(c: &mut Surface, x: f32, y: f32, w: f32, h: f32, color: (u8, u8, u8)) {
    let cx = x + w * 0.50;
    let cy = y + h * 0.50;
    let points = [
        (cx + w * 0.01, cy - h * 0.43),
        (cx + w * 0.20, cy - h * 0.43),
        (cx + w * 0.06, cy - h * 0.04),
        (cx + w * 0.21, cy - h * 0.04),
        (cx - w * 0.17, cy + h * 0.43),
        (cx - w * 0.05, cy + h * 0.03),
        (cx - w * 0.21, cy + h * 0.03),
    ];
    let min_x = points.iter().map(|p| p.0).fold(f32::MAX, f32::min).floor().max(0.0) as i32;
    let max_x = points.iter().map(|p| p.0).fold(f32::MIN, f32::max).ceil().min(c.w as f32) as i32;
    let min_y = points.iter().map(|p| p.1).fold(f32::MAX, f32::min).floor().max(0.0) as i32;
    let max_y = points.iter().map(|p| p.1).fold(f32::MIN, f32::max).ceil().min(c.h as f32) as i32;
    for py in min_y..max_y {
        for px in min_x..max_x {
            let fx = px as f32 + 0.5;
            let fy = py as f32 + 0.5;
            let mut inside = false;
            let mut j = points.len() - 1;
            for i in 0..points.len() {
                let (xi, yi) = points[i];
                let (xj, yj) = points[j];
                if (yi > fy) != (yj > fy) && fx < (xj - xi) * (fy - yi) / (yj - yi) + xi {
                    inside = !inside;
                }
                j = i;
            }
            if inside {
                c.blend(px, py, color, 1.0);
            }
        }
    }
}

fn icon_surface(states: [(Option<u8>, bool, bool); 2]) -> Surface {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16) as f32;
        let light = taskbar_is_light();
        let (base, fill) = if light { ((176, 176, 176), (20, 20, 20)) } else { ((96, 96, 96), (242, 242, 242)) };

        // 以 4 倍尺寸绘制后降采样，得到干净的 16px 图标
        let ss = 4.0;
        let mut c = Surface::new((size * ss) as i32, (size * ss) as i32);

        // 先在最终像素栅格上取整数坐标，再放大 ss 倍绘制 → 16px 下边缘干净
        let n = size;
        let body_w = (n * 0.72).round();
        let body_h = (n * 0.30).round().max(4.0);
        let nub_w = (n * 0.11).round().max(2.0);
        let nub_h = (body_h * 0.45).round().max(2.0);
        let gap = (n * 0.12).round().max(1.0);
        let total_h = body_h * 2.0 + gap;
        let x0 = ((n - (body_w + nub_w)) / 2.0).round() * ss;
        let y0 = ((n - total_h) / 2.0).round() * ss;
        let (bw, bh, nw, nh, gp) = (body_w * ss, body_h * ss, nub_w * ss, nub_h * ss, gap * ss);

        for (i, (level, stale, charging)) in states.iter().enumerate() {
            let y = y0 + i as f32 * (bh + gp);
            battery_glyph(&mut c, x0, y, bw, bh, *level, *stale, *charging, base, fill);
            c.fill_round_rect(x0 + bw - ss * 0.5, y + (bh - nh) / 2.0, nw + ss * 0.5, nh, nh * 0.35, base, 1.0, f32::MAX);
        }

        let mut small = Surface::new(size as i32, size as i32);
        let k = (ss * ss) as u32;
        for y in 0..small.h {
            for x in 0..small.w {
                let (mut a, mut r, mut g, mut b) = (0u32, 0u32, 0u32, 0u32);
                for dy in 0..ss as i32 {
                    for dx in 0..ss as i32 {
                        let p = c.px[((y * ss as i32 + dy) * c.w + (x * ss as i32 + dx)) as usize];
                        let pa = (p >> 24) & 0xFF;
                        a += pa;
                        r += ((p >> 16) & 0xFF) * pa;
                        g += ((p >> 8) & 0xFF) * pa;
                        b += (p & 0xFF) * pa;
                    }
                }
                let alpha = a / k;
                let (rr, gg, bb) = (r.checked_div(a).unwrap_or(0), g.checked_div(a).unwrap_or(0), b.checked_div(a).unwrap_or(0));
                small.px[(y * small.w + x) as usize] = alpha << 24 | rr << 16 | gg << 8 | bb;
            }
        }
        small
    }
}

fn build_icon(states: [(Option<u8>, bool, bool); 2]) -> HICON {
    let c = icon_surface(states);
    c.to_icon()
}

static mut WM_TASKBAR_CREATED: u32 = 0;

/// 添加托盘图标；图标句柄统一由 `ICON` 托管（不再出现临时构建未保存、之后漏释放的句柄）。
/// 返回是否添加成功：explorer 尚未就绪等场景失败时由 WM_TIMER 重试，TaskbarCreated 广播也会再次触发。
fn add_tray() -> bool {
    unsafe {
        if TRAY_HWND.is_null() {
            return false;
        }
        if ICON.is_null() {
            ICON = build_icon([(None, false, false), (None, false, false)]);
        }
        if ICON.is_null() {
            return false;
        }
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = TRAY_HWND;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = ICON;
        if Shell_NotifyIconW(NIM_ADD, &mut nid) == 0 {
            TRAY_ADDED = false;
            return false;
        }
        TRAY_ADDED = true;
        nid.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &mut nid);
        true
    }
}

fn refresh_icon_rect() {
    unsafe {
        let mut id: NOTIFYICONIDENTIFIER = std::mem::zeroed();
        id.cbSize = std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32;
        id.hWnd = TRAY_HWND;
        id.uID = 1;
        let mut r: RECT = std::mem::zeroed();
        if Shell_NotifyIconGetRect(&id, &mut r) == 0 {
            ICON_RECT = [r.left, r.top, r.right, r.bottom];
        }
    }
}

fn cursor_in_icon() -> bool {
    unsafe {
        if ICON_RECT[2] <= ICON_RECT[0] {
            return false;
        }
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        p.x >= ICON_RECT[0] && p.x < ICON_RECT[2] && p.y >= ICON_RECT[1] && p.y < ICON_RECT[3]
    }
}

fn update_tray() {
    unsafe {
        let s = snap().lock().unwrap();
        let now = now_ms();
        let state = |d: &DevState| {
            let stale = is_stale(d, now);
            (if d.present { d.level } else { None }, stale, d.present && d.charging)
        };
        if TRAY_HWND.is_null() {
            return;
        }
        let icon = build_icon([state(&s.kb), state(&s.ms)]);
        if icon.is_null() {
            return;
        }
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = TRAY_HWND;
        nid.uID = 1;
        nid.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = icon;
        let old = ICON;
        // 先让通知栏接收新图标，成功后再销毁旧句柄；失败时旧句柄还在通知栏使用中，不能先销毁
        if Shell_NotifyIconW(NIM_MODIFY, &mut nid) != 0 {
            ICON = icon;
            if !old.is_null() {
                DestroyIcon(old);
            }
        } else if old.is_null() {
            ICON = icon;
        } else {
            DestroyIcon(icon);
        }
    }
}

// ---------------- 悬浮卡片 ----------------

/// 型号名可能很长（罗技 HID++ 会读回完整设备名），卡片上截到 22 个字符
fn short_label(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i >= 22 {
            out.push('…');
            break;
        }
        out.push(c);
    }
    out
}

fn line_text(d: &DevState) -> String {
    let stale = is_stale(d, now_ms());
    let pct = match d.level {
        Some(l) if stale => format!("{}%?", l),
        Some(l) => format!("{}%", l),
        None => "—".to_string(),
    };
    let charge = if d.charging {
        if stale { "  充电中?" } else { "  充电中" }
    } else {
        ""
    };
    format!("{}  {}{}", short_label(&d.label), pct, charge)
}

// ---------------- 字体 ----------------

/// GDI 对不存在的字体名会静默替换成默认字体，因此必须回读实际选中的字体名。
fn face_available(name: &str) -> bool {
    unsafe {
        let w = wide(name);
        let f = CreateFontW(-20, 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, ANTIALIASED_QUALITY, 0, w.as_ptr());
        if f.is_null() {
            return false;
        }
        let screen = GetDC(ptr::null_mut());
        let mem = CreateCompatibleDC(screen);
        let old = SelectObject(mem, f as HGDIOBJ);
        let mut buf = vec![0u16; 64];
        let n = GetTextFaceW(mem, 64, buf.as_mut_ptr());
        SelectObject(mem, old);
        DeleteObject(f as HGDIOBJ);
        DeleteDC(mem);
        ReleaseDC(ptr::null_mut(), screen);
        if n <= 0 {
            return false;
        }
        let actual = String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)]);
        actual.eq_ignore_ascii_case(name)
    }
}

static FONT_FACE: OnceLock<Vec<u16>> = OnceLock::new();

fn face_wide() -> &'static [u16] {
    FONT_FACE.get_or_init(|| {
        for c in ["Segoe UI Variable Display", "Segoe UI Variable Text", "Segoe UI"] {
            if face_available(c) {
                return wide(c);
            }
        }
        wide("Segoe UI")
    })
}

// ---------------- 提示卡片（毛玻璃） ----------------

const TEXT_SS: i32 = 4; // 文字超采样倍数
const CARD_TINT: (f32, f32, f32) = (248.0, 246.0, 243.0); // 白玻璃
const CARD_TINT_MIX: f32 = 0.80;

struct CardGeo {
    w: i32,
    h: i32,
    radius: f32,
    pad_x: i32,
    pad_y: i32,
    lh: i32,
    text_h: i32,
    font_px: i32,
    lines: Vec<String>,
}

fn measure_card() -> CardGeo {
    let lines = {
        let s = snap().lock().unwrap();
        vec![line_text(&s.kb), line_text(&s.ms)]
    };
    measure_card_with(lines)
}

fn measure_card_with(lines: Vec<String>) -> CardGeo {
    unsafe {
        let font_px = (15.0 * DPI).round().max(11.0) as i32;
        // 用实际渲染字体量宽度，避免字宽差异导致截断
        let font = make_font_q(font_px, CLEARTYPE_QUALITY);
        let screen = GetDC(ptr::null_mut());
        let mem = CreateCompatibleDC(screen);
        let old = SelectObject(mem, font as HGDIOBJ);
        let (mut max_w, mut text_h) = (0i32, 0i32);
        for l in &lines {
            let wl = wide(l);
            let mut sz = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(mem, wl.as_ptr(), wl.len() as i32 - 1, &mut sz);
            max_w = max_w.max(sz.cx);
            text_h = text_h.max(sz.cy);
        }
        SelectObject(mem, old);
        DeleteObject(font as HGDIOBJ);
        DeleteDC(mem);
        ReleaseDC(ptr::null_mut(), screen);

        let pad_x = (font_px as f32 * 0.78).round() as i32;
        let pad_y = (font_px as f32 * 0.60).round() as i32;
        let lh = (font_px as f32 * 1.42).round() as i32;
        CardGeo {
            w: max_w + pad_x * 2,
            h: pad_y * 2 + lh * lines.len() as i32,
            radius: (font_px as f32 * 0.50).round(),
            pad_x,
            pad_y,
            lh,
            text_h,
            font_px,
            lines,
        }
    }
}

#[derive(Clone)]
struct Backdrop {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    sw: i32,
    sh: i32,
    px: Vec<(f32, f32, f32)>,
    t: u64,
}

impl Backdrop {
    fn sample(&self, fx: f32, fy: f32) -> (f32, f32, f32) {
        let sc = self.w as f32 / self.sw as f32;
        let u = (fx / sc - 0.5).clamp(0.0, (self.sw - 1) as f32);
        let v = (fy / sc - 0.5).clamp(0.0, (self.sh - 1) as f32);
        let x0 = u.floor() as i32;
        let y0 = v.floor() as i32;
        let x1 = (x0 + 1).min(self.sw - 1);
        let y1 = (y0 + 1).min(self.sh - 1);
        let tx = u - x0 as f32;
        let ty = v - y0 as f32;
        let p = |x: i32, y: i32| self.px[(y * self.sw + x) as usize];
        let (a, b, c, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
        let l = |m: f32, n: f32, t: f32| m + (n - m) * t;
        (
            l(l(a.0, b.0, tx), l(c.0, d.0, tx), ty),
            l(l(a.1, b.1, tx), l(c.1, d.1, tx), ty),
            l(l(a.2, b.2, tx), l(c.2, d.2, tx), ty),
        )
    }
}

fn box_blur(img: &mut [(f32, f32, f32)], w: i32, h: i32, r: i32) {
    if r <= 0 || w <= 1 || h <= 1 {
        return;
    }
    let mut tmp = img.to_vec();
    for y in 0..h {
        for x in 0..w {
            let (mut sr, mut sg, mut sb, mut n) = (0f32, 0f32, 0f32, 0f32);
            for k in -r..=r {
                let sx = (x + k).clamp(0, w - 1);
                let p = img[(y * w + sx) as usize];
                sr += p.0;
                sg += p.1;
                sb += p.2;
                n += 1.0;
            }
            tmp[(y * w + x) as usize] = (sr / n, sg / n, sb / n);
        }
    }
    for y in 0..h {
        for x in 0..w {
            let (mut sr, mut sg, mut sb, mut n) = (0f32, 0f32, 0f32, 0f32);
            for k in -r..=r {
                let sy = (y + k).clamp(0, h - 1);
                let p = tmp[(sy * w + x) as usize];
                sr += p.0;
                sg += p.1;
                sb += p.2;
                n += 1.0;
            }
            img[(y * w + x) as usize] = (sr / n, sg / n, sb / n);
        }
    }
}

/// 抓取卡片背后的画面：降采样 + 多次盒式模糊 → 磨砂底。
fn capture_backdrop(x: i32, y: i32, w: i32, h: i32) -> Backdrop {
    const SC: i32 = 4;
    let sw = (w + SC - 1) / SC;
    let sh = (h + SC - 1) / SC;
    let full = canvas::grab(x, y, w, h);
    let mut px = vec![(0f32, 0f32, 0f32); (sw * sh) as usize];
    for sy in 0..sh {
        for sx in 0..sw {
            let (mut r, mut g, mut b, mut n) = (0f32, 0f32, 0f32, 0f32);
            for dy in 0..SC {
                for dx in 0..SC {
                    let px_x = (sx * SC + dx).min(w - 1);
                    let px_y = (sy * SC + dy).min(h - 1);
                    let p = full[(px_y * w + px_x) as usize];
                    r += ((p >> 16) & 0xFF) as f32;
                    g += ((p >> 8) & 0xFF) as f32;
                    b += (p & 0xFF) as f32;
                    n += 1.0;
                }
            }
            px[(sy * sw + sx) as usize] = (r / n, g / n, b / n);
        }
    }
    for _ in 0..3 {
        box_blur(&mut px, sw, sh, 2);
    }
    let t = unsafe { GetTickCount64() };
    Backdrop { x, y, w, h, sw, sh, px, t }
}

/// 预览用：伪造一张柔和渐变背景，便于观察玻璃质感。
#[cfg(debug_assertions)]
fn synthetic_backdrop(w: i32, h: i32) -> Backdrop {
    let sc = 4;
    let sw = w / sc + 2;
    let sh = h / sc + 2;
    let mut px = Vec::with_capacity((sw * sh) as usize);
    for y in 0..sh {
        for x in 0..sw {
            let u = x as f32 / sw as f32;
            let v = y as f32 / sh as f32;
            px.push((
                96.0 + 118.0 * u + 22.0 * v,
                120.0 + 92.0 * v + 16.0 * u,
                168.0 - 58.0 * v + 12.0 * u,
            ));
        }
    }
    for _ in 0..3 {
        box_blur(&mut px, sw, sh, 2);
    }
    Backdrop { x: 0, y: 0, w, h, sw, sh, px, t: 0 }
}

static mut BACKDROP: Option<Backdrop> = None;

/// 缓存能否复用：几何相同，且卡片正在显示（此刻重抓会把卡片自己拍进去，同一几何的旧缓存仍是正确背景）
/// 或缓存还新鲜。否则每次刷新都要「藏卡片 → 抓屏 → 重建」，悬停时肉眼可见地闪。
fn backdrop_reusable(same_geom: bool, card_visible: bool, age_ms: u64) -> bool {
    same_geom && (card_visible || age_ms < 1200)
}

#[allow(static_mut_refs)]
fn backdrop_for(x: i32, y: i32, w: i32, h: i32) -> Backdrop {
    unsafe {
        let now = GetTickCount64();
        if let Some(b) = BACKDROP.as_ref() {
            let same = b.x == x && b.y == y && b.w == w && b.h == h;
            if backdrop_reusable(same, CARD_VISIBLE, now.saturating_sub(b.t)) {
                return b.clone();
            }
        }
        // 先藏起自己再抓屏，否则会把卡片本身拍进去
        if CARD_VISIBLE {
            ShowWindow(CARD_HWND, SW_HIDE);
            CARD_VISIBLE = false;
            DwmFlush();
        }
        let b = capture_backdrop(x, y, w, h);
        BACKDROP = Some(b.clone());
        b
    }
}

#[inline]
fn band(d: f32, t: f32) -> f32 {
    cov(d) * (1.0 - cov(d + t))
}

#[inline]
fn u8c(v: f32) -> u8 {
    v.clamp(0.0, 255.0).round() as u8
}

/// 以 (geo.w, geo.h) 为可见尺寸绘制，四周额外留 m 像素放投影。
static mut TEXT_MODE: i32 = 3; // 0=4x 超采样  1=1x 直绘  2=4x 世界变换  3=ClearType(max)  4=ClearType(avg)
static mut TEXT_GAMMA: f32 = 1.0;
static mut TEXT_MIX: f32 = 0.20;

static mut TEXT_FACE: Option<Vec<u16>> = None; // 测试用字体覆盖

#[allow(static_mut_refs)]
fn current_face() -> Vec<u16> {
    unsafe {
        match TEXT_FACE.as_ref() {
            Some(f) => f.clone(),
            None => face_wide().to_vec(),
        }
    }
}

fn make_font_q(px: i32, quality: u32) -> HFONT {
    let face = current_face();
    unsafe {
        CreateFontW(-px, 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, quality, 0, face.as_ptr())
    }
}

fn draw_text(dc: HDC, geo: &CardGeo, scale: i32) {
    draw_text_q(dc, geo, scale, ANTIALIASED_QUALITY)
}

fn draw_text_q(dc: HDC, geo: &CardGeo, scale: i32, quality: u32) {
    unsafe {
        let f = make_font_q(geo.font_px * scale, quality);
        let prev = SelectObject(dc, f as HGDIOBJ);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, 0x00FF_FFFF);
        SetBkColor(dc, 0x0000_0000);
        for (i, l) in geo.lines.iter().enumerate() {
            let wl = wide(l);
            let y = geo.pad_y + i as i32 * geo.lh + (geo.lh - geo.text_h) / 2;
            TextOutW(dc, geo.pad_x * scale, y * scale, wl.as_ptr(), wl.len() as i32 - 1);
        }
        GdiFlush();
        SelectObject(dc, prev);
        DeleteObject(f as HGDIOBJ);
    }
}

const CLEARTYPE_QUALITY: u32 = 5;

fn text_mask_for(geo: &CardGeo) -> Vec<u8> {
    let mode = unsafe { TEXT_MODE };
    let mix = unsafe { TEXT_MIX };
    match mode {
        1 => canvas::text_mask_ss(geo.w, geo.h, 1, mix, |dc| draw_text(dc, geo, 1)),
        3 | 5 => canvas::text_mask_ss(geo.w, geo.h, 1, mix, |dc| draw_text_q(dc, geo, 1, CLEARTYPE_QUALITY)),
        4 => canvas::text_mask_ss(geo.w, geo.h, 1, 0.0, |dc| draw_text_q(dc, geo, 1, CLEARTYPE_QUALITY)),
        2 => canvas::text_mask_ss(geo.w, geo.h, TEXT_SS, mix, |dc| unsafe {
            // 世界变换下 GDI 不做字形微调，轮廓更均匀
            SetGraphicsMode(dc, 2);
            let xf = XFORM {
                eM11: TEXT_SS as f32,
                eM12: 0.0,
                eM21: 0.0,
                eM22: TEXT_SS as f32,
                eDx: 0.0,
                eDy: 0.0,
            };
            SetWorldTransform(dc, &xf);
            draw_text(dc, geo, 1);
            let id = XFORM { eM11: 1.0, eM12: 0.0, eM21: 0.0, eM22: 1.0, eDx: 0.0, eDy: 0.0 };
            SetWorldTransform(dc, &id);
        }),
        _ => canvas::text_mask_ss(geo.w, geo.h, TEXT_SS, mix, |dc| draw_text(dc, geo, TEXT_SS)),
    }
}

fn build_card_at(geo: &CardGeo, bd: &Backdrop, m: i32) -> Surface {
    let (cw, ch) = (geo.w, geo.h);
    let (w, h) = (cw + m * 2, ch + m * 2);
    let mut s = Surface::new(w, h);
    let r = geo.radius;
    let cx = m as f32 + cw as f32 / 2.0;
    let cy = m as f32 + ch as f32 / 2.0;
    let (hw, hh) = (cw as f32 / 2.0, ch as f32 / 2.0);

    // 1) 投影 + 磨砂玻璃主体
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let d = sdf_round_rect(fx, fy, cx, cy, hw, hh, r);

            let inside = cov(d);
            if inside > 0.002 {
                let gx = ((fx - m as f32) / cw as f32).clamp(0.0, 1.0);
                let gy = ((fy - m as f32) / ch as f32).clamp(0.0, 1.0);
                let bg = bd.sample(fx - m as f32, fy - m as f32);
                let mut rr = bg.0 * (1.0 - CARD_TINT_MIX) + CARD_TINT.0 * CARD_TINT_MIX;
                let mut gg = bg.1 * (1.0 - CARD_TINT_MIX) + CARD_TINT.1 * CARD_TINT_MIX;
                let mut bb = bg.2 * (1.0 - CARD_TINT_MIX) + CARD_TINT.2 * CARD_TINT_MIX;
                // 左上受光更亮，右下略沉
                let t = gx * 0.30 + gy * 0.70;
                let lift = 10.0 * (1.0 - t) - 5.0 * t;
                rr += lift;
                gg += lift;
                bb += lift * 0.92;
                s.blend(x, y, (u8c(rr), u8c(gg), u8c(bb)), inside);
            }
        }
    }

    // 2) 玻璃边缘：细暗边 + 内侧高光
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let d = sdf_round_rect(fx, fy, cx, cy, hw, hh, r);
            if d > 1.4 {
                continue;
            }
            let gy = ((fy - m as f32) / ch as f32).clamp(0.0, 1.0);
            let hi = band(d + 0.8, 1.2);
            if hi > 0.004 {
                let k = 0.14 + 0.50 * (1.0 - gy).powf(1.7);
                s.blend(x, y, (255, 255, 255), hi * k);
            }
        }
    }

    // 3) 文字（超采样后降采样，边缘干净）
    let mask = text_mask_for(geo);
    // 轻微 gamma 提粗，让细笔画在小字号下更实
    let g_exp = unsafe { TEXT_GAMMA };
    let lut: Vec<u8> = (0..256)
        .map(|v| (255.0 * (v as f32 / 255.0).powf(g_exp)).round() as u8)
        .collect();
    let mut mask = mask;
    for v in mask.iter_mut() {
        *v = lut[*v as usize];
    }
    s.blend_mask(&mask, cw, ch, CARD_FG, m, m);
    s
}

fn place_card(geo: &CardGeo, anchor_x: i32, anchor_y: i32) -> (i32, i32) {
    let mut wa = [0i32; 4];
    let gap = unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, wa.as_mut_ptr() as *mut c_void, 0);
        (5.0 * DPI) as i32
    };
    let (left, top, right, _bottom) = (wa[0], wa[1], wa[2], wa[3]);
    let mut x = anchor_x - geo.w / 2;
    let mut y = anchor_y - geo.h - gap;
    if x + geo.w > right - 8 {
        x = right - geo.w - 8;
    }
    if x < left + 8 {
        x = left + 8;
    }
    if y < top + 8 {
        y = top + 8;
    }
    (x, y)
}

fn show_card(anchor_x: i32, anchor_y: i32) {
    unsafe {
        CARD_ANCHOR = (anchor_x, anchor_y);
        let geo = measure_card();
        let m = 0;
        let (x, y) = place_card(&geo, anchor_x, anchor_y);
        let bd = backdrop_for(x, y, geo.w, geo.h);
        let card = build_card_at(&geo, &bd, m);
        card.present(CARD_HWND, x - m, y - m);
        SetWindowPos(CARD_HWND, HWND_TOPMOST, x - m, y - m, card.w, card.h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        ShowWindow(CARD_HWND, SW_SHOWNOACTIVATE);
        CARD_VISIBLE = true;
    }
}

fn hide_card() {
    unsafe {
        if CARD_VISIBLE {
            ShowWindow(CARD_HWND, SW_HIDE);
            CARD_VISIBLE = false;
        }
    }
}

// ---------------- 自启动 ----------------

fn exe_path() -> String {
    unsafe {
        let mut buf = vec![0u16; 1024];
        let n = GetModuleFileNameW(ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32);
        String::from_utf16_lossy(&buf[..n as usize])
    }
}

/// Run 键里有没有这一条。注意：Run 键在，Windows 也可能不启动——
/// 「启动应用」页另有一套开关，见 `startup_approved_flag`。
fn run_value_exists() -> bool {
    unsafe {
        let sub = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let mut key: usize = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_QUERY_VALUE, &mut key) != ERROR_SUCCESS {
            return false;
        }
        let name = wide("BatteryTray");
        let mut buf = vec![0u8; 1024];
        let mut size: u32 = buf.len() as u32;
        let mut ty: u32 = 0;
        let rc = RegQueryValueExW(key, name.as_ptr(), ptr::null_mut(), &mut ty, buf.as_mut_ptr(), &mut size);
        RegCloseKey(key);
        rc == ERROR_SUCCESS
    }
}

/// Windows「启动应用」的开关位。最低位为 1 表示被关掉：
/// 实测 01/03/07 关，00/02/06 开；没有这条记录按默认启用算。
fn startup_flag_disabled(flag: Option<u8>) -> bool {
    flag.is_some_and(|f| f & 0x01 != 0)
}

/// 读「启动应用」里的标志字节；没有记录（或读不到）返回 None。
fn startup_approved_flag() -> Option<u8> {
    unsafe {
        let sub = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
        let mut key: usize = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_QUERY_VALUE, &mut key) != ERROR_SUCCESS {
            return None;
        }
        let name = wide("BatteryTray");
        let mut buf = [0u8; 16];
        let mut size: u32 = buf.len() as u32;
        let mut ty: u32 = 0;
        let rc = RegQueryValueExW(key, name.as_ptr(), ptr::null_mut(), &mut ty, buf.as_mut_ptr(), &mut size);
        RegCloseKey(key);
        if rc != ERROR_SUCCESS || size < 4 || ty != REG_BINARY {
            return None;
        }
        Some(buf[0])
    }
}

/// 清掉「启动应用」里的关闭标记，否则 Run 键在也不会开机启动。
fn clear_startup_approved() {
    unsafe {
        let sub = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
        let mut key: usize = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_SET_VALUE, &mut key) != ERROR_SUCCESS {
            return;
        }
        let name = wide("BatteryTray");
        RegDeleteValueW(key, name.as_ptr());
        RegCloseKey(key);
    }
}

pub(crate) fn autostart_enabled() -> bool {
    run_value_exists() && !startup_flag_disabled(startup_approved_flag())
}

/// 诊断用：区分「没设自启」和「设了但被 Windows 启动项开关关掉」，
/// 后者光看 Run 键会被误报成「开」。
pub(crate) fn autostart_status() -> &'static str {
    if !run_value_exists() {
        return "关";
    }
    if startup_flag_disabled(startup_approved_flag()) {
        return "关（Windows 启动项已禁用）";
    }
    "开"
}

fn set_autostart(on: bool) {
    unsafe {
        let sub = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let mut key: usize = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_SET_VALUE | KEY_QUERY_VALUE, &mut key) != ERROR_SUCCESS {
            return;
        }
        let name = wide("BatteryTray");
        if on {
            let val = wide(&format!("\"{}\"", exe_path()));
            RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                REG_SZ,
                val.as_ptr() as *const u8,
                (val.len() * 2) as u32,
            );
            // 只写 Run 键不够：Windows「启动应用」里可能还留着关闭标记
            clear_startup_approved();
        } else {
            RegDeleteValueW(key, name.as_ptr());
        }
        RegCloseKey(key);
    }
    // 用户显式开/关过就视为已完成首次初始化：之后手动删掉 Run 项也不会被首次逻辑写回。
    // 开启失败（Run 值没写进）时不写标记，下次启动还能重试。
    if !on || run_value_exists() {
        mark_autostart_initialized();
    }
}

/// 首次自启只做一次的标记文件。只看注册表分不清「从没设过」和「用户手动删了」，
/// 用 `%LOCALAPPDATA%\BatteryTray\autostart-init.txt` 记住已经处理过。
fn autostart_marker_path() -> std::path::PathBuf {
    diag::app_dir().join("autostart-init.txt")
}

fn mark_autostart_initialized() {
    let marker = autostart_marker_path();
    if let Some(dir) = marker.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&marker, "1\n");
}

#[derive(Debug, PartialEq, Eq)]
enum FirstRunAutostart {
    /// 已处理过（或用户已手动改过）：什么都不做
    Skip,
    /// Run 值已在：不覆盖，只补标记
    MarkDone,
    /// 真正首次：写入 Run 值
    Create,
}

fn first_run_autostart_plan(marker_exists: bool, run_exists: bool) -> FirstRunAutostart {
    if marker_exists {
        FirstRunAutostart::Skip
    } else if run_exists {
        FirstRunAutostart::MarkDone
    } else {
        FirstRunAutostart::Create
    }
}

/// 首次运行按 README / 使用说明的承诺写入开机自启项：只写 HKCU 的 Run 值（走 `set_autostart`），
/// 失败静默、不阻塞托盘启动；已有值不覆盖，用户删掉后也不会再写回。
fn ensure_first_run_autostart() {
    match first_run_autostart_plan(autostart_marker_path().exists(), run_value_exists()) {
        FirstRunAutostart::Skip => {}
        FirstRunAutostart::MarkDone => mark_autostart_initialized(),
        FirstRunAutostart::Create => set_autostart(true),
    }
}

// ---------------- 菜单 ----------------

const MENU_REFRESH: usize = 1001;
const MENU_AUTOSTART: usize = 1002;
const MENU_EXIT: usize = 1003;
const MENU_DIAG: usize = 1004;
const MENU_OPEN_DIAG: usize = 1006;
const MENU_FEEDBACK: usize = 1005;

/// 估算两级菜单的总宽度（像素）。托盘图标贴近屏幕右缘时，TrackPopupMenu 发现
/// 主菜单右边放不下子菜单，会把子菜单翻到左边显示；把锚点左移、留出子菜单的宽度
/// 就能让它照常向右展开。菜单用系统菜单字体，这里拿不到精确尺寸，
/// 用正文字体加常数余量估算即可——只要求「宁宽勿窄」，多算的部分只是让菜单离图标稍远。
fn two_level_menu_width(main: &[&str], sub: &[&str]) -> i32 {
    unsafe {
        let font_px = (12.0 * DPI).round().max(12.0) as i32;
        let font = CreateFontW(-font_px, 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, ANTIALIASED_QUALITY, 0, face_wide().as_ptr());
        let screen = GetDC(ptr::null_mut());
        let mem = CreateCompatibleDC(screen);
        let old = SelectObject(mem, font as HGDIOBJ);
        let widest = |items: &[&str]| -> i32 {
            let mut w = 0;
            for s in items {
                let ws = wide(s);
                let mut sz = SIZE { cx: 0, cy: 0 };
                GetTextExtentPoint32W(mem, ws.as_ptr(), ws.len() as i32 - 1, &mut sz);
                w = w.max(sz.cx);
            }
            w
        };
        let chrome = (44.0 * DPI) as i32; // 左侧勾选槽、右侧子菜单箭头和边距
        let mw = widest(main) + chrome;
        let sw = widest(sub) + chrome;
        SelectObject(mem, old);
        DeleteObject(font as HGDIOBJ);
        DeleteDC(mem);
        ReleaseDC(ptr::null_mut(), screen);
        mw + sw + (8.0 * DPI) as i32
    }
}

fn show_menu(hwnd: HWND, x: i32, y: i32) {
    unsafe {
        let menu = CreatePopupMenu();
        let auto_label = if autostart_enabled() { "开机自启  ✓" } else { "开机自启" };
        let ver_label = format!("当前版本 v{VERSION}");
        let r = wide("立即刷新");
        let a = wide(auto_label);
        let s = wide("设置");
        // 检测进行中把入口变灰，免得重复排队
        let diagnosing = DIAG_RUNNING.load(Ordering::SeqCst);
        let d = wide(if diagnosing { "设备检测中…" } else { "设备检测" });
        let o = wide("打开诊断文件夹");
        let f = wide("反馈");
        let v = wide(&ver_label);
        let e = wide("退出");
        let settings = CreatePopupMenu();
        AppendMenuW(settings, if diagnosing { MF_STRING | MF_GRAYED } else { MF_STRING }, MENU_DIAG, d.as_ptr());
        AppendMenuW(settings, MF_STRING, MENU_OPEN_DIAG, o.as_ptr());
        AppendMenuW(settings, MF_STRING, MENU_FEEDBACK, f.as_ptr());
        AppendMenuW(settings, MF_SEPARATOR, 0, ptr::null_mut());
        // 只展示，不可点
        AppendMenuW(settings, MF_STRING | MF_GRAYED, 0, v.as_ptr());
        AppendMenuW(menu, MF_STRING, MENU_REFRESH, r.as_ptr());
        AppendMenuW(menu, MF_STRING, MENU_AUTOSTART, a.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        AppendMenuW(menu, MF_POPUP, settings as usize, s.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        AppendMenuW(menu, MF_STRING, MENU_EXIT, e.as_ptr());
        // 贴着屏幕右缘时子菜单会被翻到左边；把锚点左移，给它留出向右展开的空间
        let mut wa = [0i32; 4];
        SystemParametersInfoW(SPI_GETWORKAREA, 0, wa.as_mut_ptr() as *mut c_void, 0);
        let total = two_level_menu_width(
            &["立即刷新", auto_label, "设置", "退出"],
            &["设备检测", "打开诊断文件夹", "反馈", &ver_label],
        );
        let x = x.min(wa[2] - (8.0 * DPI) as i32 - total);
        SetForegroundWindow(hwnd);
        MENU_OPEN = true;
        let cmd = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD, x, y, 0, hwnd, ptr::null_mut());
        MENU_OPEN = false;
        // DestroyMenu 连子菜单一起销毁，settings 不必再单独销毁
        DestroyMenu(menu);
        // 菜单关闭后光标仍停在图标上，先抑制一次，等它离开再允许弹卡片
        SUPPRESS = true;
        PostMessageW(hwnd, WM_NULL, 0, 0);
        match cmd as usize {
            MENU_REFRESH => {
                request_refresh();
            }
            MENU_AUTOSTART => {
                set_autostart(!autostart_enabled());
            }
            MENU_DIAG => start_diagnose(),
            MENU_OPEN_DIAG => open_diag_folder(),
            MENU_FEEDBACK => open_feedback(hwnd),
            MENU_EXIT => {
                DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

fn send_job(job: Job) -> bool {
    let Some(tx) = TX.get() else { return false };
    let Ok(g) = tx.lock() else { return false };
    let Some(s) = g.as_ref() else { return false };
    s.send(job).is_ok()
}

/// 是否有已经排队、还没被刷新线程消费的 Refresh（合并重复请求用）
static REFRESH_PENDING: AtomicBool = AtomicBool::new(false);
/// 上一次被接受的设备变化时间戳（GetTickCount64）
static DEVICE_CHANGE_AT: AtomicU64 = AtomicU64::new(0);
/// 设备变化前缘防抖窗口：插拔瞬间系统会连发多条 WM_DEVICECHANGE
const DEVICE_CHANGE_DEBOUNCE_MS: u64 = 300;

/// 合并重复的刷新请求：队列里最多压一个 Refresh，避免悬停/插拔时连续跑多轮完整 HID 扫描。
/// 发送失败（通道断开或 TX 尚未写入）时立刻复位标志：否则标志永远停在 true，
/// 之后所有刷新请求都会被合并逻辑丢弃，界面再也不刷新。
fn queue_refresh(pending: &AtomicBool, send: impl FnOnce() -> bool) -> bool {
    if pending.swap(true, Ordering::SeqCst) {
        return false;
    }
    if !send() {
        pending.store(false, Ordering::SeqCst);
        return false;
    }
    true
}

fn request_refresh() {
    queue_refresh(&REFRESH_PENDING, || send_job(Job::Refresh));
}

fn device_change_allowed(now: u64, last: u64) -> bool {
    now.saturating_sub(last) >= DEVICE_CHANGE_DEBOUNCE_MS
}

/// WM_DEVICECHANGE 是系统级广播（任何设备变动都会来）：只在设备节点变化时处理，
/// 并做 300ms 前缘防抖，避免插拔瞬间在 UI 线程反复枚举 HID 设备树。
fn on_device_nodes_changed() {
    let now = unsafe { GetTickCount64() };
    if !device_change_allowed(now, DEVICE_CHANGE_AT.load(Ordering::Relaxed)) {
        return;
    }
    DEVICE_CHANGE_AT.store(now, Ordering::Relaxed);
    clear_removed_charge_sources();
    request_refresh();
}

static DIAG_RUNNING: AtomicBool = AtomicBool::new(false);
static DIAG_RESULT: Mutex<Option<Result<std::path::PathBuf, String>>> = Mutex::new(None);

/// 「设备检测」：日志在刷新线程里生成，这里只排队并先提示用户。
fn start_diagnose() {
    if DIAG_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    if !send_job(Job::Diagnose) {
        DIAG_RUNNING.store(false, Ordering::SeqCst);
        return;
    }
    show_notification("BatteryTray · 设备检测", "正在检测设备并生成诊断日志，大约需要十几秒，请稍候…", NIIF_INFO);
}

/// 刷新线程：生成日志，结果交给 UI 线程去通知和定位文件。
fn run_diagnose(hwnd: HWND) {
    let result = diag::generate();
    DIAG_RUNNING.store(false, Ordering::SeqCst);
    if let Ok(mut r) = DIAG_RESULT.lock() {
        *r = Some(result);
    }
    unsafe { PostMessageW(hwnd, WM_DIAG_DONE, 0, 0) };
}

/// UI 线程：日志写好后通知用户，并在资源管理器里定位到文件。
fn finish_diagnose() {
    let result = DIAG_RESULT.lock().unwrap().take();
    match result {
        Some(Ok(path)) => {
            reveal_in_explorer(&path);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            show_notification(
                "BatteryTray · 设备检测",
                &format!("诊断日志 {name} 已生成，并打开了所在文件夹；请到「设置 → 反馈」上传。"),
                NIIF_INFO,
            );
        }
        Some(Err(e)) => show_notification("BatteryTray · 设备检测", &format!("诊断日志生成失败：{e}"), NIIF_ERROR),
        None => {}
    }
}

/// 资源管理器的「打开所在位置」
fn reveal_in_explorer(path: &std::path::Path) {
    let verb = wide("open");
    let exe = wide("explorer.exe");
    let args = wide(&format!("/select,\"{}\"", path.display()));
    unsafe {
        ShellExecuteW(ptr::null_mut(), verb.as_ptr(), exe.as_ptr(), args.as_ptr(), ptr::null(), SW_SHOWNORMAL);
    }
}

/// 「打开诊断文件」：用默认文本编辑器打开最近一次的诊断日志；还没有时提示先检测。
/// 「打开诊断文件夹」：在资源管理器里打开日志所在目录，不是用编辑器打开日志本身。
fn open_diag_folder() {
    let dir = diag::app_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        show_notification("BatteryTray · 诊断文件", &format!("打不开诊断文件夹：{e}"), NIIF_ERROR);
        return;
    }
    let verb = wide("open");
    let path = wide(&dir.display().to_string());
    let rc = unsafe { ShellExecuteW(ptr::null_mut(), verb.as_ptr(), path.as_ptr(), ptr::null(), ptr::null(), SW_SHOWNORMAL) };
    if (rc as isize) <= 32 {
        show_notification("BatteryTray · 诊断文件", "没能打开资源管理器，请手动访问：%LOCALAPPDATA%\\BatteryTray", NIIF_ERROR);
    } else if diag::latest_diag_in(&dir).is_none() {
        // 文件夹打开了但没有日志：提示一下，免得用户以为丢了
        show_notification("BatteryTray · 诊断文件", "这个文件夹里还没有诊断日志，可先点「设备检测」生成。", NIIF_INFO);
    }
}

/// 「反馈」：用默认浏览器打开收集表。
fn open_feedback(hwnd: HWND) {
    let verb = wide("open");
    let url = wide(FEEDBACK_URL);
    let rc = unsafe { ShellExecuteW(hwnd, verb.as_ptr(), url.as_ptr(), ptr::null(), ptr::null(), SW_SHOWNORMAL) };
    // 返回值 <= 32 表示没打开（例如没关联默认浏览器），把链接亮出来让用户自己访问
    if (rc as isize) <= 32 {
        show_notification("BatteryTray · 反馈", &format!("没能打开浏览器，请手动访问：{FEEDBACK_URL}"), NIIF_ERROR);
    }
}

fn clear_removed_charge_sources() {
    let present: Vec<(u16, u16)> = hid::enumerate().into_iter().map(|d| (d.vid, d.pid)).collect();
    let changed = {
        let mut s = snap().lock().unwrap();
        let kb = clear_missing_charge_source(&mut s.kb, &present);
        let ms = clear_missing_charge_source(&mut s.ms, &present);
        kb || ms
    };
    if changed {
        update_tray();
        if unsafe { CARD_VISIBLE } {
            let a = unsafe { CARD_ANCHOR };
            show_card(a.0, a.1);
        }
    }
}

/// 后台轮询间隔（秒）：充电 / 放电时 5 秒一轮，及时呼应插拔。
/// 说明：只要数据新鲜（两个槽位都有未过期电量），设备必然 present 且处于充电或放电，
/// 旧代码里「完全空闲 30 秒」的分支没有任何可达组合，已收口为固定 5 秒（行为与之前一致）。
const POLL_WAIT_SECS: u64 = 5;

// ---------------- 窗口过程 ----------------

unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if WM_TASKBAR_CREATED != 0 && msg == WM_TASKBAR_CREATED {
        add_tray();
        update_tray();
        maybe_notify_battery_alerts();
        return 0;
    }
    match msg {
        WM_TRAY => {
            let event = (lp as u32) & 0xFFFF;
            let ax = (wp & 0xFFFF) as i16 as i32;
            let ay = ((wp >> 16) & 0xFFFF) as i16 as i32;
            match event {
                NIN_POPUPOPEN => {
                    let anchor = if ax == 0 && ay == 0 {
                        let mut p = POINT { x: 0, y: 0 };
                        GetCursorPos(&mut p);
                        (p.x, p.y)
                    } else {
                        (ax, ay)
                    };
                    show_card(anchor.0, anchor.1);
                    request_refresh();
                }
                NIN_POPUPCLOSE => hide_card(),
                NIN_SELECT | WM_LBUTTONUP => {
                    hide_card();
                    request_refresh();
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    hide_card();
                    SUPPRESS = true;
                    let mut p = POINT { x: 0, y: 0 };
                    GetCursorPos(&mut p);
                    show_menu(hwnd, p.x, p.y);
                }
                _ => {}
            }
            0
        }
        WM_REFRESHED => {
            update_tray();
            maybe_notify_battery_alerts();
            if CARD_VISIBLE {
                let a = CARD_ANCHOR;
                show_card(a.0, a.1);
            }
            0
        }
        WM_DIAG_DONE => {
            finish_diagnose();
            0
        }
        WM_TIMER => {
            if !TRAY_ADDED {
                // 启动时通知栏没准备好等场景：定时重试添加，成功后立刻换上当前电量图标
                if add_tray() {
                    update_tray();
                }
                return 0;
            }
            if MENU_OPEN {
                return 0;
            }
            refresh_icon_rect();
            let over = cursor_in_icon();
            if !over {
                SUPPRESS = false;
            }
            if over && !CARD_VISIBLE && !SUPPRESS {
                let cx = (ICON_RECT[0] + ICON_RECT[2]) / 2;
                let top = ICON_RECT[1];
                show_card(cx, top);
                // 每次悬停都立刻抓一次，不要等 30 s 轮询窗口
                request_refresh();
            } else if !over && CARD_VISIBLE {
                hide_card();
            }
            0
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            update_tray();
            0
        }
        WM_DEVICECHANGE => {
            if wp as u32 == DBT_DEVNODES_CHANGED {
                on_device_nodes_changed();
            }
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, 1);
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 1;
            Shell_NotifyIconW(NIM_DELETE, &mut nid);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn card_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, wp, lp)
}

// ---------------- 命令行诊断 ----------------

/// 单实例互斥体名字：托盘模式持有；命令行诊断用它检测托盘是否在跑
const SINGLE_INSTANCE_MUTEX: &str = "Local\\BatteryTraySingleInstance";

/// stderr 是否可用：重定向到文件/管道或连着控制台时可以直接报错；否则弹一次提示框。
fn stderr_attached() -> bool {
    unsafe {
        let h = GetStdHandle(STD_ERROR_HANDLE);
        !h.is_null() && h != INVALID_HANDLE_VALUE && GetFileType(h) != FILE_TYPE_UNKNOWN
    }
}

fn cli_report(msg: &str) {
    eprintln!("BatteryTray: {msg}");
    if !stderr_attached() {
        let text = wide(msg);
        let title = wide("BatteryTray");
        unsafe {
            MessageBoxW(ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONINFORMATION | MB_TOPMOST);
        }
    }
}

fn cli_fail(msg: &str, code: i32) -> ! {
    cli_report(msg);
    std::process::exit(code);
}

/// 命令行产物写盘：成功返回 0，失败报错并返回 1（以前是静默忽略、退出码 0）。
fn write_cli_file(name: &str, body: &str) -> i32 {
    match std::fs::write(name, body) {
        Ok(()) => 0,
        Err(e) => {
            cli_report(&format!("无法写入 {name}（{e}）；请把 BatteryTray.exe 放到可写目录后再运行"));
            1
        }
    }
}

/// 命名的内核对象是否存在：能打开说明存在；返回 ACCESS_DENIED 也说明存在
/// （例如对方以更高权限运行），只有确实找不到才算不存在。
fn named_mutex_exists(name: &str) -> bool {
    unsafe {
        let w = wide(name);
        let h = OpenMutexW(SYNCHRONIZE, 0, w.as_ptr());
        if !h.is_null() {
            CloseHandle(h);
            return true;
        }
        GetLastError() == ERROR_ACCESS_DENIED
    }
}

/// 角色标记：区分占用单实例互斥体的是托盘还是诊断命令（只用于提示文案）
const TRAY_ROLE_MUTEX: &str = "Local\\BatteryTrayTrayRunning";
const DIAG_ROLE_MUTEX: &str = "Local\\BatteryTrayDiagRunning";

/// 提示文案按请求方区分：CLI 被拒时引导去退出托盘/等诊断，托盘被拒时引导去退出/等占用者，
/// 不把面向命令行的「再运行诊断命令」说给双击托盘的普通用户。
fn occupant_message_from(requester_is_tray: bool, tray_present: bool, diag_present: bool) -> &'static str {
    if requester_is_tray {
        if tray_present {
            "托盘程序已在运行，请勿重复启动"
        } else if diag_present {
            "有诊断命令正在运行，请等它结束后再启动托盘程序"
        } else {
            "BatteryTray 正在运行，请先退出后再启动托盘程序"
        }
    } else if tray_present {
        "托盘程序正在运行，请先在托盘图标上右键「退出」，再运行诊断命令"
    } else if diag_present {
        "另一个诊断命令正在运行，请等它结束后再试"
    } else {
        "BatteryTray 正在运行，请先退出托盘程序（或等待另一个诊断命令结束）后再试"
    }
}

/// 尝试占据单实例互斥体：托盘与诊断命令共用，谁先占谁持有，另一方被拒。
/// 成功后创建角色标记供被拒方区分占用者；两个句柄都持有到进程结束，由系统回收。
fn acquire_single_instance(requester_is_tray: bool, role_mutex: &str) -> Result<HANDLE, &'static str> {
    unsafe {
        let name = wide(SINGLE_INSTANCE_MUTEX);
        SetLastError(0);
        let h = CreateMutexW(ptr::null_mut(), 0, name.as_ptr());
        let occupied = |_| {
            occupant_message_from(
                requester_is_tray,
                named_mutex_exists(TRAY_ROLE_MUTEX),
                named_mutex_exists(DIAG_ROLE_MUTEX),
            )
        };
        if h.is_null() {
            // 创建失败（权限/资源极少见）：保守当作已被占用，宁可拒绝也不并发访问设备
            return Err(occupied(()));
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(h);
            return Err(occupied(()));
        }
        // 角色标记只影响提示文案，创建失败不改变互斥结论
        let role = wide(role_mutex);
        let _role = CreateMutexW(ptr::null_mut(), 0, role.as_ptr());
        Ok(h)
    }
}

/// 诊断类命令行与托盘共用同一批 HID 设备：托盘在跑时两边同时发帧会抢应答，直接提示退出（退出码 2）。
/// 不等待托盘退出：自动化场景里可能永远等不到，静默继续又会拿到串包结果。
/// --rules / --bt 只做只读枚举、不发帧，不在此列。
fn cli_diagnostic_requested(args: &[String]) -> bool {
    args.iter().any(|a| {
        matches!(a.as_str(), "--diag" | "--scan" | "--probe" | "--read" | "--feat" | "--sniff")
            || (cfg!(debug_assertions) && DEV_ONLY_ARGS.contains(&a.as_str()))
    })
}

/// 开发者调试入口：只在 debug 构建（cargo run / cargo test）里提供；发布构建会明确拒绝。
const DEV_ONLY_ARGS: &[&str] = &["--dump", "--kbcmd", "--kbfeat", "--kbraw", "--fonttest"];
#[cfg(not(debug_assertions))]
const DEV_ONLY_MSG: &str =
    "调试命令（--dump / --kbcmd / --kbfeat / --kbraw / --fonttest）只在开发者构建中提供，发布版已移除；源码调试请用 cargo run --";

/// 开发者调试入口分发（仅 debug 构建编译）。返回 true 表示命令已执行，调用方直接结束。
#[cfg(debug_assertions)]
fn run_dev_command(args: &[String]) -> bool {
    if args.iter().any(|a| a == "--dump") {
        debug_dump();
        return true;
    }
    if let Some(i) = args.iter().position(|a| a == "--kbcmd") {
        let cmd = args
            .get(i + 1)
            .and_then(|v| u8::from_str_radix(v.trim_start_matches("0x"), 16).ok())
            .unwrap_or(0x4A);
        kb_cmd(cmd);
        return true;
    }
    if args.iter().any(|a| a == "--kbfeat") {
        kb_feat();
        return true;
    }
    if args.iter().any(|a| a == "--kbraw") {
        kb_raw();
        return true;
    }
    if args.iter().any(|a| a == "--fonttest") {
        let geo = measure_card_with(vec!["X99 V2  100%".to_string(), "G04  80%".to_string()]);
        let bd = synthetic_backdrop(geo.w, geo.h);
        let cases: [(&str, &str, f32, f32); 6] = [
            ("a_mix35", "", 0.35, 1.0),
            ("b_mix20", "", 0.20, 1.0),
            ("c_mix0", "", 0.0, 1.0),
            ("d_semi60", "Segoe UI Semilight", 0.60, 1.0),
            ("e_semi35", "Segoe UI Semilight", 0.35, 1.0),
            ("f_semi60t", "Segoe UI Semilight", 0.60, 1.12),
        ];
        for (name, face, mix, gamma) in cases {
            unsafe {
                TEXT_MODE = 3;
                TEXT_MIX = mix;
                TEXT_GAMMA = gamma;
                TEXT_FACE = if face.is_empty() { None } else { Some(wide(face)) };
            }
            let g2 = measure_card_with(vec!["X99 V2  100%".to_string(), "G04  80%".to_string()]);
            let card = build_card_at(&g2, &bd, 11);
            write_bmp(&format!("font_{}.bmp", name), (250, 250, 252), &card, 1);
        }
        unsafe {
            TEXT_MODE = 3;
            TEXT_GAMMA = 1.0;
            TEXT_MIX = 0.20;
            TEXT_FACE = None;
        }
        return true;
    }
    false
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // 发布构建不含开发者调试入口：明确拒绝，避免落到托盘模式被当成普通启动
    #[cfg(not(debug_assertions))]
    if args.iter().any(|a| DEV_ONLY_ARGS.contains(&a.as_str())) {
        cli_fail(DEV_ONLY_MSG, 2);
    }
    // 诊断类命令行运行期间也持有同一个单实例互斥体：托盘与诊断命令、诊断命令之间双向互斥
    let _cli_guard = if cli_diagnostic_requested(&args) {
        match acquire_single_instance(false, DIAG_ROLE_MUTEX) {
            Ok(h) => Some(h),
            Err(msg) => cli_fail(msg, 2),
        }
    } else {
        None
    };
    // 开发者调试入口（仅 debug 构建存在）
    #[cfg(debug_assertions)]
    if run_dev_command(&args) {
        return;
    }
    if args.iter().any(|a| a == "--diag") {
        // 与右键菜单「设置 → 设备检测」相同的日志，写到当前目录
        // 被动监听要在运行中提示用户操作设备；自动化跑用 --no-prompt 跳过弹窗。
        let prompt = !args.iter().any(|a| a == "--no-prompt");
        std::process::exit(write_cli_file("diag.txt", &diag::log_text(prompt)));
    }
    if args.iter().any(|a| a == "--scan") {
        let report = profiles::scan_report(&hid::enumerate());
        let code = write_cli_file("scan.txt", &report);
        let code = code.max(write_cli_file(
            "scan_bt.txt",
            &format!("{}\n\n{}\n", report, bt::report()),
        ));
        std::process::exit(code);
    }
    if args.iter().any(|a| a == "--probe") {
        let devices = hid::enumerate();
        std::process::exit(write_cli_file("probe_raw.txt", &profiles::probe_report(&devices)));
    }
    if args.iter().any(|a| a == "--rules") {
        std::process::exit(write_cli_file("rules.txt", &rules::report()));
    }
    if args.iter().any(|a| a == "--read") {
        let devices = hid::enumerate();
        let report = profiles::read_report(&devices);
        std::process::exit(write_cli_file("read.txt", &report));
    }
    if args.iter().any(|a| a == "--feat") {
        std::process::exit(write_cli_file("feat.txt", &profiles::feat_report(&hid::enumerate())));
    }
    if args.iter().any(|a| a == "--sniff") {
        std::process::exit(write_cli_file("sniff.txt", &profiles::sniff_report(&hid::enumerate(), 6)));
    }
    if args.iter().any(|a| a == "--bt") {
        std::process::exit(write_cli_file("bt.txt", &bt::report()));
    }
    if args.iter().any(|a| a == "--autostart") {
        set_autostart(true);
        return;
    }
    if args.iter().any(|a| a == "--no-autostart") {
        set_autostart(false);
        return;
    }
    unsafe {
        // 单实例：与诊断命令共用互斥体，已有托盘或诊断命令在跑都提示后退出
        let _mtx = match acquire_single_instance(true, TRAY_ROLE_MUTEX) {
            Ok(h) => h,
            Err(msg) => {
                cli_report(msg);
                return;
            }
        };

        // 首次运行写入开机自启项（仅托盘模式；CLI 诊断分支已在上面返回）
        ensure_first_run_autostart();

        DPI = GetDpiForSystem() as f32 / 96.0;

        let inst = GetModuleHandleW(ptr::null());
        let cls = wide("BatteryTrayWnd");
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(tray_proc);
        wc.hInstance = inst;
        wc.lpszClassName = cls.as_ptr();
        RegisterClassExW(&wc);

        TRAY_HWND = CreateWindowExW(0, cls.as_ptr(), cls.as_ptr(), WS_POPUP, 0, 0, 0, 0, ptr::null_mut(), ptr::null_mut(), inst, ptr::null_mut());
        if TRAY_HWND.is_null() {
            cli_report("无法创建托盘窗口，程序无法启动");
            return;
        }

        let card_cls = wide("BatteryTrayCard");
        let mut wc2: WNDCLASSEXW = std::mem::zeroed();
        wc2.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc2.lpfnWndProc = Some(card_proc);
        wc2.hInstance = inst;
        wc2.lpszClassName = card_cls.as_ptr();
        RegisterClassExW(&wc2);
        CARD_HWND = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            card_cls.as_ptr(),
            card_cls.as_ptr(),
            WS_POPUP,
            0, 0, 10, 10,
            ptr::null_mut(),
            ptr::null_mut(),
            inst,
            ptr::null_mut(),
        );
        if CARD_HWND.is_null() {
            cli_report("无法创建悬浮卡片窗口，程序无法启动");
            return;
        }
        // 圆角由自己绘制；交给 DWM 会在窗口矩形（含投影留白）上画一圈边框

        // 托盘图标
        let taskbar_created = wide("TaskbarCreated");
        WM_TASKBAR_CREATED = RegisterWindowMessageW(taskbar_created.as_ptr());
        add_tray();

        // 首次读数 + 后台轮询线程
        load_state();
        refresh_once();
        update_tray();
        maybe_notify_battery_alerts();

        let (tx, rx): (Sender<Job>, Receiver<Job>) = channel();
        *TX.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some(tx);
        let hwnd_val = TRAY_HWND as usize;
        thread::spawn(move || loop {
            // 先清合并标志再开始这一轮：读取期间新来的请求会重新置位并再排一轮
            REFRESH_PENDING.store(false, Ordering::SeqCst);
            refresh_once();
            save_state();
            PostMessageW(hwnd_val as HWND, WM_REFRESHED, 0, 0);
            // 诊断和刷新在同一线程：诊断期间不读数，跑完回到循环开头立刻补读一次
            if let Ok(Job::Diagnose) = rx.recv_timeout(std::time::Duration::from_secs(POLL_WAIT_SECS)) {
                run_diagnose(hwnd_val as HWND);
            }
        });

        refresh_icon_rect();
        SetTimer(TRAY_HWND, 1, 180, ptr::null_mut());

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_autostart_runs_only_once() {
        use FirstRunAutostart::*;
        // 有标记：用户手动删了 Run 项也不写回
        assert_eq!(first_run_autostart_plan(true, false), Skip);
        assert_eq!(first_run_autostart_plan(true, true), Skip);
        // 没标记但 Run 值已在：不覆盖，只补标记
        assert_eq!(first_run_autostart_plan(false, true), MarkDone);
        // 真正首次：写入
        assert_eq!(first_run_autostart_plan(false, false), Create);
    }

    #[test]
    fn startup_approved_low_bit_means_disabled() {
        // 00/02/06 是 Windows 启动页写过的启用态，01/03/07 是关闭态
        for flag in [0x00u8, 0x02, 0x06] {
            assert!(!startup_flag_disabled(Some(flag)), "{flag:#04X}");
        }
        for flag in [0x01u8, 0x03, 0x07] {
            assert!(startup_flag_disabled(Some(flag)), "{flag:#04X}");
        }
        assert!(!startup_flag_disabled(None));
    }

    #[test]
    fn stale_only_after_five_minutes() {
        let mut d = DevState::new("G04");
        d.level = Some(50);
        d.updated = 1_000_000;
        assert!(!is_stale(&d, 1_000_000 + 299_999));
        assert!(is_stale(&d, 1_000_000 + 300_001));
        d.level = None;
        assert!(!is_stale(&d, 9_999_999_999));
    }

    #[test]
    fn low_battery_alert_fires_once_until_reset() {
        let now = 1_000_000;
        let mut s = Snapshot { kb: DevState::new("键盘"), ms: DevState::new("G04") };
        s.ms.level = Some(20);
        s.ms.present = true;
        s.ms.updated = now;

        let alerts = take_low_battery_alerts(&mut s, now);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].name, "鼠标（G04）");
        assert_eq!(alerts[0].level, 20);
        assert!(take_low_battery_alerts(&mut s, now).is_empty());

        s.ms.level = Some(LOW_BATTERY_RESET_PERCENT - 1);
        assert!(take_low_battery_alerts(&mut s, now).is_empty());
        assert!(s.ms.low_notified);

        s.ms.charging = true;
        assert!(take_low_battery_alerts(&mut s, now).is_empty());
        s.ms.level = Some(20);
        s.ms.charging = false;
        assert_eq!(take_low_battery_alerts(&mut s, now).len(), 1);

        s.ms.level = Some(LOW_BATTERY_RESET_PERCENT + 1);
        assert!(take_low_battery_alerts(&mut s, now).is_empty());
        assert!(!s.ms.low_notified);
        s.ms.level = Some(19);
        assert_eq!(take_low_battery_alerts(&mut s, now).len(), 1);
    }

    #[test]
    fn low_battery_alert_ignores_stale_or_charging_devices() {
        let now = 1_000_000;
        let mut s = Snapshot { kb: DevState::new("键盘"), ms: DevState::new("鼠标") };
        s.kb.level = Some(10);
        s.kb.present = true;
        s.kb.charging = true;
        s.kb.updated = now;
        s.ms.level = Some(10);
        s.ms.present = true;
        s.ms.updated = now - STALE_MS - 1;

        assert!(take_low_battery_alerts(&mut s, now).is_empty());
        assert!(!s.kb.low_notified);
        assert!(!s.ms.low_notified);
    }

    #[test]
    fn low_battery_message_lists_both_devices() {
        let alerts = vec![
            LowBatteryAlert { name: "键盘".to_string(), level: 15 },
            LowBatteryAlert { name: "鼠标（G04）".to_string(), level: 18 },
        ];
        assert_eq!(
            low_battery_message(&alerts),
            "键盘电量仅剩 15%，鼠标（G04）电量仅剩 18%，建议尽快充电。"
        );
    }

    #[test]
    fn full_charge_alert_fires_once_until_reset() {
        let now = 1_000_000;
        let mut s = Snapshot { kb: DevState::new("键盘"), ms: DevState::new("G04") };
        s.ms.level = Some(99);
        s.ms.present = true;
        s.ms.charging = true;
        s.ms.updated = now;

        assert!(take_full_charge_alerts(&mut s, now).is_empty());
        assert!(s.ms.charge_seen);

        // 设备充满后可能立刻把充电位清掉，凭之前见过的充电态照样提醒
        s.ms.level = Some(100);
        s.ms.charging = false;
        let alerts = take_full_charge_alerts(&mut s, now);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].name, "鼠标（G04）");
        assert_eq!(alerts[0].level, 100);
        assert!(take_full_charge_alerts(&mut s, now).is_empty());
        assert!(take_full_charge_alerts(&mut s, now).is_empty());
        assert!(s.ms.full_notified);

        // 拔电掉到 99% 后复位，再充到 100% 会再提醒一次
        s.ms.level = Some(99);
        assert!(take_full_charge_alerts(&mut s, now).is_empty());
        assert!(!s.ms.full_notified);
        s.ms.charging = true;
        assert!(take_full_charge_alerts(&mut s, now).is_empty());
        s.ms.level = Some(100);
        s.ms.charging = false;
        assert_eq!(take_full_charge_alerts(&mut s, now).len(), 1);
    }

    #[test]
    fn full_charge_alert_ignores_plugged_full_and_stale_devices() {
        let now = 1_000_000;
        let mut s = Snapshot { kb: DevState::new("键盘"), ms: DevState::new("鼠标") };
        // 一直满电才插上充电线：没充过电，不提醒
        s.kb.level = Some(100);
        s.kb.present = true;
        s.kb.charging = true;
        s.kb.updated = now;
        // 数据过期：不提醒
        s.ms.level = Some(100);
        s.ms.present = true;
        s.ms.charge_seen = true;
        s.ms.updated = now - STALE_MS - 1;

        assert!(take_full_charge_alerts(&mut s, now).is_empty());
        assert!(!s.kb.full_notified);
        assert!(!s.ms.full_notified);
    }

    #[test]
    fn full_charge_message_lists_both_devices() {
        let alerts = vec![
            FullChargeAlert { name: "键盘".to_string(), level: 100 },
            FullChargeAlert { name: "鼠标（G04）".to_string(), level: 100 },
        ];
        assert_eq!(
            full_charge_message(&alerts),
            "键盘已充满 100%，鼠标（G04）已充满 100%，可以拔掉充电线了。"
        );
    }

    #[test]
    fn charging_text_shows_status_and_marks_stale_data() {
        let mut d = DevState::new("G04");
        d.level = Some(60);
        d.charging = true;
        d.present = true;
        d.updated = now_ms();
        assert_eq!(line_text(&d), "G04  60%  充电中");

        d.updated = 0;
        assert_eq!(line_text(&d), "G04  60%?  充电中?");
    }

    #[test]
    fn backdrop_cache_is_reused_while_card_visible() {
        // 卡片可见、几何未变：无论缓存多旧都复用，避免每次刷新重新抓屏闪烁
        assert!(backdrop_reusable(true, true, 60_000));
        // 卡片不可见：只有新鲜缓存才复用，超时后重抓
        assert!(backdrop_reusable(true, false, 1199));
        assert!(!backdrop_reusable(true, false, 1200));
        // 几何变了必须重抓
        assert!(!backdrop_reusable(false, true, 0));
        assert!(!backdrop_reusable(false, false, 0));
    }

    #[test]
    fn device_change_uses_leading_edge_debounce() {
        assert!(device_change_allowed(10_000, 0));
        assert!(device_change_allowed(10_300, 10_000));
        assert!(!device_change_allowed(10_299, 10_000));
        assert!(!device_change_allowed(10_001, 10_000));
        // 计数回绕不会 panic：按「窗口未过」处理，最多再屏蔽 300ms
        assert!(!device_change_allowed(5, 10_000));
    }

    #[test]
    fn cli_diagnostic_commands_are_recognized() {
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(cli_diagnostic_requested(&v(&["BatteryTray.exe", "--diag"])));
        assert!(cli_diagnostic_requested(&v(&["BatteryTray.exe", "--read"])));
        // 调试入口只在 debug 构建里参与互斥判定；release 构建由 DEV_ONLY_ARGS 在更早处直接拒绝
        assert_eq!(
            cli_diagnostic_requested(&v(&["BatteryTray.exe", "--kbcmd", "0x05"])),
            cfg!(debug_assertions)
        );
        // 只读枚举命令和托盘模式不用抢设备帧
        assert!(!cli_diagnostic_requested(&v(&["BatteryTray.exe", "--rules"])));
        assert!(!cli_diagnostic_requested(&v(&["BatteryTray.exe", "--bt"])));
        assert!(!cli_diagnostic_requested(&v(&["BatteryTray.exe", "--autostart"])));
        assert!(!cli_diagnostic_requested(&v(&["BatteryTray.exe"])));
    }

    #[test]
    fn occupant_messages_distinguish_tray_and_diag() {
        // 请求方是诊断命令：引导退出托盘或等另一个诊断结束
        assert!(occupant_message_from(false, true, false).contains("托盘程序正在运行"));
        assert!(occupant_message_from(false, false, true).contains("另一个诊断命令正在运行"));
        let unknown = occupant_message_from(false, false, false);
        assert!(unknown.contains("托盘") && unknown.contains("诊断"));
        // 两种标记都在时按托盘提示
        assert!(occupant_message_from(false, true, true).contains("托盘程序正在运行"));
        // 请求方是托盘：文案不应再说「运行诊断命令」
        let tray_tray = occupant_message_from(true, true, false);
        assert!(tray_tray.contains("托盘程序已在运行") && !tray_tray.contains("诊断"));
        let tray_diag = occupant_message_from(true, false, true);
        assert!(tray_diag.contains("有诊断命令正在运行") && tray_diag.contains("托盘"));
        assert!(!tray_diag.contains("另一个诊断命令"));
        assert!(!tray_diag.contains("再运行诊断命令"));
        let tray_unknown = occupant_message_from(true, false, false);
        assert!(tray_unknown.contains("托盘程序") && !tray_unknown.contains("再运行诊断命令"));
    }

    #[test]
    fn failed_refresh_send_can_be_requested_again() {
        let pending = AtomicBool::new(false);
        // 发送失败（通道未就绪/断开）：标志必须复位，之后的刷新请求不能被合并逻辑吃掉
        assert!(!queue_refresh(&pending, || false));
        assert!(!pending.load(Ordering::SeqCst));
        // 再请求一次会真正发送，并保持置位直到刷新线程消费
        assert!(queue_refresh(&pending, || true));
        assert!(pending.load(Ordering::SeqCst));
        // 已有一个排队时，后续请求被合并，不再触发发送
        let mut sent = false;
        assert!(!queue_refresh(&pending, || {
            sent = true;
            true
        }));
        assert!(!sent);
    }

    #[test]
    fn named_mutex_existence_check_works() {
        let name = format!("Local\\BatteryTrayTest-{}", std::process::id());
        assert!(!named_mutex_exists(&name));
        unsafe {
            let w = wide(&name);
            let h = CreateMutexW(ptr::null_mut(), 0, w.as_ptr());
            assert!(!h.is_null());
            assert!(named_mutex_exists(&name));
            CloseHandle(h);
        }
        assert!(!named_mutex_exists(&name));
    }

    #[test]
    fn polling_interval_stays_fast_to_catch_plug_events() {
        // 旧代码的 30 秒分支不可达（数据新鲜时设备必然在充电或放电），收口为固定 5 秒
        assert_eq!(POLL_WAIT_SECS, 5);
    }

    #[test]
    fn dev_only_commands_are_gated_and_listed() {
        // 5 个开发者调试入口都要在门控名单里，并且 debug 构建（测试即 debug）仍然识别为诊断命令
        for a in ["--dump", "--kbcmd", "--kbfeat", "--kbraw", "--fonttest"] {
            assert!(DEV_ONLY_ARGS.contains(&a), "{a}");
            let args = vec!["BatteryTray.exe".to_string(), a.to_string()];
            assert_eq!(cli_diagnostic_requested(&args), cfg!(debug_assertions), "{a}");
        }
        assert_eq!(DEV_ONLY_ARGS.len(), 5);
    }

    #[test]
    fn bt_fallback_never_assigns_same_device_to_both_slots() {
        let devs = vec![
            bt::BtDev { name: "ATK 键盘".to_string(), level: 80 },
            bt::BtDev { name: "AULA 鼠标".to_string(), level: 55 },
        ];
        // hints 重叠在同一台设备：键盘先拿走，鼠标不能重复命中同一台
        let (kb, ms) = bt_fallback_pair(&devs, &["atk"], &["atk"], true, true);
        assert_eq!(kb, Some((80, false)));
        assert_eq!(ms, None);
        // 两个槽位各命中不同设备
        let (kb2, ms2) = bt_fallback_pair(&devs, &["atk"], &["aula"], true, true);
        assert_eq!(kb2, Some((80, false)));
        assert_eq!(ms2, Some((55, false)));
        // 键盘不需要兜底时，唯一匹配的设备留给鼠标
        let (kb3, ms3) = bt_fallback_pair(&devs, &["atk"], &["atk"], false, true);
        assert_eq!(kb3, None);
        assert_eq!(ms3, Some((80, false)));
    }

    #[test]
    fn state_file_rejects_out_of_range_level() {
        assert_eq!(parse_state_line("55|1|123456"), Some((55, true, 123456)));
        assert_eq!(parse_state_line("0|0|9"), Some((0, false, 9)));
        assert_eq!(parse_state_line("101|0|9"), None);
        assert_eq!(parse_state_line("255|0|9"), None);
        assert_eq!(parse_state_line("-"), None);
        assert_eq!(parse_state_line("55|1"), None);
        assert_eq!(parse_state_line("55|x|9"), None);
    }

    #[test]
    fn removed_charge_source_clears_charging_immediately() {
        let mut d = DevState::new("G04");
        d.charging = true;
        d.source = Some((0x248A, 0xFB01));

        assert!(!clear_missing_charge_source(&mut d, &[(0x248A, 0xFB01)]));
        assert!(d.charging);
        assert!(clear_missing_charge_source(&mut d, &[(0x248A, 0xFA02)]));
        assert!(!d.charging);
    }

    /// 右键菜单的「设置」是子菜单：销毁父菜单必须连带销毁它，否则每点一次右键漏一个句柄
    #[test]
    fn submenu_is_destroyed_together_with_parent_menu() {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> HANDLE;
        }
        #[link(name = "user32")]
        extern "system" {
            fn GetGuiResources(h: HANDLE, flags: u32) -> u32;
        }
        const GR_USEROBJECTS: u32 = 1;
        unsafe {
            let count = || GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS);
            let before = count();
            for _ in 0..100 {
                let menu = CreatePopupMenu();
                let settings = CreatePopupMenu();
                AppendMenuW(settings, MF_STRING, MENU_DIAG, wide("设备检测").as_ptr());
                AppendMenuW(menu, MF_POPUP, settings as usize, wide("设置").as_ptr());
                AppendMenuW(menu, MF_STRING, MENU_EXIT, wide("退出").as_ptr());
                DestroyMenu(menu);
            }
            assert_eq!(count(), before);
        }
    }

    /// 宽度估算只求「宁宽勿窄」：正值、随文字变长而增长
    #[test]
    fn menu_width_estimate_grows_with_text() {
        let short = two_level_menu_width(&["退出"], &["反馈"]);
        let full = two_level_menu_width(
            &["立即刷新", "开机自启  ✓", "设置", "退出"],
            &["设备检测", "反馈", "当前版本 v1.3.7"],
        );
        assert!(short > 0);
        assert!(full > short);
    }
}
