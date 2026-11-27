// 设备档案与协议适配层。
// 目标：新键鼠不再需要改常量重编译——按「已知型号表 → 产品名关键字 → 协议探针」三级识别，
// 探针命中的结果写入 devices.txt，下次启动直接复用。
use crate::hid::{self, HidPath};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    Keyboard,
    Mouse,
}

impl Slot {
    pub fn tag(self) -> &'static str {
        match self {
            Slot::Keyboard => "kb",
            Slot::Mouse => "ms",
        }
    }
    pub fn cn(self) -> &'static str {
        match self {
            Slot::Keyboard => "键盘",
            Slot::Mouse => "鼠标",
        }
    }
    pub fn from_tag(s: &str) -> Option<Slot> {
        match s.trim().to_lowercase().as_str() {
            "kb" | "keyboard" | "键盘" => Some(Slot::Keyboard),
            "ms" | "mouse" | "鼠标" => Some(Slot::Mouse),
            _ => None,
        }
    }
}

/// 已实现的私有协议族。新增厂商只需在这里加一个变体 + 一个读函数。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Proto {
    /// Compx / AULA 系：vendor 集合 0xFF02，20 字节输出报表，0x13/0x4A，末字节校验
    Compx,
    /// Telink 系：vendor 集合 0001:0000，33 字节输出报表，05 24 FA 48
    Telink,
}

impl Proto {
    pub fn tag(self) -> &'static str {
        match self {
            Proto::Compx => "compx",
            Proto::Telink => "telink",
        }
    }
    pub fn from_tag(s: &str) -> Option<Proto> {
        match s.trim().to_lowercase().as_str() {
            "compx" | "aula" => Some(Proto::Compx),
            "telink" => Some(Proto::Telink),
            _ => None,
        }
    }
    pub fn cn(self) -> &'static str {
        match self {
            Proto::Compx => "Compx/AULA",
            Proto::Telink => "Telink",
        }
    }
}

pub struct Profile {
    /// 卡片上显示的短名
    pub name: &'static str,
    /// 完整型号（名单与扫描输出用）
    pub full: &'static str,
    pub slot: Slot,
    pub proto: Proto,
    /// 接收器精确 VID:PID（已知的才填）
    pub ids: &'static [(u16, u16)],
    /// 产品名关键字（小写；命中任一即认）
    pub hints: &'static [&'static str],
    /// 备注：适配状态
    pub note: &'static str,
}

/// 支持列表。ids 为空表示「型号尚未锁定 VID/PID，靠产品名或协议探针识别」。
pub const PROFILES: &[Profile] = &[
    Profile {
        name: "X99 V2",
        full: "前行者 X99 V2 键盘",
        slot: Slot::Keyboard,
        proto: Proto::Compx,
        ids: &[(0x3554, 0xFA09)],
        hints: &["x99"],
        note: "实测通过",
    },
    Profile {
        name: "G04",
        full: "阿斯盾 AUSDOM G04 鼠标",
        slot: Slot::Mouse,
        proto: Proto::Telink,
        ids: &[(0x248A, 0xFA02)],
        hints: &["g04", "ausdom"],
        note: "实测通过",
    },
    Profile {
        name: "MINI60HE",
        full: "狼蛛 AULA MINI60HE 三模磁轴键盘",
        slot: Slot::Keyboard,
        proto: Proto::Compx,
        ids: &[],
        hints: &["mini60", "mini 60", "aula", "狼蛛"],
        note: "同 Compx/AULA 协议系，产品名与协议双通道识别",
    },
    Profile {
        name: "A9",
        full: "ATK 蜻蜓 A9 无线鼠标",
        slot: Slot::Mouse,
        proto: Proto::Telink,
        ids: &[],
        hints: &["atk", "dragonfly", "蜻蜓"],
        note: "星闪接收器，优先协议探针；不达标时走蓝牙电量通道",
    },
];

