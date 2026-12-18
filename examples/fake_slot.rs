//! A pretend game for testing: a bar of four skills on cooldown for 4, 8, 6 and 12 seconds
//! with 3 seconds in between, drawn like Mabinogi does (real icons and digits).
//!     cargo run --example fake_slot -- <x> <y> <seconds> [inventory_from inventory_to change_at]
//! The optional times (seconds) lay an "inventory" over the bar, and change the resolution:
//! the window gets 1.5 times bigger and the bar sits somewhere else in it.
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{cell::Cell, mem, ptr, time::Instant};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

const ICONS: &[u8] = include_bytes!("../tests/data/skill_bars.rgb"); // 1190 wide, RGB
const DIGITS: &str = include_str!("../assets/digit_pixels.json");
const SLOTS: [(i32, i32, f32); 4] = [(10, 190, 4.0), (54, 234, 8.0), (98, 278, 6.0), (154, 90, 12.0)]; // x, icon, seconds

#[derive(serde::Deserialize)]
struct Digit {
    w: i32,
    px: String,
}

thread_local! {
    static START: Cell<Option<Instant>> = const { Cell::new(None) };
    static TIMES: Cell<(f32, f32, f32)> = const { Cell::new((-1.0, -1.0, f32::MAX)) };
}

struct Canvas {
    px: Vec<u8>,
    w: i32,
    h: i32,
}

impl Canvas {
    fn set(&mut self, x: i32, y: i32, rgb: [u8; 3]) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            let i = ((y * self.w + x) * 4) as usize;
            self.px[i..i + 3].copy_from_slice(&[rgb[2], rgb[1], rgb[0]]);
        }
    }
    fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: [u8; 3]) {
        (y..y + h).for_each(|y| (x..x + w).for_each(|x| self.set(x, y, rgb)));
    }
}

fn paint(c: &mut Canvas, digits: &[(i32, Vec<u8>)], changed: bool) {
    let now = START.get().unwrap().elapsed().as_secs_f32();
    let (bx, by) = if changed { (70, 60) } else { (0, 10) };
    for y in 0..c.h {
        for x in 0..c.w {
            let v = (90 + (x * 7 + y * 13) % 40) as u8;
            c.set(x, y, [v, v - 10, v - 30]);
        }
    }
    for (sx, icon, cooldown) in SLOTS {
        let t = now % (3.0 + cooldown);
        let left = 3.0 + cooldown - t;
        let cooling = t >= 3.0;
        // Dark from the top; the bright part grows from the bottom as time passes.
        let dark_until = if cooling { (40.0 * left / cooldown) as i32 } else { 0 };
        c.fill(bx + sx - 2, by - 2, 44, 44, [0; 3]);
        for y in 0..40 {
            for x in 0..40 {
                let i = (((y + 12) * 1190 + icon + x) * 3) as usize;
                let dim = |v: u8| if y < dark_until { v / 3 } else { v };
                c.set(bx + sx + x, by + y, [dim(ICONS[i]), dim(ICONS[i + 1]), dim(ICONS[i + 2])]);
            }
        }
        if cooling {
            let text = format!("{:.0}", left.ceil());
            let shown: Vec<&(i32, Vec<u8>)> = text.bytes().map(|b| &digits[(b - b'0') as usize]).collect();
            let width = shown.iter().map(|d| d.0 - 2 + 3).sum::<i32>() - 3;
            for strokes in [false, true] {
                let mut x0 = bx + sx + (40 - width) / 2 - 1;
                for (w, px) in &shown {
                    for y in 0..11 {
                        for x in 0..*w {
                            let v = px[(y * w + x) as usize];
                            let at = (x0 + x, by + 18 + y);
                            if strokes && v > 0 {
                                c.set(at.0, at.1, [v; 3]);
                            } else if !strokes && v > 0 {
                                c.fill(at.0 - 1, at.1 - 1, 3, 3, [0; 3]);
                            }
                        }
                    }
                    x0 += w - 2 + 3;
                }
            }
        }
    }
    let (from, to, _) = TIMES.get();
    if now >= from && now < to {
        c.fill(0, 0, c.w, 110, [40, 60, 90]);
        for i in 0..8 {
            c.fill(12 + i * 9, 80, 5, 12, [250, 250, 250]); // its title
        }
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_TIMER => {
            InvalidateRect(h, ptr::null(), 0);
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            let mut r: RECT = mem::zeroed();
            GetClientRect(h, &mut r);
            let digits: Vec<(i32, Vec<u8>)> = serde_json::from_str::<Vec<Digit>>(DIGITS)
                .unwrap()
                .into_iter()
                .map(|d| (d.w, STANDARD.decode(d.px).unwrap()))
                .collect();
            let mut c = Canvas { px: vec![0; (r.right * r.bottom * 4) as usize], w: r.right, h: r.bottom };
            paint(&mut c, &digits, r.right > 300);
            let mut bi: BITMAPINFO = mem::zeroed();
            bi.bmiHeader.biSize = mem::size_of::<BITMAPINFOHEADER>() as u32;
            (bi.bmiHeader.biWidth, bi.bmiHeader.biHeight) = (c.w, -c.h);
            (bi.bmiHeader.biPlanes, bi.bmiHeader.biBitCount) = (1, 32);
            let px = c.px.as_ptr().cast();
            SetDIBitsToDevice(dc, 0, 0, c.w as u32, c.h as u32, 0, 0, 0, c.h as u32, px, &bi, DIB_RGB_COLORS);
            EndPaint(h, &ps);
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

fn main() {
    let a: Vec<f32> = std::env::args().skip(1).filter_map(|s| s.parse().ok()).collect();
    let &[x, y, secs, ref rest @ ..] = &a[..] else { panic!("usage: fake_slot <x> <y> <seconds>") };
    if let [from, to, at] = rest {
        TIMES.set((*from, *to, *at));
    }
    START.set(Some(Instant::now()));
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class: Vec<u16> = "FakeSlot\0".encode_utf16().collect();
        let mut wc: WNDCLASSW = mem::zeroed();
        wc.lpfnWndProc = Some(proc);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let n = ptr::null_mut();
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let (x, y) = (x as i32, y as i32);
        let h = CreateWindowExW(ex, class.as_ptr(), class.as_ptr(), WS_POPUP, x, y, 300, 200, n, n, n, ptr::null());
        ShowWindow(h, SW_SHOWNOACTIVATE);
        SetTimer(h, 1, 30, None);
        let mut m: MSG = mem::zeroed();
        loop {
            let now = START.get().unwrap().elapsed().as_secs_f32();
            if now >= secs || GetMessageW(&mut m, n, 0, 0) <= 0 {
                break;
            }
            let (from, to, at) = TIMES.get();
            if now >= at {
                TIMES.set((from, to, f32::MAX));
                SetWindowPos(h, n, x, y, 450, 300, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            DispatchMessageW(&m);
        }
    }
}
