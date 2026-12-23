// 设备档案与协议适配层。
// 目标：新键鼠不再需要改常量重编译——按「已知型号表 → 产品名关键字 → 协议探针」三级识别，
// 探针命中的结果写入 devices.txt，下次启动直接复用。
use crate::hid::{self, HidPath};
use crate::rules;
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
    /// Compx / AULA 系：vendor 集合 0xFF02 / 0xFF04，20 字节输出报表，0x13/0x4A，末字节校验
    Compx,
    /// Telink 系：vendor 集合 0001:0000，33 字节输出报表，05 24 FA 48
    Telink,
    /// Ajazz / 249A 系：顶层集合 0001:0000，33 字节无编号报表，00 10 查询，
    /// 应答以 10 00 开头，电量在第 13 字节
    Ajazz,
    /// ATK 系 64 字节通道：vendor 集合 0xFF05，report 0x08，
    /// 帧 08 7D 72 02 00 01 07 01，应答锚点 72 … 07，电量在锚点 +6
    Atk2,
    /// ATK 系 17 字节通道：vendor 集合 0xFF02，report 0x08，帧 08 04 00…，电量在 byte[6]
    Atk1,
    /// SONiX 键盘（黑爵 AK820 MAX / AK980 V2、前行者 F108 Pro 等）：
    /// dongle 05AC:024F / 0C45:FEFE，FF60:0061，33 字节报表，帧 20 01 00…sum
    Sonix,
    /// Semico 三模键盘（Attack Shark X98、黑爵 AK820 Max Plus）：
    /// 1A2C 系，FF02:0002，65 字节报表，帧 AA 55 CC 33 0E
    Semico,
    /// 荣源（Rongyuan）接收器：Attack Shark / 黑爵 / 部分 MSI 在用，
    /// 一条 feature 查询同时回「键盘槽 + 鼠标槽」的电量（89 个接收器型号）
    Rongyuan,
    /// CHERRY MX 3.0S Wireless：FF1C:0092，64 字节，report 0x04，type 0x1A
    Cherry,
    /// MCHOSE 鼠标（L7 / M7 / A7 / K7、A5 V2 Ultra）：FF01:0001，feature 0x12，载荷取反
    McHose,
    /// ATK V75X 键盘：320F:5088（接收器）/ 5055（线），FF1C:0092，report 0x04，seq 回显
    AtkV75,
    /// ATK / VXE 星闪「NK mouse NANO」dongle：373B:1216，FF05:0001，report 0x08，sum 在 byte[1]
    AtkNk,
    /// YJX-CHIP 系鼠标（AJAZZ AJ139 V2 MC / MCHOSE G7 / Smailwolf RS7 等）：
    /// vendor 集合 FF01:0010，无编号 64 字节报表，请求 55 30 A5 …，应答 AA 30 …
    Yjx,
    /// 雷蛇：VID 1532，91 字节 feature，class 0x07 / id 0x80
    Razer,
    /// 罗技 HID++ 1.0 / 2.0：VID 046D，特性现场发现，免型号表
    Hidpp,
    /// 声明式规则（protocols.json）命中，sub 为规则下标
    Rule,
    /// 型号已识别，但电量协议尚未适配（只显示设备名，不显示电量）
    Unknown,
}

impl Proto {
    pub fn tag(self) -> &'static str {
        match self {
            Proto::Compx => "compx",
            Proto::Telink => "telink",
            Proto::Ajazz => "ajazz",
            Proto::Atk2 => "atk2",
            Proto::Atk1 => "atk1",
            Proto::Sonix => "sonix",
            Proto::Semico => "semico",
            Proto::Rongyuan => "rongyuan",
            Proto::Cherry => "cherry",
            Proto::McHose => "mchose",
            Proto::AtkV75 => "atkv75",
            Proto::AtkNk => "atknk",
            Proto::Yjx => "yjx",
            Proto::Razer => "razer",
            Proto::Hidpp => "hidpp",
            Proto::Rule => "rule",
            Proto::Unknown => "none",
        }
    }
    pub fn from_tag(s: &str) -> Option<Proto> {
        match s.trim().to_lowercase().as_str() {
            "compx" | "aula" => Some(Proto::Compx),
            "telink" => Some(Proto::Telink),
            "ajazz" => Some(Proto::Ajazz),
            "atk2" | "atk" => Some(Proto::Atk2),
            "atk1" => Some(Proto::Atk1),
            "sonix" => Some(Proto::Sonix),
            "semico" => Some(Proto::Semico),
            "rongyuan" => Some(Proto::Rongyuan),
            "cherry" => Some(Proto::Cherry),
            "mchose" => Some(Proto::McHose),
            "atkv75" => Some(Proto::AtkV75),
            "atknk" => Some(Proto::AtkNk),
            "yjx" => Some(Proto::Yjx),
            "razer" => Some(Proto::Razer),
            "hidpp" | "logitech" => Some(Proto::Hidpp),
            "rule" | "json" => Some(Proto::Rule),
            "none" | "unknown" => Some(Proto::Unknown),
            _ => None,
        }
    }
    pub fn cn(self) -> &'static str {
        match self {
            Proto::Compx => "Compx/AULA",
            Proto::Telink => "Telink",
            Proto::Ajazz => "AJAZZ 249A",
            Proto::Atk2 => "ATK 64B",
            Proto::Atk1 => "ATK 17B",
            Proto::Sonix => "SONiX",
            Proto::Semico => "Semico",
            Proto::Rongyuan => "荣源双槽",
            Proto::Cherry => "CHERRY",
            Proto::McHose => "MCHOSE",
            Proto::AtkV75 => "ATK V75X",
            Proto::AtkNk => "ATK 星闪",
            Proto::Yjx => "YJX-CHIP",
            Proto::Razer => "Razer",
            Proto::Hidpp => "罗技 HID++",
            Proto::Rule => "自定义规则",
            Proto::Unknown => "未适配",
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
    /// 是否在实机 / 参考项目真机上核对过电量
    pub verified: bool,
}

/// 支持列表。ids 为空表示「型号尚未锁定 VID/PID，靠产品名或协议探针识别」。
///
/// 名单分两档：
///   * verified = true  —— 真机读到过电量，可以对外宣称
///   * verified = false —— 协议已实现、型号来自参考项目的真机记录，本机未复测；
///     卡片照常显示，名单里标「未实测」
pub const PROFILES: &[Profile] = &[
    Profile {
        name: "X99 V2",
        full: "前行者 X99 V2 键盘",
        slot: Slot::Keyboard,
        proto: Proto::Compx,
        ids: &[(0x3554, 0xFA09)],
        hints: &["x99"],
        note: "实测通过",
        verified: true,
    },
    Profile {
        name: "G04",
        full: "阿斯盾 AUSDOM G04 鼠标",
        slot: Slot::Mouse,
        proto: Proto::Telink,
        // FA02 是 2.4G 接收器，FB01 是插线后的鼠标直连接口。
        ids: &[(0x248A, 0xFA02), (0x248A, 0xFB01)],
        hints: &["g04", "ausdom"],
        note: "实测通过",
        verified: true,
    },
    Profile {
        name: "F2",
        full: "泰坦精英 F2 鼠标（249A 接收器）",
        slot: Slot::Mouse,
        proto: Proto::Ajazz,
        ids: &[(0x249A, 0x5C2F)],
        hints: &["titan", "f2", "泰坦"],
        note: "按提交结果确认",
        verified: true,
    },
    Profile {
        name: "MX 3.0S",
        full: "CHERRY MX 3.0S Wireless 键盘",
        slot: Slot::Keyboard,
        proto: Proto::Cherry,
        ids: &[(0x046A, 0x00EA), (0x046A, 0x00E3)],
        hints: &["mx 3.0s", "mx30s"],
        note: "协议按参考项目真机记录",
        verified: false,
    },
    Profile {
        name: "AK820 MAX",
        full: "黑爵 AJAZZ AK820 MAX 键盘（SONiX dongle）",
        slot: Slot::Keyboard,
        proto: Proto::Sonix,
        ids: &[],
        hints: &["ak820", "ak980"],
        note: "协议按参考项目真机记录",
        verified: false,
    },
    Profile {
        name: "AK980 V2",
        full: "黑爵 AJAZZ AK980 V2 键盘（SONiX 0C45 dongle）",
        slot: Slot::Keyboard,
        proto: Proto::Sonix,
        ids: &[(0x0C45, 0xFEFE)],
        hints: &[],
        note: "协议按参考项目真机记录",
        verified: false,
    },
    Profile {
        name: "X98",
        full: "Attack Shark X98 键盘（Semico）",
        slot: Slot::Keyboard,
        proto: Proto::Semico,
        ids: &[(0x1A2C, 0x8FFF), (0x1A2C, 0xA034)],
        hints: &["x98"],
        note: "协议按参考项目真机记录",
        verified: false,
    },
    Profile {
        name: "V75X",
        full: "ATK V75X 键盘",
        slot: Slot::Keyboard,
        proto: Proto::AtkV75,
        ids: &[(0x320F, 0x5088), (0x320F, 0x5055)],
        hints: &["v75x"],
        note: "协议按参考项目真机记录",
        verified: false,
    },
    Profile {
        name: "NK NANO",
        full: "ATK / VXE 星闪鼠标（NK NANO dongle）",
        slot: Slot::Mouse,
        proto: Proto::AtkNk,
        ids: &[(0x373B, 0x1216)],
        hints: &[],
        note: "协议按参考项目真机记录",
        verified: false,
    },
    Profile {
        name: "L7 Ultra",
        full: "MCHOSE L7 / A5 V2 Ultra 鼠标",
        slot: Slot::Mouse,
        proto: Proto::McHose,
        ids: &[(0x5253, 0x1020), (0x3837, 0x100C)],
        hints: &["mchose", "迈从"],
        note: "协议按参考项目真机记录",
        verified: false,
    },
    Profile {
        name: "YJX-CHIP",
        full: "YJX-CHIP 接收器鼠标（AJAZZ AJ139 V2 / MCHOSE G7 等）",
        slot: Slot::Mouse,
        proto: Proto::Yjx,
        // A8A5 是 2.4G 接收器，A8A4 是插线后的直连。PID 被多个品牌共用，
        // 产品名只有 USB Receiver，卡片只能按芯片族称呼，不写具体品牌。
        ids: &[(0xA8A5, 0x2255), (0xA8A4, 0x2255)],
        hints: &[],
        note: "参考项目真机确认",
        verified: true,
    },
];

#[derive(Clone)]
pub struct Binding {
    pub slot: Slot,
    pub proto: Proto,
    pub name: String,
    pub path: Vec<u16>,
    /// 同一设备的第二条通道（罗技 HID++ 的长包集合）；没有则为 None
    pub alt: Option<Vec<u16>>,
    pub vid: u16,
    pub pid: u16,
    /// 协议内的子通道：HID++ 设备序号 / 荣源槽位 / 规则下标
    pub sub: u8,
    /// 目标接口的 feature 报表长度（规则 Feature 模式回退长度不能超过它）
    pub feat_len: u16,
}