#[derive(Clone)]
pub struct Binding {
    pub slot: Slot,
    pub proto: Proto,
    pub name: &'static str,
    pub path: Vec<u16>,
    pub vid: u16,
    pub pid: u16,
}

// ---------------- 学习结果持久化 ----------------

fn learn_path() -> std::path::PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    let dir = std::path::PathBuf::from(base).join("BatteryTray");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("devices.txt")
}

/// 学到的识别结果：VID、PID、槽位、协议
type Learned = (u16, u16, Slot, Proto);

fn learned() -> &'static Mutex<Vec<Learned>> {
    static L: OnceLock<Mutex<Vec<Learned>>> = OnceLock::new();
    L.get_or_init(|| {
        let mut v = Vec::new();
        if let Ok(text) = std::fs::read_to_string(learn_path()) {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let f: Vec<&str> = line.split('|').collect();
                if f.len() < 3 {
                    continue;
                }
                if let Some((vid, pid)) = parse_id(f[0]) {
                    if let (Some(slot), Some(proto)) = (Slot::from_tag(f[1]), Proto::from_tag(f[2])) {
                        v.push((vid, pid, slot, proto));
                    }
                }
            }
        }
        Mutex::new(v)
    })
}

fn tried() -> &'static Mutex<Vec<(u16, u16, u64)>> {
    static T: OnceLock<Mutex<Vec<(u16, u16, u64)>>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(Vec::new()))
}

/// 探针冷却：键盘休眠时首帧必丢，失败后 60 秒再给一次机会
const PROBE_COOLDOWN_MS: u64 = 60_000;

fn probe_cooling(vid: u16, pid: u16) -> bool {
    let now = unsafe { crate::ffi::GetTickCount64() };
    let t = tried().lock().unwrap();
    match t.iter().find(|(v, p, _)| *v == vid && *p == pid) {
        Some((_, _, at)) => now.saturating_sub(*at) < PROBE_COOLDOWN_MS,
        None => false,
    }
}

fn mark_tried(vid: u16, pid: u16) {
    let now = unsafe { crate::ffi::GetTickCount64() };
    let mut t = tried().lock().unwrap();
    if let Some(e) = t.iter_mut().find(|(v, p, _)| *v == vid && *p == pid) {
        e.2 = now;
    } else {
        t.push((vid, pid, now));
    }
}

pub fn parse_id(s: &str) -> Option<(u16, u16)> {
    let s = s.trim();
    let (a, b) = s.split_once(':')?;
    let vid = u16::from_str_radix(a.trim().trim_start_matches("0x"), 16).ok()?;
    let pid = u16::from_str_radix(b.trim().trim_start_matches("0x"), 16).ok()?;
    Some((vid, pid))
}

fn learn(d: &HidPath, slot: Slot, proto: Proto) {
    {
        let mut l = learned().lock().unwrap();
        if l.iter().any(|(v, p, _, _)| *v == d.vid && *p == d.pid) {
            return;
        }
        l.push((d.vid, d.pid, slot, proto));
    }
    let line = format!("{:04X}:{:04X}|{}|{}\n", d.vid, d.pid, slot.tag(), proto.tag());
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(learn_path()) {
        let _ = f.write_all(line.as_bytes());
    }
}

// ---------------- 接口筛选 ----------------

/// 某协议对应的 vendor 接口特征。
pub fn iface_ok(proto: Proto, d: &HidPath) -> bool {
    match proto {
        Proto::Compx => d.usage_page == 0xFF02 && d.in_len >= 20,
        Proto::Telink => d.usage_page == 0x0001 && d.usage == 0 && d.in_len >= 8,
    }
}

fn profile_of(d: &HidPath) -> Option<&'static Profile> {
    // 1) 精确 VID:PID
    for p in PROFILES {
        if p.ids.iter().any(|(v, x)| *v == d.vid && *x == d.pid) {
            return Some(p);
        }
    }
    // 2) 产品名关键字
    let name = d.product_lower();
    if !name.is_empty() {
        for p in PROFILES {
            if p.hints.iter().any(|h| name.contains(h)) {
                return Some(p);
            }
        }
    }
    None
}

