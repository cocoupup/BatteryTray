// 一键诊断日志。右键菜单「设置 → 设备检测」和命令行 `--diag` 共用：
// 把扫描、读数、协议探针、feature 扫描、被动监听这几份报告合并进一个文件，用户不必再去敲命令行。
// 各节内容与依次运行 `--scan` `--bt` `--read` `--probe` `--feat` `--sniff` 相同，另加版本、系统信息和两份本地缓存。
// 被动监听那节会弹窗提示用户操作设备；命令行加 `--no-prompt` 可跳过弹窗。
// 只写设备产品名、VID:PID 和原始报文，不写文件路径和用户名，用户可以放心上传。
use crate::ffi::*;
use std::path::PathBuf;

/// 用户数据目录，与 last.txt、devices.txt 同在一处
pub(crate) fn app_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(base).join("BatteryTray")
}

/// 开发调试产物（trace.txt / probe_debug.txt）的落盘位置：统一收拢到用户数据目录，
/// 不再写到进程当前目录，避免用户跟着文档在不同目录里找文件、也避免敏感文件散落。
#[cfg(debug_assertions)]
pub(crate) fn debug_file(name: &str) -> PathBuf {
    let dir = app_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir.join(name)
}

/// 原子写：先写同目录临时文件再重命名覆盖，断电或崩溃不会留下半截的缓存文件。
pub(crate) fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn local_time() -> SYSTEMTIME {
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    st
}

/// 文件名里的时间戳：20261205-111400
fn stamp(st: &SYSTEMTIME) -> String {
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

fn clock_text(st: &SYSTEMTIME) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

/// Windows 11 的版本号仍是 10.0，只能按内部版本号区分
fn windows_name(build: u32) -> &'static str {
    if build >= 22000 {
        "11"
    } else {
        "10"
    }
}

fn os_version() -> String {
    let mut v: RTL_OSVERSIONINFOW = unsafe { std::mem::zeroed() };
    v.dwOSVersionInfoSize = std::mem::size_of::<RTL_OSVERSIONINFOW>() as u32;
    if unsafe { RtlGetVersion(&mut v) } < 0 {
        return "未知".to_string();
    }
    format!(
        "Windows {} ({}.{}.{})",
        windows_name(v.dwBuildNumber),
        v.dwMajorVersion,
        v.dwMinorVersion,
        v.dwBuildNumber
    )
}

/// 追加一节：标题加正文。正文末尾不是换行时补一个，节与节不会粘连。
fn section(out: &mut String, title: &str, body: &str) {
    out.push_str(&format!("\n【{title}】\n"));
    out.push_str(body);
    if !body.ends_with('\n') {
        out.push('\n');
    }
}

/// 与 `--rules` 相同的内容，但不打印配置文件路径（路径里有用户名）。
/// 被忽略/被拒的规则连同原因一起列出，规则写错时不用猜为什么没生效。
fn rules_text(devices: &[crate::hid::HidPath]) -> String {
    let mut s = String::new();
    s.push_str("声明式协议表（protocols.json）\n");
    for (place, p) in crate::rules::places() {
        s.push_str(&format!("{}  {}", place, rule_file_state(&p)));
    }
    let all = crate::rules::all();
    s.push_str(&format!("\n规则数：{}\n", all.len()));
    for r in all.iter() {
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
    if all.is_empty() {
        s.push_str("\n没有可用规则。\n");
    }
    let issues = crate::rules::issues_text(devices);
    if !issues.is_empty() {
        s.push_str("\n未生效的规则与原因：\n");
        s.push_str(&issues);
    }
    s
}

fn rule_file_state(p: &std::path::Path) -> String {
    let Ok(text) = std::fs::read_to_string(p) else {
        return "缺失\n".to_string();
    };
    match crate::rules::json::parse(&text) {
        Ok(_) => "解析成功\n".to_string(),
        Err(e) => format!("存在，但解析失败（{e}），里面的规则不会生效\n"),
    }
}

/// 本地缓存文件的原文；没有就直说
fn cached_text(name: &str) -> String {
    std::fs::read_to_string(app_dir().join(name)).unwrap_or_else(|_| "（文件不存在）\n".to_string())
}

/// 被动监听的时长：弹窗后用户还要反应一下，比单独跑 --sniff 的 6 秒留一点余量。
const SNIFF_SECONDS: u32 = 8;

/// 日志正文。各节共用同一份枚举结果，顺序与命令行一致：
/// 先扫描（会触发识别和记忆），再读数，最后探针。
fn log_text_at(now: &SYSTEMTIME, prompt: bool) -> String {
    let t0 = unsafe { GetTickCount64() };
    let devices = crate::hid::enumerate();

    let mut s = String::new();
    s.push_str("BatteryTray 诊断日志\n");
    s.push_str("====================\n\n");
    s.push_str(&format!("生成时间：{}\n", clock_text(now)));
    s.push_str(&format!("程序版本：v{}\n", crate::VERSION));
    s.push_str(&format!("系统版本：{}\n", os_version()));
    s.push_str(&format!("开机自启：{}\n", crate::autostart_status()));
    s.push_str(&format!("任务栏主题：{}", if crate::taskbar_is_light() { "浅色" } else { "深色" }));
    s.push_str("\n提交方法：右键托盘图标 → 设置 → 反馈，把本文件上传到收集表。\n");
    s.push_str("隐私：本文件只有设备产品名、VID:PID 和原始报文，不含文件路径和用户名，公开前可以先看一眼。\n");

    section(&mut s, "1. 设备扫描", &crate::profiles::scan_report(&devices));
    section(&mut s, "2. 蓝牙电量", &crate::bt::report());
    section(&mut s, "3. 当前读数", &crate::profiles::read_report(&devices));

    // 探针要对每个候选接口等到超时，是整份日志里最慢的一节，记一下耗时
    let t = unsafe { GetTickCount64() };
    let probe = crate::profiles::probe_report(&devices);
    let used = (unsafe { GetTickCount64() } - t) as f32 / 1000.0;
    section(&mut s, &format!("4. 原始报文探针（{used:.1} 秒）"), &probe);

    // feature 通道是「输入报表太短」时唯一问得到原始数据的地方，
    // 并进一键诊断，这类设备就不用再单独跑 --feat。
    let tf = unsafe { GetTickCount64() };
    let feat = crate::profiles::feat_report(&devices);
    let feat_used = (unsafe { GetTickCount64() } - tf) as f32 / 1000.0;
    section(&mut s, &format!("5. feature 报表（{feat_used:.1} 秒）"), &feat);

    // 被动监听要用户现场操作：弹窗说明该做什么，再开监听窗口。
    if prompt {
        crate::prompt_operate_devices(SNIFF_SECONDS);
    }
    let ts = unsafe { GetTickCount64() };
    let sniff = crate::profiles::sniff_report(&devices, SNIFF_SECONDS);
    let sniff_used = (unsafe { GetTickCount64() } - ts) as f32 / 1000.0;
    section(&mut s, &format!("6. 被动监听（{sniff_used:.1} 秒）"), &sniff);

    section(&mut s, "7. 自定义规则", &rules_text(&devices));
    section(&mut s, "8. 学习缓存 devices.txt", &cached_text("devices.txt"));
    section(&mut s, "9. 上次状态 last.txt", &cached_text("last.txt"));

    let secs = (unsafe { GetTickCount64() } - t0) as f32 / 1000.0;
    s.push_str(&format!("\n—— 日志生成完毕，耗时 {secs:.1} 秒 ——\n"));
    s
}

/// 生成日志正文（命令行 `--diag` 用）。`prompt` 为假时跳过被动监听前的操作提示。
pub fn log_text(prompt: bool) -> String {
    log_text_at(&local_time(), prompt)
}

/// 生成日志并写进用户数据目录，文件名带时间戳，返回路径。
pub fn generate() -> Result<PathBuf, String> {
    let now = local_time();
    let text = log_text_at(&now, true);
    let dir = app_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("diag-{}.txt", stamp(&now)));
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(path)
}

