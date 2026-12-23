// 32 位 RGBA 画布：抗锯齿圆角矩形、文字蒙版合成、生成托盘图标、推送分层窗口。
use crate::ffi::*;
use std::ffi::c_void;
use std::ptr;

#[link(name = "gdi32")]
extern "system" {
    fn CreateBitmap(w: i32, h: i32, planes: u32, bits: u32, bits_ptr: *const c_void) -> HBITMAP;
}

pub struct Surface {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>, // 预乘 alpha 的 0xAARRGGBB
}

#[inline]
pub fn sdf_round_rect(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hw - r);
    let qy = (py - cy).abs() - (hh - r);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

#[inline]
pub fn cov(d: f32) -> f32 {
    (0.5 - d).clamp(0.0, 1.0)
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Surface {
        Surface { w, h, px: vec![0u32; (w * h) as usize] }
    }

    pub fn blend(&mut self, x: i32, y: i32, color: (u8, u8, u8), a: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a <= 0.001 {
            return;
        }
        let sa = a.min(1.0);
        let i = (y * self.w + x) as usize;
        let dst = self.px[i];
        let da = ((dst >> 24) & 0xFF) as f32 / 255.0;
        let out_a = sa + da * (1.0 - sa);
        if out_a <= 0.0 {
            return;
        }
        let dr = ((dst >> 16) & 0xFF) as f32;
        let dg = ((dst >> 8) & 0xFF) as f32;
        let db = (dst & 0xFF) as f32;
        let r = (color.0 as f32 * sa + dr * da * (1.0 - sa)) / out_a;
        let g = (color.1 as f32 * sa + dg * da * (1.0 - sa)) / out_a;
        let b = (color.2 as f32 * sa + db * da * (1.0 - sa)) / out_a;
        self.px[i] = ((out_a * 255.0).round() as u32) << 24
            | ((r.clamp(0.0, 255.0)).round() as u32) << 16
            | ((g.clamp(0.0, 255.0)).round() as u32) << 8
            | (b.clamp(0.0, 255.0)).round() as u32;
    }

    /// 圆角矩形填充；limit_x 用于把填充裁到 [x0, limit_x] 之间（电池电量条）。
    #[allow(clippy::too_many_arguments)]
    pub fn fill_round_rect(
        &mut self,
        x: f32, y: f32, w: f32, h: f32, r: f32,
        color: (u8, u8, u8), alpha: f32, limit_x: f32,
    ) {
        let cx = x + w / 2.0;
        let cy = y + h / 2.0;
        let hw = w / 2.0;
        let hh = h / 2.0;
        let r = r.min(hw).min(hh);
        let x0 = (x - 1.0).floor().max(0.0) as i32;
        let x1 = (x + w + 1.0).ceil().min(self.w as f32) as i32;
        let y0 = (y - 1.0).floor().max(0.0) as i32;
        let y1 = (y + h + 1.0).ceil().min(self.h as f32) as i32;
        for py in y0..y1 {
            for px in x0..x1 {
                let fx = px as f32 + 0.5;
                let fy = py as f32 + 0.5;
                if fx > limit_x {
                    continue;
                }
                let d = sdf_round_rect(fx, fy, cx, cy, hw, hh, r);
                let c = cov(d) * alpha;
                if c > 0.002 {
                    self.blend(px, py, color, c);
                }
            }
        }
    }

    /// 用 8 位透明度蒙版叠加纯色（用于文字）。蒙版自身尺寸为 mw x mh。
    pub fn blend_mask(&mut self, mask: &[u8], mw: i32, mh: i32, color: (u8, u8, u8), ox: i32, oy: i32) {
        for y in 0..self.h {
            for x in 0..self.w {
                let mx = x - ox;
                let my = y - oy;
                if mx < 0 || my < 0 || mx >= mw || my >= mh {
                    continue;
                }
                let i = (my * mw + mx) as usize;
                if i >= mask.len() {
                    continue;
                }
                let a = mask[i] as f32 / 255.0;
                if a > 0.002 {
                    self.blend(x, y, color, a);
                }
            }
        }
    }

    /// 生成 32 位 HICON（直通 alpha）。
    pub fn to_icon(&self) -> HICON {
        unsafe {
            let hdc_screen = GetDC(ptr::null_mut());
            if hdc_screen.is_null() {
                return ptr::null_mut();
            }
            let mut bi: BITMAPINFOHEADER = std::mem::zeroed();
            bi.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.biWidth = self.w;
            bi.biHeight = -self.h;
            bi.biPlanes = 1;
            bi.biBitCount = 32;
            bi.biCompression = BI_RGB;
            let mut bits: *mut u8 = ptr::null_mut();
            let color = CreateDIBSection(hdc_screen, &bi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
            if color.is_null() || bits.is_null() {
                ReleaseDC(ptr::null_mut(), hdc_screen);
                return ptr::null_mut();
            }
            let dst = std::slice::from_raw_parts_mut(bits as *mut u32, (self.w * self.h) as usize);
            dst.copy_from_slice(&self.px);
            let mask = CreateBitmap(self.w, self.h, 1, 1, ptr::null());
            let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
            let icon = CreateIconIndirect(&info);
            DeleteObject(mask as HGDIOBJ);
            DeleteObject(color as HGDIOBJ);
            ReleaseDC(ptr::null_mut(), hdc_screen);
            icon
        }
    }

    /// 推送到分层窗口（预乘 alpha）。
    pub fn present(&self, hwnd: HWND, x: i32, y: i32) {
        unsafe {
            let screen = GetDC(ptr::null_mut());
            if screen.is_null() {
                return;
            }
            let mem = CreateCompatibleDC(screen);
            if mem.is_null() {
                ReleaseDC(ptr::null_mut(), screen);
                return;
            }
            let mut bi: BITMAPINFOHEADER = std::mem::zeroed();
            bi.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.biWidth = self.w;
            bi.biHeight = -self.h;
            bi.biPlanes = 1;
            bi.biBitCount = 32;
            bi.biCompression = BI_RGB;
            let mut bits: *mut u8 = ptr::null_mut();
            let bmp = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
            if bmp.is_null() || bits.is_null() {
                DeleteDC(mem);
                ReleaseDC(ptr::null_mut(), screen);
                return;
            }
            let old = SelectObject(mem, bmp as HGDIOBJ);
            let out = std::slice::from_raw_parts_mut(bits as *mut u32, (self.w * self.h) as usize);
            for (i, p) in self.px.iter().enumerate() {
                let a = (p >> 24) & 0xFF;
                let r = ((p >> 16) & 0xFF) * a / 255;
                let g = ((p >> 8) & 0xFF) * a / 255;
                let b = (p & 0xFF) * a / 255;
                out[i] = (a << 24) | (r << 16) | (g << 8) | b;
            }
            let mut pt = POINT { x, y };
            let mut size = SIZE { cx: self.w, cy: self.h };
            let mut src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA };
            UpdateLayeredWindow(hwnd, screen, &mut pt, &mut size, mem, &mut src, 0, &blend, ULW_ALPHA);
            SelectObject(mem, old);
            DeleteObject(bmp as HGDIOBJ);
            DeleteDC(mem);
            ReleaseDC(ptr::null_mut(), screen);
        }
    }
}

