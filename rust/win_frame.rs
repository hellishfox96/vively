//! Рамка как в Telegram Desktop (Windows).
//!
//! Окно остаётся обычным окном Windows (тень, скругление углов, Alt+Пробел, Aero Snap),
//! но стандартный заголовок убирается: WM_NCCALCSIZE отдаёт всю площадь окна под наше
//! содержимое, а WM_NCHITTEST говорит Windows, что верхняя полоса — заголовок
//! (за неё можно таскать), кроме области наших кнопок справа.

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_STYLE, HTCAPTION,
    HTCLIENT, MINMAXINFO, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
    WM_GETMINMAXINFO, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST, WS_CAPTION, WS_MAXIMIZEBOX,
    WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};

fn scale(hwnd: HWND, v: i32) -> i32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) } as i32;
    let dpi = if dpi <= 0 { 96 } else { dpi };
    (v * dpi + 48) / 96
}

/// Подключить рамку. Размеры окна в логических пикселях.
///
/// # Safety
/// hwnd — живое окно этого процесса, вызывать из потока окна.
pub unsafe fn install(hwnd: HWND, width: i32, height: i32) {
    configure(hwnd, width, height, false)
}
pub unsafe fn studio(hwnd: HWND, width: i32, height: i32) {
    configure(hwnd, width, height, true)
}
unsafe fn studio_bounds(hwnd: HWND) -> (POINT, windows_sys::Win32::Foundation::RECT) {
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    let mut info: MONITORINFO = std::mem::zeroed();
    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    let mut min = POINT {
        x: scale(hwnd, 1340),
        y: scale(hwnd, 760),
    };
    if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) != 0 {
        let w = info.rcWork;
        min.x = min.x.min(w.right - w.left);
        min.y = min.y.min(w.bottom - w.top);
    }
    (min, info.rcWork)
}
unsafe fn configure(hwnd: HWND, width: i32, height: i32, resize: bool) {
    // Both native windows use the EXE's shared icon resources.
    use windows_sys::Win32::{
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            GetSystemMetrics, LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON,
            LR_SHARED, SM_CXICON, SM_CXSMICON, WM_SETICON,
        },
    };
    for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
        let size = GetSystemMetrics(metric);
        let icon = LoadImageW(
            GetModuleHandleW(std::ptr::null()),
            1 as *const u16,
            IMAGE_ICON,
            size,
            size,
            LR_SHARED,
        );
        if !icon.is_null() {
            SendMessageW(hwnd, WM_SETICON, kind as usize, icon as isize);
        }
    }
    // Each HWND has its own size. The caption and its buttons are shared.
    let dimensions = width as usize | ((height as usize) << 16);
    if SetWindowSubclass(
        hwnd,
        Some(subclass_proc),
        if resize { 2 } else { 1 },
        dimensions,
    ) == 0
    {
        return;
    }

    // Обычное окно с заголовком (для тени и скругления), но без «развернуть» и растягивания.
    let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
    let style =
        (style | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX) & !WS_MAXIMIZEBOX & !WS_THICKFRAME;
    SetWindowLongPtrW(
        hwnd,
        GWL_STYLE,
        (if resize { style | WS_THICKFRAME } else { style }) as isize,
    );

    // 1px «стекла» сверху — чтобы DWM продолжал рисовать тень.
    let m = MARGINS {
        cxLeftWidth: 0,
        cxRightWidth: 0,
        cyTopHeight: 1,
        cyBottomHeight: 0,
    };
    DwmExtendFrameIntoClientArea(hwnd, &m);

    // Keep Studio inside the work area even on a laptop with display scaling.
    let mut size = POINT {
        x: scale(hwnd, width),
        y: scale(hwnd, height),
    };
    let mut pos = POINT { x: 0, y: 0 };
    let mut flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
    if resize {
        let (min, work) = studio_bounds(hwnd);
        let mut rect = std::mem::zeroed();
        if work.right > work.left
            && windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut rect) != 0
        {
            size.x = size.x.clamp(min.x, work.right - work.left);
            size.y = size.y.clamp(min.y, work.bottom - work.top);
            pos.x = rect.left.clamp(work.left, work.right - size.x);
            pos.y = rect.top.clamp(work.top, work.bottom - size.y);
            flags &= !SWP_NOMOVE;
        }
    }
    SetWindowPos(
        hwnd,
        std::ptr::null_mut(),
        pos.x,
        pos.y,
        size.x,
        size.y,
        flags,
    );
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    dimensions: usize,
) -> LRESULT {
    match msg {
        // Вся площадь окна — наша (стандартного заголовка нет).
        WM_NCCALCSIZE if wparam != 0 => 0,

        // Не даём Windows мигнуть стандартным заголовком при активации.
        WM_NCACTIVATE => DefSubclassProc(hwnd, msg, wparam, -1),

        // Верхняя полоса — «заголовок» (таскать окно, Aero Snap), кроме наших кнопок.
        WM_NCHITTEST => {
            let r = DefSubclassProc(hwnd, msg, wparam, lparam);
            if r != HTCLIENT as LRESULT {
                return r;
            }
            let mut pt = POINT {
                x: (lparam & 0xFFFF) as i16 as i32,
                y: ((lparam >> 16) & 0xFFFF) as i16 as i32,
            };
            ScreenToClient(hwnd, &mut pt);
            let mut rc = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            let rc: windows_sys::Win32::Foundation::RECT = rc;
            if id == 2 {
                use windows_sys::Win32::UI::WindowsAndMessaging::*;
                let edge = scale(hwnd, 5);
                let hit = match (
                    pt.x < edge,
                    pt.x >= rc.right - edge,
                    pt.y < edge,
                    pt.y >= rc.bottom - edge,
                ) {
                    (true, _, true, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, _, _, _) => HTLEFT,
                    (_, true, _, _) => HTRIGHT,
                    (_, _, true, _) => HTTOP,
                    (_, _, _, true) => HTBOTTOM,
                    _ => HTCLIENT,
                };
                if hit != HTCLIENT {
                    return hit as LRESULT;
                }
            }
            let cap = scale(hwnd, if id == 2 { 52 } else { 26 });
            let btn = scale(hwnd, 48);
            if id == 2
                && pt.x >= scale(hwnd, 52)
                && pt.x < scale(hwnd, 204)
                && pt.y >= scale(hwnd, 11)
                && pt.y < scale(hwnd, 41)
            {
                return HTCLIENT as LRESULT;
            }
            if pt.y >= 0 && pt.y < cap && pt.x < rc.right - btn {
                HTCAPTION as LRESULT
            } else {
                r
            }
        }

        // Фиксированный размер окна.
        WM_GETMINMAXINFO => {
            let r = DefSubclassProc(hwnd, msg, wparam, lparam);
            let info = lparam as *mut MINMAXINFO;
            if !info.is_null() {
                if id == 2 {
                    (*info).ptMinTrackSize = studio_bounds(hwnd).0;
                    return r;
                }
                let w = scale(hwnd, (dimensions & 0xffff) as i32);
                let h = scale(hwnd, (dimensions >> 16) as i32);
                (*info).ptMinTrackSize = POINT { x: w, y: h };
                (*info).ptMaxTrackSize = POINT { x: w, y: h };
            }
            r
        }

        _ => DefSubclassProc(hwnd, msg, wparam, lparam),
    }
}
