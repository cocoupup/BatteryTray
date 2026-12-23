// 罗技 HID++（Unifying / Bolt / LIGHTSPEED / 有线 / 蓝牙，VID 046D）。
//
// 关键点：**电量特性靠「根特性」现场查**，不靠型号表——所以罗技全系都吃这一套，
// 新增型号不用改代码。
//
//   报文：[report][设备序号][特性索引][功能<<4 | 软件ID][参数…]
//         report 0x10 = 短包 7 字节，0x11 = 长包 20 字节
//   查询特性索引：feature 0x00, function 0, 参数 [hi, lo]
//   电量特性：0x1004 统一电池（function 1 才是电量，function 0 是能力描述）
//             0x1000 电池状态（function 0）
//             0x1001 电池电压（function 0，按锂电曲线换算）
//   1.0 老设备：寄存器 0x0D（百分比）/ 0x07（档位）
//
// 踩过的坑（都来自参考实现）：
//   * 0x1004 的 function 0 返回的是「能力」，不是电量；读成电量会一直显示同一个数。
//   * 特性索引在回复第 4 字节（p[0]），不是第 6 字节。
//   * 接收器后面的设备在序号 1..6；直连设备在 0xFF，且 ping 回复 p[0] >= 2 才算 HID++ 2.0。
//   * 一个接收器可挂多台设备，所以这里返回「设备列表」而不是单个。
use crate::hid::{self, HidPath};
use crate::profiles::Slot;

const SW_ID: u8 = 0x0D;

pub struct Hidpp {
    short: Option<Vec<u16>>,
    long: Option<Vec<u16>>,
}

/// 一次 HID++ 请求的结果
enum Resp {
    Ok(Vec<u8>),
    Err,
    NoReply,
}

impl Hidpp {
    pub fn new(short: Option<&HidPath>, long: Option<&HidPath>) -> Hidpp {
        Hidpp::from_paths(short.map(|d| d.path.as_slice()), long.map(|d| d.path.as_slice()))
    }

    pub fn from_paths(short: Option<&[u16]>, long: Option<&[u16]>) -> Hidpp {
        Hidpp {
            short: short.map(|p| p.to_vec()),
            long: long.map(|p| p.to_vec()),
        }
    }

    /// 读一次电量：先 2.0 电池特性，读不到再退 1.0 寄存器。
    pub fn read_level(&self, idx: u8) -> Option<(u8, bool)> {
        self.battery(idx).or_else(|| self.hidpp10_battery(idx))
    }

    fn raw(&self, idx: u8, b2: u8, b3: u8, params: &[u8], timeout_ms: u32) -> Resp {
        self.raw_with(idx, b2, b3, params, timeout_ms, false)
    }

    /// force_short：HID++ 1.0 的寄存器（0x81 …）只走 7 字节短包，发长包设备不认。
    fn raw_with(
        &self,
        idx: u8,
        b2: u8,
        b3: u8,
        params: &[u8],
        timeout_ms: u32,
        force_short: bool,
    ) -> Resp {
        let (path, len) = match (&self.short, &self.long) {
            (Some(s), Some(l)) => {
                if force_short {
                    (s, 7usize)
                } else {
                    (l, 20usize)
                }
            }
            (Some(s), None) => (s, 7usize),
            (None, Some(l)) => (l, 20usize),
            (None, None) => return Resp::NoReply,
        };
        let mut msg = vec![0u8; len];
        msg[0] = if len == 20 { 0x11 } else { 0x10 };
        msg[1] = idx;
        msg[2] = b2;
        msg[3] = b3;
        for (i, v) in params.iter().take(len - 4).enumerate() {
            msg[4 + i] = *v;
        }
        let r = hid::exchange1(
            path,
            &msg,
            &|b: &[u8]| {
                b.len() >= 7
                    && (b[0] == 0x10 || b[0] == 0x11)
                    && b[1] == idx
                    && ((b[2] == b2 && b[3] == b3) || ((b[2] == 0xFF || b[2] == 0x8F) && b[3] == b2))
            },
            timeout_ms,
        );
        match r {
            None => Resp::NoReply,
            Some(b) => {
                if b[2] == 0xFF || b[2] == 0x8F {
                    Resp::Err
                } else {
                    Resp::Ok(b[4..].to_vec())
                }
            }
        }
    }

    fn call(&self, idx: u8, feature: u8, func: u8, params: &[u8]) -> Option<Vec<u8>> {
        match self.raw(idx, feature, (func << 4) | SW_ID, params, 600) {
            Resp::Ok(p) => Some(p),
            _ => None,
        }
    }

