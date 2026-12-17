#[path = "../geometry.rs"]
mod geometry;
use crate::model::Model;
pub use geometry::*;
use image::imageops;
use std::{
    cell::{Cell, OnceCell},
    process::Command,
    rc::Rc,
};
use x11rb::{
    connection::Connection,
    protocol::{randr, shape, xproto::*, Event},
    rust_connection::RustConnection,
};

type Fallible<T> = Result<T, Box<dyn std::error::Error>>;
thread_local! {
    pub static FINISH:Cell<Option<bool>>=const{Cell::new(None)};
    static SESSION:OnceCell<Rc<Session>>=const{OnceCell::new()};
}
struct Session {
    c: RustConnection,
    screen: usize,
    root: Window,
    active: Atom,
    clients: Atom,
    title: Atom,
    pid: Atom,
    compositor: Atom,
    gtk_extents: Atom,
}
fn session() -> Fallible<Rc<Session>> {
    SESSION.with(|slot| {
        if let Some(x) = slot.get() {
            return Ok(x.clone());
        }
        let (c, screen) = x11rb::connect(None)?;
        let root = c.setup().roots[screen].root;
        let atom =
            |s: &str| -> Fallible<Atom> { Ok(c.intern_atom(false, s.as_bytes())?.reply()?.atom) };
        let x = Rc::new(Session {
            root,
            screen,
            active: atom("_NET_ACTIVE_WINDOW")?,
            clients: atom("_NET_CLIENT_LIST_STACKING")?,
            title: atom("_NET_WM_NAME")?,
            pid: atom("_NET_WM_PID")?,
            gtk_extents: atom("_GTK_FRAME_EXTENTS")?,
            compositor: atom(&format!("_NET_WM_CM_S{screen}"))?,
            c,
        });
        let _ = slot.set(x.clone());
        Ok(x)
    })
}
impl Session {
    fn prop(&self, w: Window, a: Atom) -> Option<GetPropertyReply> {
        self.c
            .get_property(false, w, a, AtomEnum::ANY, 0, 8192)
            .ok()?
            .reply()
            .ok()
    }
    fn number(&self, w: Window, a: Atom) -> Option<u32> {
        self.prop(w, a)?.value32()?.next()
    }
}
pub fn monitors() -> Vec<(String, Area)> {
    let Ok(x) = session() else { return vec![] };
    if let Some(mut reply) = randr::get_monitors(&x.c, x.root, true)
        .ok()
        .and_then(|v| v.reply().ok())
    {
        reply.monitors.sort_by_key(|m| !m.primary);
        let list: Vec<_> = reply
            .monitors
            .iter()
            .filter(|m| m.width > 0 && m.height > 0)
            .map(|m| {
                let name =
                    x.c.get_atom_name(m.name)
                        .ok()
                        .and_then(|r| r.reply().ok())
                        .map(|r| String::from_utf8_lossy(&r.name).into_owned())
                        .unwrap_or_else(|| m.name.to_string());
                (
                    name,
                    Area {
                        x: m.x.into(),
                        y: m.y.into(),
                        w: m.width.into(),
                        h: m.height.into(),
                    },
                )
            })
            .collect();
        if !list.is_empty() {
            return list;
        }
    }
    vec![(
        "X11".into(),
        bounds(x.root).unwrap_or_else(|| {
            let s = &x.c.setup().roots[x.screen];
            Area {
                x: 0,
                y: 0,
                w: s.width_in_pixels.into(),
                h: s.height_in_pixels.into(),
            }
        }),
    )]
}
pub fn foreground() -> Window {
    session()
        .ok()
        .and_then(|x| x.number(x.root, x.active))
        .unwrap_or(0)
}
pub fn candidate(w: Window) -> Option<u32> {
    if w == 0 {
        return None;
    }
    let x = session().ok()?;
    x.number(w, x.pid)
        .filter(|&p| p != 0 && p != std::process::id())
}
#[derive(Clone, Default)]
pub struct Target {
    pub handle: Window,
    pub pid: u32,
    pub title: String,
    pub exe: String,
}
pub fn windows() -> Vec<Target> {
    let Ok(x) = session() else { return vec![] };
    let Some(list) = x.prop(x.root, x.clients) else {
        return vec![];
    };
    let Some(ids) = list.value32() else {
        return vec![];
    };
    ids.filter_map(|handle| {
        let pid = candidate(handle)?;
        let name = x
            .prop(handle, x.title)
            .filter(|r| !r.value.is_empty())
            .or_else(|| x.prop(handle, AtomEnum::WM_NAME.into()))?;
        let title = String::from_utf8_lossy(&name.value)
            .trim_end_matches('\0')
            .to_string();
        if title.is_empty() {
            return None;
        }
        let exe = std::fs::read_link(format!("/proc/{pid}/exe"))
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap_or_default();
        Some(Target {
            handle,
            pid,
            title,
            exe,
        })
    })
    .collect()
}
// GTK and Chromium can draw transparent shadows inside the X11 drawable.
// The WM's _NET_FRAME_EXTENTS, in contrast, are outside it.
fn visible_rect(raw: Area, edges: [u32; 4]) -> Area {
    let [l, r, t, b] = edges;
    if l.saturating_add(r) >= raw.w as u32 || t.saturating_add(b) >= raw.h as u32 {
        return raw;
    }
    Area {
        x: raw.x + l as i32,
        y: raw.y + t as i32,
        w: raw.w - (l + r) as i32,
        h: raw.h - (t + b) as i32,
    }
}
pub fn bounds(w: Window) -> Option<Area> {
    window_rect(w, false)
}
fn window_rect(w: Window, local: bool) -> Option<Area> {
    let x = session().ok()?;
    let attr = x.c.get_window_attributes(w).ok()?;
    let geo = x.c.get_geometry(w).ok()?;
    let pos = if local {
        None
    } else {
        Some(x.c.translate_coordinates(w, x.root, 0, 0).ok()?)
    };
    let extents =
        x.c.get_property(false, w, x.gtk_extents, AtomEnum::CARDINAL, 0, 4)
            .ok()?;
    if attr.reply().ok()?.map_state != MapState::VIEWABLE {
        return None;
    }
    let g = geo.reply().ok()?;
    let (x, y) = if let Some(pos) = pos {
        let p = pos.reply().ok()?;
        (p.dst_x.into(), p.dst_y.into())
    } else {
        (0, 0)
    };
    let mut edges = [0; 4];
    let props = extents.reply().ok()?;
    if props.value_len == 4 && props.bytes_after == 0 {
        if let Some(values) = props.value32() {
            for (edge, v) in edges.iter_mut().zip(values) {
                *edge = v;
            }
        }
    }
    Some(visible_rect(
        Area {
            x,
            y,
            w: g.width.into(),
            h: g.height.into(),
        },
        edges,
    ))
}
pub fn choose() -> Option<String> {
    let result = Command::new("zenity")
        .args([
            "--file-selection",
            "--title=Выбрать PNG",
            "--file-filter=PNG | *.png *.PNG",
        ])
        .output()
        .or_else(|_| {
            Command::new("kdialog")
                .args(["--getopenfilename", ".", "*.png *.PNG"])
                .output()
        });
    let Ok(out) = result else {
        alert("Установите zenity или kdialog для выбора PNG");
        return None;
    };
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout)
        .ok()
        .map(|v| v.trim_end_matches('\n').to_string())
        .filter(|v| !v.is_empty())
}
pub fn alert(message: &str) {
    eprintln!("Vively: {message}");
    if Command::new("zenity")
        .args([
            "--error",
            "--title=Vively",
            "--no-markup",
            "--text",
            message,
        ])
        .status()
        .is_err()
    {
        let _ = Command::new("kdialog").args(["--error", message]).status();
    }
}

