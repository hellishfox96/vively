//! All test layers are attached to a window we own, never to the selected game.
use crate::{
    desktop::{Area, Overlay},
    model::Model,
    wgc,
};
use std::ptr::null_mut;
use windows::{
    core::Interface,
    Win32::Graphics::{
        Direct3D11::{ID3D11Texture2D, D3D11_BOX},
        DirectComposition::*,
        Dxgi::{Common::*, IDXGIDevice, IDXGISurface},
    },
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*, Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
};

unsafe extern "system" fn paint(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_PAINT {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(h, &mut ps);
        let mut r = std::mem::zeroed::<RECT>();
        GetClientRect(h, &mut r);
        let child = GetWindowLongW(h, GWL_STYLE) as u32 & WS_CHILD != 0;
        let brush = CreateSolidBrush(if child { 0x00dfff } else { 0x281f18 });
        FillRect(dc, &r, brush);
        DeleteObject(brush);
        if !child {
            let green = CreateSolidBrush(0x40ee20);
            FillRect(
                dc,
                &RECT {
                    left: 20,
                    top: 26,
                    right: 100,
                    bottom: 106,
                },
                green,
            );
            DeleteObject(green);
        }
        EndPaint(h, &ps);
        return 0;
    }
    DefWindowProcW(h, msg, wp, lp)
}

struct Composition {
    _target: IDCompositionTarget,
    _device: IDCompositionDevice,
}
unsafe fn compose(h: HWND) -> windows::core::Result<Composition> {
    let (gpu, ctx) = wgc::device()?;
    let dev: IDCompositionDevice = DCompositionCreateDevice(&gpu.cast::<IDXGIDevice>()?)?;
    let target = dev.CreateTargetForHwnd(windows::Win32::Foundation::HWND(h), true)?;
    let surface = dev.CreateSurface(
        80,
        80,
        DXGI_FORMAT_B8G8R8A8_UNORM,
        DXGI_ALPHA_MODE_PREMULTIPLIED,
    )?;
    let mut origin = windows::Win32::Foundation::POINT::default();
    let dst: IDXGISurface = surface.BeginDraw(None, &mut origin)?;
    let tex: ID3D11Texture2D = dst.cast()?;
    let (x, y) = (origin.x as u32, origin.y as u32);
    let bounds = D3D11_BOX {
        left: x,
        top: y,
        right: x + 80,
        bottom: y + 80,
        front: 0,
        back: 1,
    };
    let blue = vec![0xff2060ffu32; 80 * 80];
    ctx.UpdateSubresource(&tex, 0, Some(&bounds), blue.as_ptr().cast(), 320, 0);
    surface.EndDraw()?;
    let visual = dev.CreateVisual()?;
    visual.SetContent(&surface)?;
    visual.SetOffsetX2(335.)?;
    visual.SetOffsetY2(26.)?;
    target.SetRoot(&visual)?;
    dev.Commit()?;
    Ok(Composition {
        _target: target,
        _device: dev,
    })
}