/// 超采样渲染文字蒙版：在 ss 倍尺寸上绘制后做区域平均，消除 1x 栅格化的颗粒感。
pub fn text_mask_ss(w: i32, h: i32, ss: i32, mix: f32, draw: impl FnOnce(HDC)) -> Vec<u8> {
    let ss = ss.max(1);
    let (bw, bh) = (w * ss, h * ss);
    let mut big = vec![0u8; (bw * bh) as usize];
    unsafe {
        let screen = GetDC(ptr::null_mut());
        if !screen.is_null() {
            let mem = CreateCompatibleDC(screen);
            if !mem.is_null() {
                let mut bi: BITMAPINFOHEADER = std::mem::zeroed();
                bi.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                bi.biWidth = bw;
                bi.biHeight = -bh;
                bi.biPlanes = 1;
                bi.biBitCount = 32;
                bi.biCompression = BI_RGB;
                let mut bits: *mut u8 = ptr::null_mut();
                let bmp = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
                if !bmp.is_null() && !bits.is_null() {
                    let old = SelectObject(mem, bmp as HGDIOBJ);
                    PatBlt(mem, 0, 0, bw, bh, 0x0000_0042); // BLACKNESS
                    draw(mem);
                    GdiFlush();
                    let src = std::slice::from_raw_parts(bits as *const u32, (bw * bh) as usize);
                    for (i, p) in src.iter().enumerate() {
                        let r = (p >> 16) & 0xFF;
                        let g = (p >> 8) & 0xFF;
                        let b = p & 0xFF;
                        // ClearType 的亚像素覆盖：取通道最大值会偏粗，三通道平均会偏细，按 mix 折中
                        let mx = r.max(g).max(b) as f32;
                        let av = ((r + g + b) / 3) as f32;
                        big[i] = (mx * mix + av * (1.0 - mix)).round().clamp(0.0, 255.0) as u8;
                    }
                    SelectObject(mem, old);
                }
                if !bmp.is_null() {
                    DeleteObject(bmp as HGDIOBJ);
                }
                DeleteDC(mem);
            }
            ReleaseDC(ptr::null_mut(), screen);
        }
    }

    let mut mask = vec![0u8; (w * h) as usize];
    let n = (ss * ss) as u32;
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0u32;
            for dy in 0..ss {
                let row = (y * ss + dy) * bw + x * ss;
                for dx in 0..ss {
                    acc += big[(row + dx) as usize] as u32;
                }
            }
            mask[(y * w + x) as usize] = (acc / n) as u8;
        }
    }
    mask
}

