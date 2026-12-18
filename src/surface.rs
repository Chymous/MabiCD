//! A 32-bit top-down DIB: used both to grab screen pixels and to feed overlays.
use std::{ffi::c_void, mem, ptr, slice};
use windows_sys::Win32::Graphics::Gdi::*;

pub struct Surface {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    pub w: i32,
    pub h: i32,
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Self {
        let (w, h) = (w.max(1), h.max(1));
        unsafe {
            let mut bi: BITMAPINFO = mem::zeroed();
            bi.bmiHeader.biSize = mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            let mut bits: *mut c_void = ptr::null_mut();
            let dc = CreateCompatibleDC(ptr::null_mut());
            let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
            assert!(!bmp.is_null() && !bits.is_null(), "CreateDIBSection {w}x{h} failed");
            let old = SelectObject(dc, bmp);
            Self { dc, bmp, old, bits: bits.cast(), w, h }
        }
    }

    pub fn bytes(&self) -> &[u8] {
        unsafe { slice::from_raw_parts(self.bits, (self.w * self.h * 4) as usize) }
    }
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        unsafe { slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize) }
    }

    /// Copies a part of another surface, starting at (x, y), which must lie inside it.
    pub fn copy_from(&mut self, src: &Surface, x: i32, y: i32) {
        let row = (self.w * 4) as usize;
        let (w, from) = (src.w, src.bytes());
        for (i, line) in self.bytes_mut().chunks_exact_mut(row).enumerate() {
            let at = (((y + i as i32) * w + x) * 4) as usize;
            line.copy_from_slice(&from[at..at + row]);
        }
    }

    /// Copies screen pixels starting at (x, y). False if Windows refused (e.g. UAC screen).
    pub fn grab(&mut self, x: i32, y: i32) -> bool {
        unsafe {
            let screen = GetDC(ptr::null_mut());
            let ok = BitBlt(self.dc, 0, 0, self.w, self.h, screen, x, y, SRCCOPY);
            ReleaseDC(ptr::null_mut(), screen);
            GdiFlush();
            ok != 0
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}
