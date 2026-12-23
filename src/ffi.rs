// 最小化 Win32 绑定：只声明本程序用到的 API，避免引入第三方依赖。
#![allow(non_snake_case, dead_code, clippy::upper_case_acronyms)]

use std::ffi::c_void;

pub type HWND = *mut c_void;
pub type HINSTANCE = *mut c_void;
pub type HICON = *mut c_void;
pub type HMENU = *mut c_void;
pub type HDC = *mut c_void;
pub type HBITMAP = *mut c_void;
pub type HGDIOBJ = *mut c_void;
pub type HFONT = *mut c_void;
pub type HANDLE = *mut c_void;
pub type HMODULE = *mut c_void;
pub type HBRUSH = *mut c_void;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GUID {
    pub d1: u32,
    pub d2: u16,
    pub d3: u16,
    pub d4: [u8; 8],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SIZE {
    pub cx: i32,
    pub cy: i32,
}

#[repr(C)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: u32,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: u32,
    pub pt: POINT,
    pub lPrivate: u32,
}

#[repr(C)]
pub struct BLENDFUNCTION {
    pub BlendOp: u8,
    pub BlendFlags: u8,
    pub SourceConstantAlpha: u8,
    pub AlphaFormat: u8,
}

pub const AC_SRC_OVER: u8 = 0;
pub const AC_SRC_ALPHA: u8 = 1;
pub const ULW_ALPHA: u32 = 2;

#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: u32,
    pub style: u32,
    pub lpfnWndProc: Option<unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT>,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: HINSTANCE,
    pub hIcon: HICON,
    pub hCursor: *mut c_void,
    pub hbrBackground: HBRUSH,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
    pub hIconSm: HICON,
}

#[repr(C)]
pub struct NOTIFYICONDATAW {
    pub cbSize: u32,
    pub hWnd: HWND,
    pub uID: u32,
    pub uFlags: u32,
    pub uCallbackMessage: u32,
    pub hIcon: HICON,
    pub szTip: [u16; 128],
    pub dwState: u32,
    pub dwStateMask: u32,
    pub szInfo: [u16; 256],
    pub uVersion: u32,
    pub szInfoTitle: [u16; 64],
    pub dwInfoFlags: u32,
    pub guidItem: GUID,
    pub hBalloonIcon: HICON,
}

#[repr(C)]
pub struct BITMAPINFOHEADER {
    pub biSize: u32,
    pub biWidth: i32,
    pub biHeight: i32,
    pub biPlanes: u16,
    pub biBitCount: u16,
    pub biCompression: u32,
    pub biSizeImage: u32,
    pub biXPelsPerMeter: i32,
    pub biYPelsPerMeter: i32,
    pub biClrUsed: u32,
    pub biClrImportant: u32,
}

#[repr(C)]
pub struct ICONINFO {
    pub fIcon: i32,
    pub xHotspot: u32,
    pub yHotspot: u32,
    pub hbmMask: HBITMAP,
    pub hbmColor: HBITMAP,
}

#[repr(C)]
pub struct PAINTSTRUCT {
    pub hdc: HDC,
    pub fErase: i32,
    pub rcPaint: [i32; 4],
    pub fRestore: i32,
    pub fIncUpdate: i32,
    pub rgbReserved: [u8; 32],
}

#[repr(C)]
pub struct OVERLAPPED {
    pub Internal: usize,
    pub InternalHigh: usize,
    pub Offset: u32,
    pub OffsetHigh: u32,
    pub hEvent: HANDLE,
}

// ---- SetupAPI / HID ----
#[repr(C)]
pub struct SP_DEVICE_INTERFACE_DATA {
    pub cbSize: u32,
    pub InterfaceClassGuid: GUID,
    pub Flags: u32,
    pub Reserved: usize,
}

#[repr(C)]
pub struct HIDD_ATTRIBUTES {
    pub Size: u32,
    pub VendorID: u16,
    pub ProductID: u16,
    pub VersionNumber: u16,
}

// 设备节点（SetupDiEnumDeviceInfo 用），区别于接口数据
#[repr(C)]
pub struct SP_DEVINFO_DATA {
    pub cbSize: u32,
    pub ClassGuid: GUID,
    pub DevInst: u32,
    pub Reserved: usize,
}

// 设备属性键，如 DEVPKEY_Bluetooth_Battery
#[repr(C)]
pub struct DEVPROPKEY {
    pub fmtid: GUID,
    pub pid: u32,
}

