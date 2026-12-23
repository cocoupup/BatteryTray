// 声明式协议表：**不改代码、不重新编译**就能加型号。
//
// 位置（两处都会读，同 VID/PID 时用户目录的覆盖 exe 旁边的）：
//   1. exe 同目录 / 源码目录：protocols.json
//   2. %LOCALAPPDATA%\BatteryTray\protocols.json
//
// 适合「发一包请求、电量在回复的某个字节」这类协议，覆盖绝大多数国产 2.4G 键鼠：
//   {
//     "rules": [
//       {
//         "name": "某品牌 X1 键盘", "slot": "keyboard",
//         "vid": "3554", "pid": "FA09", "usage_page": "FF02",
//         "mode": "output", "report_length": 20,
//         "request": "13 4A 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 55",
//         "expect": {"0": "13", "1": "CA"},
//         "level_offset": 5, "level_max": 100,
//         "charging_offset": 6, "charging_mask": 16,
//         "verified": false
//       }
//     ]
//   }
//
// 字段说明：
//   vid              必填，十六进制；缺 vid 的规则不加载（避免对任意 HID 设备发帧）
//   pid              十六进制；省略 = 同 VID 全认
//   usage_page       `--scan` 里看到的 page；省略 = 该型号所有接口都试（仍限厂商私有接口）
//   mode             output（写 Output Report 等 Input 回复）/ feature（SetFeature 后 GetFeature）
//   report_length    请求补齐长度，1..=512 的整数（feature 至少 2）；省略 = 20（output）/ 65（feature）
//   request          请求报文，十六进制、空格分隔，第 0 字节是 Report ID
//
// 生效还要求接口能力匹配：output 要 out_len > 0、feature 要 feat_len > 0，且请求帧长不超过对应报表长度。
// 不满足的规则不会被使用，`--rules` 与诊断日志会列出被拒原因。
//   expect           回复过滤 {下标: 期望值}，只接受符合的那条（防止收到厂商软件的回包）
//   level_offset     电量字节下标（从 Report ID 算第 0 个）
//   scale            电量 = 字节 × scale（默认 1）
//   level_max        允许的最大值（默认 100，超过视为无效）
//   charging_offset  充电标志字节下标；charging_mask 位掩码（默认 1）
//   verified         是否实机验证过（false 时名单里标「未实测」）
use crate::hid::{self, HidPath};
use crate::profiles::Slot;
use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Output,
    Feature,
}

#[derive(Clone)]
pub struct Rule {
    pub name: String,
    pub slot: Slot,
    pub vid: u16,
    pub pid: Option<u16>,
    pub page: Option<u16>,
    pub mode: Mode,
    pub report_len: Option<u16>,
    pub request: Vec<u8>,
    pub expect: Vec<(usize, u8)>,
    pub level_offset: usize,
    pub level_max: u16,
    pub scale: f32,
    pub charging: Option<(usize, u8)>,
    pub verified: bool,
}

impl Rule {
    /// 只比型号标识：VID 必须相同，PID / 接口页写了才比。
    fn ids_match(&self, d: &HidPath) -> bool {
        self.vid == d.vid
            && self.pid.map_or(true, |p| p == d.pid)
            && self.page.map_or(true, |pg| pg == d.usage_page)
    }

    /// 请求帧实际长度：补齐长度与用户写的报文长度取大者。
    fn frame_len(&self) -> usize {
        let want = self.report_len.map(|n| n as usize).unwrap_or(match self.mode {
            Mode::Output => 20,
            Mode::Feature => 65,
        });
        want.max(self.request.len())
    }

    /// Feature 模式依次尝试的报表长度：只取不超过接口 feat_len 的候选。
    /// 首轮失败后回退时也不能超过接口的 feature 报表长度，否则必然写失败或写错长度。
    fn feature_candidates(&self, feat_len: u16) -> Vec<usize> {
        let want = self.report_len.map(|n| n as usize).unwrap_or(65);
        let cap = feat_len as usize;
        let mut out: Vec<usize> = Vec::new();
        for len in [want, 65usize, 64, 32, 16, 8] {
            if len > 0 && len <= cap && !out.contains(&len) {
                out.push(len);
            }
        }
        out
    }

