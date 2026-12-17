use crate::model::{text, wide};
use image::{imageops, RgbaImage};
use std::{
    cell::Cell,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, Threading::*},
        UI::{Controls::Dialogs::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

#[path = "geometry.rs"]
mod geometry;
pub use geometry::*;
impl From<RECT> for Area {
    fn from(r: RECT) -> Self {
        Self {
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
        }
    }
}
pub fn monitors() -> Vec<(String, Area)> {
    unsafe extern "system" fn collect(mon: HMONITOR, _: HDC, _: *mut RECT, ptr: LPARAM) -> BOOL {
        let list = &mut *(ptr as *mut Vec<(String, Area)>);
        let mut info: MONITORINFOEXW = zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(mon, &mut info.monitorInfo) != 0 {
            let item = (text(&info.szDevice), info.monitorInfo.rcMonitor.into());
            if info.monitorInfo.dwFlags & 1 != 0 {
                list.insert(0, item)
            } else {
                list.push(item)
            }
        }
        1
    }
    let mut list = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(collect),
            &mut list as *mut _ as isize,
        );
    }
    list
}
#[derive(Clone, Default)]
pub struct Target {
    pub handle: HWND,
    pub pid: u32,
    pub title: String,
    pub exe: String,
}
pub fn candidate(hwnd: HWND) -> Option<u32> {
    unsafe {
        let mut pid = 0;
        if hwnd.is_null()
            || IsWindowVisible(hwnd) == 0
            || GetWindowThreadProcessId(hwnd, &mut pid) == 0
            || pid == std::process::id()
        {
            return None;
        }
        let mut class = [0; 128];
        GetClassNameW(hwnd, class.as_mut_ptr(), 128);
        if matches!(
            text(&class).as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return None;
        }
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as _,
            (&mut cloaked as *mut u32).cast(),
            4,
        );
        (cloaked == 0).then_some(pid)
    }
}
pub fn windows() -> Vec<Target> {
    unsafe extern "system" fn collect(hwnd: HWND, ptr: LPARAM) -> BOOL {
        let Some(pid) = candidate(hwnd) else { return 1 };
        let mut buf = [0; 512];
        if GetWindowTextW(hwnd, buf.as_mut_ptr(), 512) == 0 {
            return 1;
        }
        let mut exe = String::new();
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if !process.is_null() {
            let mut path = [0; 2048];
            let mut len = 2048;
            if QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len) != 0 {
                exe = text(&path)
            }
            CloseHandle(process);
        }
        (*(ptr as *mut Vec<Target>)).push(Target {
            handle: hwnd,
            pid,
            title: text(&buf),
            exe,
        });
        1
    }
    let mut list = Vec::new();
    unsafe {
        EnumWindows(Some(collect), &mut list as *mut _ as isize);
    }
    list
}
pub fn bounds(hwnd: HWND) -> Option<Area> {
    unsafe {
        let mut rect: RECT = zeroed();
        if IsIconic(hwnd) != 0 || IsWindowVisible(hwnd) == 0 {
            return None;
        }
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as _,
            (&mut rect as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        ) != 0
            && GetWindowRect(hwnd, &mut rect) == 0
        {
            return None;
        }
        (rect.right > rect.left && rect.bottom > rect.top).then(|| rect.into())
    }
}
pub fn choose(owner: HWND) -> Option<String> {
    unsafe {
        let mut file = [0u16; 32768];
        let mut dialog = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: owner,
            lpstrFile: file.as_mut_ptr(),
            nMaxFile: file.len() as u32,
            lpstrFilter: w!("PNG\0*.png\0"),
            Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
            ..zeroed()
        };
        (GetOpenFileNameW(&mut dialog) != 0).then(|| text(&file))
    }
}
pub fn alert(message: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            w!("Vively"),
            MB_ICONWARNING | MB_TOPMOST,
        );
    }
}