pub struct Overlay {
    x: Rc<Session>,
    pub hwnd: Window,
    parent: Window,
    depth: u8,
    last: Option<(Area, usize, bool)>,
    pixmaps: std::collections::HashMap<usize, (Pixmap, Option<Pixmap>)>,
    drag: Option<(i16, i16)>,
}
impl Overlay {
    pub fn new(edit: bool) -> Result<Self, String> {
        Self::create(None, edit).map_err(|e| format!("Оверлей X11: {e}"))
    }
    pub fn child(parent: Window) -> Result<Self, String> {
        Self::create(Some(parent), false).map_err(|e| e.to_string())
    }
    pub fn attached(&self, parent: Window) -> bool {
        self.parent == parent
            && self
                .x
                .c
                .query_tree(self.hwnd)
                .ok()
                .and_then(|v| v.reply().ok())
                .is_some_and(|r| r.parent == parent)
    }
    pub fn client_area(&self) -> Option<Area> {
        window_rect(self.parent, true)
    }
    fn create(target: Option<Window>, edit: bool) -> Fallible<Self> {
        let x = session()?;
        let c = &x.c;
        let parent = target.unwrap_or(x.root);
        let shape = shape::query_version(c)?.reply()?;
        if (shape.major_version, shape.minor_version) < (1, 1) {
            return Err("Требуется X Shape 1.1".into());
        }
        let screen = &c.setup().roots[x.screen];
        let visual32 = screen
            .allowed_depths
            .iter()
            .filter(|d| d.depth == 32)
            .flat_map(|d| &d.visuals)
            .find(|v| {
                v.class == VisualClass::TRUE_COLOR
                    && v.red_mask == 0xff0000
                    && v.green_mask == 0xff00
                    && v.blue_mask == 255
            });
        // Child surfaces are not independently composited. Use a binary silhouette.
        let alpha = target.is_none()
            && visual32.is_some()
            && c.get_selection_owner(x.compositor)?.reply()?.owner != 0;
        let (depth, visual) = if alpha {
            (32, visual32.unwrap().visual_id)
        } else {
            (24, screen.root_visual)
        };
        if !alpha && screen.root_depth != 24 {
            return Err("Требуется TrueColor 24/32".into());
        }
        let hwnd = c.generate_id()?;
        let cmap = c.generate_id()?;
        c.create_colormap(ColormapAlloc::NONE, cmap, x.root, visual)?
            .check()?;
        let events = if edit {
            EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::BUTTON1_MOTION
        } else {
            EventMask::NO_EVENT
        };
        let aux = CreateWindowAux::new()
            .override_redirect(1)
            .colormap(cmap)
            .border_pixel(0)
            .background_pixel(0)
            .event_mask(events);
        let created = c
            .create_window(
                depth,
                hwnd,
                parent,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_OUTPUT,
                visual,
                &aux,
            )?
            .check();
        c.free_colormap(cmap)?;
        created?;
        let layer = Self {
            x: x.clone(),
            hwnd,
            parent,
            depth,
            last: None,
            pixmaps: Default::default(),
            drag: None,
        };
        if !edit {
            shape::rectangles(
                c,
                shape::SO::SET,
                shape::SK::INPUT,
                ClipOrdering::UNSORTED,
                hwnd,
                0,
                0,
                &[],
            )?
            .check()?;
        }
        Ok(layer)
    }
    fn release(&mut self) {
        for (_, (pix, mask)) in self.pixmaps.drain() {
            let _ = self.x.c.free_pixmap(pix);
            if let Some(m) = mask {
                let _ = self.x.c.free_pixmap(m);
            }
        }
    }
    pub fn hide(&mut self) {
        self.release();
        if self.last.take().is_some() {
            let _ = self.x.c.unmap_window(self.hwnd);
            let _ = self.x.c.flush();
        }
    }
    pub fn preview_drag(
        &mut self,
        model: &Model,
        screens: &[(String, Area)],
        enabled: bool,
    ) -> Option<bool> {
        let mut a = self.last?.0;
        while let Some(event) = self.x.c.poll_for_event().ok()? {
            match event {
                Event::ButtonPress(e) if e.event == self.hwnd && e.detail == 1 => {
                    self.drag = Some((e.event_x, e.event_y))
                }
                Event::ButtonRelease(e) if e.detail == 1 => self.drag = None,
                Event::MotionNotify(e) => {
                    if let Some((dx, dy)) = self.drag {
                        a.x = e.root_x as i32 - dx as i32;
                        a.y = e.root_y as i32 - dy as i32;
                    }
                }
                _ => {}
            }
        }
        let flip = enabled && drag_mirror(a, screens);
        self.render(model, 0, a, flip, false).ok()?;
        Some(flip)
    }
    pub fn render(
        &mut self,
        model: &Model,
        frame: usize,
        area: Area,
        flip: bool,
        raise: bool,
    ) -> Result<(), String> {
        if self.last == Some((area, frame, flip)) && !raise {
            return Ok(());
        }
        self.paint(model, frame, area, flip)
            .map_err(|e| e.to_string())
    }
    fn paint(&mut self, model: &Model, frame: usize, a: Area, flip: bool) -> Fallible<()> {
        if self
            .last
            .is_none_or(|(old, _, m)| (old.w, old.h, m) != (a.w, a.h, flip))
        {
            self.release();
        }
        let c = &self.x.c;
        let (w, h) = (u16::try_from(a.w)?, u16::try_from(a.h)?);
        if !self.pixmaps.contains_key(&frame) {
            let mut pixels = imageops::resize(
                &model.frames[frame],
                w.into(),
                h.into(),
                imageops::FilterType::Triangle,
            );
            if flip {
                imageops::flip_horizontal_in_place(&mut pixels);
            }
            let (rgb, mask) = encode(&pixels, self.depth == 32);
            let bitmap = if self.depth == 24 {
                Some(self.upload(1, w, h, &mask)?)
            } else {
                None
            };
            let pix = self.upload(self.depth, w, h, &rgb)?;
            self.pixmaps.insert(frame, (pix, bitmap));
        }
        let (pix, mask) = self.pixmaps[&frame];
        let repaint = self
            .last
            .is_none_or(|(old, f, m)| (old.w, old.h, f, m) != (a.w, a.h, frame, flip));
        if repaint {
            c.change_window_attributes(
                self.hwnd,
                &ChangeWindowAttributesAux::new().background_pixmap(pix),
            )?;
            if let Some(mask) = mask {
                shape::mask(
                    c,
                    shape::SO::SET,
                    shape::SK::BOUNDING,
                    self.hwnd,
                    0,
                    0,
                    mask,
                )?;
            }
        }
        c.configure_window(
            self.hwnd,
            &ConfigureWindowAux::new()
                .x(a.x)
                .y(a.y)
                .width(w as u32)
                .height(h as u32)
                .stack_mode(StackMode::ABOVE),
        )?;
        if repaint {
            c.clear_area(false, self.hwnd, 0, 0, 0, 0)?;
        }
        if self.last.is_none() {
            c.map_window(self.hwnd)?.check()?;
        }
        c.flush()?;
        self.last = Some((a, frame, flip));
        Ok(())
    }
    fn upload(&self, depth: u8, w: u16, h: u16, data: &[u8]) -> Fallible<Pixmap> {
        let c = &self.x.c;
        let pix = c.generate_id()?;
        let gc = c.generate_id()?;
        c.create_pixmap(depth, pix, self.hwnd, w, h)?.check()?;
        c.create_gc(gc, pix, &CreateGCAux::new())?;
        let stride = data.len() / h as usize;
        let rows = (240000 / stride).max(1);
        for (i, chunk) in data.chunks(rows * stride).enumerate() {
            c.put_image(
                ImageFormat::Z_PIXMAP,
                pix,
                gc,
                w,
                (chunk.len() / stride) as u16,
                0,
                (i * rows) as i16,
                0,
                depth,
                chunk,
            )?;
        }
        c.free_gc(gc)?;
        Ok(pix)
    }
}
impl Drop for Overlay {
    fn drop(&mut self) {
        self.release();
        let _ = self.x.c.destroy_window(self.hwnd);
        let _ = self.x.c.flush();
    }
}
#[path = "pixels.rs"]
mod pixels;
use pixels::encode;

