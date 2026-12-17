#![windows_subsystem = "windows"]
#[cfg_attr(target_os = "linux", path = "linux/audio.rs")]
mod audio;
#[cfg_attr(target_os = "linux", path = "linux/desktop.rs")]
mod desktop;
mod headaudio;
mod library;
mod model;
mod studio;
#[cfg(windows)]
mod taskbar;
#[cfg(windows)]
mod tray;
mod ui;
mod update;
#[cfg(windows)]
mod win_frame;
use desktop::{Area, Overlay, Target};
use model::{Animation, Model, Settings, ANCHORS, CORNERS};
#[cfg(windows)]
use slint::winit_030::{
    winit::raw_window_handle::{HasWindowHandle, RawWindowHandle},
    WinitWindowAccessor,
};
use slint::{CloseRequestResponse, ComponentHandle, ModelRc, SharedString, Timer, TimerMode};
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};
#[cfg(windows)]
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use ui::{App, Placement};
#[cfg(windows)]
use windows_sys::{
    core::w,
    Win32::{Foundation::*, System::Threading::CreateMutexW, UI::WindowsAndMessaging::*},
};

#[cfg(windows)]
fn hwnd(ui: &impl ComponentHandle) -> HWND {
    ui.window()
        .with_winit_window(|win| match win.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
            _ => None,
        })
        .flatten()
        .unwrap_or_default()
}
fn strings(items: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::from(
        items
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>()
            .as_slice(),
    )
}
#[cfg(windows)]
type WindowId = HWND;
#[cfg(target_os = "linux")]
type WindowId = u32;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
fn main() {
    model::portable::handle_import();
    if let Err(e) = linux::run() {
        desktop::alert(&e);
    }
}
struct State {
    updater: update::Updater,
    library: Vec<library::Entry>,
    s: Settings,
    model: Model,
    animation: Animation,
    overlay: Overlay,
    stream: Option<Overlay>,
    editor: Option<Overlay>,
    screens: Vec<(String, Area)>,
    windows: Vec<Target>,
    devices: Vec<(u32, String)>,
    selected: Option<Target>,
    active: WindowId,
    retry_window: u64,
    mic: Option<audio::Mic>,
    mic_error: String,
    retry_audio: u64,
    last_audio: u64,
    level: f32,
    preview: Option<(usize, bool, u32, u32)>,
    scaled_frames: Vec<Option<slint::Image>>,
    studio: ui::Studio,
    engine: studio::Engine,
    studio_frames: Vec<Option<slint::Image>>,
    started: Instant,
    save_at: Option<Instant>,
    #[cfg(windows)]
    styled: HWND,
}
impl State {
    fn new() -> Result<Self, String> {
        let mut s = Settings::load()?;
        #[cfg(target_os = "linux")]
        if s.close_action == 0 {
            s.close_action = 1;
        }
        let model = Model::load(&s).or_else(|_| {
            for r in &mut s.studio.reactions {
                if !r.png.is_empty() && image::image_dimensions(&r.png).is_err() {
                    r.png.clear();
                    r.enabled = false;
                }
            }
            for i in 0..model::SLOTS {
                let mut test = Settings::default();
                test.studio.decoration = false;
                test.set_path(i, s.paths()[i].into());
                if Model::load(&test).is_err() {
                    s.set_path(i, String::new());
                }
            }
            Model::load(&s).or_else(|_| {
                s.studio.layered = false;
                s.studio.decoration = false;
                Model::load(&s)
            })
        })?;
        Ok(Self {
            updater: Default::default(),
            library: library::list(&library::root()).unwrap_or_else(|e| {
                desktop::alert(&e);
                vec![]
            }),
            engine: studio::Engine::new(&s),
            s,
            model,
            studio: ui::Studio::new().map_err(|e| e.to_string())?,
            studio_frames: Default::default(),
            animation: Animation::default(),
            overlay: Overlay::new(false)?,
            stream: None,
            editor: None,
            screens: desktop::monitors(),
            windows: vec![],
            devices: vec![],
            selected: None,
            active: Default::default(),
            retry_window: 0,
            mic: None,
            mic_error: String::new(),
            retry_audio: 0,
            last_audio: 0,
            level: 0.,
            preview: None,
            scaled_frames: Default::default(),
            started: Instant::now(),
            save_at: None,
            #[cfg(windows)]
            styled: Default::default(),
        })
    }
    fn reload_lists(&mut self, ui: &App) {
        self.windows = desktop::windows();
        self.screens = desktop::monitors();
        self.devices = audio::devices();
        ui.set_screens(strings(
            std::iter::once("Основной".into()).chain(
                self.screens
                    .iter()
                    .enumerate()
                    .map(|(i, (_, a))| format!("Монитор {} · {} × {}", i + 1, a.w, a.h)),
            ),
        ));
        ui.set_windows(strings(
            std::iter::once(if self.s.selected_title.is_empty() {
                "Выберите окно".into()
            } else {
                format!("Ожидается · {}", self.s.selected_title)
            })
            .chain(self.windows.iter().map(|w| w.title.clone())),
        ));
        ui.set_inputs(strings(self.devices.iter().map(|(_, n)| n.clone())));
        self.sync(ui);
    }
    fn sync(&self, ui: &App) {
        let s = &self.s;
        let anchor = ANCHORS.iter().position(|v| *v == s.anchor).unwrap_or(0);
        let corner = CORNERS.iter().position(|v| *v == s.corner).unwrap_or(3);
        let screen = self
            .screens
            .iter()
            .position(|(id, _)| id == &s.screen)
            .map_or(0, |i| i + 1);
        let window = self
            .windows
            .iter()
            .position(|w| self.selected.as_ref().is_some_and(|t| t.handle == w.handle))
            .map_or(0, |i| i + 1);
        let input = self
            .devices
            .iter()
            .position(|(_, name)| name == &s.microphone)
            .unwrap_or(0);
        ui.set_values(ModelRc::from(
            &[
                anchor as i32,
                screen as i32,
                window as i32,
                corner as i32,
                s.size,
                s.margin,
                s.blink_interval,
                s.blink_duration,
                s.shake_amount,
                s.shake_speed,
                input as i32,
                s.threshold,
                s.speech_hold,
            ][..],
        ));
        ui.set_close_action(s.close_action);
        ui.set_flags(ModelRc::from(
            &[
                s.hidden,
                s.mirror_on_left,
                s.blink_enabled,
                s.shake_enabled,
                s.muted,
            ][..],
        ));
    }
    fn library_list(&self, ui: &App) {
        ui.set_saved_names(strings(self.library.iter().map(|m| m.name.clone())));
        ui.set_saved_images(ModelRc::from(
            self.library
                .iter()
                .map(library::Entry::thumbnail)
                .collect::<Vec<_>>()
                .as_slice(),
        ));
        self.studio.set_saved_names(ui.get_saved_names());
        self.studio.set_saved_images(ui.get_saved_images());
        self.active_model(ui);
    }
    fn active_model(&self, ui: &App) {
        let index = self.library.iter().position(|m| {
            let a = m.apply(&self.s);
            a.paths() == self.s.paths() && a.studio == self.s.studio
        });
        ui.set_current_model(index.map_or(-1, |i| i as i32));
        ui.set_unsaved(
            index.is_none()
                && (self.s.paths().iter().any(|p| !p.is_empty())
                    || self.s.studio != Default::default()),
        );
    }
    fn images(&mut self, ui: &App) {
        self.studio.set_recording(-1);
        self.studio.set_status("".into());
        self.studio_frames = Default::default();
        self.studio.set_selected(0);
        self.studio.set_tab(0);
        self.studio.set_slot(-1);
        self.engine = studio::Engine::new(&self.s);
        self.animation = Default::default();
        if let Some(layer) = &mut self.stream {
            layer.hide();
        }
        self.active_model(ui);
        self.preview = None;
        self.scaled_frames = Default::default();
        self.overlay.hide();
        ui.set_frames(ModelRc::from(
            self.model
                .frames
                .iter()
                .map(|frame| {
                    if frame.width() == 0 {
                        return slint::Image::default();
                    }
                    let scale = 54.0 / frame.width().max(frame.height()) as f32;
                    let side = |n: u32| ((n as f32 * scale).round() as u32).max(1);
                    model::ui_image(&image::imageops::thumbnail(
                        frame,
                        side(frame.width()),
                        side(frame.height()),
                    ))
                })
                .collect::<Vec<_>>()
                .as_slice(),
        ));
        self.studio.set_pictures(ui.get_frames());
        self.sync_studio();
        ui.set_notice(if !self.model.blink {
            "Настройте моргание в Vively Studio".into()
        } else {
            SharedString::default()
        });
    }
    fn show(&mut self, ui: &App) {
        if self.studio.window().is_visible() {
            self.studio.window().set_minimized(false);
            #[cfg(windows)]
            unsafe {
                SetForegroundWindow(hwnd(&self.studio));
            }
            return;
        }
        self.reload_lists(ui);
        let _ = ui.show();
        ui.window().set_minimized(false);
        self.style(ui);
        #[cfg(windows)]
        unsafe {
            SetForegroundWindow(hwnd(ui));
        }
    }
    #[cfg(windows)]
    fn style(&mut self, ui: &App) {
        let handle = hwnd(ui);
        if !handle.is_null() && handle != self.styled {
            unsafe { win_frame::install(handle, ui.get_frame_width(), ui.get_panel_height()) }
            self.styled = handle;
        }
    }
    #[cfg(target_os = "linux")]
    fn style(&mut self, _: &App) {}
    fn save(&mut self) {
        self.save_at = None;
        if let Err(e) = self.s.save() {
            desktop::alert(&format!("Не удалось сохранить настройки. {e}"))
        }
    }
    fn area(&mut self, now: u64) -> Option<Area> {
        match self.s.anchor.as_str() {
            "ActiveWindow" => {
                desktop::candidate(self.active).and_then(|_| desktop::bounds(self.active))
            }
            "SelectedWindow" => {
                if let Some(target) = &self.selected {
                    if desktop::candidate(target.handle) == Some(target.pid) {
                        return desktop::bounds(target.handle);
                    }
                }
                self.selected = None;
                if now < self.retry_window {
                    return None;
                }
                self.retry_window = now + 1000;
                let options: Vec<_> = desktop::windows()
                    .into_iter()
                    .filter(|w| {
                        if !self.s.selected_executable.is_empty() {
                            w.exe.eq_ignore_ascii_case(&self.s.selected_executable)
                        } else if !self.s.selected_process.is_empty() {
                            Path::new(&w.exe).file_stem().is_some_and(|v| {
                                v.to_string_lossy()
                                    .eq_ignore_ascii_case(&self.s.selected_process)
                            })
                        } else {
                            !self.s.selected_title.is_empty() && self.s.selected_title == w.title
                        }
                    })
                    .collect();
                self.selected = options
                    .iter()
                    .find(|t| t.title == self.s.selected_title || options.len() == 1)
                    .cloned();
                self.selected
                    .as_ref()
                    .and_then(|t| desktop::bounds(t.handle))
            }
            _ => {
                let name = if self.s.anchor == "Free" {
                    &self.s.free_monitor
                } else {
                    &self.s.screen
                };
                self.screens
                    .iter()
                    .find(|(id, _)| id == name)
                    .or(self.screens.first())
                    .map(|(_, a)| *a)
            }
        }
    }
    fn move_model(&mut self, toolbar: &Placement) -> Result<(), String> {
        if self.editor.is_some() {
            return Ok(());
        }
        self.screens = desktop::monitors();
        let area = self
            .area(self.started.elapsed().as_millis() as u64)
            .or_else(|| self.screens.first().map(|s| s.1))
            .ok_or("Монитор недоступен")?;
        let (position, mirror) = area.place(&self.s, &self.model.frames[0], (0, 0));
        let mut edit = Overlay::new(true)?;
        edit.render(&self.model, 0, position, mirror, true)?;
        toolbar.show().map_err(|e| e.to_string())?;
        toolbar.window().set_minimized(false);
        #[cfg(windows)]
        unsafe {
            win_frame::install(hwnd(toolbar), 330, 118);
        }
        self.overlay.hide();
        self.editor = Some(edit);
        Ok(())
    }
    fn finish(&mut self, ui: &App, toolbar: &Placement, save: bool) {
        if let Some(edit) = self.editor.take() {
            if save {
                if let Some(area) = desktop::bounds(edit.hwnd) {
                    self.screens = desktop::monitors();
                    desktop::record(&mut self.s, area, &self.screens, &self.model.frames[0]);
                    self.save();
                }
            }
            drop(edit);
            let _ = toolbar.hide();
            self.sync(ui);
        }
    }
    fn stop_stream(&mut self, ui: &App, note: &str) {
        self.stream = None;
        ui.set_stream_y(0);
        ui.set_streaming(false);
        ui.set_stream_note(note.into());
    }
    fn toggle_stream(&mut self, ui: &App) {
        if self.stream.is_some() {
            self.stop_stream(ui, "");
            return;
        }
        let Some(target) = self.selected.as_ref().filter(|t| {
            self.s.anchor == "SelectedWindow" && desktop::candidate(t.handle) == Some(t.pid)
        }) else {
            ui.set_stream_note("Сначала выберите доступное окно".into());
            return;
        };
        match Overlay::child(target.handle) {
            Ok(layer) if layer.attached(target.handle) => {
                self.overlay.hide();
                self.stream = Some(layer);
                ui.set_streaming(true);
                ui.set_stream_note("".into());
            }
            _ => self.stop_stream(ui, "Не удалось подключиться к окну"),
        }
    }
    fn command(&mut self, ui: &App, bar: &Placement, key: &str, v: i32) -> Result<(), String> {
        let i = v as usize;
        if key == "update" {
            self.updater.click(ui);
            return Ok(());
        }
        if key == "exit" {
            self.save();
            let _ = slint::quit_event_loop();
            return Ok(());
        }
        if key == "finish" {
            self.finish(ui, bar, v != 0);
            return Ok(());
        }
        if self.editor.is_some() {
            let _ = bar.show();
            bar.window().set_minimized(false);
            return Ok(());
        }
        if key == "anchor" || key == "window" || key == "move" {
            self.stop_stream(ui, "");
        }
        match key {
            "studio" => {
                self.open_studio(ui)?;
                return Ok(());
            }
            k if k.starts_with("st-") => {
                self.studio_command(ui, k, v)?;
                return Ok(());
            }
            "stream" => {
                self.toggle_stream(ui);
                return Ok(());
            }
            "settings" | "show" => {
                if key == "settings" {
                    ui.set_picker(-1);
                    ui.set_page(2);
                    if self.studio.window().is_visible() {
                        self.close_studio(ui)?;
                        return Ok(());
                    }
                    ui.set_library_open(false);
                }
                self.show(ui);
                return Ok(());
            }
            "close-action" if (0..=2).contains(&v) => self.s.close_action = v,
            "hide" if self.s.close_action == 1 => {
                ui.window().set_minimized(true);
                return Ok(());
            }
            "hide" => {
                let _ = ui.hide();
                #[cfg(windows)]
                {
                    self.styled = Default::default();
                }
                return Ok(());
            }
            "minimize" => {
                ui.window().set_minimized(true);
                return Ok(());
            }
            "refresh" => {
                self.reload_lists(ui);
                return Ok(());
            }
            "move" => return self.move_model(bar),
            "visible" => self.s.hidden = !self.s.hidden,
            "anchor" if i == 3 && self.s.free_monitor.is_empty() => {
                if let Some(area) = self
                    .area(self.started.elapsed().as_millis() as u64)
                    .or_else(|| self.screens.first().map(|x| x.1))
                {
                    let pos = area.place(&self.s, &self.model.frames[0], (0, 0)).0;
                    desktop::record(&mut self.s, pos, &self.screens, &self.model.frames[0]);
                } else {
                    self.s.anchor = "Free".into();
                }
            }
            "anchor" => {
                self.s.anchor = ANCHORS[i].into();
                if i == 2 {
                    ui.set_page(1);
                    if self.studio.window().is_visible() {
                        self.close_studio(ui)?;
                    } else {
                        self.show(ui);
                    }
                }
            }
            "corner" => {
                if self.s.anchor == "Free" {
                    self.s.screen = self.s.free_monitor.clone();
                    self.s.anchor = "Screen".into();
                }
                self.s.corner = CORNERS[i].into();
            }
            "screen" => {
                self.s.screen = if i == 0 {
                    String::new()
                } else {
                    self.screens[i - 1].0.clone()
                }
            }
            "window" if i > 0 => {
                let target = self.windows[i - 1].clone();
                self.s.selected_title = target.title.clone();
                self.s.selected_executable = target.exe.clone();
                self.s.selected_process = Path::new(&target.exe)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                self.selected = Some(target);
            }
            "input" | "mute" => {
                if key == "mute" {
                    self.s.muted = !self.s.muted
                } else {
                    self.s.microphone = if i == 0 {
                        String::new()
                    } else {
                        self.devices[i].1.clone()
                    }
                }
                self.mic = None;
                self.engine.reset_audio();
                self.retry_audio = 0;
                self.level = 0.;
            }
            "size" => self.s.size = v,
            "margin" => self.s.margin = v,
            "threshold" => {
                self.s.threshold = v;
                self.s.studio.limit = self.s.studio.limit.max(v + 1);
                self.active_model(ui);
            }
            "hold" => self.s.speech_hold = v,
            "mirror" => self.s.mirror_on_left = !self.s.mirror_on_left,
            "blink" => self.s.blink_enabled = !self.s.blink_enabled,
            "shake" => self.s.shake_enabled = !self.s.shake_enabled,
            "interval" => {
                self.s.blink_interval = v;
                self.animation = Animation::default()
            }
            "duration" => self.s.blink_duration = v,
            "amount" => self.s.shake_amount = v,
            "speed" => self.s.shake_speed = v,
            "snapshot" => {
                self.save_model(ui, &ui.get_draft(), &library::root())?;
                ui.set_draft("".into());
            }
            "archive" => {
                let Some(entry) = self.library.get(i) else {
                    return Ok(());
                };
                entry.archive()?;
                self.library.remove(i);
                self.library_list(ui);
            }
            "select-model" => {
                let Some(entry) = self.library.get(i) else {
                    return Ok(());
                };
                let next = entry.apply(&self.s);
                self.model = Model::load(&next)?;
                self.s = next;
                self.images(ui);
                ui.set_library_open(false);
            }
            _ => return Ok(()),
        }
        self.sync(ui);
        self.sync_studio();
        self.save_at = Some(Instant::now() + Duration::from_millis(220));
        Ok(())
    }
    fn audio(&mut self, now: u64) {
        if self.s.muted {
            return;
        }
        if self.mic.is_none() && now >= self.retry_audio {
            self.retry_audio = now + 3000;
            match audio::Mic::open(&self.s.microphone) {
                Ok(mic) => {
                    self.mic = Some(mic);
                    self.last_audio = now;
                    self.mic_error.clear();
                }
                Err(e) => self.mic_error = e,
            }
        }
        if let Some(mic) = &mut self.mic {
            match mic.read(|pcm, rms| self.engine.sample(&self.s, pcm, rms, now)) {
                Ok(Some(level)) => {
                    self.level = level;
                    self.last_audio = now
                }
                Ok(None) if now - self.last_audio < 1000 => self.level = 0.,
                other => {
                    self.mic = None;
                    self.level = 0.;
                    self.retry_audio = now + 3000;
                    self.mic_error = other.err().unwrap_or("Нет данных микрофона".into());
                }
            }
        }
    }
    fn tick(&mut self, ui: &App, bar: &Placement) {
        self.updater.poll(ui);
        if self.save_at.is_some_and(|time| time <= Instant::now()) {
            self.save()
        }
        if let Some(save) = desktop::FINISH.take() {
            self.finish(ui, bar, save)
        }
        let now = self.started.elapsed().as_millis() as u64;
        self.audio(now);
        let frame = self
            .animation
            .frame(&self.s, now, self.level, self.model.blink);
        let state = self.engine.react(&self.s, now, self.level, frame);
        let frame = studio::resolve(&self.s, state);
        self.studio_tick(now, state);
        #[cfg(target_os = "linux")]
        let foreground = desktop::foreground();
        #[cfg(windows)]
        let foreground = unsafe { GetForegroundWindow() };
        let raise = self.active != foreground && desktop::candidate(foreground).is_some();
        if raise {
            self.active = foreground
        }
        // Never follow an automatically re-matched title or a replacement game window.
        if self.stream.as_ref().is_some_and(|layer| {
            self.s.anchor != "SelectedWindow"
                || !self.selected.as_ref().is_some_and(|t| {
                    layer.attached(t.handle) && desktop::candidate(t.handle) == Some(t.pid)
                })
        }) {
            self.stop_stream(ui, "Связь с окном потеряна · режим выключен");
            self.reload_lists(ui);
        }
        let area = match &self.stream {
            Some(layer) => layer.client_area(),
            None => self.area(now),
        };
        let placement = area.map(|a| {
            let (dx, dy) = model::motion(&self.s, now, state);
            let shift = if self.stream.is_some() {
                ui.get_stream_y()
            } else {
                0
            };
            a.place_scaled(
                &self.s,
                &self.model.frames[0],
                (dx, dy + shift),
                model::scale(&self.s, state),
            )
        });
        let editing_flip = self
            .editor
            .as_mut()
            .and_then(|edit| edit.preview_drag(&self.model, &self.screens, self.s.mirror_on_left));
        if ui.window().is_visible() {
            self.style(ui);
            let shown = frame;
            let flip = editing_flip.unwrap_or_else(|| placement.is_some_and(|p| p.1));
            let dpi = ui.window().scale_factor();
            let width = (ui.get_preview_width() * dpi).round() as u32;
            let height = (ui.get_preview_height() * dpi).round() as u32;
            let key = (shown, flip, width, height);
            if ui.get_page() == 0 && self.preview != Some(key) {
                if self.preview.map(|(_, f, w, h)| (f, w, h)) != Some((flip, width, height)) {
                    self.scaled_frames = Default::default();
                }
                self.scaled_frames.resize(self.model.frames.len(), None);
                let image = self.scaled_frames[shown].get_or_insert_with(|| {
                    model::ui_image(&model::preview_pixels(
                        &self.model.frames[shown],
                        width,
                        height,
                        flip,
                    ))
                });
                ui.set_preview(image.clone());

                self.preview = Some(key);
            }
            ui.set_live(studio::label(&self.s, state).into());
            ui.set_scale_percent(model::scale(&self.s, state));
            let (dx, dy) = model::motion(&self.s, now, state);
            ui.set_dx(dx);
            ui.set_dy(dy);
            ui.set_level(self.level);
            ui.set_mic_status(if self.s.muted {
                "Микрофон выключен".into()
            } else if !self.mic_error.is_empty() {
                self.mic_error.clone().into()
            } else {
                format!("Уровень · {:.1} % RMS", self.level * 100.).into()
            });
        }
        let layer = self.stream.as_mut().unwrap_or(&mut self.overlay);
        if self.s.hidden || self.editor.is_some() {
            layer.hide();
            return;
        }
        if let Some((pos, flip)) = placement {
            if layer.render(&self.model, frame, pos, flip, raise).is_err() {
                layer.hide();
                if self.stream.is_some() {
                    self.stop_stream(ui, "Ошибка вывода · обычный режим");
                }
            }
        } else {
            layer.hide()
        }
    }
}
#[cfg(windows)]
fn run() -> Result<(), String> {
    let commands = taskbar::Commands::new()?;
    let ui = App::new().map_err(|e| e.to_string())?;
    unsafe {
        let mut work: RECT = std::mem::zeroed();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0) != 0 {
            let dpi = windows_sys::Win32::UI::HiDpi::GetDpiForSystem().max(96) as i32;
            ui.set_panel_height((((work.bottom - work.top) * 96 / dpi) - 12).clamp(440, 760));
        }
    }
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    let menu = ui::TrayPanel::new().map_err(|e| e.to_string())?;
    let bar = Placement::new().map_err(|e| e.to_string())?;
    let logo = image::load_from_memory(include_bytes!(concat!(env!("OUT_DIR"), "/vively.png")))
        .map_err(|e| e.to_string())?
        .into_rgba8();
    let logo = model::ui_image(&logo);
    ui.set_logo(logo.clone());
    bar.set_logo(logo);
    let settings_logo = image::load_from_memory(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/settings-logo.png"
    )))
    .map_err(|e| e.to_string())?
    .into_rgba8();
    let mut logo_size = 0;
    let mut state = State::new()?;
    state.library_list(&ui);
    state.images(&ui);
    state.reload_lists(&ui);
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
    let tray = TrayIconBuilder::new()
        .with_tooltip("Vively")
        .with_menu_on_right_click(false)
        .with_menu_on_left_click(false)
        .with_icon(Icon::from_resource(1, Some((size, size))).map_err(|e| e.to_string())?)
        .build()
        .map_err(|e| e.to_string())?;
    if state.s.close_action != 0 {
        let _ = tray.set_visible(false);
    }
    let mut tray = Some(tray);
    let (sender, receiver) = bind(&state, &ui, &bar);
    let from_tray = sender.clone();
    let weak_menu = menu.as_weak();
    menu.on_command(move |key, v| {
        if let Some(menu) = weak_menu.upgrade() {
            if !matches!(key.as_str(), "visible" | "mute") {
                let _ = menu.hide();
            }
        }
        if key != "dismiss" {
            let _ = from_tray.send((key.into(), v));
        }
    });
    let timer = Timer::default();
    let weak = ui.as_weak();
    let mut last_refresh = Instant::now();
    let mut opened = Instant::now();
    state.show(&ui);
    if !cfg!(test) {
        let key = taskbar::argument();
        if std::env::args_os().nth(1).is_some() {
            let _ = sender.send(((if key == "show" { "settings" } else { key }).into(), 0));
        }
        std::thread::spawn(|| {
            if let Ok(exe) = std::env::current_exe() {
                if let Err(e) = taskbar::set_tasks(&exe) {
                    eprintln!("Jump List: {e}");
                }
            }
        });
    }
    #[cfg(test)]
    let mut step = 0;
    timer.start(TimerMode::Repeated, Duration::from_millis(30), move || {
        let Some(ui) = weak.upgrade() else { return };
        for key in commands.pending() {
            let _ = sender.send(((if key == "show" { "settings" } else { key }).into(), 0));
        }
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            match event {
                TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => {
                    let _ = sender.send(("show".into(), 0));
                }
                TrayIconEvent::Click {
                    button: MouseButton::Right,
                    button_state: MouseButtonState::Up,
                    position,
                    ..
                } => {
                    if menu.window().is_visible() {
                        let _ = menu.hide();
                    } else if state.editor.is_some() {
                        let _ = sender.send(("show".into(), 0));
                    } else {
                        if let Err(e) = tray::show(&menu, &ui, position.x as i32, position.y as i32)
                        {
                            desktop::alert(&e);
                        }
                        opened = Instant::now();
                    }
                }
                _ => {}
            }
        }
        if menu.window().is_visible()
            && opened.elapsed() > Duration::from_millis(180)
            && unsafe { GetForegroundWindow() } != hwnd(&menu)
        {
            let _ = menu.hide();
        }
        while let Ok((key, value)) = receiver.try_recv() {
            let key = if key == "hide" && state.s.close_action == 2 {
                "exit".to_string()
            } else {
                key
            };
            if key == "exit" {
                drop(tray.take());
            }
            let old_action = state.s.close_action;
            if let Err(e) = state.command(&ui, &bar, &key, value) {
                desktop::alert(&e)
            }
            if menu.window().is_visible() {
                tray::sync(&menu, &ui);
            }
            if old_action != state.s.close_action {
                if let Some(icon) = &tray {
                    let _ = icon.set_visible(state.s.close_action == 0);
                }
            }
        }
        if last_refresh.elapsed() > Duration::from_secs(2) {
            let screens = desktop::monitors();
            if screens != state.screens {
                state.reload_lists(&ui);
            }
            last_refresh = Instant::now();
        }
        let size = (28.0 * ui.window().scale_factor()).round() as u32;
        if size != logo_size {
            ui.set_settings_logo(model::ui_image(&model::preview_pixels(
                &settings_logo,
                size,
                size,
                false,
            )));
            logo_size = size;
        }
        state.tick(&ui, &bar);
        #[cfg(test)]
        {
            step += 1;
            if step == 82 {
                ui.window()
                    .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                        position: slint::LogicalPosition::new(
                            330.,
                            ui.get_panel_height() as f32 / 2. - 120.,
                        ),
                    });
            }
            if step % 10 == 0 {
                let page = step / 10 - 1;
                let snapshot = ui.window().take_snapshot().unwrap();
                image::save_buffer(
                    format!("target/page-{page}.png"),
                    snapshot.as_bytes(),
                    snapshot.width(),
                    snapshot.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
                if page == 6 {
                    return;
                } else if page == 7 {
                    if ui.get_panel_height() >= 750 {
                        tests::click(&ui, 90., 605.);
                        assert!(ui.get_library_open());
                    } else {
                        ui.set_library_open(true);
                    }
                    ui.set_saved_names(strings(["Лис".into(), "Вечер".into()]));
                    ui.set_saved_images(ui.get_frames());
                    ui.set_current_model(0);
                } else if page == 8 {
                    ui.set_library_open(false);
                    ui.set_page(1);
                    ui.set_flags(ModelRc::from(&[false, false, false, false, false][..]));
                    state.move_model(&bar).unwrap();
                } else if page == 9 {
                    for handle in [hwnd(&ui), hwnd(&bar)] {
                        unsafe {
                            for kind in [ICON_SMALL, ICON_BIG] {
                                assert_ne!(
                                    SendMessageW(handle, WM_GETICON, kind as usize, 0),
                                    0,
                                    "window icon {kind}"
                                );
                            }
                            let mut window: RECT = std::mem::zeroed();
                            let mut client: RECT = std::mem::zeroed();
                            assert_ne!(GetWindowRect(handle, &mut window), 0);
                            assert_ne!(GetClientRect(handle, &mut client), 0);
                            assert_eq!(window.bottom - window.top, client.bottom - client.top);
                        }
                    }
                    let shot = bar.window().take_snapshot().unwrap();
                    image::save_buffer(
                        "target/page-10.png",
                        shot.as_bytes(),
                        shot.width(),
                        shot.height(),
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                    state.finish(&ui, &bar, false);
                    state.library_list(&ui);
                    tray::show(&menu, &ui, 400, 500).unwrap();
                    opened = Instant::now();
                } else if (10..=12).contains(&page) {
                    let shot = menu.window().take_snapshot().unwrap();
                    image::save_buffer(
                        format!("target/tray-{}.png", page - 10),
                        shot.as_bytes(),
                        shot.width(),
                        shot.height(),
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                    if page == 10 {
                        tests::check_round_menu(hwnd(&menu));
                        tests::click(&menu, 100., 152.);
                        assert_eq!(menu.get_panel(), 1);
                        opened = Instant::now();
                        return;
                    }
                    if page == 11 {
                        tests::click(&menu, 90., 23.);
                        assert_eq!(menu.get_panel(), 0);
                        tests::click(&menu, 90., 34.);
                        assert_eq!(menu.get_panel(), 3);
                        opened = Instant::now();
                        return;
                    }
                    // Exercise the real menu callback with a temporary library.
                    let base = std::path::PathBuf::from("target").join(format!(
                        "tray-test-{}",
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_nanos()
                    ));
                    state.library =
                        vec![library::snapshot(&base, "Test", &Settings::default()).unwrap()];
                    state.library_list(&ui);
                    tray::sync(&menu, &ui);
                    menu.set_unsaved(false);
                    ui.hide().unwrap();
                    tests::click(&menu, 90., 74.);
                    let (key, index) = receiver.try_recv().unwrap();
                    assert_eq!((key.as_str(), index), ("select-model", 0));
                    state.command(&ui, &bar, &key, index).unwrap();
                    state.save_at = None;
                    assert_eq!(ui.get_current_model(), 0);
                    assert!(!ui.window().is_visible());
                    assert!(!menu.window().is_visible());
                    println!(
                        "Mic open: {}, frames: {}, screens: {}",
                        state.mic.is_some(),
                        state.model.frames.len(),
                        state.screens.len()
                    );
                    println!("Tray rect: {:?}", tray.as_ref().and_then(|t| t.rect()));
                    drop(tray.take());
                    slint::quit_event_loop().unwrap();
                } else if page == 2 || page == 3 {
                    tests::click(
                        &ui,
                        if page == 2 { 190. } else { 316. },
                        ui.get_panel_height() as f32 - 30.,
                    );
                    assert_eq!(ui.get_page(), page - 1);
                } else if page == 4 {
                    tests::click(&ui, 90., 160.);
                    assert_eq!(ui.get_picker(), 4);
                } else if page == 5 {
                    ui.set_picker(-1);
                    tests::click(&ui, 46., ui.get_panel_height() as f32 - 30.);
                    assert_eq!(ui.get_page(), 0);
                } else {
                    tests::click(
                        &ui,
                        63.0 + 126.0 * (page + 1) as f32,
                        ui.get_panel_height() as f32 - 30.,
                    );
                    assert_eq!(ui.get_page(), page + 1);
                }
            }
        }
    });
    slint::run_event_loop_until_quit().map_err(|e| e.to_string())
}
#[cfg(all(test, windows))]
#[path = "linux/pixels.rs"]
mod linux_pixels;
#[cfg(all(test, windows))]
mod tests;
#[cfg(windows)]
fn main() {
    model::portable::handle_import();
    unsafe {
        // Keep the legacy mutex: both versions use the same profile.
        let instance = CreateMutexW(std::ptr::null(), 0, w!("Local\\CornerTuber"));
        if instance.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            if !instance.is_null() {
                CloseHandle(instance);
            }
            if taskbar::send(taskbar::argument()) {
                return;
            }
            desktop::alert(
                "Уже запущена другая версия приложения. Завершите её перед запуском Vively.",
            );
            return;
        }
        if taskbar::argument() == "exit" {
            CloseHandle(instance);
            return;
        }
        if let Err(e) = run() {
            desktop::alert(&e)
        }
        CloseHandle(instance);
    }
}