// ---------------- 协议读取 ----------------

fn percent_from_mv(mv: i32) -> u8 {
    const MV: [i32; 9] = [4200, 4100, 4000, 3900, 3800, 3700, 3500, 3400, 3200];
    const PCT: [u8; 9] = [100, 90, 80, 70, 60, 50, 40, 30, 20];
    for i in 0..MV.len() {
        if mv >= MV[i] {
            return PCT[i];
        }
    }
    10
}

/// Compx / AULA 系电量查询。
pub fn read_compx(path: &[u16]) -> Option<(u8, bool)> {
    let frame = compx_frame(0x4A);
    let r = hid::exchange(
        path,
        &frame,
        &|b: &[u8]| b.len() >= 7 && b[0] == 0x13 && (b[1] & 0x7F) == 0x4A,
        4200,
    )?;
    let level = r[5];
    if level == 0 || level > 100 {
        return None;
    }
    Some((level, (r[6] & 0xF0) != 0))
}

pub fn compx_frame(cmd: u8) -> [u8; 20] {
    let mut f = [0u8; 20];
    f[0] = 0x13;
    f[1] = cmd;
    let mut sum: u32 = 0;
    for b in f.iter().take(19) {
        sum += *b as u32;
    }
    f[19] = 0x55u32.wrapping_sub(sum & 0xFF) as u8;
    f
}

/// Telink 系电量查询。
pub fn read_telink(path: &[u16]) -> Option<(u8, bool)> {
    let mut f = [0u8; 33];
    f[0] = 0x05;
    f[1] = 0x24;
    f[2] = 0xFA;
    f[3] = 0x48;
    let r = hid::exchange(
        path,
        &f,
        &|b: &[u8]| b.len() >= 7 && b[0] == 0x05 && b[2] == 0xFA && b[3] == 0x48,
        3000,
    )?;
    let raw = r[4] as i32 | ((r[5] as i32) << 8);
    if raw == 0 {
        return None;
    }
    let mv = raw * 990 / 240;
    Some((percent_from_mv(mv), r[6] != 0))
}

pub fn read(proto: Proto, path: &[u16]) -> Option<(u8, bool)> {
    match proto {
        Proto::Compx => read_compx(path),
        Proto::Telink => read_telink(path),
    }
}

/// 候选过滤：只对「长得像键鼠接收器」的接口做探针。
/// 否则每次刷新都会对麦克风、虚拟触摸屏等设备发帧并等超时，把刷新线程拖死。
fn plausible(d: &HidPath) -> bool {
    let n = d.product.to_lowercase();
    const BAD: [&str; 7] = ["microphone", "audio", "camera", "webcam", "touch", "vhf", "tablet"];
    if BAD.iter().any(|b| n.contains(b)) {
        return false;
    }
    if d.in_len < 8 || d.in_len > 128 {
        return false;
    }
    d.usage_page >= 0xFF00 || (d.usage_page == 0x0001 && d.usage == 0)
}

/// 探针用的短超时版本：正常读取会把窗口拉到 4 秒等休眠设备重发，
/// 探针只用于「确认协议」，用 1.2 秒就够，避免拖慢首屏。
fn probe_compx(path: &[u16]) -> Option<u8> {
    let f = compx_frame(0x4A);
    let r = hid::exchange(
        path,
        &f,
        &|b: &[u8]| b.len() >= 7 && b[0] == 0x13 && (b[1] & 0x7F) == 0x4A,
        1200,
    )?;
    let lvl = r[5];
    if lvl == 0 || lvl > 100 {
        return None;
    }
    Some(lvl)
}

