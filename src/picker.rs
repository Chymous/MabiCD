//! Pick a screen area on a frozen, dimmed screenshot.
//! The slot under the cursor is outlined: click takes it. Drag = free size,
//! Esc / right-click = cancel.
use crate::{
    model::Rect,
    slots::{self, Image},
    surface::Surface,
    win::wide,
};
use std::{cell::RefCell, mem, ptr};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE},
        WindowsAndMessaging::*,
    },
};

struct Pick {
    shot: Surface,
    dim: Surface,
    back: Surface,
    fixed: i32,
    cur: (i32, i32),
    /// Slot found under the cursor.
    slot: Option<Rect>,
    start: Option<(i32, i32)>,
    done: Option<Option<Rect>>,
}

impl Pick {
    /// Current selection in screenshot coordinates.
    fn rect(&self) -> Rect {
        selection(self.start, self.cur, self.slot, self.fixed, (self.shot.w, self.shot.h))
    }

    fn move_to(&mut self, p: (i32, i32)) {
        self.cur = p;
        let inside = |r: Rect| p.0 >= r.x && p.1 >= r.y && p.0 < r.x + r.w && p.1 < r.y + r.h;
        if self.start.is_none() && !self.slot.is_some_and(inside) {
            let img = Image { px: self.shot.bytes(), w: self.shot.w, h: self.shot.h };
            self.slot = slots::snap(img, p.0, p.1);
        }
    }
}

fn selection(start: Option<(i32, i32)>, cur: (i32, i32), slot: Option<Rect>, fixed: i32, max: (i32, i32)) -> Rect {
    if let Some(s) = start {
        let (w, h) = ((cur.0 - s.0).abs(), (cur.1 - s.1).abs());
        if w >= 6 && h >= 6 {
            return Rect { x: s.0.min(cur.0), y: s.1.min(cur.1), w: w.min(1024), h: h.min(1024) };
        }
    }
    if let Some(r) = slot {
        return r;
    }
    Rect {
        x: (cur.0 - fixed / 2).clamp(0, (max.0 - fixed).max(0)),
        y: (cur.1 - fixed / 2).clamp(0, (max.1 - fixed).max(0)),
        w: fixed,
        h: fixed,
    }
}

thread_local!(static PICK: RefCell<Option<Pick>> = const { RefCell::new(None) });

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pos = (lp as i16 as i32, (lp >> 16) as i16 as i32);
    let with = |f: &mut dyn FnMut(&mut Pick)| {
        PICK.with_borrow_mut(|p| {
            if let Some(p) = p {
                f(p)
            }
        });
        InvalidateRect(hwnd, ptr::null(), 0);
        0
    };
    match msg {
        WM_MOUSEMOVE => with(&mut |p| p.move_to(pos)),
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            with(&mut |p| {
                p.move_to(pos);
                p.start = Some(pos);
            })
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            with(&mut |p| {
                p.cur = pos;
                if p.start.is_some() {
                    p.done = Some(Some(p.rect()));
                }
            })
        }
        WM_RBUTTONUP => with(&mut |p| p.done = Some(None)),
        // The wheel sizes the box offered where no slot is found.
        WM_MOUSEWHEEL => with(&mut |p| {
            let up = (wp >> 16) as i16 > 0;
            p.fixed = (p.fixed + if up { 1 } else { -1 }).clamp(16, 160);
        }),
        WM_KEYDOWN if wp == VK_ESCAPE as usize => with(&mut |p| p.done = Some(None)),
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            PICK.with_borrow(|p| {
                if let Some(p) = p {
                    paint(p, dc);
                }
            });
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn paint(p: &Pick, dc: HDC) {
    let (b, r) = (p.back.dc, p.rect());
    BitBlt(b, 0, 0, p.back.w, p.back.h, p.dim.dc, 0, 0, SRCCOPY);
    BitBlt(b, r.x, r.y, r.w, r.h, p.shot.dc, r.x, r.y, SRCCOPY);
    let frame = RECT { left: r.x - 1, top: r.y - 1, right: r.x + r.w + 1, bottom: r.y + r.h + 1 };
    let brush = CreateSolidBrush(0x0000D7FF);
    FrameRect(b, &frame, brush);
    DeleteObject(brush);
    let what = if p.slot.is_some() { "slot found, click to take it" } else { "no slot found: click to take this box, scroll to size it" };
    let t = wide(&format!(" {}x{}  {what}   (drag: own size, Esc: cancel) ", r.w, r.h));
    SetBkColor(b, 0);
    SetTextColor(b, 0x00FFFFFF);
    let ty = if r.y > 24 { r.y - 22 } else { r.y + r.h + 6 };
    TextOutW(b, r.x, ty, t.as_ptr(), t.len() as i32 - 1);
    BitBlt(dc, 0, 0, p.back.w, p.back.h, b, 0, 0, SRCCOPY);
}