pub const DEVPROP_TYPE_STRING: u32 = 0x0000_0012;
pub const DEVPROP_TYPE_BYTE: u32 = 0x0000_0003;
pub const DEVPROP_TYPE_UINT16: u32 = 0x0000_0005;

// 本地时间（诊断日志的生成时间和文件名）
#[repr(C)]
pub struct SYSTEMTIME {
    pub wYear: u16,
    pub wMonth: u16,
    pub wDayOfWeek: u16,
    pub wDay: u16,
    pub wHour: u16,
    pub wMinute: u16,
    pub wSecond: u16,
    pub wMilliseconds: u16,
}

// RtlGetVersion 用。GetVersionExW 没有清单时会谎报 6.2，诊断日志要真实的系统版本号
#[repr(C)]
pub struct RTL_OSVERSIONINFOW {
    pub dwOSVersionInfoSize: u32,
    pub dwMajorVersion: u32,
    pub dwMinorVersion: u32,
    pub dwBuildNumber: u32,
    pub dwPlatformId: u32,
    pub szCSDVersion: [u16; 128],
}

#[repr(C)]
pub struct HIDP_CAPS {
    pub Usage: u16,
    pub UsagePage: u16,
    pub InputReportByteLength: u16,
    pub OutputReportByteLength: u16,
    pub FeatureReportByteLength: u16,
    pub Reserved: [u16; 17],
    pub NumberLinkCollectionNodes: u16,
    pub NumberInputButtonCaps: u16,
    pub NumberInputValueCaps: u16,
    pub NumberInputDataIndices: u16,
    pub NumberOutputButtonCaps: u16,
    pub NumberOutputValueCaps: u16,
    pub NumberOutputDataIndices: u16,
    pub NumberFeatureButtonCaps: u16,
    pub NumberFeatureValueCaps: u16,
    pub NumberFeatureDataIndices: u16,
}

pub const DIGCF_PRESENT: u32 = 0x0000_0002;
pub const DIGCF_DEVICEINTERFACE: u32 = 0x0000_0010;
pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const FILE_SHARE_READ: u32 = 1;
pub const FILE_SHARE_WRITE: u32 = 2;
pub const OPEN_EXISTING: u32 = 3;
pub const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
pub const INVALID_HANDLE_VALUE: HANDLE = -1isize as HANDLE;
pub const ERROR_IO_PENDING: i32 = 997;
pub const WAIT_OBJECT_0: u32 = 0;
pub const ERROR_ACCESS_DENIED: u32 = 5;
pub const ERROR_ALREADY_EXISTS: u32 = 183;
pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
pub const SYNCHRONIZE: u32 = 0x0010_0000;
pub const STD_ERROR_HANDLE: u32 = -12i32 as u32;
pub const FILE_TYPE_UNKNOWN: u32 = 0;

// ---- 消息常量 ----
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_COMMAND: u32 = 0x0111;
pub const WM_CONTEXTMENU: u32 = 0x007B;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_DEVICECHANGE: u32 = 0x0219;
/// WM_DEVICECHANGE 的 wParam：设备节点树变化（插拔外设）
pub const DBT_DEVNODES_CHANGED: u32 = 0x0007;
pub const WM_DISPLAYCHANGE: u32 = 0x007E;
pub const WM_SETTINGCHANGE: u32 = 0x001A;
pub const WM_NULL: u32 = 0x0000;
pub const WM_APP: u32 = 0x8000;

pub const NIN_SELECT: u32 = 0x0400;
pub const NIN_POPUPOPEN: u32 = 0x0400 + 6;
pub const NIN_POPUPCLOSE: u32 = 0x0400 + 7;

pub const NIM_ADD: u32 = 0;
pub const NIM_MODIFY: u32 = 1;
pub const NIM_DELETE: u32 = 2;
pub const NIM_SETVERSION: u32 = 4;
pub const NOTIFYICON_VERSION_4: u32 = 4;
pub const NIF_MESSAGE: u32 = 1;
pub const NIF_ICON: u32 = 2;
pub const NIF_TIP: u32 = 4;
pub const NIF_INFO: u32 = 0x10;
pub const NIF_SHOWTIP: u32 = 0x80;
pub const NIIF_INFO: u32 = 0x1;
pub const NIIF_WARNING: u32 = 0x2;
pub const NIIF_ERROR: u32 = 0x3;
pub const MB_OK: u32 = 0x0000_0000;
pub const MB_ICONINFORMATION: u32 = 0x0000_0040;
pub const MB_TOPMOST: u32 = 0x0004_0000;

pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
pub const WS_EX_TOPMOST: u32 = 0x0000_0008;
pub const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
pub const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
pub const WS_EX_LAYERED: u32 = 0x0008_0000;

pub const HWND_TOPMOST: HWND = -1isize as HWND;
pub const SW_SHOWNORMAL: i32 = 1;
pub const SW_SHOWNOACTIVATE: i32 = 4;
pub const SW_HIDE: i32 = 0;
pub const SWP_NOACTIVATE: u32 = 0x0010;
pub const SWP_SHOWWINDOW: u32 = 0x0040;

pub const MF_STRING: u32 = 0;
pub const MF_GRAYED: u32 = 1;
pub const MF_CHECKED: u32 = 8;
pub const MF_POPUP: u32 = 0x10;
pub const MF_SEPARATOR: u32 = 0x800;
pub const TPM_RIGHTBUTTON: u32 = 2;
pub const TPM_RETURNCMD: u32 = 0x0100;

pub const SM_CXSMICON: i32 = 49;
pub const SM_CYSMICON: i32 = 50;
pub const SM_XVIRTUALSCREEN: i32 = 76;
pub const SM_YVIRTUALSCREEN: i32 = 77;
pub const SM_CXVIRTUALSCREEN: i32 = 78;
pub const SM_CYVIRTUALSCREEN: i32 = 79;
pub const SPI_GETWORKAREA: u32 = 0x0030;

pub const DIB_RGB_COLORS: u32 = 0;
pub const BI_RGB: u32 = 0;
pub const TRANSPARENT: i32 = 1;
pub const OPAQUE: i32 = 2;
pub const ANTIALIASED_QUALITY: u32 = 4;
pub const DEFAULT_CHARSET: u32 = 1;
pub const FW_NORMAL: i32 = 400;
pub const FW_SEMIBOLD: i32 = 600;

pub const HKEY_CURRENT_USER: usize = 0x8000_0001;
pub const KEY_SET_VALUE: u32 = 0x0002;
pub const KEY_QUERY_VALUE: u32 = 0x0001;
pub const REG_SZ: u32 = 1;
pub const REG_BINARY: u32 = 3;
pub const REG_OPTION_NON_VOLATILE: u32 = 0;
pub const ERROR_SUCCESS: i32 = 0;

pub const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;

#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleHandleW(name: *const u16) -> HMODULE;
    pub fn CreateMutexW(attr: *mut c_void, owner: i32, name: *const u16) -> HANDLE;
    pub fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> HANDLE;
    pub fn GetStdHandle(n: u32) -> HANDLE;
    pub fn GetFileType(h: HANDLE) -> u32;
    pub fn GetLastError() -> u32;
    pub fn SetLastError(e: u32);
    pub fn CloseHandle(h: HANDLE) -> i32;
    pub fn Sleep(ms: u32);
    pub fn GetTickCount64() -> u64;
    pub fn GetLocalTime(st: *mut SYSTEMTIME);
    pub fn GetModuleFileNameW(m: HMODULE, buf: *mut u16, n: u32) -> u32;
    pub fn CreateEventW(attr: *mut c_void, manual: i32, init: i32, name: *const u16) -> HANDLE;
    pub fn WaitForSingleObject(h: HANDLE, ms: u32) -> u32;
    pub fn ReadFile(h: HANDLE, buf: *mut u8, n: u32, read: *mut u32, ov: *mut OVERLAPPED) -> i32;
    pub fn WriteFile(h: HANDLE, buf: *const u8, n: u32, written: *mut u32, ov: *mut OVERLAPPED) -> i32;
    pub fn GetOverlappedResult(h: HANDLE, ov: *mut OVERLAPPED, transferred: *mut u32, wait: i32) -> i32;
    pub fn CancelIoEx(h: HANDLE, ov: *mut OVERLAPPED) -> i32;
    pub fn ResetEvent(h: HANDLE) -> i32;
}