    /// 特性索引在每个设备上是固定的，缓存起来：设备休眠时每条请求都要等到超时，
    /// 不缓存的话每次刷新会白发 3 条。
    fn feature_index(&self, idx: u8, feature: u16) -> Option<u8> {
        let key = self.long.as_deref().or(self.short.as_deref());
        if let Some(k) = key {
            if let Some(v) = feat_get(k, idx, feature) {
                return Some(v);
            }
        }
        let p = self.call(idx, 0x00, 0, &[(feature >> 8) as u8, feature as u8])?;
        let v = p.first().copied().filter(|x| *x != 0)?;
        if let Some(k) = key {
            feat_put(k, idx, feature, v);
        }
        Some(v)
    }

    /// ping：能应答且 p[0] >= 2 才算 HID++ 2.0 设备
    fn ping(&self, idx: u8) -> Option<Vec<u8>> {
        match self.raw(idx, 0x00, 0x10 | SW_ID, &[0, 0, 0x5A], 400) {
            Resp::Ok(p) if p.len() >= 3 && p[0] >= 2 => Some(p),
            _ => None,
        }
    }

    fn battery(&self, idx: u8) -> Option<(u8, bool)> {
        if let Some(f) = self.feature_index(idx, 0x1004) {
            if let Some(p) = self.call(idx, f, 1, &[]) {
                if p.len() >= 3 {
                    let soc = p[0];
                    let level = p[1];
                    let st = p[2];
                    let pct = if soc > 0 && soc <= 100 {
                        soc
                    } else if level != 0 {
                        match level {
                            l if l & 8 != 0 => 100,
                            l if l & 4 != 0 => 60,
                            l if l & 2 != 0 => 20,
                            _ => 5,
                        }
                    } else {
                        return None;
                    };
                    return Some((pct, matches!(st, 1..=3)));
                }
            }
        }
        if let Some(f) = self.feature_index(idx, 0x1000) {
            if let Some(p) = self.call(idx, f, 0, &[]) {
                if p.len() >= 3 {
                    let st = p[2];
                    let mut pct = if p[0] <= 100 { p[0] } else { 0 };
                    if pct == 0 && st == 3 {
                        pct = 100;
                    }
                    if pct > 0 {
                        return Some((pct, (1..=4).contains(&st)));
                    }
                }
            }
        }
        if let Some(f) = self.feature_index(idx, 0x1001) {
            if let Some(p) = self.call(idx, f, 0, &[]) {
                if p.len() >= 3 {
                    let mv = ((p[0] as i32) << 8) | p[1] as i32;
                    if mv > 0 {
                        return Some((lithium_percent(mv), (p[2] & 0x80) != 0));
                    }
                }
            }
        }
        None
    }

    fn hidpp10_battery(&self, idx: u8) -> Option<(u8, bool)> {
        // 1.0：寄存器 0x0D 直接给百分比
        if let Resp::Ok(p) = self.raw_with(idx, 0x81, 0x0D, &[], 500, true) {
            if p.len() >= 3 && p[0] > 0 && p[0] <= 100 {
                return Some((p[0], (0x21..=0x26).contains(&p[2])));
            }
        }
        // 寄存器 0x07：7 档
        if let Resp::Ok(p) = self.raw_with(idx, 0x81, 0x07, &[], 500, true) {
            if p.len() >= 2 && p[0] > 0 {
                const PCT: [u8; 8] = [0, 5, 10, 20, 35, 50, 75, 100];
                return Some((PCT[(p[0] as usize).min(7)], (0x21..=0x26).contains(&p[1])));
            }
        }
        None
    }

    fn name(&self, idx: u8) -> Option<String> {
        let f = self.feature_index(idx, 0x0005)?;
        let p = self.call(idx, f, 0, &[])?;
        let want = *p.first()? as usize;
        if want == 0 || want > 64 {
            return None;
        }
        let mut bytes: Vec<u8> = Vec::new();
        for chunk in 0..4 {
            let q = self.call(idx, f, 1, &[(bytes.len() as u8), chunk])?;
            let before = bytes.len();
            for b in q {
                if bytes.len() >= want || b == 0 {
                    break;
                }
                bytes.push(b);
            }
            if bytes.len() == before {
                break;
            }
        }
        let s = decode_device_name(&bytes);
        if s.is_empty() {
            None
        } else {
            Some(s.trim().to_string())
        }
    }

