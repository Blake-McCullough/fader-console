//! Windows app icons: the exe's own icon at 256x256 (`PrivateExtractIconsW` picks the closest
//! one it has; most apps have a 256 one), drawn with `DrawIconEx` into a 32-bit DIB twice,
//! onto black and onto white: the two give its see-through parts back ([`super::unblend`]),
//! however the icon keeps them. The console's 64x64 and the window's picture are made from it.

use image::RgbaImage;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, DrawIconEx, PrivateExtractIconsW, DI_NORMAL, HICON,
};

/// The size the icon is taken at.
const BIG: usize = 256;

/// The exe's icon (see-through where it is), or None if it has none.
pub fn exe_icon(path: &str) -> Option<RgbaImage> {
    let size = BIG as i32;
    let mut name = [0u16; 260];
    let wide: Vec<u16> = path.encode_utf16().collect();
    if wide.is_empty() || wide.len() >= name.len() {
        return None;
    }
    name[..wide.len()].copy_from_slice(&wide);

    let mut icons = [HICON::default()];
    let got = unsafe { PrivateExtractIconsW(&name, 0, size, size, Some(&mut icons), None, 0) };
    let hicon = icons[0];
    if got < 1 || got == u32::MAX || hicon.is_invalid() {
        return None;
    }
    let (on_black, on_white) = unsafe {
        let screen = GetDC(None);
        let hdc = CreateCompatibleDC(Some(screen));
        let black = draw(hdc, hicon, 0x00);
        let white = draw(hdc, hicon, 0xFF);
        let _ = DeleteDC(hdc);
        ReleaseDC(None, screen);
        let _ = DestroyIcon(hicon);
        (black, white)
    };
    super::unblend(&on_black?, &on_white?, BIG as u32)
}

/// The icon drawn onto a BIG x BIG background of grey `level`, as BGRX bytes (`hdc`: a memory
/// DC, `hicon`: a live icon).
fn draw(hdc: HDC, hicon: HICON, level: u8) -> Option<Vec<u8>> {
    let size = BIG as i32;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let len = BIG * BIG * 4;
    // SAFETY: the DIB's bits are BIG x BIG x 4 bytes (32-bit, top-down) until it's deleted
    unsafe {
        let bitmap = CreateDIBSection(Some(hdc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let mut out = None;
        if !bits.is_null() {
            std::ptr::write_bytes(bits as *mut u8, level, len);
            let old = SelectObject(hdc, HGDIOBJ(bitmap.0));
            if DrawIconEx(hdc, 0, 0, hicon, size, size, 0, None, DI_NORMAL).is_ok() {
                let _ = GdiFlush();
                out = Some(std::slice::from_raw_parts(bits as *const u8, len).to_vec());
            }
            SelectObject(hdc, old);
        }
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        out
    }
}
