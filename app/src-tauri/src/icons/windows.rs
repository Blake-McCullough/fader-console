//! Windows app icons: the exe's own icon at 64x64, drawn onto black like the Python app does
//! (`PrivateExtractIconsW`, then `DrawIconEx` into a 32-bit DIB).

use image::RgbaImage;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, DrawIconEx, PrivateExtractIconsW, DI_NORMAL, HICON,
};

use super::SIZE;

/// The exe's icon as 64x64 pixels on black, or None if it has none (nothing was drawn).
pub fn exe_icon(path: &str) -> Option<RgbaImage> {
    let size = SIZE as i32;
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

    let mut bgrx = vec![0u8; SIZE * SIZE * 4];
    unsafe {
        let screen = GetDC(None);
        let hdc = CreateCompatibleDC(Some(screen));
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
        if let Ok(bitmap) = CreateDIBSection(Some(hdc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(hdc, HGDIOBJ(bitmap.0));
            // DI_NORMAL, onto the black of a new DIB
            let drawn = DrawIconEx(hdc, 0, 0, hicon, size, size, 0, None, DI_NORMAL).is_ok();
            if drawn && !bits.is_null() {
                std::ptr::copy_nonoverlapping(bits as *const u8, bgrx.as_mut_ptr(), bgrx.len());
            }
            SelectObject(hdc, old);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
        }
        let _ = DeleteDC(hdc);
        ReleaseDC(None, screen);
        let _ = DestroyIcon(hicon);
    }

    let mut img = RgbaImage::new(SIZE as u32, SIZE as u32);
    let mut any = false;
    for (px, p) in img.pixels_mut().zip(bgrx.as_chunks::<4>().0) {
        *px = image::Rgba([p[2], p[1], p[0], 255]);
        any |= p[0] != 0 || p[1] != 0 || p[2] != 0;
    }
    any.then_some(img)
}
