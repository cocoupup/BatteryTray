// 蓝牙键鼠电量通道。
// 只读 Windows 已经缓存的设备属性 DEVPKEY_Bluetooth_Battery（Win10 1709+），
// 不需要配对、不需要 GATT 客户端，也不改动任何设备状态。
use crate::ffi::*;
use std::ptr;

// {E0CBF06C-CD8B-4647-BB8A-263B43F0F974} 蓝牙设备类（设备节点，不是接口类）
// 注意：属性读取必须用「设备类 GUID + DIGCF_PRESENT」，
// 接口类 GUID（如 BTHPORT 0850302A…）配 DIGCF_PRESENT 会枚举到 0 个节点。
const GUID_BT_CLASS: GUID = GUID {
    d1: 0xE0CB_F06C,
    d2: 0xCD8B,
    d3: 0x4647,
    d4: [0xBB, 0x8A, 0x26, 0x3B, 0x43, 0xF0, 0xF9, 0x74],
};

// DEVPKEY_Bluetooth_Battery {104EA319-6EE2-4701-BD47-8DDBF425BBE5}, 2
const DEVPKEY_BT_BATTERY: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID {
        d1: 0x104E_A319,
        d2: 0x6EE2,
        d3: 0x4701,
        d4: [0xBD, 0x47, 0x8D, 0xDB, 0xF4, 0x25, 0xBB, 0xE5],
    },
    pid: 2,
};

// DEVPKEY_Device_FriendlyName {A45C254E-DF1C-4EFD-8020-67D146A850E0}, 14
const DEVPKEY_DEV_NAME: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID {
        d1: 0xA45C_254E,
        d2: 0xDF1C,
        d3: 0x4EFD,
        d4: [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0],
    },
    pid: 14,
};

// DEVPKEY_Device_DeviceDesc 同 fmtid, 2（FriendlyName 缺失时的回退）
const DEVPKEY_DEV_DESC: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID {
        d1: 0xA45C_254E,
        d2: 0xDF1C,
        d3: 0x4EFD,
        d4: [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0],
    },
    pid: 2,
};

// DEVPKEY_Device_InstanceId {78C34FC8-104A-4ACA-9EA4-524D52996E57}, 256
const DEVPKEY_INSTANCE_ID: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID {
        d1: 0x78C3_4FC8,
        d2: 0x104A,
        d3: 0x4ACA,
        d4: [0x9E, 0xA4, 0x52, 0x4D, 0x52, 0x99, 0x6E, 0x57],
    },
    pid: 256,
};

// HIDClass {745A17A0-74D3-11D0-B6FE-00A0C90F57DA}，仅用于通道自检
const GUID_HIDCLASS: GUID = GUID {
    d1: 0x745A_17A0,
    d2: 0x74D3,
    d3: 0x11D0,
    d4: [0xB6, 0xFE, 0x00, 0xA0, 0xC9, 0x0F, 0x57, 0xDA],
};

#[derive(Clone)]
pub struct BtDev {
    pub name: String,
    pub level: u8,
}

unsafe fn prop_byte(set: HANDLE, di: *mut SP_DEVINFO_DATA, key: *const DEVPROPKEY) -> Option<u8> {
    let mut ty: u32 = 0;
    let mut buf = [0u8; 8];
    let mut need: u32 = 0;
    let ok = SetupDiGetDevicePropertyW(
        set,
        di,
        key,
        &mut ty,
        buf.as_mut_ptr(),
        buf.len() as u32,
        &mut need,
        0,
    );
    if ok == 0 {
        return None;
    }
    match ty {
        DEVPROP_TYPE_BYTE => Some(buf[0]),
        DEVPROP_TYPE_UINT16 => Some(u16::from_le_bytes([buf[0], buf[1]]).min(255) as u8),
        _ => None,
    }
}

