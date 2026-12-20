//! Native child HWND for the video renderer; owned only by the UI thread.
use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, SetWindowPos, ShowWindow,
        SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS},
};
pub struct VideoHost { hwnd: HWND, last: Option<[i32; 4]> }
impl VideoHost {
    pub fn new(frame: &eframe::Frame) -> Result<Self, String> {
        let handle = frame.window_handle().map_err(|e| e.to_string())?;
        let RawWindowHandle::Win32(win) = handle.as_raw() else { return Err("Не найдено окно Win32".into()); };
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let hwnd = unsafe { CreateWindowExW(0, class.as_ptr(), null(),
            WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS | 4, // SS_BLACKRECT
            0, 0, 1, 1, win.hwnd.get() as HWND, null_mut(), null_mut(), null()) };
        if hwnd.is_null() { return Err(std::io::Error::last_os_error().to_string()); }
        Ok(Self { hwnd, last: None })
    }
    pub fn id(&self) -> usize { self.hwnd as usize }
    pub fn place(&mut self, rect: egui::Rect, scale: f32, visible: bool) {
        if !visible {
            if self.last.take().is_some() { unsafe { ShowWindow(self.hwnd, SW_HIDE); } }
            return;
        }
        let coords = [(rect.min.x * scale).round() as i32, (rect.min.y * scale).round() as i32,
            (rect.width() * scale).round().max(1.) as i32, (rect.height() * scale).round().max(1.) as i32];
        if self.last != Some(coords) {
            unsafe { SetWindowPos(self.hwnd, null_mut(), coords[0], coords[1], coords[2], coords[3], SWP_NOACTIVATE | SWP_SHOWWINDOW); }
            self.last = Some(coords);
        }
    }
}
impl Drop for VideoHost {
    fn drop(&mut self) { unsafe { DestroyWindow(self.hwnd); } }
}