/// 诊断日志的文件名：diag- 后必须是数字和连字符（时间戳），
/// 这样用户随手建的 diag-note.txt 不会被误当成日志。
fn is_diag_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("diag-") else {
        return false;
    };
    let Some(stem) = rest.strip_suffix(".txt") else {
        return false;
    };
    !stem.is_empty() && stem.chars().all(|c| c.is_ascii_digit() || c == '-')
}

/// 最近一次生成的诊断日志。文件名带时间戳且按字典序递增，取最大者即最新。
pub(crate) fn latest_diag_in(dir: &std::path::Path) -> Option<PathBuf> {
    let mut best: Option<(String, PathBuf)> = None;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return None;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if is_diag_name(&name) && best.as_ref().is_none_or(|(n, _)| name > *n) {
            best = Some((name, e.path()));
        }
    }
    best.map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(y: u16, mo: u16, d: u16, h: u16, mi: u16, s: u16) -> SYSTEMTIME {
        SYSTEMTIME { wYear: y, wMonth: mo, wDayOfWeek: 0, wDay: d, wHour: h, wMinute: mi, wSecond: s, wMilliseconds: 0 }
    }

    #[test]
    fn atomic_write_replaces_existing_file() {
        let dir = std::env::temp_dir().join(format!("bt-atomic-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("state.txt");
        write_atomic(&path, b"first").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first");
        write_atomic(&path, b"second\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second\n");
        // 临时文件不残留
        assert!(!dir.join("state.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_stamp_uses_local_time() {
        assert_eq!(stamp(&st(2026, 12, 5, 9, 7, 4)), "20261205-090704");
    }

    #[test]
    fn windows_11_is_told_by_build_number() {
        assert_eq!(windows_name(19045), "10");
        assert_eq!(windows_name(22000), "11");
        assert_eq!(windows_name(26300), "11");
    }

    #[test]
    fn section_keeps_reports_apart() {
        let mut s = String::from("head");
        section(&mut s, "1. 设备扫描", "a\n");
        section(&mut s, "2. 当前读数", "b");
        assert_eq!(s, "head\n【1. 设备扫描】\na\n\n【2. 当前读数】\nb\n");
    }

    #[test]
    fn diag_name_requires_timestamp() {
        assert!(is_diag_name("diag-20261205-111400.txt"));
        assert!(!is_diag_name("diag-old.txt")); // 字典序比时间戳大，必须排除
        assert!(!is_diag_name("diag-.txt"));
        assert!(!is_diag_name("diag.txt"));
        assert!(!is_diag_name("other.txt"));
    }

    #[test]
    fn latest_diag_picks_newest_timestamp() {
        let dir = std::env::temp_dir().join(format!("bt-diag-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        for name in ["diag-20261205-090000.txt", "diag-20261205-111400.txt", "diag-old.txt", "other.txt"] {
            let _ = std::fs::write(dir.join(name), "x");
        }
        let got = latest_diag_in(&dir).unwrap();
        assert!(got.ends_with("diag-20261205-111400.txt"));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(latest_diag_in(&dir).is_none());
    }
}
