use crate::{
    hwnd,
    ui::{App, TrayPanel},
};
use slint::{ComponentHandle, Model};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

pub fn sync(menu: &TrayPanel, ui: &App) {
    menu.set_values(ui.get_values());
    menu.set_flags(ui.get_flags());
    menu.set_saved_names(ui.get_saved_names());
    menu.set_saved_images(ui.get_saved_images());
    menu.set_current_model(ui.get_current_model());
    menu.set_unsaved(ui.get_unsaved());
    menu.set_avatar(ui.get_frames().row_data(0).unwrap_or_default());
    menu.set_model_name(
        ui.get_saved_names()
            .row_data(ui.get_current_model() as usize)
            .unwrap_or_else(|| "Текущая модель".into()),
    );
}

pub fn show(menu: &TrayPanel, ui: &App, x: i32, y: i32) -> Result<(), String> {
    sync(menu, ui);
    menu.set_panel(0);
    menu.window()
        .set_position(slint::PhysicalPosition::new(x, y));
    menu.show().map_err(|e| e.to_string())?;
    unsafe {
        let h = hwnd(menu);
        let style = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        SetWindowLongPtrW(
            h,
            GWL_EXSTYLE,
            ((style | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW) as isize,
        );
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut info) != 0 {
            let r = info.rcWork;
            let size = menu.window().size();
            let (w, hgt) = (size.width as i32, size.height as i32);
            let left = (x - w / 2).clamp(r.left + 4, (r.right - w - 4).max(r.left + 4));
            let top = if y - hgt - 6 >= r.top {
                y - hgt - 6
            } else {
                y + 6
            };
            let top = top.clamp(r.top + 4, (r.bottom - hgt - 4).max(r.top + 4));
            SetWindowPos(
                h,
                HWND_TOPMOST,
                left,
                top,
                0,
                0,
                SWP_NOSIZE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
            );
        }
        // Clip the native window as well as the Slint border.
        let size = menu.window().size();
        let diameter = (24.0 * menu.window().scale_factor()).round() as i32;
        let region = CreateRoundRectRgn(
            0,
            0,
            size.width as i32 + 1,
            size.height as i32 + 1,
            diameter,
            diameter,
        );
        if !region.is_null() && SetWindowRgn(h, region, 1) == 0 {
            // Windows takes ownership only on success.
            DeleteObject(region);
        }
        SetForegroundWindow(h);
    }
    Ok(())
}
