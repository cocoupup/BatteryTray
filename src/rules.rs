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
//   vid / pid        十六进制；pid 省略 = 同 VID 全认
//   usage_page       `--scan` 里看到的 page；省略 = 该型号所有接口都试
//   mode             output（写 Output Report 等 Input 回复）/ feature（SetFeature 后 GetFeature）
//   report_length    请求补齐长度；省略 = 接口自身的输出/Feature 长度
//   request          请求报文，十六进制、空格分隔，第 0 字节是 Report ID
//   expect           回复过滤 {下标: 期望值}，只接受符合的那条（防止收到厂商软件的回包）
//   level_offset     电量字节下标（从 Report ID 算第 0 个）
//   scale            电量 = 字节 × scale（默认 1）
//   level_max        允许的最大值（默认 100，超过视为无效）
//   charging_offset  充电标志字节下标；charging_mask 位掩码（默认 1）
//   verified         是否实机验证过（false 时名单里标「未实测」）
use crate::hid::{self, HidPath};
use crate::profiles::Slot;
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
    pub vid: Option<u16>,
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
    pub fn matches(&self, d: &HidPath) -> bool {
        if let Some(v) = self.vid {
            if v != d.vid {
                return false;
            }
        }
        if let Some(p) = self.pid {
            if p != d.pid {
                return false;
            }
        }
        if let Some(pg) = self.page {
            if pg != d.usage_page {
                return false;
            }
        }
        !self.request.is_empty()
    }

    fn reply_ok(&self, b: &[u8]) -> bool {
        if b.len() <= self.level_offset {
            return false;
        }
        self.expect.iter().all(|(i, v)| b.get(*i).map(|x| x == v).unwrap_or(false))
    }

    pub fn read(&self, path: &[u16]) -> Option<(u8, bool)> {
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
                // 所以按常见长度逐个试，取第一条能通过 expect 的应答。
                let mut got = None;
                for len in [want, 65usize, 64, 32, 16, 8] {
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

pub fn dirs() -> Vec<std::path::PathBuf> {
    let mut v = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(p) = exe.parent() {
            v.push(p.join("protocols.json"));
        }
    }
    if let Ok(base) = std::env::var("LOCALAPPDATA") {
        v.push(std::path::PathBuf::from(base).join("BatteryTray").join("protocols.json"));
    }
    v
}

fn load() -> Vec<Rule> {
    let mut out: Vec<Rule> = Vec::new();
    for p in dirs() {
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        let Ok(j) = json::parse(&text) else { continue };
        let list = j
            .get("rules")
            .and_then(|r| r.as_arr())
            .or_else(|| j.as_arr())
            .cloned()
            .unwrap_or_default();
        for item in list {
            if let Some(r) = rule_from(&item) {
                // 后面的文件覆盖前面的同型号同名规则
                if let Some(slot) = out
                    .iter()
                    .position(|x| x.vid == r.vid && x.pid == r.pid && x.page == r.page)
                {
                    out[slot] = r;
                } else {
                    out.push(r);
                }
            }
        }
    }
    // 具体程度：pid > page > 仅 vid。稳定排序，同分保持加载顺序（用户目录覆盖 exe 目录）。
    out.sort_by_key(|r| {
        std::cmp::Reverse(
            r.pid.is_some() as u8 * 4 + r.page.is_some() as u8 * 2 + r.vid.is_some() as u8,
        )
    });
    out
}

pub fn all() -> &'static Vec<Rule> {
    static R: OnceLock<Vec<Rule>> = OnceLock::new();
    R.get_or_init(load)
}

pub fn find(d: &HidPath) -> Option<(usize, &'static Rule)> {
    let list = all();
    list.iter().enumerate().find(|(_, r)| r.matches(d))
}

/// 按规则下标读一次（Binding.sub 存的就是这个下标）。
pub fn read_by_index(i: usize, path: &[u16]) -> Option<(u8, bool)> {
    all().get(i)?.read(path)
}

