//! The pointer's shape over the timeline and the picture. The toolkit's canvases only know the arrow and the hand, so while
//! the editor is open its window asks here first.
use kairos_uikit::{Cursor, Ui};
use std::cell::Cell;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! { static WISH: Cell<Cursor> = const { Cell::new(Cursor::Arrow) }; }
const ID: usize = 0x4B45;

fn put(c: Cursor) {
    let name = match c {
        Cursor::Arrow => IDC_ARROW, Cursor::Hand => IDC_HAND, Cursor::Text => IDC_IBEAM, Cursor::SizeX => IDC_SIZEWE, Cursor::SizeY => IDC_SIZENS, Cursor::SizeAll | Cursor::Grab => IDC_SIZEALL,
        Cursor::SizeDiag => IDC_SIZENWSE, Cursor::SizeDiag2 => IDC_SIZENESW, Cursor::Cross => IDC_CROSS, Cursor::No => IDC_NO,
        Cursor::Hidden => return unsafe { SetCursor(None); },
    };
    unsafe { SetCursor(LoadCursorW(None, name).ok()); }
}
/// This shape until the next frame says otherwise.
pub fn wish(c: Cursor) { if WISH.replace(c) != c { put(c); } }

/// On for as long as it lives.
#[derive(Default)]
pub struct Watch(isize);
impl Watch {
    /// First thing in a frame: nothing is wished yet.
    pub fn frame(&mut self, ui: &Ui) {
        let h = ui.window().hwnd;
        if self.0 != h { self.off(); if h != 0 && unsafe { SetWindowSubclass(HWND(h as _), Some(told), ID, 0) }.as_bool() { self.0 = h; } }
        WISH.set(Cursor::Arrow);
    }
    fn off(&mut self) { if self.0 != 0 { unsafe { let _ = RemoveWindowSubclass(HWND(self.0 as _), Some(told), ID); } self.0 = 0; } }
}
impl Drop for Watch { fn drop(&mut self) { self.off(); } }

unsafe extern "system" fn told(h: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    let wish = WISH.get();
    if msg == WM_SETCURSOR && l.0 as u32 & 0xFFFF == HTCLIENT && wish != Cursor::Arrow { put(wish); return LRESULT(1); }
    unsafe { DefSubclassProc(h, msg, w, l) }
}