#[link(name = "user32")]
extern "system" {
    pub fn RegisterClassExW(c: *const WNDCLASSEXW) -> u16;
    pub fn CreateWindowExW(
        ex: u32, class: *const u16, title: *const u16, style: u32,
        x: i32, y: i32, w: i32, h: i32, parent: HWND, menu: HMENU, inst: HINSTANCE, param: *mut c_void,
    ) -> HWND;
    pub fn DefWindowProcW(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT;
    pub fn GetMessageW(msg: *mut MSG, h: HWND, min: u32, max: u32) -> i32;
    pub fn TranslateMessage(msg: *const MSG) -> i32;
    pub fn DispatchMessageW(msg: *const MSG) -> LRESULT;
    pub fn PostQuitMessage(code: i32);
    pub fn PostMessageW(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> i32;
    pub fn DestroyWindow(h: HWND) -> i32;
    pub fn ShowWindow(h: HWND, cmd: i32) -> i32;
    pub fn SetWindowPos(h: HWND, after: HWND, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    pub fn SetTimer(h: HWND, id: usize, ms: u32, cb: *mut c_void) -> usize;
    pub fn KillTimer(h: HWND, id: usize) -> i32;
    pub fn CreatePopupMenu() -> HMENU;
    pub fn AppendMenuW(m: HMENU, flags: u32, id: usize, text: *const u16) -> i32;
    pub fn TrackPopupMenu(m: HMENU, flags: u32, x: i32, y: i32, res: i32, h: HWND, rect: *mut c_void) -> i32;
    pub fn DestroyMenu(m: HMENU) -> i32;
    pub fn SetForegroundWindow(h: HWND) -> i32;
    pub fn GetCursorPos(p: *mut POINT) -> i32;
    pub fn GetSystemMetrics(i: i32) -> i32;
    pub fn SystemParametersInfoW(action: u32, p: u32, v: *mut c_void, winini: u32) -> i32;
    pub fn GetDC(h: HWND) -> HDC;
    pub fn ReleaseDC(h: HWND, dc: HDC) -> i32;
    pub fn FillRect(dc: HDC, rc: *const [i32; 4], br: HBRUSH) -> i32;
    pub fn BeginPaint(h: HWND, ps: *mut PAINTSTRUCT) -> HDC;
    pub fn EndPaint(h: HWND, ps: *const PAINTSTRUCT) -> i32;
    pub fn UpdateLayeredWindow(
        h: HWND, dst: HDC, dstPt: *mut POINT, size: *mut SIZE, src: HDC, srcPt: *mut POINT,
        color: u32, blend: *const BLENDFUNCTION, flags: u32,
    ) -> i32;
    pub fn CreateIconIndirect(ii: *const ICONINFO) -> HICON;
    pub fn DestroyIcon(i: HICON) -> i32;
    pub fn InvalidateRect(h: HWND, rc: *const c_void, erase: i32) -> i32;
    pub fn GetDpiForSystem() -> u32;
    pub fn RegisterWindowMessageW(name: *const u16) -> u32;
    pub fn MessageBoxW(h: HWND, text: *const u16, caption: *const u16, flags: u32) -> i32;
}

#[repr(C)]
pub struct XFORM {
    pub eM11: f32,
    pub eM12: f32,
    pub eM21: f32,
    pub eM22: f32,
    pub eDx: f32,
    pub eDy: f32,
}

#[repr(C)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
pub struct NOTIFYICONIDENTIFIER {
    pub cbSize: u32,
    pub hWnd: HWND,
    pub uID: u32,
    pub guidItem: GUID,
}

#[link(name = "shell32")]
extern "system" {
    pub fn Shell_NotifyIconW(msg: u32, data: *mut NOTIFYICONDATAW) -> i32;
    pub fn Shell_NotifyIconGetRect(id: *const NOTIFYICONIDENTIFIER, rect: *mut RECT) -> i32;
    pub fn ShellExecuteW(h: HWND, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> HINSTANCE;
}

#[link(name = "gdi32")]
extern "system" {
    pub fn CreateSolidBrush(c: u32) -> HBRUSH;
    pub fn CreatePen(style: u32, w: i32, c: u32) -> HGDIOBJ;
    pub fn CreateFontW(
        h: i32, w: i32, esc: i32, orient: i32, weight: i32, italic: u32, underline: u32,
        strike: u32, charset: u32, outprec: u32, clipprec: u32, quality: u32, pitch: u32, face: *const u16,
    ) -> HFONT;
    pub fn SelectObject(dc: HDC, o: HGDIOBJ) -> HGDIOBJ;
    pub fn DeleteObject(o: HGDIOBJ) -> i32;
    pub fn CreateCompatibleDC(dc: HDC) -> HDC;
    pub fn DeleteDC(dc: HDC) -> i32;
    pub fn CreateDIBSection(dc: HDC, bi: *const BITMAPINFOHEADER, usage: u32, bits: *mut *mut u8, sec: HANDLE, off: u32) -> HBITMAP;
    pub fn SetTextColor(dc: HDC, c: u32) -> u32;
    pub fn SetBkColor(dc: HDC, c: u32) -> u32;
    pub fn SetBkMode(dc: HDC, m: i32) -> i32;
    pub fn TextOutW(dc: HDC, x: i32, y: i32, s: *const u16, n: i32) -> i32;
    pub fn GetTextExtentPoint32W(dc: HDC, s: *const u16, n: i32, sz: *mut SIZE) -> i32;
    pub fn GetTextFaceW(dc: HDC, n: i32, out: *mut u16) -> i32;
    pub fn SetGraphicsMode(dc: HDC, mode: i32) -> i32;
    pub fn SetWorldTransform(dc: HDC, xf: *const XFORM) -> i32;
    pub fn GdiFlush() -> i32;
    pub fn BitBlt(dst: HDC, x: i32, y: i32, w: i32, h: i32, src: HDC, sx: i32, sy: i32, rop: u32) -> i32;
    pub fn PatBlt(dc: HDC, x: i32, y: i32, w: i32, h: i32, rop: u32) -> i32;
}

#[link(name = "setupapi")]
extern "system" {
    pub fn SetupDiGetClassDevsW(g: *const GUID, enumerator: *const u16, parent: HWND, flags: u32) -> HANDLE;
    pub fn SetupDiEnumDeviceInterfaces(set: HANDLE, info: *mut c_void, g: *const GUID, idx: u32, data: *mut SP_DEVICE_INTERFACE_DATA) -> i32;
    pub fn SetupDiGetDeviceInterfaceDetailW(
        set: HANDLE, data: *mut SP_DEVICE_INTERFACE_DATA, detail: *mut c_void, size: u32, needed: *mut u32, info: *mut c_void,
    ) -> i32;
    pub fn SetupDiDestroyDeviceInfoList(set: HANDLE) -> i32;
    pub fn SetupDiEnumDeviceInfo(set: HANDLE, idx: u32, data: *mut SP_DEVINFO_DATA) -> i32;
    pub fn SetupDiGetDevicePropertyW(
        set: HANDLE,
        dev: *mut SP_DEVINFO_DATA,
        key: *const DEVPROPKEY,
        ty: *mut u32,
        buf: *mut u8,
        size: u32,
        needed: *mut u32,
        flags: u32,
    ) -> i32;
}

#[link(name = "hid")]
extern "system" {
    pub fn HidD_GetHidGuid(g: *mut GUID);
    pub fn HidD_GetAttributes(h: HANDLE, a: *mut HIDD_ATTRIBUTES) -> i32;
    pub fn HidD_GetPreparsedData(h: HANDLE, pp: *mut *mut c_void) -> i32;
    pub fn HidD_FreePreparsedData(pp: *mut c_void) -> i32;
    pub fn HidP_GetCaps(pp: *mut c_void, caps: *mut HIDP_CAPS) -> i32;
    pub fn HidD_GetFeature(h: HANDLE, buf: *mut c_void, len: u32) -> i32;
    pub fn HidD_SetFeature(h: HANDLE, buf: *const c_void, len: u32) -> i32;
    pub fn HidD_GetProductString(h: HANDLE, buf: *mut c_void, len: u32) -> i32;
    pub fn HidD_GetManufacturerString(h: HANDLE, buf: *mut c_void, len: u32) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    pub fn RegOpenKeyExW(root: usize, sub: *const u16, opt: u32, sam: u32, out: *mut usize) -> i32;
    pub fn RegSetValueExW(key: usize, name: *const u16, res: u32, ty: u32, data: *const u8, len: u32) -> i32;
    pub fn RegDeleteValueW(key: usize, name: *const u16) -> i32;
    pub fn RegQueryValueExW(key: usize, name: *const u16, res: *mut u32, ty: *mut u32, data: *mut u8, len: *mut u32) -> i32;
    pub fn RegCloseKey(key: usize) -> i32;
}

#[link(name = "dwmapi")]
extern "system" {
    pub fn DwmSetWindowAttribute(h: HWND, attr: u32, value: *const c_void, size: u32) -> i32;
    pub fn DwmFlush() -> i32;
}

#[link(name = "ntdll")]
extern "system" {
    pub fn RtlGetVersion(info: *mut RTL_OSVERSIONINFOW) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    pub fn CreateFileW(
        name: *const u16, access: u32, share: u32, sec: *mut c_void, disp: u32, flags: u32, tmpl: HANDLE,
    ) -> HANDLE;
}

// ---- 工具函数 ----
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
