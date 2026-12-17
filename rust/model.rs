use image::{imageops, RgbaImage};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};

pub const ANCHORS: [&str; 4] = ["Screen", "ActiveWindow", "SelectedWindow", "Free"];
pub const SLOTS: usize = 15;
pub const CORNERS: [&str; 4] = ["TopLeft", "TopRight", "BottomLeft", "BottomRight"];

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Settings {
    pub studio: StudioConfig,
    pub voice_samples: Vec<String>,
    pub close_action: i32,
    pub auto_check: bool,
    pub anchor: String,
    pub corner: String,
    pub screen: String,
    pub free_monitor: String,
    pub free_x: f64,
    pub free_y: f64,
    pub selected_title: String,
    pub selected_executable: String,
    pub selected_process: String,
    pub microphone: String,
    pub idle_png: String,
    pub talking_png: String,
    pub blink_png: String,
    pub size: i32,
    pub margin: i32,
    pub threshold: i32,
    pub speech_hold: i32,
    pub blink_interval: i32,
    pub blink_duration: i32,
    pub shake_amount: i32,
    pub shake_speed: i32,
    pub hidden: bool,
    pub muted: bool,
    pub mirror_on_left: bool,
    pub blink_enabled: bool,
    pub shake_enabled: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            studio: Default::default(),
            voice_samples: vec![],
            close_action: 1,
            auto_check: true,
            anchor: "Screen".into(),
            corner: "BottomRight".into(),
            screen: String::new(),
            free_monitor: String::new(),
            free_x: 0.,
            free_y: 0.,
            selected_title: String::new(),
            selected_executable: String::new(),
            selected_process: String::new(),
            microphone: String::new(),
            idle_png: String::new(),
            talking_png: String::new(),
            blink_png: String::new(),
            size: 220,
            margin: 12,
            threshold: 3,
            speech_hold: 180,
            blink_interval: 5,
            blink_duration: 150,
            shake_amount: 3,
            shake_speed: 9,
            hidden: false,
            muted: false,
            mirror_on_left: false,
            blink_enabled: true,
            shake_enabled: true,
        }
    }
}
#[cfg(windows)]
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
#[cfg(windows)]
pub fn text(s: &[u16]) -> String {
    String::from_utf16_lossy(s.split(|c| *c == 0).next().unwrap_or_default())
}
#[cfg(windows)]
pub fn system_directory() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("CornerTuber")
}
#[cfg(target_os = "linux")]
pub fn system_directory() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").expect("HOME")).join(".config"))
        .join("vively")
}
#[path = "portable.rs"]
pub mod portable;
pub fn directory() -> PathBuf {
    portable::root().clone()
}
impl Settings {
    pub fn load() -> Result<Self, String> {
        Self::read_from(&directory(), true)
    }
    pub(super) fn read_from(dir: &std::path::Path, portable: bool) -> Result<Self, String> {
        let mut path = dir.join(if portable {
            "settings.xml"
        } else {
            "settings-rust.xml"
        });
        if !portable && !path.exists() {
            path = dir.join("settings.xml")
        }
        if !path.exists() {
            return Ok(Self::default());
        }
        let xml = fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut s: Self = quick_xml::de::from_str(xml.trim_start_matches('\u{feff}'))
            .map_err(|e| e.to_string())?;
        if s.close_action != 2 {
            s.close_action = 1;
        }
        s.size = s.size.clamp(48, 800);
        s.margin = s.margin.clamp(0, 100);
        s.threshold = s.threshold.clamp(1, 30);
        s.studio.limit = s.studio.limit.clamp(s.threshold + 1, 100);
        s.studio.hold = s.studio.hold.clamp(0, 1500);
        s.studio.sleep = s.studio.sleep.clamp(1, 3600);
        s.studio.force = s.studio.force.clamp(0, 32);
        s.studio.extra.resize(SLOTS - 3, String::new());
        s.speech_hold = s.speech_hold.clamp(0, 1200);
        s.blink_interval = s.blink_interval.clamp(1, 20);
        s.blink_duration = s.blink_duration.clamp(60, 500);
        s.shake_amount = s.shake_amount.clamp(0, 32);
        s.shake_speed = s.shake_speed.clamp(1, 20);
        if portable {
            portable::resolve(&mut s, dir)?;
        }
        Ok(s)
    }
    pub fn save(&self) -> Result<(), String> {
        portable::save(self, portable::root())
    }
    fn write_to(&self, dir: &std::path::Path, file: &str) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let temp = dir.join("settings-rust.tmp");
        let target = dir.join(file);
        let xml = quick_xml::se::to_string(self).map_err(|e| e.to_string())?;
        fs::write(&temp, xml).map_err(|e| e.to_string())?;
        #[cfg(target_os = "linux")]
        fs::rename(&temp, &target).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        if unsafe {
            MoveFileExW(
                wide(&temp.to_string_lossy()).as_ptr(),
                wide(&target.to_string_lossy()).as_ptr(),
                MOVEFILE_REPLACE_EXISTING,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    }
    pub fn uses_default_model(&self) -> bool {
        self.idle_png.is_empty() && self.talking_png.is_empty()
    }
    pub fn has_sleep_frame(&self) -> bool {
        self.uses_default_model() || !self.paths()[4].is_empty()
    }
    pub fn paths(&self) -> [&str; SLOTS] {
        std::array::from_fn(|i| match i {
            0 => self.idle_png.as_str(),
            1 => &self.talking_png,
            2 => &self.blink_png,
            _ => self.studio.extra.get(i - 3).map_or("", String::as_str),
        })
    }
    pub fn set_path(&mut self, index: usize, path: String) {
        match index {
            0 => self.idle_png = path,
            1 => self.talking_png = path,
            2 => self.blink_png = path,
            _ => {
                self.studio.extra.resize(SLOTS - 3, String::new());
                self.studio.extra[index - 3] = path;
            }
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Reaction {
    pub name: String,
    pub png: String,
    pub enabled: bool,
    pub trigger: i32,
    pub threshold: i32,
    pub seconds: i32,
    pub hold: i32,
    pub shake: i32,
    pub scale: i32,
    pub source: usize,
}
impl Default for Reaction {
    fn default() -> Self {
        Self {
            name: "Новая реакция".into(),
            png: String::new(),
            enabled: true,
            trigger: 0,
            threshold: 55,
            seconds: 60,
            hold: 400,
            shake: 6,
            scale: 100,
            source: 1,
        }
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StudioConfig {
    pub reactions: Vec<Reaction>,
    pub scales: Vec<i32>,
    pub shakes: Vec<i32>,
    pub sleep_enabled: bool,
    pub extra: Vec<String>,
    pub limit: i32,
    pub hold: i32,
    pub sleep: i32,
    pub force: i32,
    #[serde(deserialize_with = "read_lip_mode")]
    pub lip: i32,
    pub cry: bool,
    pub motion: bool,
    pub decoration: bool,
    pub layered: bool,
}
// Both library entries and settings can contain the retired automatic mode (3).
fn read_lip_mode<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
    Ok(i32::deserialize(d)?.clamp(0, 2))
}
impl Default for StudioConfig {
    fn default() -> Self {
        Self {
            extra: vec![String::new(); SLOTS - 3],
            reactions: vec![],
            scales: vec![],
            shakes: vec![],
            sleep_enabled: true,
            limit: 35,
            hold: 400,
            sleep: 60,
            force: 8,
            lip: 0,
            cry: true,
            motion: false,
            decoration: true,
            layered: false,
        }
    }
}
pub struct Model {
    pub frames: Vec<RgbaImage>,
    pub blink: bool,
}
impl Model {
    pub fn load(s: &Settings) -> Result<Self, String> {
        let defaults: [&[u8]; 5] = [
            include_bytes!("../default/Idle.PNG"),
            include_bytes!("../default/Talking.PNG"),
            include_bytes!("../default/Blink.PNG"),
            include_bytes!("../default/Scream.PNG"),
            include_bytes!("../default/Sleep.PNG"),
        ];
        let paths = s.paths();
        let builtin = s.uses_default_model();
        let mut frames = Vec::new();
        for (i, path) in paths
            .iter()
            .copied()
            .chain(s.studio.reactions.iter().map(|r| r.png.as_str()))
            .enumerate()
        {
            if i >= 3 && path.is_empty() && !(builtin && i < defaults.len()) {
                frames.push(RgbaImage::default());
                continue;
            }
            let file = if path.is_empty() {
                if i == 1 {
                    paths[0]
                } else if !paths[0].is_empty() {
                    paths[0]
                } else {
                    paths[1]
                }
            } else {
                path
            };
            let frame = if file.is_empty() {
                image::load_from_memory(defaults[i])
                    .map_err(|e| format!("Встроенный кадр {i}: {e}"))?
                    .into_rgba8()
            } else {
                let mut reader =
                    image::ImageReader::open(file).map_err(|e| format!("{file}: {e}"))?;
                reader.set_format(image::ImageFormat::Png);
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(4096);
                limits.max_image_height = Some(4096);
                reader.limits(limits);
                reader
                    .decode()
                    .map_err(|e| format!("{file}: {e}"))?
                    .into_rgba8()
            };
            frames.push(frame);
        }
        let accessory = std::mem::take(&mut frames[10]);
        if s.studio.layered {
            for i in 5..SLOTS {
                if frames[i].width() == 0 {
                    continue;
                }
                let mut composite = frames[0].clone();
                if frames[i].dimensions() != composite.dimensions() {
                    return Err("Размер слоя рта должен совпадать с PNG тишины".into());
                }
                imageops::overlay(&mut composite, &frames[i], 0, 0);
                frames[i] = composite;
            }
        }
        let w = frames.iter().map(|f| f.width()).max().unwrap();
        let h = frames.iter().map(|f| f.height()).max().unwrap();
        if w as u64 * h as u64 * frames.iter().filter(|f| f.width() > 0).count() as u64
            > 200_000_000
        {
            return Err(
                "Для этих кадров требуется слишком много памяти. Уменьшите разрешение PNG.".into(),
            );
        }
        if s.studio.decoration && accessory.width() > 0 {
            if accessory.dimensions() != (w, h) {
                return Err("Размер аксессуара должен совпадать с холстом модели".into());
            }
            for f in &mut frames {
                if f.width() == 0 {
                    continue;
                }
                let mut canvas = RgbaImage::new(w, h);
                imageops::replace(
                    &mut canvas,
                    f,
                    ((w - f.width()) / 2).into(),
                    (h - f.height()).into(),
                );
                imageops::overlay(&mut canvas, &accessory, 0, 0);
                *f = canvas;
            }
        }
        let (mut l, mut t, mut r, mut b) = (w, h, 0, 0);
        for f in &frames {
            let (dx, dy) = ((w - f.width()) / 2, h - f.height());
            for (x, y, p) in f.enumerate_pixels() {
                if p[3] != 0 {
                    l = l.min(x + dx);
                    r = r.max(x + dx + 1);
                    t = t.min(y + dy);
                    b = b.max(y + dy + 1)
                }
            }
        }
        if r == 0 {
            return Err("Все кадры полностью прозрачны".into());
        }
        for f in &mut frames {
            if f.width() == 0 {
                continue;
            }
            let mut out = RgbaImage::new(r - l, b - t);
            imageops::replace(
                &mut out,
                f,
                ((w - f.width()) / 2) as i64 - l as i64,
                (h - f.height()) as i64 - t as i64,
            );
            *f = out;
        }
        Ok(Self {
            frames,
            blink: builtin || !paths[2].is_empty(),
        })
    }
}
// Resize directly to the physical preview bounds. Filtering premultiplied
// channels keeps invisible RGB values from bleeding into the outline.
pub fn preview_pixels(source: &RgbaImage, w: u32, h: u32, flip: bool) -> RgbaImage {
    let scale = (w as f64 / source.width() as f64).min(h as f64 / source.height() as f64);
    let side = |n: u32| ((n as f64 * scale).round() as u32).max(1);
    let mut pixels = source.clone();
    for p in pixels.pixels_mut() {
        let alpha = p[3] as u16;
        for channel in &mut p.0[..3] {
            *channel = ((*channel as u16 * alpha + 127) / 255) as u8;
        }
    }
    let mut scaled = imageops::resize(
        &pixels,
        side(source.width()),
        side(source.height()),
        imageops::FilterType::Lanczos3,
    );
    for p in scaled.pixels_mut() {
        let alpha = p[3] as u32;
        if alpha > 0 && alpha < 255 {
            for channel in &mut p.0[..3] {
                *channel = ((*channel as u32 * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    if flip {
        imageops::flip_horizontal_in_place(&mut scaled);
    }
    scaled
}
pub fn ui_image(f: &RgbaImage) -> slint::Image {
    slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
        f.as_raw(),
        f.width(),
        f.height(),
    ))
}
#[derive(Default)]
pub struct Animation {
    speech_until: u64,
    next_blink: u64,
    blink_until: u64,
    seed: u32,
}
impl Animation {
    pub fn frame(&mut self, s: &Settings, time: u64, level: f32, can_blink: bool) -> usize {
        let threshold = s.threshold as f32
            * if time < self.speech_until {
                0.0065
            } else {
                0.01
            };
        if level >= threshold {
            self.speech_until = time + s.speech_hold as u64 + 1;
        }
        if s.muted {
            self.speech_until = 0
        }
        if time < self.speech_until || !can_blink || !s.blink_enabled {
            self.next_blink = 0;
            self.blink_until = 0;
            return usize::from(time < self.speech_until);
        }
        if time >= self.next_blink {
            if self.next_blink != 0 {
                self.blink_until = time + s.blink_duration as u64;
            }
            self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
            self.next_blink = time.max(self.blink_until)
                + s.blink_interval as u64 * (750 + (self.seed % 501) as u64);
        }
        if time < self.blink_until {
            2
        } else {
            0
        }
    }
}
pub fn scale(s: &Settings, frame: usize) -> i32 {
    if frame >= SLOTS {
        s.studio.reactions[frame - SLOTS].scale
    } else {
        s.studio
            .scales
            .get(if frame >= 5 { 1 } else { frame })
            .copied()
            .unwrap_or(100)
    }
    .clamp(75, 130)
}
pub fn amplitude(s: &Settings, frame: usize) -> i32 {
    if frame >= SLOTS {
        return s.studio.reactions[frame - SLOTS].shake.clamp(0, 32);
    }
    if frame == 3 && s.studio.motion {
        s.studio.force
    } else if (frame == 1 || frame == 3 || frame >= 5) && s.shake_enabled {
        s.shake_amount
    } else {
        s.studio.shakes.get(frame).copied().unwrap_or(0)
    }
}
pub fn motion(s: &Settings, time: u64, frame: usize) -> (i32, i32) {
    let amount = amplitude(s, frame);
    if amount == 0 {
        return (0, 0);
    }
    let phase = time as f64 * s.shake_speed as f64 / 1000.;
    let axis = |seed: u32| {
        let sample = |n: u32| {
            let h = n.wrapping_add(seed).wrapping_mul(0x9E3779B9);
            let h = (h ^ (h >> 16)).wrapping_mul(0x85EBCA6B);
            (h ^ (h >> 13)) as f64 / u32::MAX as f64 * 2. - 1.
        };
        let t = phase.fract();
        let k = t * t * (3. - 2. * t);
        let n = phase as u32;
        ((sample(n) * (1. - k) + sample(n.wrapping_add(1)) * k) * amount as f64).round() as i32
    };
    (axis(13), axis(97))
}