#[cfg(test)]
#[test]
#[ignore = "Run on an isolated X server with xvfb-run"]
fn x11_overlay_smoke() {
    let model = Model::load(&Default::default()).unwrap();
    let a = Area {
        x: 10,
        y: 15,
        w: 100,
        h: 100,
    };
    let mut layer = Overlay::new(false).unwrap();
    layer.render(&model, 0, a, false, false).unwrap();
    assert_eq!(bounds(layer.hwnd), Some(a));
    let input = |l: &Overlay| {
        shape::get_rectangles(&l.x.c, l.hwnd, shape::SK::INPUT)
            .unwrap()
            .reply()
            .unwrap()
            .rectangles
    };
    assert!(input(&layer).is_empty());
    let mut child = Overlay::child(layer.hwnd).unwrap();
    assert!(child.attached(layer.hwnd));
    assert_eq!(child.client_area(), Some(Area { x: 0, y: 0, ..a }));
    use x11rb::wrapper::ConnectionExt as _;
    layer
        .x
        .c
        .change_property32(
            PropMode::REPLACE,
            layer.hwnd,
            layer.x.gtk_extents,
            AtomEnum::CARDINAL,
            &[2, 3, 5, 30],
        )
        .unwrap()
        .check()
        .unwrap();
    assert_eq!(
        child.client_area(),
        Some(Area {
            x: 2,
            y: 5,
            w: 95,
            h: 65
        })
    );
    assert_eq!(
        bounds(layer.hwnd),
        Some(Area {
            x: 12,
            y: 20,
            w: 95,
            h: 65
        })
    );
    layer
        .x
        .c
        .delete_property(layer.hwnd, layer.x.gtk_extents)
        .unwrap()
        .check()
        .unwrap();
    child
        .render(&model, 1, Area { x: 0, y: 0, ..a }, true, false)
        .unwrap();
    assert!(input(&child).is_empty());
    let mut drag = Overlay::new(true).unwrap();
    drag.render(&model, 0, a, false, false).unwrap();
    assert!(!input(&drag).is_empty());
    layer.hide();
    assert!(bounds(layer.hwnd).is_none());
}