fn rule_from(j: &json::Json) -> Option<Rule> {
    let request = hex_bytes(j.get("request")?.as_str()?)?;
    let slot = match j.get("slot").and_then(|s| s.as_str()).unwrap_or("keyboard").to_lowercase().as_str() {
        "mouse" | "ms" | "鼠标" => Slot::Mouse,
        _ => Slot::Keyboard,
    };
    let mode = match j.get("mode").and_then(|s| s.as_str()).unwrap_or("output").to_lowercase().as_str() {
        "feature" => Mode::Feature,
        _ => Mode::Output,
    };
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
    Some(Rule {
        name: j.get("name").and_then(|s| s.as_str()).unwrap_or("外部型号").to_string(),
        slot,
        vid: j.get("vid").and_then(u16_of),
        pid: j.get("pid").and_then(u16_of),
        page: j.get("usage_page").and_then(u16_of),
        mode,
        report_len: j.get("report_length").and_then(|v| v.as_num()).map(|n| n as u16),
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
        json::Json::Num(n) => Some(*n as u16),
        json::Json::Str(s) => u16::from_str_radix(s.trim().trim_start_matches("0x").trim_start_matches("0X"), 16).ok(),
        _ => None,
    }
}

fn byte_of(v: &json::Json) -> Option<u8> {
    match v {
        json::Json::Num(n) => Some(*n as u8),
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

/// 报告用：把加载到的规则列表打出来，方便用户确认自己的 protocols.json 有没有被读到。
pub fn report() -> String {
    let mut s = String::new();
    s.push_str("BatteryTray 声明式协议表（protocols.json）\n");
    s.push_str("==========================================\n\n");
    for p in dirs() {
        s.push_str(&format!(
            "{}  {}\n",
            if p.exists() { "已读取" } else { "缺失  " },
            p.display()
        ));
    }
    s.push_str(&format!("\n规则数：{}\n", all().len()));
    for r in all() {
        s.push_str(&format!(
            "- {}  槽位={}  {}:{}  page={:?}  {}  电量@{}{}\n",
            r.name,
            r.slot.cn(),
            r.vid.map(|v| format!("{:04X}", v)).unwrap_or_else(|| "????".into()),
            r.pid.map(|v| format!("{:04X}", v)).unwrap_or_else(|| "????".into()),
            r.page,
            if r.verified { "已实测" } else { "未实测" },
            r.level_offset,
            if r.charging.is_some() { "（带充电位）" } else { "" }
        ));
    }
    if all().is_empty() {
        s.push_str("\n没有规则。把 protocols.json 放到上面任一路径即可，格式见源码 rules.rs 头部注释。\n");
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

    pub fn parse(s: &str) -> Result<Json, String> {
        let b: Vec<char> = s.chars().collect();
        let mut i = 0usize;
        let v = value(&b, &mut i)?;
        Ok(v)
    }

    fn ws(b: &[char], i: &mut usize) {
        while *i < b.len() && (b[*i] == ' ' || b[*i] == '\t' || b[*i] == '\r' || b[*i] == '\n') {
            *i += 1;
        }
    }

    fn value(b: &[char], i: &mut usize) -> Result<Json, String> {
        ws(b, i);
        if *i >= b.len() {
            return Err("unexpected end".into());
        }
        match b[*i] {
            '{' => obj(b, i),
            '[' => arr(b, i),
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

    fn obj(b: &[char], i: &mut usize) -> Result<Json, String> {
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
            let v = value(b, i)?;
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

    fn arr(b: &[char], i: &mut usize) -> Result<Json, String> {
        *i += 1;
        let mut out = Vec::new();
        ws(b, i);
        if *i < b.len() && b[*i] == ']' {
            *i += 1;
            return Ok(Json::Arr(out));
        }
        loop {
            out.push(value(b, i)?);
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
        assert_eq!(r.vid, Some(0x3554));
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
            vid: Some(1),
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
}