    /// 型号与通道都可用才算命中；Err 给出被拒原因（供 `--rules` / 诊断输出）。
    pub fn check(&self, d: &HidPath) -> Result<(), &'static str> {
        if self.request.is_empty() {
            return Err("request 为空");
        }
        if self.request.len() > 512 {
            return Err("request 超过 512 字节");
        }
        if !self.ids_match(d) {
            return Err("VID/PID/接口页不匹配");
        }
        if !crate::profiles::iface_ok(crate::profiles::Proto::Rule, d) {
            return Err("不是厂商私有接口");
        }
        let need = self.frame_len();
        match self.mode {
            Mode::Output => {
                if d.out_len == 0 {
                    return Err("接口没有输出报表");
                }
                if need > d.out_len as usize {
                    return Err("请求帧长超过输出报表长度");
                }
            }
            Mode::Feature => {
                if d.feat_len == 0 {
                    return Err("接口没有 feature 通道");
                }
                if need > d.feat_len as usize {
                    return Err("请求帧长超过 feature 报表长度");
                }
            }
        }
        Ok(())
    }

    pub fn matches(&self, d: &HidPath) -> bool {
        self.check(d).is_ok()
    }

    fn reply_ok(&self, b: &[u8]) -> bool {
        if b.len() <= self.level_offset {
            return false;
        }
        self.expect.iter().all(|(i, v)| b.get(*i).map(|x| x == v).unwrap_or(false))
    }

    /// `feat_len`：目标接口的 feature 报表长度，Feature 模式的回退候选不能超过它。
    pub fn read(&self, path: &[u16], feat_len: u16) -> Option<(u8, bool)> {
        if self.request.is_empty() || self.request.len() > 512 {
            return None;
        }
        let mut req = self.request.clone();
        let want = self.report_len.map(|n| n as usize).unwrap_or(match self.mode {
            Mode::Output => 20,
            Mode::Feature => 65,
        });
        if want > req.len() && want <= 512 {
            req.resize(want, 0);
        }
        let reply = match self.mode {
            Mode::Output => {
                let once = || hid::exchange1(path, &req, &|b: &[u8]| self.reply_ok(b), 1500);
                match once() {
                    Some(v) => v,
                    None => {
                        std::thread::sleep(std::time::Duration::from_millis(120));
                        once()?
                    }
                }
            }
            Mode::Feature => {
                // FeatLen 因设备而异，SetFeature/GetFeature 的缓冲长度必须与报表长度一致，
                // 所以按常见长度逐个试，取第一条能通过 expect 的应答；候选都不超过 feat_len。
                let mut got = None;
                for len in self.feature_candidates(feat_len) {
                    let mut r = req.clone();
                    if r.len() < len {
                        r.resize(len, 0);
                    }
                    if !hid::set_feature(path, &r) {
                        continue;
                    }
                    if let Some(b) = hid::get_feature(path, r[0], len) {
                        if self.reply_ok(&b) {
                            got = Some(b);
                            break;
                        }
                    }
                }
                got?
            }
        };
        if !self.reply_ok(&reply) {
            return None;
        }
        let raw = *reply.get(self.level_offset)?;
        let lvl = (raw as f32 * if self.scale > 0.0 { self.scale } else { 1.0 }).round() as i32;
        if lvl <= 0 || lvl > self.level_max as i32 || lvl > 100 {
            return None;
        }
        let charging = match self.charging {
            Some((i, mask)) => reply.get(i).map(|b| (b & mask) != 0).unwrap_or(false),
            None => false,
        };
        Some((lvl as u8, charging))
    }
}

pub(crate) fn places() -> Vec<(&'static str, PathBuf)> {
    let mut v = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(p) = exe.parent() {
            v.push(("exe 同目录", p.join("protocols.json")));
        }
    }
    if let Ok(base) = std::env::var("LOCALAPPDATA") {
        v.push(("用户数据目录", PathBuf::from(base).join("BatteryTray").join("protocols.json")));
    }
    v
}

struct Loaded {
    rules: Vec<Rule>,
    /// 加载期问题（文件读取/解析失败、规则缺字段或越界），每项一行可直接打印的说明，不含路径
    issues: Vec<String>,
}