type CommandMessage = (String, i32);
fn bind(
    state: &State,
    ui: &App,
    bar: &Placement,
) -> (mpsc::Sender<CommandMessage>, mpsc::Receiver<CommandMessage>) {
    let (sender, receiver) = mpsc::channel::<(String, i32)>();
    let send_studio = sender.clone();
    state.studio.on_action(move |key, v| {
        let _ = send_studio.send((format!("st-{key}"), v));
    });
    let close_studio = sender.clone();
    state.studio.window().on_close_requested(move || {
        let _ = close_studio.send(("st-close".into(), 0));
        CloseRequestResponse::KeepWindowShown
    });
    let action = sender.clone();
    ui.on_action(move |key| {
        let _ = action.send((key.into(), 0));
    });
    let change = sender.clone();
    ui.on_change(move |key, v| {
        let _ = change.send((key.into(), v));
    });
    let close = sender.clone();
    ui.window().on_close_requested(move || {
        let _ = close.send(("hide".into(), 0));
        CloseRequestResponse::KeepWindowShown
    });
    let finish = sender.clone();
    let weak_bar = bar.as_weak();
    bar.on_minimize(move || {
        if let Some(bar) = weak_bar.upgrade() {
            bar.window().set_minimized(true);
        }
    });
    bar.on_finish(move |value| {
        let _ = finish.send(("finish".into(), value as i32));
    });
    bar.window().on_close_requested(|| {
        desktop::FINISH.set(Some(false));
        CloseRequestResponse::HideWindow
    });
    (sender, receiver)
}
