use slint::{
    winit_030::{
        winit::{
            event::{ElementState, MouseButton, WindowEvent},
            window::{CursorIcon, ResizeDirection as Edge},
        },
        EventResult, WinitWindowAccessor,
    },
    ComponentHandle,
};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    time::Duration,
};

pub const ID: &str = "io.github.hellishfox96.Vively";

// Like Foxray, release Slint's implicit mouse grab after the compositor takes over.
pub fn drag<T: ComponentHandle + 'static>(weak: slint::Weak<T>) {
    let Some(ui) = weak.upgrade() else { return };
    if ui
        .window()
        .with_winit_window(|win| win.drag_window().is_ok())
        != Some(true)
    {
        return;
    }
    slint::Timer::single_shot(Duration::from_millis(50), move || {
        if let Some(ui) = weak.upgrade() {
            use slint::platform::{PointerEventButton, WindowEvent};
            ui.window().dispatch_event(WindowEvent::PointerReleased {
                position: slint::LogicalPosition::new(0., 0.),
                button: PointerEventButton::Left,
            });
            ui.window().dispatch_event(WindowEvent::PointerExited);
        }
    });
}

fn edge(x: f64, y: f64, w: f64, h: f64) -> Option<Edge> {
    // The content starts 16 logical pixels inside the shadow.
    match (x < 16., x >= w - 16., y < 16., y >= h - 16.) {
        (true, _, true, _) => Some(Edge::NorthWest),
        (_, true, true, _) => Some(Edge::NorthEast),
        (true, _, _, true) => Some(Edge::SouthWest),
        (_, true, _, true) => Some(Edge::SouthEast),
        (true, _, _, _) => Some(Edge::West),
        (_, true, _, _) => Some(Edge::East),
        (_, _, true, _) => Some(Edge::North),
        (_, _, _, true) => Some(Edge::South),
        _ => None,
    }
}
pub fn resize_studio(window: &slint::Window) {
    let mut resize = None;
    window.on_winit_window_event(move |win, event| {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let dpi = win.scale_factor() as f64;
                let size = win.size();
                let next = edge(
                    position.x / dpi,
                    position.y / dpi,
                    size.width as f64 / dpi,
                    size.height as f64 / dpi,
                );
                if resize != next {
                    resize = next;
                    win.with_winit_window(|w| {
                        w.set_cursor(match next {
                            Some(Edge::East | Edge::West) => CursorIcon::EwResize,
                            Some(Edge::North | Edge::South) => CursorIcon::NsResize,
                            Some(Edge::NorthWest | Edge::SouthEast) => CursorIcon::NwseResize,
                            Some(_) => CursorIcon::NeswResize,
                            None => CursorIcon::Default,
                        })
                    });
                }
            }
            WindowEvent::CursorLeft { .. } => resize = None,
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            } => {
                if let Some(dir) = resize {
                    win.with_winit_window(|w| {
                        let _ = w.drag_resize_window(dir);
                    });
                    return EventResult::PreventDefault;
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

fn desktop_entry(exe: &Path, icon: &Path) -> io::Result<String> {
    let path = |p: &Path| {
        p.to_str()
            .filter(|s| !s.chars().any(char::is_control))
            .map(str::to_owned)
            .ok_or(io::ErrorKind::InvalidInput)
    };
    let mut command = String::new();
    for ch in path(exe)?.chars() {
        match ch {
            '%' => command.push('%'),
            '\\' | '`' | '$' | '"' => command.push('\\'),
            _ => {}
        }
        command.push(ch);
    }
    let exec = command.replace('\\', "\\\\");
    let icon = path(icon)?.replace('\\', "\\\\");
    Ok(format!("[Desktop Entry]\nType=Application\nName=Vively\nExec=\"{exec}\"\nIcon={icon}\nStartupWMClass={ID}\nTerminal=false\nCategories=AudioVideo;Graphics;\n"))
}
pub fn shortcut() -> io::Result<()> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share")))
        .ok_or(io::ErrorKind::NotFound)?;
    let dir = base.join("applications");
    let icon = crate::model::directory().join("vively-icon.png");
    let entry = desktop_entry(&std::env::current_exe()?, &icon)?;
    fs::create_dir_all(&dir)?;
    let mut png = tempfile::NamedTempFile::new_in(icon.parent().unwrap())?;
    png.write_all(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/settings-logo.png"
    )))?;
    png.persist(icon).map_err(|e| e.error)?;
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    file.write_all(entry.as_bytes())?;
    file.persist(dir.join(format!("{ID}.desktop")))
        .map_err(|e| e.error)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges_and_launcher() {
        assert_eq!(edge(1., 2., 900., 640.), Some(Edge::NorthWest));
        assert_eq!(edge(870., 32., 900., 640.), None);
        let text =
            desktop_entry(Path::new("/test dir/100%/Vively"), Path::new("/icon.png")).unwrap();
        assert!(text.contains("Exec=\"/test dir/100%%/Vively\""));
        assert!(desktop_entry(Path::new("/bad\npath"), Path::new("/icon.png")).is_err());
    }
}