fn load() -> Loaded {
    let mut out: Vec<Rule> = Vec::new();
    let mut issues: Vec<String> = Vec::new();
    for (place, p) in places() {
        let text = match std::fs::read_to_string(&p) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                issues.push(format!("{place} protocols.json 读取失败：{e}"));
                continue;
            }
        };
        let j = match json::parse(&text) {
            Ok(j) => j,
            Err(e) => {
                issues.push(format!("{place} protocols.json 解析失败：{e}"));
                continue;
            }
        };
        let list = j
            .get("rules")
            .and_then(|r| r.as_arr())
            .or_else(|| j.as_arr())
            .cloned()
            .unwrap_or_default();
        for (n, item) in list.iter().enumerate() {
            match rule_from(item) {
                Ok(r) => {
                    // 后面的文件覆盖前面的同 VID/PID/接口页规则
                    if let Some(slot) = out
                        .iter()
                        .position(|x| x.vid == r.vid && x.pid == r.pid && x.page == r.page)
                    {
                        out[slot] = r;
                    } else {
                        out.push(r);
                    }
                }
                Err(why) => {
                    let name = item.get("name").and_then(|s| s.as_str()).unwrap_or("");
                    let label = if name.is_empty() {
                        format!("第 {} 条规则", n + 1)
                    } else {
                        format!("规则「{name}」")
                    };
                    issues.push(format!("{place} {label}被忽略：{why}"));
                }
            }
        }
    }
    // 具体程度：pid > page。稳定排序，同分保持加载顺序（用户目录覆盖 exe 目录）。
    out.sort_by_key(|r| {
        std::cmp::Reverse(r.pid.is_some() as u8 * 4 + r.page.is_some() as u8 * 2 + 1)
    });
    Loaded { rules: out, issues }
}

fn loaded() -> &'static Loaded {
    static R: OnceLock<Loaded> = OnceLock::new();
    R.get_or_init(load)
}

pub fn all() -> &'static Vec<Rule> {
    &loaded().rules
}

pub fn find(d: &HidPath) -> Option<(usize, &'static Rule)> {
    all().iter().enumerate().find(|(_, r)| r.matches(d))
}

/// 按规则下标读一次（Binding.sub 存的就是这个下标）。
pub fn read_by_index(i: usize, path: &[u16], feat_len: u16) -> Option<(u8, bool)> {
    all().get(i)?.read(path, feat_len)
}

/// 针对当前枚举到的设备，找出「VID/PID 对上了、但所有接口都不满足通道条件」而被拒的规则。
/// 按 (规则, vid:pid) 聚合：同一接收器有多个接口（标准键盘集合 + 厂商集合）时，
/// 任一接口可用就不算被拒，避免对省略 usage_page 的可用规则误报。
fn runtime_issues(rules: &[Rule], devices: &[HidPath]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in rules {
        let mut groups: Vec<(u16, u16)> = Vec::new();
        for d in devices {
            if r.ids_match(d) && !groups.contains(&(d.vid, d.pid)) {
                groups.push((d.vid, d.pid));
            }
        }
        for (vid, pid) in groups {
            let mut cands: Vec<&HidPath> = devices
                .iter()
                .filter(|d| d.vid == vid && d.pid == pid && r.ids_match(d))
                .collect();
            if cands.iter().any(|d| r.check(d).is_ok()) {
                continue;
            }
            // 原因优先取 page 明确匹配的接口，其次厂商私有接口，最后才是第一个命中的接口
            cands.sort_by_key(|d| {
                let page_match = r.page.is_some_and(|pg| pg == d.usage_page);
                let vendor = d.usage_page >= 0xFF00 || d.feat_len > 0;
                if page_match { 0 } else if vendor { 1 } else { 2 }
            });
            let why = cands.first().and_then(|d| r.check(d).err()).unwrap_or("接口不满足条件");
            out.push(format!("规则「{}」命中 {:04X}:{:04X} 但被拒：{why}", r.name, vid, pid));
        }
    }
    out
}

/// 规则未生效的原因：加载期问题 + 对当前设备被拒原因。不含文件路径，可直接进诊断日志。
pub fn issues_text(devices: &[HidPath]) -> String {
    let mut s = String::new();
    for line in &loaded().issues {
        s.push_str(&format!("- {line}\n"));
    }
    for line in runtime_issues(all(), devices) {
        s.push_str(&format!("- {line}\n"));
    }
    s
}