    /// DEVICE_NAME function 2 返回的设备类型：0/2 键盘，3/4/5 鼠标，8 耳机，B/C 手柄
    fn type_byte(&self, idx: u8) -> Option<u8> {
        let f = self.feature_index(idx, 0x0005)?;
        let p = self.call(idx, f, 2, &[])?;
        p.first().copied()
    }

    fn kind(&self, idx: u8) -> Option<Slot> {
        match self.type_byte(idx)? {
            0x00 | 0x02 => Some(Slot::Keyboard),
            0x03..=0x05 => Some(Slot::Mouse),
            _ => None,
        }
    }
}

/// 锂电开路电压 → 剩余电量（全项目唯一一份曲线表，profiles 的电压法读数也用它）。
/// 低端刻意保守：3.7 V 负载下通常只剩 20% 左右，宁可提前提示充电。
pub(crate) fn lithium_percent(mv: i32) -> u8 {
    const V: [i32; 13] = [4186, 4067, 3989, 3922, 3859, 3811, 3778, 3751, 3717, 3671, 3646, 3579, 3500];
    const P: [u8; 13] = [100, 90, 80, 70, 60, 50, 40, 30, 20, 10, 5, 2, 0];
    for i in 0..V.len() {
        if mv >= V[i] {
            return P[i];
        }
    }
    0
}

/// HID++ 设备名多数是 UTF-8，少数旧固件是 Latin-1/ASCII：
/// 先按 UTF-8 严格解码，失败再按 Latin-1 逐字节映射，避免非 ASCII 名称变成乱码。
fn decode_device_name(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    bytes.iter().map(|&b| b as char).collect()
}

/// 一台罗技设备：序号 + 槽位 + 名字
#[derive(Clone)]
pub struct Found {
    pub index: u8,
    pub slot: Slot,
    pub name: String,
}

fn product_guess(name: &str, dongle: bool) -> Option<Slot> {
    let n = name.to_lowercase();
    if n.contains("keyboard") || n.contains("keys") || n.contains("k380") || n.contains("mx keys") {
        return Some(Slot::Keyboard);
    }
    if n.contains("mouse") || n.contains("m ") || n.contains("superlight") || n.contains("lift") {
        return Some(Slot::Mouse);
    }
    if dongle {
        return None;
    }
    None
}

/// 发现结果缓存：`resolve()` 每轮刷新都会调这里，不缓存的话每个罗技接收器
/// 每轮都要 ping 6 个序号（睡着的最坏 400ms × 6），把刷新拖到两三秒。
type CacheEntry = ((u16, u16), u64, Vec<Found>);

/// 特性索引缓存：(短包或长包路径, 设备序号, 特性号, 索引)。
/// 键必须带序号：同一接收器下键盘和鼠标共用路径，特性索引却各自独立。
type FeatEntry = (Vec<u16>, u8, u16, u8);

fn feat_cache() -> &'static std::sync::Mutex<Vec<FeatEntry>> {
    static C: std::sync::OnceLock<std::sync::Mutex<Vec<FeatEntry>>> = std::sync::OnceLock::new();
    C.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

fn feat_get(path: &[u16], idx: u8, feature: u16) -> Option<u8> {
    feat_cache()
        .lock()
        .unwrap()
        .iter()
        .find(|(p, i, f, _)| p == path && *i == idx && *f == feature)
        .map(|(_, _, _, v)| *v)
}

fn feat_put(path: &[u16], idx: u8, feature: u16, v: u8) {
    let mut c = feat_cache().lock().unwrap();
    if c.len() > 64 {
        c.clear();
    }
    c.push((path.to_vec(), idx, feature, v));
}

fn cache() -> &'static std::sync::Mutex<Vec<CacheEntry>> {
    static C: std::sync::OnceLock<std::sync::Mutex<Vec<CacheEntry>>> = std::sync::OnceLock::new();
    C.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

const CACHE_TTL_MS: u64 = 90_000;

/// 在同一个 VID:PID 的接口组上找所有能读到电量的设备（一个接收器可能挂多台）。
pub fn discover(colls: &[&HidPath]) -> Vec<Found> {
    let key = colls.first().map(|c| (c.vid, c.pid)).unwrap_or((0, 0));
    let now = unsafe { crate::ffi::GetTickCount64() };
    {
        let c = cache().lock().unwrap();
        if let Some((_, at, list)) = c.iter().find(|(k, _, _)| *k == key) {
            if now.saturating_sub(*at) < CACHE_TTL_MS {
                return list.clone();
            }
        }
    }
    let found = discover_uncached(colls);
    let mut c = cache().lock().unwrap();
    match c.iter_mut().find(|(k, _, _)| *k == key) {
        Some(e) => {
            e.1 = now;
            e.2 = found.clone();
        }
        None => c.push((key, now, found.clone())),
    }
    found
}