fn probe_telink(path: &[u16]) -> Option<u8> {
    let mut f = [0u8; 33];
    f[0] = 0x05;
    f[1] = 0x24;
    f[2] = 0xFA;
    f[3] = 0x48;
    let r = hid::exchange(
        path,
        &f,
        &|b: &[u8]| b.len() >= 7 && b[0] == 0x05 && b[2] == 0xFA && b[3] == 0x48,
        1200,
    )?;
    let raw = r[4] as i32 | ((r[5] as i32) << 8);
    if raw == 0 {
        return None;
    }
    Some(percent_from_mv(raw * 990 / 240))
}

/// 协议探针：只发只读电量命令，收到合法应答即认定。
fn probe(d: &HidPath) -> Option<(Slot, Proto)> {
    if !plausible(d) {
        return None;
    }
    // Compx/AULA：vendor 定义页，20 字节以上输入报表
    if d.usage_page >= 0xFF00 && d.in_len >= 20 && probe_compx(&d.path).is_some() {
        return Some((Slot::Keyboard, Proto::Compx));
    }
    // Telink：顶层集合（usage 0）或 vendor 页，响应 05 xx FA 48
    if probe_telink(&d.path).is_some() {
        return Some((Slot::Mouse, Proto::Telink));
    }
    None
}

fn make_binding(d: &HidPath, slot: Slot, proto: Proto, name: &'static str) -> Binding {
    Binding { slot, proto, name, path: d.path.clone(), vid: d.vid, pid: d.pid }
}

fn name_for(slot: Slot) -> &'static str {
    match slot {
        Slot::Keyboard => "键盘",
        Slot::Mouse => "鼠标",
    }
}

/// 三级识别：已知表 → 学习缓存 → 协议探针。
pub fn resolve(devices: &[HidPath]) -> (Option<Binding>, Option<Binding>) {
    let mut kb: Option<Binding> = None;
    let mut ms: Option<Binding> = None;

    // 第一轮：已知型号（精确 ID 或产品名）
    for d in devices {
        if let Some(p) = profile_of(d) {
            if !iface_ok(p.proto, d) {
                continue;
            }
            let slot_taken = match p.slot {
                Slot::Keyboard => kb.is_some(),
                Slot::Mouse => ms.is_some(),
            };
            if slot_taken {
                continue;
            }
            let b = make_binding(d, p.slot, p.proto, p.name);
            learn(d, p.slot, p.proto);
            match p.slot {
                Slot::Keyboard => kb = Some(b),
                Slot::Mouse => ms = Some(b),
            }
        }
    }

    // 第二轮：学习缓存（同一接收器换接口后仍可命中）
    for d in devices {
        let hit = {
            let l = learned().lock().unwrap();
            l.iter().find(|(v, p, _, _)| *v == d.vid && *p == d.pid).copied()
        };
        if let Some((_, _, slot, proto)) = hit {
            if !iface_ok(proto, d) {
                continue;
            }
            let taken = match slot {
                Slot::Keyboard => kb.is_some(),
                Slot::Mouse => ms.is_some(),
            };
            if taken {
                continue;
            }
            let b = make_binding(d, slot, proto, name_for(slot));
            match slot {
                Slot::Keyboard => kb = Some(b),
                Slot::Mouse => ms = Some(b),
            }
        }
    }

    // 第三轮：协议探针（每个 VID:PID 只试一次；单轮最多探 2 个，防止首屏被超时拖住）
    if kb.is_none() || ms.is_none() {
        let mut budget = 2usize;
        for d in devices {
            if budget == 0 {
                break;
            }
            // 已绑定到某个槽的接口不重复探
            let bound = kb.as_ref().is_some_and(|b| b.path == d.path)
                || ms.as_ref().is_some_and(|b| b.path == d.path);
            if bound {
                continue;
            }
            if probe_cooling(d.vid, d.pid) {
                continue;
            }
            // 已知型号已占用的接口不重复探针
            let known = profile_of(d).is_some();
            if known {
                continue;
            }
            if let Some((slot, proto)) = probe(d) {
                let taken = match slot {
                    Slot::Keyboard => kb.is_some(),
                    Slot::Mouse => ms.is_some(),
                };
                if taken {
                    continue;
                }
                learn(d, slot, proto);
                let b = make_binding(d, slot, proto, name_for(slot));
                match slot {
                    Slot::Keyboard => kb = Some(b),
                    Slot::Mouse => ms = Some(b),
                }
                budget -= 1;
            }
            mark_tried(d.vid, d.pid);
        }
    }

    (kb, ms)
}