fn rule_from(j: &json::Json) -> Result<Rule, String> {
    let request = j
        .get("request")
        .and_then(|s| s.as_str())
        .and_then(hex_bytes)
        .ok_or_else(|| "缺少 request，或不是空格分隔的十六进制报文".to_string())?;
    if request.len() > 512 {
        return Err("request 超过 512 字节".to_string());
    }
    let vid = j
        .get("vid")
        .and_then(u16_of)
        .ok_or_else(|| "缺少 vid（必填，16 位十六进制，如 \"3554\"）".to_string())?;
    let slot = match j.get("slot").and_then(|s| s.as_str()).unwrap_or("keyboard").to_lowercase().as_str() {
        "mouse" | "ms" | "鼠标" => Slot::Mouse,
        _ => Slot::Keyboard,
    };
    let mode = match j.get("mode").and_then(|s| s.as_str()).unwrap_or("output").to_lowercase().as_str() {
        "feature" => Mode::Feature,
        _ => Mode::Output,
    };
    let report_len = match j.get("report_length") {
        None => None,
        Some(v) => {
            let n = v.as_num().ok_or_else(|| "report_length 不是数字".to_string())?;
            if !n.is_finite() || n.fract() != 0.0 || n < 1.0 || n > 512.0 {
                return Err("report_length 必须是 1..=512 的整数".to_string());
            }
            let n = n as u16;
            if mode == Mode::Feature && n < 2 {
                return Err("feature 模式 report_length 至少为 2（第 0 字节是 Report ID）".to_string());
            }
            Some(n)
        }
    };
    if let Some(n) = report_len {
        if request.len() > n as usize {
            return Err(format!("request 长度 {} 超过 report_length {}", request.len(), n));
        }
    }
    let expect = j
        .get("expect")
        .and_then(|e| e.as_obj())
        .map(|o| {
            o.iter()
                .filter_map(|(k, v)| {
                    let idx: usize = k.trim().parse().ok()?;
                    Some((idx, byte_of(v)?))
                })
                .collect()
        })
        .unwrap_or_default();
    let charging = match (j.get("charging_offset").and_then(|v| v.as_num()), j.get("charging_mask")) {
        (Some(i), mask) => Some((i as usize, mask.and_then(byte_of).unwrap_or(1))),
        _ => None,
    };
    Ok(Rule {
        name: j.get("name").and_then(|s| s.as_str()).unwrap_or("外部型号").to_string(),
        slot,
        vid,
        pid: j.get("pid").and_then(u16_of),
        page: j.get("usage_page").and_then(u16_of),
        mode,
        report_len,
        request,
        expect,
        level_offset: j.get("level_offset").and_then(|v| v.as_num()).unwrap_or(2.0) as usize,
        level_max: j.get("level_max").and_then(|v| v.as_num()).unwrap_or(100.0) as u16,
        scale: j.get("scale").and_then(|v| v.as_num()).unwrap_or(1.0) as f32,
        charging,
        verified: j.get("verified").and_then(|v| v.as_bool()).unwrap_or(false),
    })
}

fn u16_of(v: &json::Json) -> Option<u16> {
    match v {
        json::Json::Num(n) if n.is_finite() && n.fract() == 0.0 && (0.0..=65535.0).contains(n) => Some(*n as u16),
        json::Json::Str(s) => u16::from_str_radix(s.trim().trim_start_matches("0x").trim_start_matches("0X"), 16).ok(),
        _ => None,
    }
}

fn byte_of(v: &json::Json) -> Option<u8> {
    match v {
        json::Json::Num(n) if n.is_finite() && n.fract() == 0.0 && (0.0..=255.0).contains(n) => Some(*n as u8),
        json::Json::Str(s) => {
            let t = s.trim().trim_start_matches("0x").trim_start_matches("0X");
            u8::from_str_radix(t, 16).ok()
        }
        _ => None,
    }
}