// ---------------- 学习结果持久化 ----------------

fn learn_path() -> std::path::PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    let dir = std::path::PathBuf::from(base).join("BatteryTray");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("devices.txt")
}

/// 学到的识别结果：VID、PID、槽位、协议、子通道
type Learned = (u16, u16, Slot, Proto, u8);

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
                        let sub = f.get(3).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
                        v.push((vid, pid, slot, proto, sub));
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

/// 学习结果落盘：整份重写成临时文件再原子替换，避免追加写到一半留下残缺缓存。
fn learn(d: &HidPath, slot: Slot, proto: Proto, sub: u8) {
    let entries: Vec<Learned> = {
        let mut l = learned().lock().unwrap();
        // 去重键必须带槽位：荣源接收器一个 VID:PID 会同时产出键盘和鼠标两条
        if l.iter().any(|(v, p, s2, _, _)| *v == d.vid && *p == d.pid && *s2 == slot) {
            return;
        }
        l.push((d.vid, d.pid, slot, proto, sub));
        l.clone()
    };
    let mut body = String::new();
    for (vid, pid, slot, proto, sub) in entries {
        body.push_str(&format!("{:04X}:{:04X}|{}|{}|{}\n", vid, pid, slot.tag(), proto.tag(), sub));
    }
    let _ = crate::diag::write_atomic(&learn_path(), body.as_bytes());
}

// ---------------- 接口筛选 ----------------