/// 扫描报告：列出全部 HID 接口与识别结果，写入 scan.txt。
pub fn scan_report(devices: &[HidPath]) -> String {
    let (kb, ms) = resolve(devices);
    let mut s = String::new();
    s.push_str("BatteryTray 设备扫描\n");
    s.push_str("====================\n\n");
    s.push_str(&format!("HID 接口总数：{}\n\n", devices.len()));
    for d in devices {
        s.push_str(&format!(
            "{:04X}:{:04X}  page={:04X} usage={:04X} in={:<4} {}\n",
            d.vid,
            d.pid,
            d.usage_page,
            d.usage,
            d.in_len,
            if d.product.is_empty() { "(无产品名)" } else { &d.product }
        ));
    }
    s.push_str("\n识别结果\n--------\n");
    match &kb {
        Some(b) => s.push_str(&format!(
            "{}：{}  {:04X}:{:04X}  协议={}\n",
            b.slot.cn(), b.name, b.vid, b.pid, b.proto.cn()
        )),
        None => s.push_str("键盘：未识别到接收器\n"),
    }
    match &ms {
        Some(b) => s.push_str(&format!(
            "{}：{}  {:04X}:{:04X}  协议={}\n",
            b.slot.cn(), b.name, b.vid, b.pid, b.proto.cn()
        )),
        None => s.push_str("鼠标：未识别到接收器\n"),
    }
    s.push_str(&format!("\n档案表内置 {} 款：\n", PROFILES.len()));
    for p in PROFILES {
        s.push_str(&format!("- {}（{}）{} / {}\n", p.full, p.name, p.proto.cn(), p.note));
    }
    s
}

fn fmt_exchange(tag: &str, r: Option<Vec<u8>>) -> String {
    match r {
        Some(v) => format!("  {:<12} -> {:02X?}
", tag, &v[..v.len().min(24)]),
        None => format!("  {:<12} -> timeout
", tag),
    }
}

/// 原始报文探针：对候选接口逐族试一次只读命令，输出应答。
/// 用于新设备进门时定位协议（把结果贴进 issue 即可）。
pub fn probe_report(devices: &[HidPath]) -> String {
    let mut s = String::new();
    s.push_str("BatteryTray 原始报文探针（只读命令，不改设备状态）
");
    s.push_str("================================================
");
    for d in devices {
        let vendor = d.usage_page >= 0xFF00;
        let top = d.usage_page == 0x0001 && d.usage == 0;
        if !(vendor || top) || d.in_len < 8 {
            continue;
        }
        s.push_str(&format!(
            "
== {:04X}:{:04X} page={:04X} usage={:04X} in={}  {}
",
            d.vid,
            d.pid,
            d.usage_page,
            d.usage,
            d.in_len,
            if d.product.is_empty() { "(无产品名)" } else { &d.product }
        ));
        let f = compx_frame(0x4A);
        s.push_str(&fmt_exchange("compx 0x4A", hid::exchange(&d.path, &f, &|_: &[u8]| true, 1200)));
        let f2 = compx_frame(0x05);
        s.push_str(&fmt_exchange("compx 0x05", hid::exchange(&d.path, &f2, &|_: &[u8]| true, 1200)));
        let mut t = [0u8; 33];
        t[0] = 0x05;
        t[1] = 0x24;
        t[2] = 0xFA;
        t[3] = 0x48;
        s.push_str(&fmt_exchange("telink", hid::exchange(&d.path, &t, &|_: &[u8]| true, 1200)));
    }
    s.push_str("
说明：电量应答通常为 compx 0x4A 的 byte[5]，或 telink 的 byte[4..6] 电压。
");
    s
}