pub fn hex_bytes(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for tok in s.split(|c: char| c.is_whitespace() || c == ',' || c == '-') {
        let t = tok.trim().trim_start_matches("0x");
        if t.is_empty() {
            continue;
        }
        out.push(u8::from_str_radix(t, 16).ok()?);
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// 单个加载位置的一行说明：只写位置标签与状态，不写本机绝对路径（路径里有用户名）。
fn place_line(place: &str, exists: bool) -> String {
    format!(
        "{place}  protocols.json  {}\n",
        if exists { "已读取" } else { "缺失" }
    )
}

/// 报告用：把加载到的规则列表打出来，方便用户确认自己的 protocols.json 有没有被读到。
/// 不打印完整路径：诊断产物可能被上传，只保留「exe 同目录 / 用户数据目录」这样的位置标识。
pub fn report() -> String {
    let mut s = String::new();
    s.push_str("BatteryTray 声明式协议表（protocols.json）\n");
    s.push_str("==========================================\n\n");
    for (place, p) in places() {
        s.push_str(&place_line(place, p.exists()));
    }
    s.push_str(&format!("\n规则数：{}\n", all().len()));
    for r in all() {
        s.push_str(&format!(
            "- {}  槽位={}  {:04X}:{}  page={:?}  {}  电量@{}{}\n",
            r.name,
            r.slot.cn(),
            r.vid,
            r.pid.map(|v| format!("{:04X}", v)).unwrap_or_else(|| "????".into()),
            r.page,
            if r.verified { "已实测" } else { "未实测" },
            r.level_offset,
            if r.charging.is_some() { "（带充电位）" } else { "" }
        ));
    }
    if all().is_empty() {
        s.push_str("\n没有可用规则。把 protocols.json 放到上面任一位置即可，格式见 README「适配新设备」。\n");
    }
    let issues = issues_text(&hid::enumerate());
    if !issues.is_empty() {
        s.push_str("\n未生效的规则与原因：\n");
        s.push_str(&issues);
    }
    s
}

// ---------------- 极简 JSON ----------------

pub mod json {
    #[derive(Clone, Debug)]
    pub enum Json {
        Null,
        Bool(bool),
        Num(f64),
        Str(String),
        Arr(Vec<Json>),
        Obj(Vec<(String, Json)>),
    }

    impl Json {
        pub fn get(&self, k: &str) -> Option<&Json> {
            match self {
                Json::Obj(o) => o.iter().find(|(a, _)| a == k).map(|(_, v)| v),
                _ => None,
            }
        }
        pub fn as_str(&self) -> Option<&str> {
            match self {
                Json::Str(s) => Some(s),
                _ => None,
            }
        }
        pub fn as_num(&self) -> Option<f64> {
            match self {
                Json::Num(n) => Some(*n),
                Json::Str(s) => s.trim().parse().ok(),
                _ => None,
            }
        }
        pub fn as_bool(&self) -> Option<bool> {
            match self {
                Json::Bool(b) => Some(*b),
                Json::Str(s) => match s.trim().to_lowercase().as_str() {
                    "true" | "1" | "yes" => Some(true),
                    "false" | "0" | "no" => Some(false),
                    _ => None,
                },
                Json::Num(n) => Some(*n != 0.0),
                _ => None,
            }
        }
        pub fn as_arr(&self) -> Option<&Vec<Json>> {
            match self {
                Json::Arr(a) => Some(a),
                _ => None,
            }
        }
        pub fn as_obj(&self) -> Option<&Vec<(String, Json)>> {
            match self {
                Json::Obj(o) => Some(o),
                _ => None,
            }
        }
    }

    /// 嵌套深度上限：防止损坏或恶意的文件把递归解析打爆栈（panic = "abort" 下会直接终止进程）
    pub const MAX_DEPTH: usize = 64;

    pub fn parse(s: &str) -> Result<Json, String> {
        // 记事本、PowerShell 5.1 写出的 UTF-8 文件可能带 BOM
        let s = s.strip_prefix('\u{feff}').unwrap_or(s);
        let b: Vec<char> = s.chars().collect();
        let mut i = 0usize;
        let v = value(&b, &mut i, 0)?;
        Ok(v)
    }

    fn ws(b: &[char], i: &mut usize) {
        while *i < b.len() && (b[*i] == ' ' || b[*i] == '\t' || b[*i] == '\r' || b[*i] == '\n') {
            *i += 1;
        }
    }

    fn value(b: &[char], i: &mut usize, depth: usize) -> Result<Json, String> {
        if depth > MAX_DEPTH {
            return Err("嵌套过深".into());
        }
        ws(b, i);
        if *i >= b.len() {
            return Err("unexpected end".into());
        }
        match b[*i] {
            '{' => obj(b, i, depth),
            '[' => arr(b, i, depth),
            '"' => Ok(Json::Str(string(b, i)?)),
            't' => {
                lit(b, i, "true")?;
                Ok(Json::Bool(true))
            }
            'f' => {
                lit(b, i, "false")?;
                Ok(Json::Bool(false))
            }
            'n' => {
                lit(b, i, "null")?;
                Ok(Json::Null)
            }
            _ => num(b, i),
        }
    }

    fn lit(b: &[char], i: &mut usize, w: &str) -> Result<(), String> {
        for c in w.chars() {
            if *i >= b.len() || b[*i] != c {
                return Err(format!("expect {w}"));
            }
            *i += 1;
        }
        Ok(())
    }

    fn obj(b: &[char], i: &mut usize, depth: usize) -> Result<Json, String> {
        *i += 1;
        let mut out = Vec::new();
        ws(b, i);
        if *i < b.len() && b[*i] == '}' {
            *i += 1;
            return Ok(Json::Obj(out));
        }
        loop {
            ws(b, i);
            let k = string(b, i)?;
            ws(b, i);
            if *i >= b.len() || b[*i] != ':' {
                return Err("expect :".into());
            }
            *i += 1;
            let v = value(b, i, depth + 1)?;
            out.push((k, v));
            ws(b, i);
            if *i < b.len() && b[*i] == ',' {
                *i += 1;
                continue;
            }
            if *i < b.len() && b[*i] == '}' {
                *i += 1;
                return Ok(Json::Obj(out));
            }
            return Err("expect , or }".into());
        }
    }

    fn arr(b: &[char], i: &mut usize, depth: usize) -> Result<Json, String> {
        *i += 1;
        let mut out = Vec::new();
        ws(b, i);
        if *i < b.len() && b[*i] == ']' {
            *i += 1;
            return Ok(Json::Arr(out));
        }
        loop {
            out.push(value(b, i, depth + 1)?);
            ws(b, i);
            if *i < b.len() && b[*i] == ',' {
                *i += 1;
                continue;
            }
            if *i < b.len() && b[*i] == ']' {
                *i += 1;
                return Ok(Json::Arr(out));
            }
            return Err("expect , or ]".into());
        }
    }

    fn string(b: &[char], i: &mut usize) -> Result<String, String> {
        if *i >= b.len() || b[*i] != '"' {
            return Err("expect string".into());
        }
        *i += 1;
        let mut s = String::new();
        while *i < b.len() {
            let c = b[*i];
            *i += 1;
            match c {
                '"' => return Ok(s),
                '\\' => {
                    if *i >= b.len() {
                        break;
                    }
                    let e = b[*i];
                    *i += 1;
                    match e {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'r' => s.push('\r'),
                        'u' => {
                            if *i + 4 > b.len() {
                                return Err("bad \\u".into());
                            }
                            let hex: String = b[*i..*i + 4].iter().collect();
                            *i += 4;
                            if let Ok(n) = u32::from_str_radix(&hex, 16) {
                                if let Some(ch) = char::from_u32(n) {
                                    s.push(ch);
                                }
                            }
                        }
                        other => s.push(other),
                    }
                }
                _ => s.push(c),
            }
        }
        Err("unterminated string".into())
    }

    fn num(b: &[char], i: &mut usize) -> Result<Json, String> {
        let start = *i;
        while *i < b.len() && (b[*i].is_ascii_digit() || b[*i] == '-' || b[*i] == '+' || b[*i] == '.' || b[*i] == 'e' || b[*i] == 'E') {
            *i += 1;
        }
        if start == *i {
            return Err("expect number".into());
        }
        let s: String = b[start..*i].iter().collect();
        s.parse::<f64>().map(Json::Num).map_err(|_| format!("bad number {s}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hex_frame() {
        assert_eq!(hex_bytes("13 4A 0x00").unwrap(), vec![0x13, 0x4A, 0x00]);
        assert_eq!(hex_bytes("0D,4A").unwrap(), vec![0x0D, 0x4A]);
        assert!(hex_bytes("  ").is_none());
    }

    #[test]
    fn parse_json_rule() {
        let src = r#"{"rules":[{"name":"T1","slot":"mouse","vid":"3554","pid":"FA09",
            "usage_page":"FF02","mode":"output","request":"13 4A 00","expect":{"0":"13"},
            "level_offset":5,"charging_offset":6,"charging_mask":16}]}"#;
        let j = json::parse(src).unwrap();
        let r = rule_from(j.get("rules").unwrap().as_arr().unwrap().first().unwrap()).unwrap();
        assert_eq!(r.name, "T1");
        assert_eq!(r.vid, 0x3554);
        assert_eq!(r.pid, Some(0xFA09));
        assert_eq!(r.page, Some(0xFF02));
        assert_eq!(r.level_offset, 5);
        assert_eq!(r.charging, Some((6, 16)));
        assert!(!r.verified);
    }

    #[test]
    fn expect_filters_foreign_replies() {
        let r = Rule {
            name: "x".into(),
            slot: Slot::Mouse,
            vid: 1,
            pid: None,
            page: None,
            mode: Mode::Output,
            report_len: None,
            request: vec![0x13],
            expect: vec![(0, 0x13), (1, 0xCA)],
            level_offset: 5,
            level_max: 100,
            scale: 1.0,
            charging: None,
            verified: true,
        };
        assert!(r.reply_ok(&[0x13, 0xCA, 0, 0, 0, 60]));
        assert!(!r.reply_ok(&[0x13, 0x4A, 0, 0, 0, 60])); // 厂商软件的其它回包
        assert!(!r.reply_ok(&[0x13, 0xCA])); // 太短
    }

    #[test]
    fn rules_report_places_hide_absolute_paths() {
        // 诊断产物会被上传：位置行只保留标签与状态，不能出现盘符/路径分隔符
        let line = place_line("exe 同目录", true);
        assert_eq!(line, "exe 同目录  protocols.json  已读取\n");
        assert!(!line.contains(":\\") && !line.contains('/'));
        assert_eq!(place_line("用户数据目录", false), "用户数据目录  protocols.json  缺失\n");
    }

    fn json_rule(s: &str) -> Result<Rule, String> {
        let j = json::parse(s)?;
        rule_from(&j)
    }

    fn err_text(r: Result<Rule, String>) -> String {
        match r {
            Ok(_) => panic!("这条规则本应被拒"),
            Err(e) => e,
        }
    }

    fn dev(vid: u16, pid: u16, page: u16, out_len: u16, feat_len: u16) -> HidPath {
        HidPath {
            path: vec![0],
            vid,
            pid,
            usage_page: page,
            usage: 0,
            in_len: 64,
            out_len,
            feat_len,
            product: String::new(),
        }
    }

    fn output_rule() -> Rule {
        Rule {
            name: "T1".into(),
            slot: Slot::Keyboard,
            vid: 0x3554,
            pid: Some(0xFA09),
            page: Some(0xFF02),
            mode: Mode::Output,
            report_len: Some(20),
            request: vec![0x13, 0x4A, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x55],
            expect: vec![(0, 0x13)],
            level_offset: 5,
            level_max: 100,
            scale: 1.0,
            charging: None,
            verified: false,
        }
    }

    #[test]
    fn rule_without_vid_is_rejected() {
        let err = err_text(json_rule(r#"{"name":"X1","pid":"FA09","request":"13 4A"}"#));
        assert!(err.contains("vid"), "{err}");
        // pid 省略、vid 必填时仍可加载
        let ok = json_rule(r#"{"name":"X1","vid":"3554","request":"13 4A"}"#).unwrap();
        assert_eq!(ok.vid, 0x3554);
        assert_eq!(ok.pid, None);
        // vid 超出 u16 或非法字符串都不认
        assert!(json_rule(r#"{"vid":"10000","request":"13 4A"}"#).is_err());
        assert!(json_rule(r#"{"vid":70000,"request":"13 4A"}"#).is_err());
    }

    #[test]
    fn report_length_out_of_range_is_rejected() {
        for bad in ["0", "-1", "513", "20.5", "\"abc\""] {
            let src = format!(r#"{{"vid":"3554","request":"13 4A","report_length":{bad}}}"#);
            assert!(json_rule(&src).is_err(), "report_length={bad} 应被拒");
        }
        let feature1 = r#"{"vid":"3554","mode":"feature","request":"12 F9","report_length":1}"#;
        assert!(err_text(json_rule(feature1)).contains("至少为 2"));
        let feature2 = r#"{"vid":"3554","mode":"feature","request":"12 F9","report_length":2}"#;
        assert!(json_rule(feature2).is_ok());
        // request 比 report_length 长：直接判规则无效
        let too_long = r#"{"vid":"3554","request":"13 4A 00","report_length":2}"#;
        assert!(err_text(json_rule(too_long)).contains("超过 report_length"));
    }

    #[test]
    fn output_rule_requires_output_report_and_fitting_frame() {
        let r = output_rule();
        let good = dev(0x3554, 0xFA09, 0xFF02, 20, 0);
        assert!(r.check(&good).is_ok());
        assert!(r.matches(&good));

        let no_out = dev(0x3554, 0xFA09, 0xFF02, 0, 0);
        assert_eq!(r.check(&no_out), Err("接口没有输出报表"));

        let short = dev(0x3554, 0xFA09, 0xFF02, 8, 0);
        assert_eq!(r.check(&short), Err("请求帧长超过输出报表长度"));

        // 未写 usage_page 的规则会看遍该 VID 的接口，但标准键盘页（非厂商私有、无 feature）仍被拒
        let any_page = json_rule(r#"{"vid":"3554","request":"13 4A"}"#).unwrap();
        let std_keyboard = dev(0x3554, 0xFA09, 0x0001, 20, 0);
        assert_eq!(any_page.check(&std_keyboard), Err("不是厂商私有接口"));

        let other_pid = dev(0x3554, 0xFA08, 0xFF02, 20, 0);
        assert_eq!(r.check(&other_pid), Err("VID/PID/接口页不匹配"));
    }

    #[test]
    fn feature_rule_requires_feature_channel_and_fitting_frame() {
        let r = json_rule(r#"{"vid":"5253","usage_page":"FF01","mode":"feature","request":"12 F9","report_length":32}"#).unwrap();
        let good = dev(0x5253, 0x1234, 0xFF01, 0, 32);
        assert!(r.check(&good).is_ok());
        let no_feat = dev(0x5253, 0x1234, 0xFF01, 64, 0);
        assert_eq!(r.check(&no_feat), Err("接口没有 feature 通道"));
        let short = dev(0x5253, 0x1234, 0xFF01, 0, 16);
        assert_eq!(r.check(&short), Err("请求帧长超过 feature 报表长度"));
    }

    #[test]
    fn empty_request_never_matches() {
        let mut r = output_rule();
        r.request.clear();
        assert_eq!(r.check(&dev(0x3554, 0xFA09, 0xFF02, 20, 0)), Err("request 为空"));
        assert!(r.read(&[0u16], 0).is_none());
    }

    #[test]
    fn runtime_issues_explains_rejected_rule() {
        let devices = vec![dev(0x3554, 0xFA09, 0xFF02, 0, 0)];
        let lines = runtime_issues(&[output_rule()], &devices);
        assert_eq!(lines.len(), 1);
        assert!(
            lines[0].contains("T1") && lines[0].contains("被拒") && lines[0].contains("没有输出报表"),
            "{lines:?}"
        );
        // 不相关设备不产生被拒说明
        assert!(runtime_issues(&[output_rule()], &[dev(0x1234, 0x0001, 0xFF02, 20, 0)]).is_empty());
    }

    #[test]
    fn json_skips_utf8_bom() {
        let src = "\u{feff}{\"rules\":[{\"vid\":\"3554\",\"request\":\"13 4A\"}]}";
        let j = json::parse(src).unwrap();
        assert_eq!(j.get("rules").unwrap().as_arr().unwrap().len(), 1);
    }

    #[test]
    fn json_rejects_excessive_nesting() {
        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        let err = json::parse(&deep).unwrap_err();
        assert!(err.contains("嵌套过深"), "{err}");
        // 正常深度不受影响
        assert!(json::parse(&format!("{}1{}", "[".repeat(10), "]".repeat(10))).is_ok());
    }

    #[test]
    fn runtime_issues_skips_page_agnostic_rule_that_works_on_vendor_interface() {
        // 省略 usage_page 的规则 + 同一接收器的标准键盘接口与厂商接口：厂商接口可用就不算被拒
        let r = json_rule(r#"{"vid":"3554","pid":"FA09","request":"13 4A"}"#).unwrap();
        let devices = vec![
            dev(0x3554, 0xFA09, 0x0001, 20, 0),
            dev(0x3554, 0xFA09, 0xFF02, 20, 0),
        ];
        assert_eq!(r.check(&devices[0]), Err("不是厂商私有接口"));
        assert!(r.check(&devices[1]).is_ok());
        assert!(runtime_issues(&[r], &devices).is_empty());
    }

    #[test]
    fn runtime_issues_aggregates_per_device_and_reports_one_reason() {
        // 标准接口 + 厂商接口都不满足：只出一条（聚合），原因取厂商接口那条
        let r = json_rule(r#"{"vid":"3554","pid":"FA09","request":"13 4A"}"#).unwrap();
        let devices = vec![
            dev(0x3554, 0xFA09, 0x0001, 20, 0),
            dev(0x3554, 0xFA09, 0xFF02, 8, 0),
        ];
        let lines = runtime_issues(&[r], &devices);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("超过输出报表长度"), "{lines:?}");
        // 写了 usage_page 时，原因取 page 匹配的接口
        let r2 = json_rule(r#"{"vid":"3554","pid":"FA09","usage_page":"FF02","request":"13 4A"}"#).unwrap();
        let devices2 = vec![
            dev(0x3554, 0xFA09, 0xFF02, 8, 0),
            dev(0x3554, 0xFA09, 0x0001, 20, 0),
        ];
        let lines2 = runtime_issues(&[r2], &devices2);
        assert_eq!(lines2.len(), 1);
        assert!(lines2[0].contains("超过输出报表长度"), "{lines2:?}");
    }

    #[test]
    fn feature_fallback_lengths_stay_within_feat_len() {
        let r = json_rule(r#"{"vid":"5253","mode":"feature","request":"12 F9","report_length":32}"#).unwrap();
        assert_eq!(r.feature_candidates(32), vec![32, 16, 8]);
        assert_eq!(r.feature_candidates(64), vec![32, 64, 16, 8]);
        // 接口 feature 报表比 want 短：候选不能出现超过 feat_len 的长度
        assert_eq!(r.feature_candidates(16), vec![16, 8]);
        assert!(r.feature_candidates(0).is_empty());
        // 默认 want=65，在 feat_len=64 的接口上只能退到 <=64 的候选
        let r2 = json_rule(r#"{"vid":"5253","mode":"feature","request":"12 F9"}"#).unwrap();
        assert_eq!(r2.feature_candidates(64), vec![64, 32, 16, 8]);
    }
}