/// 某协议对应的 vendor 接口特征。
pub fn iface_ok(proto: Proto, d: &HidPath) -> bool {
    match proto {
        Proto::Compx => {
            (d.usage_page == 0xFF02 || d.usage_page == 0xFF04) && d.in_len >= 20 && d.out_len >= 20
        }
        Proto::Telink => d.usage_page == 0x0001 && d.usage == 0 && d.in_len >= 8,
        Proto::Ajazz => {
            (d.vid == 0x249A || d.vid == 0x248A)
                && d.usage_page == 0x0001
                && d.usage == 0
                && d.in_len >= 32
                && d.out_len >= 32
        }
        // ATK 64 字节私有通道：集合 FF05，输入报表 64 字节
        Proto::Atk2 => d.usage_page == 0xFF05 && d.in_len >= 64,
        // ATK 17 字节通道：集合 FF02 且报表正好 17 字节（与 Compx 的 20 字节区分开）
        Proto::Atk1 => d.usage_page == 0xFF02 && d.in_len == 17,
        Proto::Sonix => d.usage_page == 0xFF60 && d.usage == 0x0061 && d.in_len >= 33 && d.out_len >= 33,
        Proto::Semico => d.usage_page == 0xFF02 && d.usage == 0x0002 && d.in_len == 65,
        Proto::Rongyuan => d.usage_page == 0xFFFF && d.usage == 0x0002 && d.feat_len >= 7,
        Proto::Cherry | Proto::AtkV75 => d.usage_page == 0xFF1C && d.usage == 0x0092 && d.in_len >= 32,
        Proto::McHose => d.usage_page == 0xFF01 && d.usage == 0x0001 && d.feat_len >= 65,
        Proto::Yjx => d.usage_page == 0xFF01 && d.usage == 0x0010 && d.in_len >= 65 && d.out_len >= 65,
        Proto::AtkNk => d.usage_page == 0xFF05 && d.usage <= 0x0001 && d.out_len >= 64,
        Proto::Razer => d.feat_len == 91,
        Proto::Hidpp => {
            (d.usage_page == 0xFF00 && (d.usage == 0x0001 || d.usage == 0x0002) && d.out_len >= 7)
                || (d.usage_page == 0xFF43 && d.out_len >= 7)
        }
        Proto::Rule => d.usage_page >= 0xFF00 || d.feat_len > 0,
        Proto::Unknown => false,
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

/// 产品名只说明「是个接收器」时，型号只能靠 VID:PID 或协议判断。
fn generic_product(name: &str) -> bool {
    let mut rest = name.to_lowercase();
    for w in [
        "2.4g",
        "wireless",
        "receiver",
        "dongle",
        "usb",
        "hid",
        "composite",
        "device",
        "keyboard",
        "mouse",
        "gaming",
        "nano",
    ] {
        rest = rest.replace(w, "");
    }
    !rest.chars().any(|c| c.is_alphanumeric())
}

/// 接收器 VID:PID 常被同厂多款型号共用（320F:5088 就有 ATK V75X、VGN N75 PRO）。
/// 产品名已经说出别的型号时，不能再按 ID 叫成档案里的那一款。
fn id_claim_ok(p: &Profile, name: &str) -> bool {
    p.hints.is_empty()
        || name.is_empty()
        || generic_product(name)
        || p.hints.iter().any(|h| name.contains(h))
}

/// 卡片短名：产品名能说出型号时以产品名为准，否则沿用档案名。
fn product_label(d: &HidPath, slot: Slot) -> String {
    const ALIASES: [(&str, &str); 2] = [("atk v75x", "V75X"), ("vgn n75 pro", "N75 PRO")];
    let name = d.product.trim();
    let low = name.to_lowercase();
    if let Some((_, label)) = ALIASES.iter().find(|(key, _)| low.contains(key)) {
        return (*label).to_string();
    }
    if name.is_empty() || generic_product(&low) {
        return name_for(slot).to_string();
    }
    clean_product_name(name)
}

/// 去掉「2.4G Dongle」「Wireless Receiver」这类通用尾巴，卡片上只留型号。
fn clean_product_name(name: &str) -> String {
    let low = name.to_lowercase();
    let cut = [" 2.4g", " wireless", " dongle", " receiver", " usb"]
        .iter()
        .filter_map(|t| low.find(t))
        .min()
        .unwrap_or(name.len());
    name.get(..cut).unwrap_or(name).trim().to_string()
}

// ---------------- 协议读取 ----------------

/// 锂电开路电压 → 剩余电量。曲线表全项目只保留一份（`hidpp::lithium_percent`），
/// 这里直接复用，避免两份表改一处漏一处。低端刻意保守，读不准也要提前报警。
fn percent_from_mv(mv: i32) -> u8 {
    crate::hidpp::lithium_percent(mv)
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
    *last_raw().lock().unwrap() = r.clone();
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
    *last_raw().lock().unwrap() = r.clone();
    let mv = raw * 990 / 240;
    Some((percent_from_mv(mv), r[6] != 0))
}

/// 249A / 248A 鼠标：33 字节无编号报表。
/// Windows 的读回可能带一个 0 前缀，也可能直接从命令字节开始，两种布局都接受。
fn parse_ajazz(b: &[u8]) -> Option<(u8, bool)> {
    let p = if b.starts_with(&[0x10, 0x00]) {
        b
    } else if b.starts_with(&[0x00, 0x10, 0x00]) {
        &b[1..]
    } else {
        return None;
    };
    if p.len() < 32 || p[13] > 100 || p[14] == 0 {
        return None;
    }
    if checksum_sum(p, 4, 31) != p[31] {
        return None;
    }
    Some((p[13], p[12] != 0))
}

pub fn read_ajazz(path: &[u16]) -> Option<(u8, bool)> {
    retry_once(&|| {
        let mut f = [0u8; 33];
        f[0] = 0x00;
        f[1] = 0x10;
        let r = hid::exchange1(path, &f, &|b: &[u8]| parse_ajazz(b).is_some(), 1500)?;
        let result = parse_ajazz(&r)?;
        *last_raw().lock().unwrap() = r;
        Some(result)
    })
}

pub fn read(proto: Proto, path: &[u16], alt: Option<&[u16]>, slot: Slot, sub: u8, feat_len: u16) -> Option<(u8, bool)> {
    match proto {
        Proto::Compx => read_compx(path),
        Proto::Telink => read_telink(path),
        Proto::Ajazz => read_ajazz(path),
        Proto::Atk2 => read_atk2(path),
        Proto::Atk1 => read_atk1(path),
        Proto::Sonix => read_sonix(path),
        Proto::Semico => read_semico(path),
        Proto::Rongyuan => read_rongyuan(path, slot),
        Proto::Cherry => read_cherry(path),
        Proto::McHose => read_mchose(path),
        Proto::AtkV75 => read_atk_v75(path),
        Proto::AtkNk => read_atk_nk(path),
        Proto::Yjx => read_yjx(path),
        Proto::Razer => read_razer(path),
        Proto::Hidpp => read_hidpp(path, alt, sub),
        Proto::Rule => rules::read_by_index(sub as usize, path, feat_len),
        Proto::Unknown => None,
    }
}

// ---------------- 新增协议族 ----------------

/// 在报文里找一段特征字节，返回起始下标。
/// Report ID 为 0 的集合，回包不带 ID 字节；带 ID 的固件会多一个前缀。
/// 两种布局都靠特征串定位，避免「偏移差一位、读数错得莫名其妙」。
fn anchor(b: &[u8], pat: &[u8]) -> Option<usize> {
    if pat.is_empty() || b.len() < pat.len() {
        return None;
    }
    (0..=b.len() - pat.len()).find(|i| &b[*i..*i + pat.len()] == pat)
}

fn checksum_sum(b: &[u8], from: usize, to: usize) -> u8 {
    let mut s: u32 = 0;
    for x in &b[from..to.min(b.len())] {
        s += *x as u32;
    }
    (s & 0xFF) as u8
}

/// 单发协议（SONiX / Semico / CHERRY / ATK V75X）首帧常被丢，失败后补一次。
fn retry_once(f: &dyn Fn() -> Option<(u8, bool)>) -> Option<(u8, bool)> {
    match f() {
        Some(v) => Some(v),
        None => {
            std::thread::sleep(std::time::Duration::from_millis(120));
            f()
        }
    }
}

fn accept_level(lvl: u8, charging: bool, raw: &[u8]) -> Option<(u8, bool)> {
    if lvl == 0 || lvl > 100 {
        return None;
    }
    *last_raw().lock().unwrap() = raw.to_vec();
    Some((lvl, charging))
}

/// SONiX 键盘：33 字节报表，帧 00 20 01 … sum（sum = byte1..31 之和），电量在 byte[4]。
pub fn read_sonix(path: &[u16]) -> Option<(u8, bool)> {
    retry_once(&|| read_sonix_once(path))
}

fn read_sonix_once(path: &[u16]) -> Option<(u8, bool)> {
    let mut f = [0u8; 33];
    f[0] = 0x00;
    f[1] = 0x20;
    f[2] = 0x01;
    f[32] = checksum_sum(&f, 1, 32);
    let r = hid::exchange1(
        path,
        &f,
        &|b: &[u8]| {
            // Report ID 为 0 时回包不带 ID 字节，两种布局都靠 20 01 锚点对齐
            anchor(b, &[0x20, 0x01]).is_some()
        },
        900,
    )?;
    let i = anchor(&r, &[0x20, 0x01])?;
    accept_level(*r.get(i + 3)?, false, &r)
}

/// Semico 三模键盘：65 字节，帧 00 AA 55 CC 33 0E，应答 AA 55 CC 33 0E pct state。
pub fn read_semico(path: &[u16]) -> Option<(u8, bool)> {
    retry_once(&|| read_semico_once(path))
}

fn read_semico_once(path: &[u16]) -> Option<(u8, bool)> {
    let mut f = [0u8; 65];
    f[0] = 0x00;
    f[1] = 0xAA;
    f[2] = 0x55;
    f[3] = 0xCC;
    f[4] = 0x33;
    f[5] = 0x0E;
    let head = [0xAA, 0x55, 0xCC, 0x33, 0x0E];
    let r = hid::exchange1(path, &f, &|b: &[u8]| anchor(b, &head).is_some(), 1000)?;
    let i = anchor(&r, &head)?;
    // state 0 = 键盘关机 / 不在 2.4G 模式
    if *r.get(i + 6)? == 0 {
        return None;
    }
    accept_level(*r.get(i + 5)?, false, &r)
}

/// 荣源接收器：一条 feature 查询同时回两个槽位。
/// 应答 [0]=id [1]=ok [2]=键盘% [3]=鼠标% [4]=键盘离线 [5]=鼠标离线
pub fn read_rongyuan(path: &[u16], slot: Slot) -> Option<(u8, bool)> {
    let r = rongyuan_status(path)?;
    let (lvl, off) = match slot {
        Slot::Keyboard => (r[2], r[4]),
        Slot::Mouse => (r[3], r[5]),
    };
    if off != 0 {
        return None;
    }
    accept_level(lvl, false, &r)
}

fn rongyuan_status(path: &[u16]) -> Option<Vec<u8>> {
    // feat_len 因接收器而异（7~64 都有可能），HidD_SetFeature 要求缓冲长度与报表长度一致，
    // 所以按常见长度各试一次，第一次写成功就以该长度读回。
    for len in [8usize, 16, 32, 64] {
        let mut cmd = vec![0u8; len];
        cmd[0] = 0x00;
        cmd[1] = 0xF7;
        if !hid::set_feature(path, &cmd) {
            continue;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        for _ in 0..3 {
            if let Some(r) = hid::get_feature(path, 0x00, len.max(8)) {
                if r.len() >= 7 && (r[2] | r[3] | r[4] | r[5] | r[6]) != 0 {
                    return Some(r);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    }
    None
}

/// CHERRY MX 3.0S Wireless：64 字节，report 0x04，type 0x1A，电量在 byte[8]，byte[9] 为 USB 供电。
pub fn read_cherry(path: &[u16]) -> Option<(u8, bool)> {
    retry_once(&|| read_cherry_once(path))
}

fn read_cherry_once(path: &[u16]) -> Option<(u8, bool)> {
    let mut f = [0u8; 64];
    f[0] = 0x04;
    f[3] = 0x1A;
    f[4] = 0x03;
    f[7] = 0x55;
    let sum: u32 = f[3..].iter().map(|b| *b as u32).sum();
    f[1] = (sum & 0xFF) as u8;
    f[2] = ((sum >> 8) & 0xFF) as u8;
    let r = hid::exchange1(
        path,
        &f,
        &|b: &[u8]| b.len() >= 10 && b[0] == 0x04 && b[3] == 0x1A,
        900,
    )?;
    accept_level(r[8], r[9] != 0, &r)
}

/// MCHOSE 鼠标：feature 0x12，载荷整段取反（含补齐的 0xFF）。
pub fn read_mchose(path: &[u16]) -> Option<(u8, bool)> {
    let mut req = [0xFFu8; 65];
    req[0] = 0x12;
    req[1] = 0x06 ^ 0xFF;
    let mut best: Option<(u8, bool, Vec<u8>)> = None;
    for attempt in 0..4 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if !hid::set_feature(path, &req) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(120));
        let Some(r) = hid::get_feature(path, 0x12, 65) else { continue };
        if r.len() < 13 || r[0] != 0x12 || r[1] != (0x06 ^ 0xFF) {
            continue;
        }
        let mut p = [0u8; 11];
        for (i, slot) in p.iter_mut().enumerate() {
            *slot = r.get(2 + i).copied().unwrap_or(0) ^ 0xFF;
        }
        if p.iter().all(|b| *b == 0) {
            continue; // 鼠标休眠，接收器只回空载荷
        }
        let field = (p[0] as u16) | ((p[1] as u16) << 8);
        if !matches!(field, 0x5253 | 0x41E4 | 0x3837) {
            continue;
        }
        if p[9] <= 100 {
            best = Some((p[9], p[10] != 0, r));
        }
    }
    let (lvl, chg, raw) = best?;
    accept_level(lvl, chg, &raw)
}

/// ATK V75X 键盘：report 0x04 + 序号回显 + type 0x1A，电量在 byte[8]，byte[9] 为充电态。
pub fn read_atk_v75(path: &[u16]) -> Option<(u8, bool)> {
    retry_once(&|| read_atk_v75_once(path))
}

fn read_atk_v75_once(path: &[u16]) -> Option<(u8, bool)> {
    static SEQ: Mutex<u16> = Mutex::new(0);
    let seq = {
        let mut s = SEQ.lock().unwrap();
        *s = (*s % 0xFFFF) + 1;
        *s
    };
    let mut f = [0u8; 32];
    f[0] = 0x04;
    f[1] = (seq & 0xFF) as u8;
    f[2] = (seq >> 8) as u8;
    f[3] = 0x1A;
    let lo = f[1];
    let hi = f[2];
    let r = hid::exchange1(
        path,
        &f,
        &|b: &[u8]| {
            b.len() >= 10 && b[0] == 0x04 && b[1] == lo && b[2] == hi && b[3] == 0x1A && b[5] == 0 && b[6] == 0
        },
        1100,
    )?;
    if r[9] > 2 {
        return None;
    }
    accept_level(r[8], r[9] == 1 || r[9] == 2, &r)
}

/// ATK / VXE 星闪 NK dongle：report 0x08，byte[1] 为 byte2..63 之和，cmd 0x07 电量 / 0x0F 充电。
pub fn read_atk_nk(path: &[u16]) -> Option<(u8, bool)> {
    fn query(path: &[u16], cmd: u8) -> Option<u8> {
        let mut f = [0u8; 64];
        f[0] = 0x08;
        f[2] = 0x72;
        f[3] = 0x02;
        f[5] = 0x01;
        f[6] = cmd;
        f[7] = 0x01;
        f[1] = checksum_sum(&f, 2, 64);
        let r = hid::exchange1(
            path,
            &f,
            &|b: &[u8]| b.len() >= 8 && b[0] == 0x08 && b[1] == 0x72 && b[5] == cmd,
            800,
        )?;
        if r[2] == 0xFF {
            return None;
        }
        r.get(7).copied()
    }
    let lvl = query(path, 0x07)?;
    if lvl == 0 || lvl > 100 {
        return None;
    }
    let chg = query(path, 0x0F) == Some(1);
    Some((lvl, chg))
}

/// YJX-CHIP 系鼠标：无编号 64 字节报表，请求 55 30 A5 …，应答 AA 30 …，
/// 电量在 byte[8]，byte[9] 非 0 表示 USB 供电。
pub fn read_yjx(path: &[u16]) -> Option<(u8, bool)> {
    retry_once(&|| read_yjx_once(path))
}

/// 请求帧：report id 0 + 命令字节，补零到 65 字节（与接口的输出报表等长）。
fn yjx_frame(cmd: &[u8; 8]) -> [u8; 65] {
    let mut f = [0u8; 65];
    f[1..9].copy_from_slice(cmd);
    f
}

/// 与 parse_ajazz 同理：Windows 的读回可能带一个 0 前缀（无编号报表的 report id 字节）。
/// 接收器还会主动上报 AA FA / AA ED 等无关报文，只认 AA 30 开头的。
fn parse_yjx(b: &[u8]) -> Option<(u8, bool)> {
    let p = if b.starts_with(&[0xAA, 0x30]) {
        b
    } else if b.starts_with(&[0x00, 0xAA, 0x30]) {
        &b[1..]
    } else {
        return None;
    };
    if p.len() < 10 || p[8] > 100 {
        return None;
    }
    Some((p[8], p[9] != 0))
}

fn read_yjx_once(path: &[u16]) -> Option<(u8, bool)> {
    let hit = |b: &[u8]| parse_yjx(b).is_some();
    // 两份参考记录的请求第 3 字节不同：HaloBattery 在 MCHOSE G7 真机上确认过 0B，
    // ajazz-aj139-macos 发的是 2E，所以先发已确认的，无应答再试另一种。
    let confirmed = yjx_frame(&[0x55, 0x30, 0xA5, 0x0B, 0x2E, 0x01, 0x01, 0x01]);
    let other = yjx_frame(&[0x55, 0x30, 0xA5, 0x2E, 0x2E, 0, 0, 0]);
    let r = match hid::exchange1(path, &confirmed, &hit, 700) {
        Some(r) => r,
        None => hid::exchange1(path, &other, &hit, 800)?,
    };
    let (lvl, chg) = parse_yjx(&r)?;
    accept_level(lvl, chg, &r)
}

/// 雷蛇：91 字节 feature（report id 0），class 0x07，id 0x80 电量 / 0x84 充电。
pub fn read_razer(path: &[u16]) -> Option<(u8, bool)> {
    let mut args = [0u8; 80];
    razer_command(path, 0x80, &mut args)?;
    let pct = ((args[1] as u32 * 100 + 127) / 255) as u8;
    let mut ch = [0u8; 80];
    let charging = razer_command(path, 0x84, &mut ch).map(|_| ch[1] == 1).unwrap_or(false);
    accept_level(pct, charging, &args[..8])
}

/// 返回实际可用的 transaction id（不同型号不同），失败返回 None。
fn razer_command(path: &[u16], cmd: u8, args: &mut [u8; 80]) -> Option<u8> {
    // 整体时间预算：Synapse 占着通道时不能每轮都空转两秒
    let deadline = unsafe { crate::ffi::GetTickCount64() } + 900;
    for tid in [0x1F, 0x3F, 0xFF, 0x08, 0x9F] {
        if unsafe { crate::ffi::GetTickCount64() } > deadline {
            break;
        }
        let mut rep = [0u8; 91];
        rep[1] = tid;
        rep[5] = 0x02;
        rep[6] = 0x07;
        rep[7] = cmd;
        let mut crc = 0u8;
        for b in &rep[2..88] {
            crc ^= *b;
        }
        rep[88] = crc;
        if !hid::set_feature(path, &rep) {
            return None;
        }
        for attempt in 0..6 {
            std::thread::sleep(std::time::Duration::from_millis(if attempt == 0 { 15 } else { 40 }));
            let Some(r) = hid::get_feature(path, 0x00, 91) else { continue };
            if r.len() < 89 {
                continue;
            }
            let mut rcrc = 0u8;
            for b in &r[2..88] {
                rcrc ^= *b;
            }
            if r[1] != tid || r[5] != 0x02 || r[6] != 0x07 || r[7] != cmd || r[88] != rcrc {
                continue;
            }
            match r[0] {
                0x02 => {
                    args.copy_from_slice(&r[8..88]);
                    return Some(tid);
                }
                0x01 => continue,                       // busy
                0x04 => break,                          // 接收器超时，换 tid
                0x03 | 0x05 => return None,             // 不支持
                _ => break,
            }
        }
    }
    None
}

/// 罗技 HID++：sub 为设备序号。
fn read_hidpp(path: &[u16], alt: Option<&[u16]>, idx: u8) -> Option<(u8, bool)> {
    match alt {
        Some(a) if a != path => crate::hidpp::Hidpp::from_paths(Some(path), Some(a)).read_level(idx),
        // 只有一条通道：不确定它是短包集合还是长包集合，两种报文各试一次
        _ => crate::hidpp::Hidpp::from_paths(Some(path), None)
            .read_level(idx)
            .or_else(|| crate::hidpp::Hidpp::from_paths(None, Some(path)).read_level(idx)),
    }
}

// ---------------- ATK 系 ----------------

/// 最近一次成功应答的原始报文，供 `--read` 打印（用于核对偏移）
fn last_raw() -> &'static Mutex<Vec<u8>> {
    static R: OnceLock<Mutex<Vec<u8>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn take_raw() -> Vec<u8> {
    let mut r = last_raw().lock().unwrap();
    std::mem::take(&mut *r)
}

/// ATK 64 字节通道的查询帧：report id 0x08 + 7 字节命令，其余补零到 64。
pub fn atk2_frame() -> [u8; 64] {
    let mut f = [0u8; 64];
    f[0] = 0x08;
    f[1] = 0x7D;
    f[2] = 0x72;
    f[3] = 0x02;
    f[4] = 0x00;
    f[5] = 0x01;
    f[6] = 0x07;
    f[7] = 0x01;
    f
}

/// 在应答里找 72 … 07 锚点。回包是否带 report id 因固件而异，
/// 用锚点定位偏移，两种布局都能解：无 id 时锚点下标 1，有 id 时 2。
fn atk_anchor(r: &[u8]) -> Option<usize> {
    if r.len() < 6 {
        return None;
    }
    (0..=r.len() - 5).find(|i| r[*i] == 0x72 && r[i + 4] == 0x07)
}

/// ATK 64 字节通道电量查询。
pub fn read_atk2(path: &[u16]) -> Option<(u8, bool)> {
    let frame = atk2_frame();
    let r = hid::exchange(path, &frame, &|b: &[u8]| b.len() >= 8 && atk_anchor(b).is_some(), 3000)?;
    let i = atk_anchor(&r)?;
    let level = *r.get(i + 6)?;
    if level == 0 || level > 100 {
        return None;
    }
    // 电压：锚点 +7/+8 小端毫伏（部分型号不带，缺字节时置 0）
    let mv = match (r.get(i + 7), r.get(i + 8)) {
        (Some(a), Some(b)) => (*a as i32) | ((*b as i32) << 8),
        _ => 0,
    };
    *last_raw().lock().unwrap() = r.clone();
    let charging = (2500..=4500).contains(&mv) && mv >= 4150;
    Some((level, charging))
}

/// ATK 17 字节通道电量查询（FF02 + 17 字节报表）。
pub fn read_atk1(path: &[u16]) -> Option<(u8, bool)> {
    let mut f = [0u8; 17];
    f[0] = 0x08;
    f[1] = 0x04;
    let r = hid::exchange(path, &f, &|b: &[u8]| b.len() >= 7 && b[0] == 0x08, 3000)?;
    let level = *r.get(6)?;
    if level == 0 || level > 100 {
        return None;
    }
    *last_raw().lock().unwrap() = r.clone();
    Some((level, false))
}

/// 与键鼠电量无关的外设（音频、摄像头、触摸屏一类）。
/// 识别与诊断都共用这份名单，避免两处松紧不一致。
pub(crate) fn unrelated_peripheral(name: &str) -> bool {
    let n = name.to_lowercase();
    const BAD: [&str; 7] = ["microphone", "audio", "camera", "webcam", "touch", "vhf", "tablet"];
    BAD.iter().any(|b| n.contains(b))
}

/// 候选过滤：只对「长得像键鼠接收器」的接口做探针。
/// 否则每次刷新都会对麦克风、虚拟触摸屏等设备发帧并等超时，把刷新线程拖死。
fn plausible(d: &HidPath) -> bool {
    if unrelated_peripheral(&d.product) {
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
/// 返回命中的 (槽位, 协议, 子通道)——荣源接收器一次能给两个槽位。
fn probe(d: &HidPath) -> Vec<(Slot, Proto, u8)> {
    let mut out: Vec<(Slot, Proto, u8)> = Vec::new();
    if !plausible(d) {
        return out;
    }

    // 荣源：一条 feature 查询同时确认键盘槽与鼠标槽
    if d.usage_page == 0xFFFF && d.usage == 0x0002 && d.feat_len >= 7 {
        if let Some(r) = rongyuan_status(&d.path) {
            let kb_ok = r[4] == 0 && r[2] >= 1 && r[2] <= 100;
            let ms_ok = r[5] == 0 && r[3] >= 1 && r[3] <= 100;
            if kb_ok {
                out.push((Slot::Keyboard, Proto::Rongyuan, 0));
            }
            if ms_ok {
                out.push((Slot::Mouse, Proto::Rongyuan, 1));
            }
            if !out.is_empty() {
                return out;
            }
        }
    }

    // SONiX 键盘（黑爵 / 前行者 F108 Pro 一类）
    if d.usage_page == 0xFF60 && d.usage == 0x0061 && d.in_len >= 33 && read_sonix(&d.path).is_some() {
        out.push((Slot::Keyboard, Proto::Sonix, 0));
        return out;
    }

    // Semico 三模键盘
    if d.usage_page == 0xFF02 && d.usage == 0x0002 && d.in_len == 65 && read_semico(&d.path).is_some() {
        out.push((Slot::Keyboard, Proto::Semico, 0));
        return out;
    }

    // FF1C:0092 —— CHERRY 与 ATK V75X 共用通道，先按 CHERRY 帧问，再按 V75X 帧问。
    // 读包只要 10 字节就够，报表长度不同的固件也给它一次机会。
    if d.usage_page == 0xFF1C && d.usage == 0x0092 && d.in_len >= 10 {
        if read_cherry(&d.path).is_some() {
            out.push((Slot::Keyboard, Proto::Cherry, 0));
            return out;
        }
        if read_atk_v75(&d.path).is_some() {
            out.push((Slot::Keyboard, Proto::AtkV75, 0));
            return out;
        }
    }

    // ATK 64 字节私有通道
    if d.usage_page == 0xFF05 && d.in_len >= 64 {
        if let Some((lvl, _)) = read_atk2(&d.path) {
            if (1..=100).contains(&lvl) {
                out.push((Slot::Mouse, Proto::Atk2, 0));
                return out;
            }
        }
        if d.out_len >= 64 {
            if let Some((lvl, _)) = read_atk_nk(&d.path) {
                if (1..=100).contains(&lvl) {
                    out.push((Slot::Mouse, Proto::AtkNk, 0));
                    return out;
                }
            }
        }
    }

    // ATK 17 字节通道
    if d.usage_page == 0xFF02 && d.in_len == 17 {
        if let Some((lvl, _)) = read_atk1(&d.path) {
            if (1..=100).contains(&lvl) {
                out.push((Slot::Mouse, Proto::Atk1, 0));
                return out;
            }
        }
    }

    // MCHOSE 鼠标（feature 通道）
    if d.usage_page == 0xFF01 && d.usage == 0x0001 && d.feat_len >= 65 && read_mchose(&d.path).is_some() {
        out.push((Slot::Mouse, Proto::McHose, 0));
        return out;
    }

    // 雷蛇：只在确认是雷蛇 VID 时发，避免把 91 字节 feature 写到别的设备上
    if d.vid == 0x1532 && d.feat_len == 91 && !razer_not_kb_ms(&d.product) && read_razer(&d.path).is_some() {
        out.push((razer_slot(d.pid), Proto::Razer, 0));
        return out;
    }

    // 249A / 248A 鼠标：33 字节顶层集合，先于通用 Compx / Telink 探测。
    if iface_ok(Proto::Ajazz, d) && read_ajazz(&d.path).is_some() {
        out.push((Slot::Mouse, Proto::Ajazz, 0));
        return out;
    }

    // YJX-CHIP 系鼠标（AJAZZ AJ139 V2 / MCHOSE G7 等）
    if iface_ok(Proto::Yjx, d) && read_yjx(&d.path).is_some() {
        out.push((Slot::Mouse, Proto::Yjx, 0));
        return out;
    }

    // Compx/AULA：vendor 定义页，20 字节以上输入报表
    if d.usage_page >= 0xFF00 && d.in_len >= 20 && probe_compx(&d.path).is_some() {
        out.push((Slot::Keyboard, Proto::Compx, 0));
        return out;
    }

    // Telink：顶层集合（usage 0）或 vendor 页，响应 05 xx FA 48
    if probe_telink(&d.path).is_some() {
        out.push((Slot::Mouse, Proto::Telink, 0));
        return out;
    }
    out
}

fn make_binding(d: &HidPath, slot: Slot, proto: Proto, name: &str, sub: u8) -> Binding {
    Binding {
        slot,
        proto,
        name: name.to_string(),
        path: d.path.clone(),
        alt: None,
        vid: d.vid,
        pid: d.pid,
        sub,
        feat_len: d.feat_len,
    }
}

fn name_for(slot: Slot) -> &'static str {
    match slot {
        Slot::Keyboard => "键盘",
        Slot::Mouse => "鼠标",
    }
}

fn place(kb: &mut Option<Binding>, ms: &mut Option<Binding>, b: Binding) -> bool {
    match b.slot {
        Slot::Keyboard => {
            if kb.is_none() {
                *kb = Some(b);
                true
            } else {
                false
            }
        }
        Slot::Mouse => {
            if ms.is_none() {
                *ms = Some(b);
                true
            } else {
                false
            }
        }
    }
}

/// 型号认出来但协议没通时的占位名；同一型号有多条 collection 时留最长的那条。
fn keep_model(
    kb_model: &mut Option<(String, Vec<u16>, u16, u16, u16)>,
    ms_model: &mut Option<(String, Vec<u16>, u16, u16, u16)>,
    slot: Slot,
    name: String,
    d: &HidPath,
) {
    let slot_ref = match slot {
        Slot::Keyboard => kb_model,
        Slot::Mouse => ms_model,
    };
    let better = match &slot_ref {
        None => true,
        Some((_, _, _, _, l)) => d.in_len > *l,
    };
    if better {
        *slot_ref = Some((name, d.path.clone(), d.vid, d.pid, d.in_len));
    }
}

/// 荣源（Rongyuan）接收器 VID:PID 表：Attack Shark / 黑爵 / 部分 MSI 在用，
/// 一条 feature 查询同时回键盘槽与鼠标槽。
const RONGYUAN_IDS: [(u16, u16); 81] = [
    (0x0DB0, 0x197E), (0x0DB0, 0x8E9A), (0x145F, 0x0376), (0x145F, 0x038D), (0x14A5, 0xC045),
    (0x25AA, 0x2008), (0x25AA, 0x4008), (0x25AA, 0x4018), (0x3151, 0x4011), (0x3151, 0x4014),
    (0x3151, 0x4017), (0x3151, 0x4021), (0x3151, 0x4027), (0x3151, 0x402D), (0x3151, 0x4038),
    (0x3151, 0x5006), (0x3151, 0x5007), (0x3151, 0x5008), (0x3151, 0x5020), (0x3151, 0x5026),
    (0x3151, 0x502B), (0x3151, 0x5031), (0x3151, 0x5037), (0x3151, 0x5038), (0x3151, 0x503D),
    (0x3151, 0x503F), (0x3151, 0x5040), (0x3151, 0x5042), (0x3151, 0x5045), (0x3151, 0x504B),
    (0x3151, 0x504E), (0x3151, 0x5050), (0x3151, 0x5052), (0x3151, 0x5055), (0x3151, 0x505A),
    (0x342D, 0xE3E0), (0x342D, 0xE3E1), (0x342D, 0xE3E2), (0x342D, 0xE3E6), (0x342D, 0xE3E7),
    (0x342D, 0xE3E8), (0x342D, 0xE3F5), (0x342D, 0xE3F6), (0x342D, 0xE3F7), (0x342D, 0xE3FB),
    (0x342D, 0xE3FC), (0x342D, 0xE3FD), (0x347A, 0xA302), (0x347A, 0xA305), (0x374A, 0xA205),
    (0x374A, 0xA217), (0x374A, 0xA220), (0x374A, 0xA223), (0x374A, 0xA226), (0x374A, 0xA229),
    (0x374A, 0xA234), (0x374A, 0xA237), (0x374A, 0xA251), (0x374A, 0xA263), (0x374A, 0xA268),
    (0x374A, 0xA311), (0x374A, 0xA314), (0x374A, 0xA319), (0x374A, 0xA322), (0x374A, 0xA329),
    (0x374A, 0xA355), (0x379A, 0x1804), (0x379A, 0x1807), (0x38A9, 0x0002), (0x38EE, 0x0000),
    (0x38EE, 0x0002), (0x38EE, 0x0039), (0x391D, 0x1A04), (0x391D, 0x1A08), (0x391D, 0x1A0E),
    (0x391D, 0x1A13), (0x391D, 0x1A25), (0x391D, 0x1A2B), (0x391D, 0x1A34), (0x391D, 0x2017),
    (0x391D, 0x2A05),
];

fn is_rongyuan(vid: u16, pid: u16) -> bool {
    RONGYUAN_IDS.contains(&(vid, pid))
}

/// 雷蛇的耳机、手柄也会暴露同一条 91 字节 feature 通道，别把它们塞进键鼠槽。
fn razer_not_kb_ms(name: &str) -> bool {
    let n = name.to_lowercase();
    const BAD: [&str; 10] = [
        "headset", "headphone", "blackshark", "kraken", "barracuda", "hammerhead", "mouse bungee",
        "speaker", "leviathan", "handheld",
    ];
    BAD.iter().any(|b| n.contains(b))
}

/// 雷蛇型号 → 槽位（键盘 / 键盘垫 / 笔记本与鼠标分开两张表，照 OpenRazer 抄，不做 PID 区间猜测）
fn razer_slot(pid: u16) -> Slot {
    const KB: [u16; 126] = [
        0x010D, 0x010E, 0x010F, 0x0111, 0x0113, 0x0118, 0x011A, 0x011B, 0x011C, 0x0201, 0x0202, 0x0203, 0x0204,
        0x0205, 0x0207, 0x0208, 0x0209, 0x020F, 0x0210, 0x0211, 0x0214, 0x0216, 0x0217, 0x021A, 0x021E, 0x021F,
        0x0220, 0x0221, 0x0224, 0x0225, 0x0226, 0x0227, 0x0228, 0x022A, 0x022B, 0x022C, 0x022D, 0x022F, 0x0232,
        0x0233, 0x0234, 0x0235, 0x0237, 0x0239, 0x023A, 0x023B, 0x023F, 0x0240, 0x0241, 0x0243, 0x0244, 0x0245,
        0x0246, 0x024A, 0x024B, 0x024C, 0x024D, 0x024E, 0x0252, 0x0253, 0x0255, 0x0256, 0x0257, 0x0258, 0x0259,
        0x025A, 0x025C, 0x025D, 0x025E, 0x0266, 0x0268, 0x0269, 0x026A, 0x026B, 0x026C, 0x026D, 0x026E, 0x026F,
        0x0270, 0x0271, 0x0276, 0x0279, 0x027A, 0x0282, 0x0287, 0x028A, 0x028B, 0x028C, 0x028D, 0x028F, 0x0290,
        0x0292, 0x0293, 0x0294, 0x0295, 0x0296, 0x0298, 0x029D, 0x029E, 0x029F, 0x02A0, 0x02A1, 0x02A2, 0x02A3,
        0x02A5, 0x02A6, 0x02A7, 0x02B0, 0x02B6, 0x02B8, 0x02B9, 0x02BA, 0x02C5, 0x02C6, 0x02C7, 0x02C9, 0x02CD,
        0x02CF, 0x02D2, 0x02D4, 0x02D5, 0x02D7, 0x02E0, 0x02E1, 0x02EA, 0x0A24,
    ];
    if KB.contains(&pid) {
        Slot::Keyboard
    } else {
        Slot::Mouse
    }
}

/// G04 插线后会同时出现 FA02 接收器和 FB01 直连鼠标。接收器此时可能返回空电量，
/// 因此直连通道在线时必须让 FA02 让位，才能读到实时电量和充电位。
fn wired_g04_supersedes_receiver(devices: &[HidPath], d: &HidPath) -> bool {
    d.vid == 0x248A
        && d.pid == 0xFA02
        && devices.iter().any(|x| {
            x.vid == 0x248A && x.pid == 0xFB01 && iface_ok(Proto::Telink, x)
        })
}

/// 多级识别：声明式规则 → 罗技 HID++（一拖多）→ 已知型号 → 学习缓存 → 协议探针。
pub fn resolve(devices: &[HidPath]) -> (Option<Binding>, Option<Binding>) {
    let mut kb: Option<Binding> = None;
    let mut ms: Option<Binding> = None;
    // 型号认出来、但找不到对应 vendor 接口时留个名字，避免报告里只剩「未识别」
    let mut kb_model: Option<(String, Vec<u16>, u16, u16, u16)> = None;
    let mut ms_model: Option<(String, Vec<u16>, u16, u16, u16)> = None;

    // 第零轮：用户自己的 protocols.json（优先级最高，可覆盖内置判断）
    for d in devices {
        if let Some((ri, r)) = crate::rules::find(d) {
            let b = make_binding(d, r.slot, Proto::Rule, &r.name, ri as u8);
            if place(&mut kb, &mut ms, b) {
                learn(d, r.slot, Proto::Rule, ri as u8);
            }
        }
    }

    // 第一轮：罗技 HID++（一个接收器可能挂多台设备，必须按 VID:PID 分组整体处理）
    if kb.is_none() || ms.is_none() {
        let mut seen: Vec<(u16, u16)> = Vec::new();
        for d in devices.iter().filter(|d| d.vid == 0x046D) {
            if seen.contains(&(d.vid, d.pid)) {
                continue;
            }
            seen.push((d.vid, d.pid));
            let group: Vec<&HidPath> = devices.iter().filter(|x| x.vid == d.vid && x.pid == d.pid).collect();
            let found = crate::hidpp::discover(&group);
            if found.is_empty() {
                continue;
            }
            let short = group.iter().find(|c| {
                c.out_len == 7 && ((c.usage_page == 0xFF00 && c.usage == 0x0001) || c.usage_page == 0xFF43)
            });
            let long = group.iter().find(|c| {
                c.out_len == 20 && ((c.usage_page == 0xFF00 && c.usage == 0x0002) || c.usage_page == 0xFF43)
            });
            let (path, alt) = match (short, long) {
                (Some(s), Some(l)) => (s.path.clone(), Some(l.path.clone())),
                (None, Some(l)) => (l.path.clone(), None),
                (Some(s), None) => (s.path.clone(), None),
                (None, None) => continue,
            };
            for f in found {
                let b = Binding {
                    slot: f.slot,
                    proto: Proto::Hidpp,
                    name: f.name,
                    path: path.clone(),
                    alt: alt.clone(),
                    vid: d.vid,
                    pid: d.pid,
                    sub: f.index,
                    feat_len: 0,
                };
                if place(&mut kb, &mut ms, b) {
                    if let Some(dd) = short.or(long) {
                        learn(dd, f.slot, Proto::Hidpp, f.index);
                    }
                }
            }
        }
    }

    // 第二轮：已知型号（精确 ID 或产品名）+ 雷蛇 PID 表 + 荣源接收器
    for d in devices {
        if kb.is_some() && ms.is_some() {
            break;
        }
        if wired_g04_supersedes_receiver(devices, d) {
            continue;
        }
        // 雷蛇：型号表外还有一百多个 PID，统一按 feat 长度 + PID 表分槽位
        if d.vid == 0x1532 && d.feat_len == 91 && !razer_not_kb_ms(&d.product) {
            let slot = razer_slot(d.pid);
            let name = if d.product.is_empty() { "Razer 设备" } else { &d.product };
            let b = make_binding(d, slot, Proto::Razer, name, 0);
            if place(&mut kb, &mut ms, b) {
                learn(d, slot, Proto::Razer, 0);
            }
            continue;
        }
        // 荣源接收器：查一次就知道两个槽位在不在线，不必等探针
        if is_rongyuan(d.vid, d.pid) && d.usage_page == 0xFFFF && d.usage == 0x0002 && d.feat_len >= 7 {
            if let Some(r) = rongyuan_status(&d.path) {
                for slot in [Slot::Keyboard, Slot::Mouse] {
                    let (lvl, off) = match slot {
                        Slot::Keyboard => (r[2], r[4]),
                        Slot::Mouse => (r[3], r[5]),
                    };
                    if off != 0 || lvl == 0 || lvl > 100 {
                        continue;
                    }
                    let name = if d.product.is_empty() { name_for(slot) } else { &d.product };
                    let sub = if slot == Slot::Keyboard { 0 } else { 1 };
                    let b = make_binding(d, slot, Proto::Rongyuan, name, sub);
                    if place(&mut kb, &mut ms, b) {
                        learn(d, slot, Proto::Rongyuan, sub);
                    }
                }
            }
        }
        if let Some(p) = profile_of(d) {
            let name = d.product_lower();
            if !id_claim_ok(p, &name) {
                // 共用接收器 ID、产品名却是另一款：卡片先用真实型号占位，
                // 协议交给第四轮探针，别把别的键盘硬套成档案里的型号。
                keep_model(
                    &mut kb_model,
                    &mut ms_model,
                    p.slot,
                    product_label(d, p.slot),
                    d,
                );
                continue;
            }
            if !iface_ok(p.proto, d) {
                // 同一型号会有多个 collection，取输入报表最长的那条作为占位
                keep_model(&mut kb_model, &mut ms_model, p.slot, p.name.to_string(), d);
                continue;
            }
            let already = match p.slot {
                Slot::Keyboard => kb.is_some(),
                Slot::Mouse => ms.is_some(),
            };
            if already {
                continue;
            }
            let b = make_binding(d, p.slot, p.proto, p.name, 0);
            if place(&mut kb, &mut ms, b) {
                learn(d, p.slot, p.proto, 0);
            }
        }
    }

    // 第三轮：学习缓存（同一接收器换接口 / 重启后仍可命中）
    for d in devices {
        if kb.is_some() && ms.is_some() {
            break;
        }
        let hit = {
            let l = learned().lock().unwrap();
            l.iter().find(|(v, p, _, _, _)| *v == d.vid && *p == d.pid).copied()
        };
        if let Some((_, _, slot, proto, sub)) = hit {
            if proto != Proto::Rule && !iface_ok(proto, d) {
                continue;
            }
            if proto == Proto::Hidpp {
                // HID++ 需要同组的另一条通道，交给第一轮，这里跳过
                continue;
            }
            // 共用 ID 的另一款型号：旧缓存里的协议不一定适用，交给探针重认
            if profile_of(d).is_some_and(|p| !id_claim_ok(p, &d.product_lower())) {
                continue;
            }
            let b = make_binding(d, slot, proto, name_for(slot), sub);
            place(&mut kb, &mut ms, b);
        }
    }

    // 第四轮：协议探针（每个 VID:PID 只试一次；单轮最多探 2 个，防止首屏被超时拖住）
    if kb.is_none() || ms.is_none() {
        let mut budget = 2usize;
        for d in devices {
            if budget == 0 {
                break;
            }
            // 这个接收器已经占到一个槽位：它的其它 collection 不再探，避免
            // 同一个 dongle 被同时认成键盘和鼠标。
            let claimed = kb.as_ref().is_some_and(|b| b.vid == d.vid && b.pid == d.pid)
                || ms.as_ref().is_some_and(|b| b.vid == d.vid && b.pid == d.pid);
            if claimed {
                continue;
            }
            if !plausible(d) || probe_cooling(d.vid, d.pid) {
                continue;
            }
            let hits = probe(d);
            if hits.is_empty() {
                mark_tried(d.vid, d.pid);
                continue;
            }
            for (slot, proto, sub) in hits {
                let b = make_binding(d, slot, proto, &product_label(d, slot), sub);
                if place(&mut kb, &mut ms, b) {
                    learn(d, slot, proto, sub);
                }
            }
            budget -= 1;
            mark_tried(d.vid, d.pid);
        }
    }

    // 只有型号、没有协议：仍然显示名字
    if kb.is_none() {
        if let Some((name, path, vid, pid, _)) = kb_model {
            kb = Some(Binding {
                slot: Slot::Keyboard,
                proto: Proto::Unknown,
                name,
                path,
                alt: None,
                vid,
                pid,
                sub: 0,
                feat_len: 0,
            });
        }
    }
    if ms.is_none() {
        if let Some((name, path, vid, pid, _)) = ms_model {
            ms = Some(Binding {
                slot: Slot::Mouse,
                proto: Proto::Unknown,
                name,
                path,
                alt: None,
                vid,
                pid,
                sub: 0,
                feat_len: 0,
            });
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
    s.push_str(&format!("\n档案表内置 {} 款（实测量 = 真机读到过电量）：\n", PROFILES.len()));
    for p in PROFILES {
        s.push_str(&format!(
            "- {}（{}）{} / {} [{}]\n",
            p.full,
            p.name,
            p.proto.cn(),
            p.note,
            if p.verified { "实测" } else { "未实测" }
        ));
    }
    s.push_str(&format!(
        "\n声明式规则 {} 条（`--rules` 查看，放 protocols.json 即可加型号）\n",
        crate::rules::all().len()
    ));
    let rule_issues = crate::rules::issues_text(devices);
    if !rule_issues.is_empty() {
        s.push_str(&format!("未生效的规则 {} 条：\n{}", rule_issues.lines().count(), rule_issues));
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
    s.push_str("BatteryTray 原始报文探针（只读查询命令，不改设备状态）\n");
    s.push_str("======================================================\n");
    for d in devices {
        let vendor = d.usage_page >= 0xFF00;
        let top = d.usage_page == 0x0001 && d.usage == 0;
        if !(vendor || top) || d.in_len < 8 {
            continue;
        }
        s.push_str(&format!(
            "\n== {:04X}:{:04X} page={:04X} usage={:04X} in={} out={} feat={}  {}\n",
            d.vid,
            d.pid,
            d.usage_page,
            d.usage,
            d.in_len,
            d.out_len,
            d.feat_len,
            if d.product.is_empty() { "(无产品名)" } else { &d.product }
        ));

        let show = |tag: &str, r: Option<(u8, bool)>, buf: &mut String| {
            match r {
                Some((lvl, chg)) => {
                    let raw = take_raw();
                    let n = raw.len().min(24);
                    buf.push_str(&format!(
                        "  {:<12} -> {}%{}   原始={:02X?}\n",
                        tag,
                        lvl,
                        if chg { " 充电中" } else { "" },
                        &raw[..n]
                    ));
                }
                None => buf.push_str(&format!("  {:<12} -> 无应答\n", tag)),
            }
        };

        // 全通道兜底：Compx / Telink 几乎每个 vendor 接口都值得试一次
        let f = compx_frame(0x4A);
        s.push_str(&fmt_exchange("compx 0x4A", hid::exchange(&d.path, &f, &|_: &[u8]| true, 900)));
        let mut t = [0u8; 33];
        t[0] = 0x05;
        t[1] = 0x24;
        t[2] = 0xFA;
        t[3] = 0x48;
        s.push_str(&fmt_exchange("telink", hid::exchange(&d.path, &t, &|_: &[u8]| true, 900)));

        if iface_ok(Proto::Ajazz, d) {
            show("ajazz 0x10", read_ajazz(&d.path), &mut s);
        }
        if d.usage_page == 0xFF02 && d.usage == 0x0002 && d.in_len == 65 {
            show("semico AA55", read_semico(&d.path), &mut s);
        }
        if d.usage_page == 0xFF02 && d.in_len == 17 {
            let mut a1 = [0u8; 17];
            a1[0] = 0x08;
            a1[1] = 0x04;
            s.push_str(&fmt_exchange("atk1 0x08", hid::exchange(&d.path, &a1, &|_: &[u8]| true, 1200)));
            show("atk1 读出", read_atk1(&d.path), &mut s);
        }
        if d.usage_page == 0xFF05 && d.in_len >= 64 {
            let a = atk2_frame();
            s.push_str(&fmt_exchange("atk2 0x08", hid::exchange(&d.path, &a, &|_: &[u8]| true, 1200)));
            show("atk2 读出", read_atk2(&d.path), &mut s);
            show("atknk 0x07", read_atk_nk(&d.path), &mut s);
        }
        if d.usage_page == 0xFF60 && d.usage == 0x0061 && d.in_len >= 33 {
            show("sonix 20 01", read_sonix(&d.path), &mut s);
        }
        if d.usage_page == 0xFF1C && d.usage == 0x0092 {
            show("cherry 0x1A", read_cherry(&d.path), &mut s);
            show("atkv75 0x1A", read_atk_v75(&d.path), &mut s);
        }
        if d.usage_page == 0xFF01 && d.feat_len >= 65 {
            show("mchose 0x12", read_mchose(&d.path), &mut s);
        }
        if iface_ok(Proto::Yjx, d) {
            show("yjx 55 30", read_yjx(&d.path), &mut s);
        }
        if d.usage_page == 0xFFFF && d.usage == 0x0002 && d.feat_len >= 7 {
            s.push_str(&fmt_exchange("rongyuan F7", rongyuan_status(&d.path)));
        }
        if d.vid == 0x1532 && d.feat_len == 91 {
            show("razer 0x80", read_razer(&d.path), &mut s);
        }
        if d.vid == 0x046D {
            let group: Vec<&HidPath> = devices.iter().filter(|x| x.vid == d.vid && x.pid == d.pid).collect();
            let found = crate::hidpp::discover(&group);
            if found.is_empty() {
                s.push_str("  hidpp        -> 未发现可读电量的设备（可能在休眠，动一下鼠标再试）\n");
            }
            for f in found {
                s.push_str(&format!(
                    "  hidpp        -> index {:#04X}  {}  {}\n",
                    f.index,
                    f.slot.cn(),
                    f.name
                ));
            }
        }
    }
    s.push_str(&skipped_probe_report(devices));
    s.push_str(
        "\n说明：\n\
         · compx 0x4A 的电量在回复 byte[5]、充电位在 byte[6] 高四位\n\
         · telink 的电量在 byte[4..6]（小端电压，按曲线换算）\n\
         · ajazz 0x10 的电量在回复 byte[13]、byte[12] 为充电、byte[14] 为鼠标在线\n\
         · atk 系在 72..07 锚点之后第 6 字节\n\
         · sonix 在 byte[4]、semico 在 byte[6]、cherry 在 byte[8]、mchose 在取反后的 p[9]\n\
         · yjx 在 AA 30 回包的 byte[8]，byte[9] 为 USB 供电\n\
         把本文件贴进 issue，或者照着写一条 protocols.json 规则即可长期支持。\n",
    );
    s
}

/// 报表过短而被探针跳过的厂商接口：必须单列出来。
/// 反馈里整台设备「一行都没有」时，看不出是设备没应答还是我们根本没问。
fn skipped_probe_report(devices: &[HidPath]) -> String {
    let mut s = String::new();
    for d in devices {
        let vendor = d.usage_page >= 0xFF00;
        let top = d.usage_page == 0x0001 && d.usage == 0;
        if !(vendor || top) || d.in_len >= 8 || unrelated_peripheral(&d.product) {
            continue;
        }
        if s.is_empty() {
            s.push_str("\n跳过以下接口（输入报表不足 8 字节，未发探针帧）：\n");
        }
        s.push_str(&format!(
            "- {:04X}:{:04X} page={:04X} usage={:04X} in={} out={} feat={}  {}\n",
            d.vid,
            d.pid,
            d.usage_page,
            d.usage,
            d.in_len,
            d.out_len,
            d.feat_len,
            if d.product.is_empty() { "(无产品名)" } else { &d.product }
        ));
    }
    if !s.is_empty() {
        s.push_str("（这类接口不发探针帧；如需主动推包的原始报文，运行 --sniff 并在此期间操作设备）\n");
    }
    s
}

/// feature 报表扫描：只读 GetFeature，覆盖输入报表太短、写不了命令的接口。
/// 与 `--feat` 共用，免得命令行和一键诊断两处输出不一致。
pub fn feat_report(devices: &[HidPath]) -> String {
    let mut out = String::new();
    out.push_str("BatteryTray feature report 扫描（只读，不改设备状态）\n");
    out.push_str("==================================================\n");
    for d in devices {
        // 只扫厂商私有页接口：标准 HID 页（键盘 / 鼠标 / 多媒体等）的 feature 报表与电量无关，
        // 对所有 feat_len>0 的接口做 0..255 全 ID 探测会把其它外设的数据带进可上传的诊断日志。
        if d.usage_page < 0xFF00 || unrelated_peripheral(&d.product) {
            continue;
        }
        if d.feat_len == 0 {
            out.push_str(&format!(
                "\n== {:04X}:{:04X} page={:04X} usage={:04X} in={} feat=0  {}\n  （无 feature 报表，无法扫描）\n",
                d.vid, d.pid, d.usage_page, d.usage, d.in_len, d.product
            ));
            continue;
        }
        if d.feat_len > 512 {
            continue;
        }
        let hits = crate::hid::scan_features(&d.path, d.feat_len as usize);
        if hits.is_empty() {
            continue;
        }
        out.push_str(&format!(
            "\n== {:04X}:{:04X} page={:04X} usage={:04X} in={} feat={}  {}\n",
            d.vid, d.pid, d.usage_page, d.usage, d.in_len, d.feat_len, d.product
        ));
        // 收集表附加文件有大小限制，全 256 个 ID 都回包时只留前 40 条。
        const MAX_HITS: usize = 40;
        for (id, v) in hits.iter().take(MAX_HITS) {
            let n = v.len().min(40);
            out.push_str(&format!("  id {:02X} -> {:02X?}\n", id, &v[..n]));
        }
        if hits.len() > MAX_HITS {
            out.push_str(&format!("  （共 {} 个 ID 有应答，只列前 {MAX_HITS} 个）\n", hits.len()));
        }
    }
    out.push_str("\n说明：若某个 id 的应答里出现 0x01..0x64 之间且随电量变化的字节，那就是电量字段。\n");
    out
}

/// 被动监听候选：厂商页、有输入报表、不是音视频/触摸外设，最多 10 个。
fn sniff_candidates(devices: &[HidPath]) -> Vec<&HidPath> {
    devices
        .iter()
        .filter(|d| d.usage_page >= 0xFF00 && d.in_len > 0 && !unrelated_peripheral(&d.product))
        .take(10)
        .collect()
}

/// 被动监听报告。候选接口并行监听：串行会把每个接口的等待时间乘以接口数，
/// 一键诊断等不起；并行后用户只需在一个窗口内操作设备。
pub fn sniff_report(devices: &[HidPath], seconds: u32) -> String {
    let cands = sniff_candidates(devices);
    let mut out = String::new();
    out.push_str(&format!(
        "BatteryTray input report 被动监听（只读，共 {seconds} 秒，最多 10 个接口）\n"
    ));
    out.push_str("=====================================================\n");
    out.push_str("重要：监听开始后请摇动鼠标 / 敲几下键盘，否则接收器不发包\n\n");
    if cands.is_empty() {
        out.push_str("（没有可监听的厂商接口）\n");
        return out;
    }
    let pkts: Vec<Vec<(u32, Vec<u8>)>> = std::thread::scope(|s| {
        let hs: Vec<_> = cands
            .iter()
            .map(|d| s.spawn(move || crate::hid::sniff(&d.path, seconds)))
            .collect();
        hs.into_iter().map(|h| h.join().unwrap_or_default()).collect()
    });
    for (d, got) in cands.iter().zip(pkts) {
        out.push_str(&format!(
            "\n== {:04X}:{:04X} page={:04X} usage={:04X} in={}  {}\n",
            d.vid, d.pid, d.usage_page, d.usage, d.in_len, d.product
        ));
        if got.is_empty() {
            out.push_str("  （监听期间无数据；必须操作该设备）\n");
        }
        for (t, p) in got.iter().take(20) {
            let k = p.len().min(40);
            out.push_str(&format!("  +{t:>5}ms  {:02X?}\n", &p[..k]));
        }
    }
    out
}

/// 单次读数报告：两个槽位各读一次并附原始应答，供实机验收。
pub fn read_report(devices: &[HidPath]) -> String {
    let (kb, ms) = resolve(devices);
    let mut s = String::new();
    s.push_str("BatteryTray 读数测试\n====================\n\n");
    let mut any = false;
    for b in [kb.as_ref(), ms.as_ref()].into_iter().flatten() {
        any = true;
        s.push_str(&format!(
            "{}：{}  {:04X}:{:04X}  协议={}\n",
            b.slot.cn(),
            b.name,
            b.vid,
            b.pid,
            b.proto.cn()
        ));
        if b.proto == Proto::Unknown {
            s.push_str("  该型号电量协议未适配，跳过读取\n\n");
            continue;
        }
        let _ = take_raw();
        let t0 = unsafe { crate::ffi::GetTickCount64() };
        let r = read(b.proto, &b.path, b.alt.as_deref(), b.slot, b.sub, b.feat_len);
        let used = unsafe { crate::ffi::GetTickCount64() } - t0;
        let raw = take_raw();
        match r {
            Some((lvl, chg)) => {
                let tail = if chg { "（充电中）" } else { "" };
                s.push_str(&format!("  电量 {}%{}  耗时 {}ms\n", lvl, tail, used));
            }
            None => s.push_str(&format!("  !! 读取失败（{}ms）：设备可能在休眠，摇一下鼠标 / 敲一下键盘再试\n", used)),
        }
        if !raw.is_empty() {
            let n = raw.len().min(32);
            s.push_str(&format!("  原始应答 {:02X?}\n", &raw[..n]));
        }
        s.push('\n');
    }
    if !any {
        s.push_str("未识别到任何设备\n");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 不带 report id 的回包：7D 72 02 00 01 07 01 <level> <mvLo> <mvHi>
    #[test]
    fn atk_anchor_without_report_id() {
        let r = [0x7D, 0x72, 0x02, 0x00, 0x01, 0x07, 0x01, 0x4B, 0x6C, 0x10];
        let i = atk_anchor(&r).unwrap();
        assert_eq!(i, 1);
        assert_eq!(r[i + 6], 0x4B); // 75%
        assert_eq!(r[i + 7] as i32 | ((r[i + 8] as i32) << 8), 4204);
    }

    /// 带 report id 的回包：08 7D 72 02 00 01 07 01 <level> ...
    #[test]
    fn atk_anchor_with_report_id() {
        let r = [0x08, 0x7D, 0x72, 0x02, 0x00, 0x01, 0x07, 0x01, 0x32, 0x58, 0x0F];
        let i = atk_anchor(&r).unwrap();
        assert_eq!(i, 2);
        assert_eq!(r[i + 6], 0x32); // 50%
        assert_eq!(r[i + 7] as i32 | ((r[i + 8] as i32) << 8), 3928);
    }


    /// SONiX 回包：Report ID 为 0 时不带 ID 字节，带 ID 的固件会多一位前缀。
    #[test]
    fn sonix_reply_anchor_both_layouts() {
        let with_id = [0x00u8, 0x20, 0x01, 0x00, 0x64, 0, 0];
        let i = anchor(&with_id, &[0x20, 0x01]).unwrap();
        assert_eq!(i, 1);
        assert_eq!(with_id[i + 3], 0x64); // 100%

        let no_id = [0x20u8, 0x01, 0x00, 0x32, 0];
        let i = anchor(&no_id, &[0x20, 0x01]).unwrap();
        assert_eq!(i, 0);
        assert_eq!(no_id[i + 3], 0x32); // 50%
    }

    #[test]
    fn semico_reply_anchor_both_layouts() {
        let head = [0xAAu8, 0x55, 0xCC, 0x33, 0x0E];
        let with_id = [0x00u8, 0xAA, 0x55, 0xCC, 0x33, 0x0E, 0x4B, 0x01];
        let i = anchor(&with_id, &head).unwrap();
        assert_eq!(i, 1);
        assert_eq!((with_id[i + 5], with_id[i + 6]), (0x4B, 1));

        let no_id = [0xAAu8, 0x55, 0xCC, 0x33, 0x0E, 0x32, 0x02];
        let i = anchor(&no_id, &head).unwrap();
        assert_eq!(i, 0);
        assert_eq!((no_id[i + 5], no_id[i + 6]), (0x32, 2));
    }

    #[test]
    fn anchor_rejects_short_or_empty() {
        assert!(anchor(&[], &[0x20, 0x01]).is_none());
        assert!(anchor(&[0x20], &[0x20, 0x01]).is_none());
        assert!(anchor(&[0x20, 0x01], &[]).is_none());
    }

    #[test]
    fn atk_frame_layout() {
        let f = atk2_frame();
        assert_eq!(f.len(), 64);
        assert_eq!(&f[..8], &[0x08, 0x7D, 0x72, 0x02, 0x00, 0x01, 0x07, 0x01]);
        assert!(f[8..].iter().all(|b| *b == 0));
    }

    #[test]
    fn atk_anchor_rejects_noise() {
        assert!(atk_anchor(&[0, 1, 2, 3]).is_none());
        assert!(atk_anchor(&[]).is_none());
    }

    fn ajazz_reply() -> [u8; 32] {
        let mut p = [0u8; 32];
        p[0] = 0x10;
        p[1] = 0x00;
        p[4..8].copy_from_slice(b"M620");
        p[12] = 1;
        p[13] = 76;
        p[14] = 1;
        p[31] = checksum_sum(&p, 4, 31);
        p
    }

    #[test]
    fn ajazz_reply_accepts_both_report_layouts() {
        let p = ajazz_reply();
        assert_eq!(parse_ajazz(&p), Some((76, true)));

        let mut with_prefix = [0u8; 33];
        with_prefix[1..].copy_from_slice(&p);
        assert_eq!(parse_ajazz(&with_prefix), Some((76, true)));
    }

    #[test]
    fn ajazz_reply_rejects_bad_checksum_and_disconnected_mouse() {
        let mut bad_sum = ajazz_reply();
        bad_sum[31] ^= 1;
        assert!(parse_ajazz(&bad_sum).is_none());

        let mut disconnected = ajazz_reply();
        disconnected[14] = 0;
        disconnected[31] = checksum_sum(&disconnected, 4, 31);
        assert!(parse_ajazz(&disconnected).is_none());
    }

    #[test]
    fn feat_report_only_probes_vendor_pages() {
        let mk = |page: u16, usage: u16, feat_len: u16, product: &str| HidPath {
            path: vec![0],
            vid: 0x1234,
            pid: 0x5678,
            usage_page: page,
            usage,
            in_len: 64,
            out_len: 0,
            feat_len,
            product: product.to_string(),
        };
        let devices = vec![
            // 标准 HID 页（键盘页）即使带 feature 报表也不探测
            mk(0x0001, 0x0006, 8, "StdHidFeatureDevice"),
            // 厂商页但属于音频外设，同样跳过
            mk(0xFF00, 0x0001, 64, "USB Audio Device"),
            // 厂商页但没有 feature 通道：保留说明行
            mk(0xFF00, 0x0001, 0, "VendorFeatZero"),
        ];
        let out = feat_report(&devices);
        assert!(!out.contains("StdHidFeatureDevice"));
        assert!(!out.contains("USB Audio Device"));
        assert!(out.contains("VendorFeatZero"));
        assert!(out.contains("无 feature 报表"));
    }

    #[test]
    fn titan_f2_matches_ajazz_receiver_interface() {
        let d = HidPath {
            path: vec![0],
            vid: 0x249A,
            pid: 0x5C2F,
            usage_page: 0x0001,
            usage: 0x0000,
            in_len: 33,
            out_len: 33,
            feat_len: 0,
            product: "Wireless-Receiver".to_string(),
        };
        let profile = profile_of(&d).unwrap();
        assert_eq!(profile.name, "F2");
        assert_eq!(profile.proto, Proto::Ajazz);
        assert!(iface_ok(profile.proto, &d));
        assert!(id_claim_ok(profile, &d.product_lower()));
    }

    /// YJX-CHIP 回包（HaloBattery 在 MCHOSE G7 上的真机记录）：
    /// AA 30 A5 xx 0A 01 01 01 <电量> <USB 供电>，byte[3] 接收器与插线时不同，不参与判断。
    #[test]
    fn yjx_reply_accepts_both_report_layouts() {
        let dongle = [0xAAu8, 0x30, 0xA5, 0x0B, 0x0A, 0x01, 0x01, 0x01, 0x2E, 0x00, 0x00, 0x00];
        assert_eq!(parse_yjx(&dongle), Some((46, false)));
        let cable = [0xAAu8, 0x30, 0xA5, 0x3C, 0x0A, 0x01, 0x01, 0x01, 0x2E, 0x01, 0x00, 0x00];
        assert_eq!(parse_yjx(&cable), Some((46, true)));

        let mut with_prefix = [0u8; 13];
        with_prefix[1..].copy_from_slice(&dongle);
        assert_eq!(parse_yjx(&with_prefix), Some((46, false)));
    }

    /// Smailwolf RS7 反馈日志里被动监听抓到的帧：接收器主动上报的 AA FA 报文，
    /// byte[4] 恰好是 0x64，不能当成 100%。
    #[test]
    fn yjx_reply_rejects_unrelated_push_reports() {
        let mut push = [0u8; 38];
        push[1..11].copy_from_slice(&[0xAA, 0xFA, 0xAE, 0x64, 0x38, 0x01, 0x01, 0x01, 0xD0, 0x59]);
        assert!(parse_yjx(&push).is_none());

        // 无关报文的 byte[8..9] 长得像电量也不行，必须靠 AA 30 头把关
        push[9] = 0x50;
        push[10] = 0x00;
        assert!(parse_yjx(&push).is_none());

        let over = [0xAAu8, 0x30, 0xA5, 0x0B, 0x0A, 0x01, 0x01, 0x01, 0x65, 0x00];
        assert!(parse_yjx(&over).is_none()); // 101%
        assert!(parse_yjx(&[0xAA, 0x30, 0xA5]).is_none()); // 太短
    }

    #[test]
    fn yjx_frame_layout() {
        let f = yjx_frame(&[0x55, 0x30, 0xA5, 0x0B, 0x2E, 0x01, 0x01, 0x01]);
        assert_eq!(f.len(), 65);
        assert_eq!(&f[..9], &[0x00, 0x55, 0x30, 0xA5, 0x0B, 0x2E, 0x01, 0x01, 0x01]);
        assert!(f[9..].iter().all(|b| *b == 0));
    }

    /// RS7 反馈日志里的接收器：FF01:0010 是电量通道，同接收器的 FF05 / FF06 接口不能套用。
    #[test]
    fn yjx_receiver_matches_profile_interface() {
        let d = HidPath {
            path: vec![0],
            vid: 0xA8A5,
            pid: 0x2255,
            usage_page: 0xFF01,
            usage: 0x0010,
            in_len: 65,
            out_len: 65,
            feat_len: 0,
            product: "USB Receiver".to_string(),
        };
        let profile = profile_of(&d).unwrap();
        assert_eq!(profile.proto, Proto::Yjx);
        assert!(iface_ok(profile.proto, &d));
        assert!(id_claim_ok(profile, &d.product_lower()));

        let other = HidPath { usage_page: 0xFF06, usage: 0x0002, in_len: 64, out_len: 64, ..d };
        assert!(!iface_ok(Proto::Yjx, &other));
    }

    #[test]
    fn probe_report_lists_short_vendor_interfaces() {
        let devices = vec![
            HidPath {
                path: vec![1],
                vid: 0x258A,
                pid: 0x0049,
                usage_page: 0xFF00,
                usage: 0x0001,
                in_len: 4,
                out_len: 0,
                feat_len: 0,
                product: "TR KL6104".to_string(),
            },
            HidPath {
                path: vec![2],
                vid: 0x3554,
                pid: 0xFA09,
                usage_page: 0xFF02,
                usage: 0x0002,
                in_len: 20,
                out_len: 20,
                feat_len: 0,
                product: "2.4G Wireless Receiver".to_string(),
            },
        ];
        let s = skipped_probe_report(&devices);
        assert!(s.contains("258A:0049"), "{s}");
        assert!(s.contains("in=4"), "{s}");
        assert!(!s.contains("3554:FA09"), "{s}");
    }

    #[test]
    fn sniff_candidates_take_short_receivers_but_not_audio() {
        let devices = vec![
            HidPath {
                path: vec![1],
                vid: 0x258A,
                pid: 0x0049,
                usage_page: 0xFF00,
                usage: 0x0001,
                in_len: 4,
                out_len: 0,
                feat_len: 0,
                product: "TR KL6104".to_string(),
            },
            HidPath {
                path: vec![2],
                vid: 0x352F,
                pid: 0x0105,
                usage_page: 0xFF01,
                usage: 0x0001,
                in_len: 64,
                out_len: 64,
                feat_len: 0,
                product: "DGM20 USB Microphone".to_string(),
            },
            HidPath {
                path: vec![3],
                vid: 0x3554,
                pid: 0xFA09,
                usage_page: 0x0001,
                usage: 0x0006,
                in_len: 9,
                out_len: 0,
                feat_len: 0,
                product: "2.4G Wireless Receiver".to_string(),
            },
            HidPath {
                path: vec![4],
                vid: 0x3554,
                pid: 0xFA09,
                usage_page: 0xFF04,
                usage: 0x0002,
                in_len: 0,
                out_len: 0,
                feat_len: 8,
                product: "2.4G Wireless Receiver".to_string(),
            },
            HidPath {
                path: vec![5],
                vid: 0x36F9,
                pid: 0xAA20,
                usage_page: 0xFF0A,
                usage: 0x0001,
                in_len: 65,
                out_len: 65,
                feat_len: 0,
                product: "X7 Receiver 8K".to_string(),
            },
        ];
        let cands = sniff_candidates(&devices);
        assert_eq!(cands.len(), 2, "{}", cands.len());
        assert!(cands.iter().any(|d| d.pid == 0x0049));
        assert!(cands.iter().any(|d| d.product == "X7 Receiver 8K"));
    }

    fn g04_interface(pid: u16, product: &str) -> HidPath {
        HidPath {
            path: vec![0],
            vid: 0x248A,
            pid,
            usage_page: 0x0001,
            usage: 0x0000,
            in_len: 33,
            out_len: 33,
            feat_len: 0,
            product: product.to_string(),
        }
    }

    #[test]
    fn wired_g04_prefers_direct_interface_over_receiver() {
        let receiver = g04_interface(0xFA02, "Wireless Receiver");
        let wired = g04_interface(0xFB01, "Wireless Gaming Mouse");
        let devices = vec![
            HidPath { path: vec![1], ..g04_interface(0xFA02, "Wireless Receiver") },
            HidPath { path: vec![2], ..g04_interface(0xFB01, "Wireless Gaming Mouse") },
        ];

        let profile = profile_of(&wired).unwrap();
        assert_eq!(profile.proto, Proto::Telink);
        assert!(iface_ok(profile.proto, &wired));
        assert!(wired_g04_supersedes_receiver(&devices, &receiver));
        assert!(!wired_g04_supersedes_receiver(&devices, &wired));
        let (_, mouse) = resolve(&devices);
        assert_eq!(mouse.unwrap().pid, 0xFB01);
    }

    #[test]
    fn lithium_curve_is_conservative_at_low_end() {
        assert_eq!(percent_from_mv(4286), 100);
        assert_eq!(percent_from_mv(4100), 90);
        assert_eq!(percent_from_mv(3800), 40);
        assert_eq!(percent_from_mv(3700), 10);
        assert_eq!(percent_from_mv(3500), 0);
        assert_eq!(percent_from_mv(3300), 0);
    }

    fn atk_receiver(product: &str) -> HidPath {
        HidPath {
            path: vec![0],
            vid: 0x320F,
            pid: 0x5088,
            usage_page: 0xFF1C,
            usage: 0x0092,
            in_len: 32,
            out_len: 32,
            feat_len: 0,
            product: product.to_string(),
        }
    }

    /// 320F:5088 被多款 Evision 键盘共用，卡片名必须跟产品名走。
    #[test]
    fn shared_atk_receiver_uses_real_product_name() {
        assert_eq!(product_label(&atk_receiver("ATK V75X 2.4G Dongle"), Slot::Keyboard), "V75X");
        assert_eq!(product_label(&atk_receiver("VGN N75 PRO 2.4G Dongle"), Slot::Keyboard), "N75 PRO");
        assert_eq!(product_label(&atk_receiver("ATK V75 Pro 2.4G Dongle"), Slot::Keyboard), "ATK V75 Pro");
        assert_eq!(product_label(&atk_receiver("2.4G Wireless Receiver"), Slot::Keyboard), "键盘");
    }

    #[test]
    fn shared_id_is_not_claimed_by_another_model() {
        let v75 = PROFILES.iter().find(|p| p.name == "V75X").unwrap();
        assert!(id_claim_ok(v75, "atk v75x 2.4g dongle"));
        assert!(id_claim_ok(v75, "2.4g wireless receiver"));
        assert!(!id_claim_ok(v75, "vgn n75 pro 2.4g dongle"));
        assert!(!id_claim_ok(v75, "atk v75 pro 2.4g dongle"));
    }
}