fn discover_uncached(colls: &[&HidPath]) -> Vec<Found> {
    let shorts: Vec<&HidPath> = colls
        .iter()
        .copied()
        .filter(|c| c.out_len == 7 && c.usage_page == 0xFF00 && c.usage == 0x0001)
        .collect();
    let longs: Vec<&HidPath> = colls
        .iter()
        .copied()
        .filter(|c| {
            c.out_len == 20
                && c.usage_page == 0xFF00
                && (c.usage == 0x0002 || c.usage == 0x0202)
        })
        .collect();
    // SUPERSTRIKE 一类接收器把 HID++ 放在 FF43 上
    let alt_short: Vec<&HidPath> = colls
        .iter()
        .copied()
        .filter(|c| c.out_len == 7 && c.usage_page == 0xFF43)
        .collect();
    let alt_long: Vec<&HidPath> = colls
        .iter()
        .copied()
        .filter(|c| c.out_len == 20 && c.usage_page == 0xFF43)
        .collect();
    if shorts.is_empty() && longs.is_empty() && alt_short.is_empty() && alt_long.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for group in [
        (shorts.first().copied(), longs.first().copied()),
        (alt_short.first().copied(), alt_long.first().copied()),
    ] {
        if group.0.is_none() && group.1.is_none() {
            continue;
        }
        let h = Hidpp::new(group.0, group.1);
        let product = group
            .1
            .or(group.0)
            .map(|d| d.product.clone())
            .unwrap_or_default();
        let is_receiver = product.to_lowercase().contains("receiver");

        let indices: Vec<u8> = if h.ping(0xFF).is_some() && !is_receiver {
            vec![0xFF]
        } else {
            (1u8..=6).collect()
        };
        for idx in indices {
            let alive = idx == 0xFF || h.ping(idx).is_some();
            if !alive {
                continue;
            }
            // 耳机（0x08）、手柄（0x0B/0x0C）不占键鼠槽位，直接跳过
            if let Some(t) = h.type_byte(idx) {
                if t == 0x08 || t == 0x0B || t == 0x0C {
                    continue;
                }
            }
            // 能读到电量才算有效设备（读不到说明这个序号是空的或设备在睡）
            if h.read_level(idx).is_none() {
                continue;
            }
            let name = h.name(idx).unwrap_or_else(|| {
                if product.is_empty() {
                    "罗技无线设备".to_string()
                } else {
                    product.clone()
                }
            });
            let slot = h
                .kind(idx)
                .or_else(|| product_guess(&name, is_receiver))
                .unwrap_or(Slot::Mouse);
            out.push(Found { index: idx, slot, name });
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lithium_curve() {
        assert_eq!(lithium_percent(4200), 100);
        assert_eq!(lithium_percent(3922), 70);
        assert_eq!(lithium_percent(3400), 0);
    }

    #[test]
    fn feature_cache_is_keyed_by_path_index_and_feature() {
        // 同一接收器路径下不同序号的同一特性号不能串用
        let path = vec![0xAB01u16, 0xCD02];
        feat_put(&path, 1, 0x1004, 0x20);
        feat_put(&path, 2, 0x1004, 0x21);
        assert_eq!(feat_get(&path, 1, 0x1004), Some(0x20));
        assert_eq!(feat_get(&path, 2, 0x1004), Some(0x21));
        assert_eq!(feat_get(&path, 3, 0x1004), None);
        assert_eq!(feat_get(&path, 1, 0x1000), None);
        let other = vec![0xAB01u16, 0xCD03];
        assert_eq!(feat_get(&other, 1, 0x1004), None);
    }

    #[test]
    fn device_name_decodes_utf8_before_latin1() {
        assert_eq!(decode_device_name(b"MX Master 3S"), "MX Master 3S");
        // 中文 UTF-8 名称按 UTF-8 解码，不再逐字节变乱码
        let zh = "罗技键盘".as_bytes();
        assert_eq!(decode_device_name(zh), "罗技键盘");
        // 旧固件的 Latin-1 字节不是合法 UTF-8 时退回 Latin-1 映射
        assert_eq!(decode_device_name(&[0x41, 0xE9, 0x42]), "AéB");
        assert_eq!(decode_device_name(&[]), "");
    }
}