/// 抓取屏幕一块区域，返回 0x00RRGGBB（alpha 置 255）。
pub fn grab(x: i32, y: i32, w: i32, h: i32) -> Vec<u32> {
    let mut out = vec![0xFF00_0000u32; (w * h) as usize];
    if w <= 0 || h <= 0 {
        return out;
    }
    unsafe {
        let screen = GetDC(ptr::null_mut());
        if screen.is_null() {
            return out;
        }
        let mem = CreateCompatibleDC(screen);
        if mem.is_null() {
            ReleaseDC(ptr::null_mut(), screen);
            return out;
        }
        let mut bi: BITMAPINFOHEADER = std::mem::zeroed();
        bi.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.biWidth = w;
        bi.biHeight = -h;
        bi.biPlanes = 1;
        bi.biBitCount = 32;
        bi.biCompression = BI_RGB;
        let mut bits: *mut u8 = ptr::null_mut();
        let bmp = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        if bmp.is_null() || bits.is_null() {
            if !bmp.is_null() {
                DeleteObject(bmp as HGDIOBJ);
            }
            DeleteDC(mem);
            ReleaseDC(ptr::null_mut(), screen);
            return out;
        }
        let old = SelectObject(mem, bmp as HGDIOBJ);
        // SRCCOPY | CAPTUREBLT
        let ok = BitBlt(mem, 0, 0, w, h, screen, x, y, 0x00CC_0020 | 0x4000_0000);
        if ok != 0 {
            let src = std::slice::from_raw_parts(bits as *const u32, (w * h) as usize);
            for (i, p) in src.iter().enumerate() {
                out[i] = 0xFF00_0000 | (p & 0x00FF_FFFF);
            }
        }
        SelectObject(mem, old);
        DeleteObject(bmp as HGDIOBJ);
        DeleteDC(mem);
        ReleaseDC(ptr::null_mut(), screen);
    }
    out
}