pub struct Picked {
    /// The chosen area in screen coordinates.
    pub rect: Rect,
    /// The frozen screenshot and its top left corner on the screen.
    pub shot: Surface,
    pub at: (i32, i32),
}

impl Picked {
    /// The area's pixels, BGRA.
    pub fn pixels(&self) -> Vec<u8> {
        let mut s = Surface::new(self.rect.w, self.rect.h);
        s.copy_from(&self.shot, self.rect.x - self.at.0, self.rect.y - self.at.1);
        s.bytes().to_vec()
    }
}

/// Blocks until the user picks or cancels.
pub fn pick(fixed: i32) -> Option<Picked> {
    unsafe {
        let m = |i| GetSystemMetrics(i);
        let (vx, vy) = (m(SM_XVIRTUALSCREEN), m(SM_YVIRTUALSCREEN));
        let (vw, vh) = (m(SM_CXVIRTUALSCREEN), m(SM_CYVIRTUALSCREEN));
        let mut shot = Surface::new(vw, vh);
        if !shot.grab(vx, vy) {
            return None;
        }
        let mut dim = Surface::new(vw, vh);
        for (d, s) in dim.bytes_mut().iter_mut().zip(shot.bytes()) {
            *d = s / 2;
        }
        let mut c: POINT = mem::zeroed();
        GetCursorPos(&mut c);
        let back = Surface::new(vw, vh);
        PICK.set(Some(Pick { shot, dim, back, fixed, cur: (-1, -1), slot: None, start: None, done: None }));
        PICK.with_borrow_mut(|p| p.as_mut().unwrap().move_to((c.x - vx, c.y - vy)));

        let class = wide("MabiCdPicker");
        let inst = GetModuleHandleW(ptr::null());
        let mut wc: WNDCLASSW = mem::zeroed();
        wc.lpfnWndProc = Some(proc);
        wc.hInstance = inst;
        wc.hCursor = LoadCursorW(ptr::null_mut(), IDC_CROSS);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc); // fails harmlessly after the first time
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            vx,
            vy,
            vw,
            vh,
            ptr::null_mut(),
            ptr::null_mut(),
            inst,
            ptr::null(),
        );
        if hwnd.is_null() {
            PICK.set(None);
            return None;
        }
        SetForegroundWindow(hwnd);
        let mut msg: MSG = mem::zeroed();
        while PICK.with_borrow(|p| p.as_ref().is_some_and(|p| p.done.is_none()))
            && GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0
        {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        DestroyWindow(hwnd);
        let p = PICK.take()?;
        let r = p.done??;
        Some(Picked { rect: Rect { x: r.x + vx, y: r.y + vy, ..r }, shot: p.shot, at: (vx, vy) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_takes_the_slot_and_drag_a_free_box() {
        let max = (100, 100);
        let slot = Rect { x: 3, y: 4, w: 28, h: 28 };
        assert_eq!(selection(Some((9, 9)), (9, 9), Some(slot), 40, max), slot);
        assert_eq!(selection(Some((50, 50)), (20, 70), Some(slot), 40, max), Rect { x: 20, y: 50, w: 30, h: 20 });
        assert_eq!(selection(Some((50, 50)), (51, 50), None, 40, max), Rect { x: 31, y: 30, w: 40, h: 40 });
        assert_eq!(selection(None, (2, 99), None, 40, max), Rect { x: 0, y: 60, w: 40, h: 40 });
    }
}