pub struct TestWindow {
    pub hwnd: HWND,
    popup: Overlay,
    marker: Model,
    composition: Option<Composition>,
    pub note: String,
    probe: Option<std::process::Child>,
}
impl TestWindow {
    pub fn new() -> Result<Self, String> {
        let popup = Overlay::new(false)?;
        let marker = Model {
            frames: vec![image::RgbaImage::from_pixel(
                80,
                80,
                image::Rgba([255, 20, 220, 255]),
            )],
            blink: false,
        };
        unsafe {
            let module = GetModuleHandleW(null_mut());
            let class = w!("Vively.Wgc.Test");
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(paint),
                hInstance: module,
                lpszClassName: class,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..std::mem::zeroed()
            });
            let hwnd = CreateWindowExW(
                WS_EX_APPWINDOW,
                class,
                w!("Vively · Контрольное окно"),
                WS_VISIBLE | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN,
                32,
                42,
                564,
                185,
                null_mut(),
                null_mut(),
                module,
                null_mut(),
            );
            if hwnd.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let mut test = Self {
                hwnd,
                popup,
                marker,
                composition: None,
                note: String::new(),
                probe: None,
            };
            let child = CreateWindowExW(
                0,
                class,
                w!(""),
                WS_CHILD | WS_VISIBLE,
                230,
                26,
                80,
                80,
                hwnd,
                null_mut(),
                module,
                null_mut(),
            );
            if child.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            match compose(hwnd) {
                Ok(c) => test.composition = Some(c),
                Err(e) => test.note = format!("DirectComposition недоступен: {e}"),
            }
            test.update()?;
            test.probe = std::env::current_exe().ok().and_then(|exe| {
                std::process::Command::new(exe)
                    .arg("--probe")
                    .arg((hwnd as usize).to_string())
                    .spawn()
                    .ok()
            });
            Ok(test)
        }
    }
    pub fn update(&mut self) -> Result<(), String> {
        unsafe {
            let mut point = POINT { x: 125, y: 26 };
            if ClientToScreen(self.hwnd, &mut point) == 0 {
                return Err("Контрольное окно закрыто".into());
            }
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
            self.popup.render(
                &self.marker,
                0,
                Area {
                    x: point.x,
                    y: point.y,
                    w: 80,
                    h: 80,
                },
                false,
                false,
            )
        }
    }
    pub fn report(&self, frame: &image::RgbaImage) -> String {
        let mut counts = [0usize; 5];
        for p in frame.pixels() {
            let [r, g, b, _] = p.0;
            counts[0] += (g > 170 && r < 100 && b < 135) as usize;
            counts[1] += (r > 180 && g < 100 && b > 150) as usize;
            counts[2] += (r > 180 && g > 160 && b < 100) as usize;
            counts[3] += (b > 185 && r < 100 && g < 155) as usize;
            counts[4] += (b > 170 && g > 180 && r < 90) as usize;
        }
        if counts[0] < 800 {
            return "В кадре не найден контрольный квадрат".into();
        }
        let mut labels = vec![];
        for (i, label) in [
            "Окно",
            "Vively",
            "Дочернее",
            "DirectComposition",
            "Другой процесс",
        ]
        .iter()
        .enumerate()
        {
            let result = if counts[i] > 800 {
                "да"
            } else if i == 3 && self.composition.is_none()
                || i == 4 && self.probe_window().is_null()
            {
                "н/д"
            } else {
                "нет"
            };
            labels.push(format!("{label}: {result}"));
        }
        labels.join("    ·    ")
    }
    fn probe_window(&self) -> HWND {
        unsafe {
            let mut child = GetWindow(self.hwnd, GW_CHILD);
            while !child.is_null() {
                let mut pid = 0;
                GetWindowThreadProcessId(child, &mut pid);
                if self.probe.as_ref().is_some_and(|p| p.id() == pid) {
                    return child;
                }
                child = GetWindow(child, GW_HWNDNEXT);
            }
            null_mut()
        }
    }
    pub fn check_input(&self) -> String {
        unsafe {
            let mut pt = POINT { x: 450, y: 66 };
            ClientToScreen(self.hwnd, &mut pt);
            let hit = WindowFromPoint(pt);
            let child = self.probe_window();
            if child.is_null() {
                return "Нет дочернего HWND".into();
            }
            if hit == self.hwnd {
                "Мышь проходит".into()
            } else if hit == child {
                "Мышь перехвачена".into()
            } else {
                "Точка перекрыта".into()
            }
        }
    }
}
impl Drop for TestWindow {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(self.hwnd) != 0 {
                DestroyWindow(self.hwnd);
            }
        }
    }
}

// A second instance draws a per-pixel-alpha ring using the Vively renderer.
// Refuse every target except this executable's dedicated test window.
pub fn run_probe() -> Result<(), String> {
    let id = std::env::args()
        .nth(2)
        .and_then(|v| v.parse::<usize>().ok())
        .ok_or("Missing test HWND")?;
    let host = id as HWND;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if !crate::desktop::windows()
        .iter()
        .any(|t| t.handle == host && std::path::Path::new(&t.exe) == exe)
    {
        return Err("Unknown test host".into());
    }
    unsafe {
        let mut class = [0u16; 80];
        GetClassNameW(host, class.as_mut_ptr(), 80);
        if crate::model::text(&class) != "Vively.Wgc.Test" {
            return Err("Invalid test class".into());
        }
        let mut overlay = Overlay::child(host)?;
        let h = overlay.hwnd;
        if !overlay.attached(host) || overlay.client_area().is_none() {
            return Err("Test child unavailable".into());
        }
        let pixels = image::RgbaImage::from_fn(80, 80, |x, y| {
            let d = (x as i32 - 40).pow(2) + (y as i32 - 40).pow(2);
            image::Rgba([15, 238, 245, if (420..1550).contains(&d) { 245 } else { 0 }])
        });
        let model = Model {
            frames: vec![pixels],
            blink: false,
        };
        overlay.render(
            &model,
            0,
            Area {
                x: 440,
                y: 26,
                w: 80,
                h: 80,
            },
            false,
            true,
        )?;
        let mut msg: MSG = std::mem::zeroed();
        while IsWindow(host) != 0 && IsWindow(h) != 0 {
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
    }
    Ok(())
}