thread_local! {
    static GRIP:Cell<Option<(i32,i32)>>=const{Cell::new(None)};
    pub static FINISH:Cell<Option<bool>>=const{Cell::new(None)};
}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let edit = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT == 0;
    let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
    match msg {
        WM_NCHITTEST => return if edit { HTCLIENT as isize } else { -1 },
        WM_MOUSEACTIVATE if !edit => return MA_NOACTIVATE as isize,
        WM_SETCURSOR if edit => {
            SetCursor(LoadCursorW(null_mut(), IDC_SIZEALL));
            return 1;
        }
        WM_LBUTTONDOWN if edit => {
            GRIP.set(Some((x, y)));
            SetCapture(hwnd);
            return 0;
        }
        WM_MOUSEMOVE | WM_LBUTTONUP if edit => {
            if let Some((dx, dy)) = GRIP.get() {
                let mut pt = POINT { x, y };
                if ClientToScreen(hwnd, &mut pt) != 0 {
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        pt.x - dx,
                        pt.y - dy,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                if msg == WM_LBUTTONUP {
                    GRIP.set(None);
                    ReleaseCapture();
                }
            }
            return 0;
        }
        WM_CAPTURECHANGED => GRIP.set(None),
        WM_KEYDOWN if edit && (wp == 13 || wp == 27) => {
            FINISH.set(Some(wp == 13));
            return 0;
        }
        WM_CLOSE => {
            if edit {
                FINISH.set(Some(false))
            }
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
pub fn layer_error(operation: &str, code: u32) -> String {
    let detail = match code {
        ERROR_ACCESS_DENIED => "Windows отказала в доступе к окну.",
        ERROR_INVALID_WINDOW_HANDLE => "Окно больше недоступно. Выберите его заново.",
        ERROR_INVALID_PARAMETER => "Windows отклонила параметры окна. Попробуйте оконный режим.",
        0 => "Windows не сообщила причину.",
        _ => {
            return format!(
                "{operation} · {}",
                std::io::Error::from_raw_os_error(code as i32)
            )
        }
    };
    format!("{detail} ({operation}, код {code})")
}
pub struct Overlay {
    pub hwnd: HWND,
    parent: HWND,
    last: Option<(Area, usize, bool)>,
    cached: Vec<Option<RgbaImage>>,
    geometry: Option<(i32, i32, bool)>,
}
impl Overlay {
    pub fn new(edit: bool) -> Result<Self, String> {
        Self::create(edit, null_mut()).map_err(|code| layer_error("CreateWindowExW", code))
    }
    pub fn child(parent: HWND) -> Result<Self, u32> {
        if parent.is_null() {
            return Err(ERROR_INVALID_WINDOW_HANDLE);
        }
        Self::create(false, parent)
    }
    pub fn attached(&self, parent: HWND) -> bool {
        !parent.is_null()
            && self.parent == parent
            && unsafe { GetParent(self.hwnd) == parent && IsWindow(self.hwnd) != 0 }
    }
    pub fn client_area(&self) -> Option<Area> {
        unsafe {
            let mut r: RECT = zeroed();
            if IsIconic(self.parent) != 0
                || GetClientRect(self.parent, &mut r) == 0
                || r.right <= 0
                || r.bottom <= 0
            {
                return None;
            }
            Some(r.into())
        }
    }
    fn create(edit: bool, parent: HWND) -> Result<Self, u32> {
        unsafe {
            let module = GetModuleHandleW(null());
            let class = w!("Vively.Layer");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: module,
                lpszClassName: class,
                ..zeroed()
            };
            RegisterClassW(&wc);
            let flags = WS_EX_LAYERED
                | if parent.is_null() {
                    WS_EX_TOOLWINDOW | WS_EX_TOPMOST
                } else {
                    WS_EX_NOPARENTNOTIFY
                }
                | if edit {
                    0
                } else {
                    WS_EX_TRANSPARENT | WS_EX_NOACTIVATE
                };
            let hwnd = CreateWindowExW(
                flags,
                class,
                w!("Vively"),
                if parent.is_null() { WS_POPUP } else { WS_CHILD },
                0,
                0,
                1,
                1,
                parent,
                null_mut(),
                module,
                null(),
            );
            if hwnd.is_null() {
                return Err(GetLastError());
            }
            Ok(Self {
                hwnd,
                parent,
                last: None,
                cached: vec![],
                geometry: None,
            })
        }
    }
    pub fn hide(&mut self) {
        self.cached.clear();
        self.geometry = None;
        if self.last.take().is_some() {
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
    pub fn preview_drag(
        &mut self,
        model: &crate::model::Model,
        screens: &[(String, Area)],
        enabled: bool,
    ) -> Option<bool> {
        let area = bounds(self.hwnd)?;
        let flip = enabled && drag_mirror(area, screens);
        if self.last.is_none_or(|(_, _, old)| old != flip) {
            self.render(model, 0, area, flip, false).ok()?;
        }
        Some(flip)
    }
    pub fn render(
        &mut self,
        model: &crate::model::Model,
        frame: usize,
        area: Area,
        flip: bool,
        raise: bool,
    ) -> Result<(), String> {
        if self.last == Some((area, frame, flip)) && !raise {
            return Ok(());
        }
        if self.last.map(|(a, f, m)| (a.w, a.h, f, m)) != Some((area.w, area.h, frame, flip)) {
            // Lip sync can switch frames every few ticks. Reuse premultiplied BGRA
            // surfaces until a model reload (hide), resize or mirror change.
            if self.geometry != Some((area.w, area.h, flip)) {
                self.cached.clear();
                self.geometry = Some((area.w, area.h, flip));
            }
            self.cached.resize_with(model.frames.len(), || None);
            self.cached[frame].get_or_insert_with(|| {
                let mut pixels = imageops::resize(
                    &model.frames[frame],
                    area.w as u32,
                    area.h as u32,
                    imageops::FilterType::Triangle,
                );
                if flip {
                    imageops::flip_horizontal_in_place(&mut pixels)
                }
                for p in pixels.pixels_mut() {
                    let [r, g, b, a] = p.0;
                    let alpha = |v: u8| ((v as u16 * a as u16 + 127) / 255) as u8;
                    p.0 = [alpha(b), alpha(g), alpha(r), a];
                }
                pixels
            });
            unsafe { self.paint(area, self.cached[frame].as_ref().unwrap().as_raw())? }
        }
        unsafe {
            let flags = SWP_NOACTIVATE
                | SWP_NOSIZE
                | SWP_SHOWWINDOW
                | if raise || self.last.is_none() {
                    0
                } else {
                    SWP_NOZORDER
                };
            let z = if self.parent.is_null() {
                HWND_TOPMOST
            } else {
                HWND_TOP
            };
            if SetWindowPos(self.hwnd, z, area.x, area.y, 0, 0, flags) == 0 {
                return Err(layer_error("SetWindowPos", GetLastError()));
            }
        }
        self.last = Some((area, frame, flip));
        Ok(())
    }
    unsafe fn paint(&self, a: Area, bytes: &[u8]) -> Result<(), String> {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return Err("Нет контекста GDI".into());
        }
        let mut bits = null_mut();
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: a.w,
                biHeight: -a.h,
                biPlanes: 1,
                biBitCount: 32,
                ..zeroed()
            },
            ..zeroed()
        };
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bmp.is_null() {
            DeleteDC(dc);
            return Err("Нет памяти для кадра".into());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), bits.cast(), bytes.len());
        let old = SelectObject(dc, bmp);
        let blend = BLENDFUNCTION {
            BlendOp: 0,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: 1,
        };
        let ok = UpdateLayeredWindow(
            self.hwnd,
            null_mut(),
            &POINT { x: a.x, y: a.y },
            &SIZE { cx: a.w, cy: a.h },
            dc,
            &POINT { x: 0, y: 0 },
            0,
            &blend,
            ULW_ALPHA,
        );
        let error = (ok == 0).then(|| GetLastError());
        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
        if let Some(code) = error {
            return Err(layer_error("UpdateLayeredWindow", code));
        }
        Ok(())
    }
}
impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}