unsafe fn prop_string(set: HANDLE, di: *mut SP_DEVINFO_DATA, key: *const DEVPROPKEY) -> Option<String> {
    let mut ty: u32 = 0;
    let mut buf = [0u16; 256];
    let mut need: u32 = 0;
    let ok = SetupDiGetDevicePropertyW(
        set,
        di,
        key,
        &mut ty,
        buf.as_mut_ptr() as *mut u8,
        (buf.len() * 2) as u32,
        &mut need,
        0,
    );
    if ok == 0 {
        return None;
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// 列出所有报了电量的蓝牙外设。
pub fn list() -> Vec<BtDev> {
    list_impl().0
}

/// 返回（有电量的设备, 枚举到的蓝牙设备节点总数）。
fn list_impl() -> (Vec<BtDev>, usize) {
    let mut out = Vec::new();
    let mut total = 0usize;
    unsafe {
        let set = SetupDiGetClassDevsW(&GUID_BT_CLASS, ptr::null(), ptr::null_mut(), DIGCF_PRESENT);
        if set == INVALID_HANDLE_VALUE {
            return (out, 0);
        }
        let mut idx = 0u32;
        loop {
            let mut di: SP_DEVINFO_DATA = std::mem::zeroed();
            di.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;
            if SetupDiEnumDeviceInfo(set, idx, &mut di) == 0 {
                break;
            }
            idx += 1;
            total += 1;
            if let Some(level) = prop_byte(set, &mut di, &DEVPKEY_BT_BATTERY) {
                if level <= 100 {
                    let name = prop_string(set, &mut di, &DEVPKEY_DEV_NAME)
                        .or_else(|| prop_string(set, &mut di, &DEVPKEY_DEV_DESC))
                        .unwrap_or_default();
                    out.push(BtDev { name, level });
                }
            }
            if idx > 256 {
                break;
            }
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    (out, total)
}

/// 诊断报告：所有蓝牙外设及其电量。
pub fn report() -> String {
    let (devs, total) = list_impl();
    let mut s = String::new();
    s.push_str("蓝牙外设电量（DEVPKEY_Bluetooth_Battery）\n");
    s.push_str("=====================================\n");
    s.push_str(&format!("枚举到蓝牙设备节点：{} 个，其中报电量的：{} 个\n", total, devs.len()));
    s.push_str(&selfcheck());
    s.push('\n');
    if devs.is_empty() {
        if total == 0 {
            s.push_str("没有蓝牙设备节点：本机蓝牙未开启，或尚未配对任何蓝牙外设。\n");
        } else {
            s.push_str("设备节点存在，但没有电量属性：\n");
            s.push_str("- 键鼠当前走 2.4G 接收器（Windows 不接管其电量）\n");
            s.push_str("- 或该系统版本蓝牙栈不填充 DEVPKEY_Bluetooth_Battery\n");
        }
    }
    for d in &devs {
        s.push_str(&format!("{:>3}%  {}\n", d.level, d.name));
    }
    s
}
/// 通道自检：用 HIDClass 走一遍「类 GUID → 设备节点 → 读属性」，
/// 证明 SetupAPI 链路本身是通的，从而把「0 个蓝牙设备」和「程序读不到」区分开。
pub fn selfcheck() -> String {
    let mut nodes = 0usize;
    let mut ok = 0usize;
    unsafe {
        let set = SetupDiGetClassDevsW(&GUID_HIDCLASS, ptr::null(), ptr::null_mut(), DIGCF_PRESENT);
        if set == INVALID_HANDLE_VALUE {
            return "通道自检：SetupDiGetClassDevs 失败
".to_string();
        }
        let mut idx = 0u32;
        loop {
            let mut di: SP_DEVINFO_DATA = std::mem::zeroed();
            di.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;
            if SetupDiEnumDeviceInfo(set, idx, &mut di) == 0 {
                break;
            }
            idx += 1;
            nodes += 1;
            if prop_string(set, &mut di, &DEVPKEY_INSTANCE_ID).is_some() {
                ok += 1;
            }
            if idx > 512 {
                break;
            }
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    format!(
        "通道自检（HIDClass 对照）：{} 个设备节点，属性读取成功 {} 个  → {}
",
        nodes,
        ok,
        if nodes > 0 && ok == nodes { "链路正常" } else { "链路异常，请反馈" }
    )
}
