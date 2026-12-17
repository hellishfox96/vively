#[cfg(test)]
#[test]
fn match_trained_spectra() {
    let tone = |n: f32| {
        (0..960)
            .map(|i| (10000. * (std::f32::consts::TAU * n * i as f32 / 960.).sin()) as i16)
            .collect::<Vec<_>>()
    };
    let mut s = Settings::default();
    s.studio.lip = 2;
    s.voice_samples = [8., 40., 12., 16., 20., 4., 80., 140., 100.]
        .map(|n| {
            features(&tone(n))
                .iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .to_vec();
    let mut engine = Engine::new(&s);
    for (i, n) in [8., 40., 12., 16., 20., 4., 80., 140., 100.]
        .into_iter()
        .enumerate()
    {
        let t = 100 * (i as u64 + 1);
        let id = [5, 6, 7, 8, 9, 11, 12, 13, 14][i];
        engine.sample(&s, &tone(n), 0.2, t);
        assert_eq!(engine.react(&s, t, 0.2, 1), id);
    }
}
#[cfg(test)]
#[test]
fn legacy_speech_profiles() {
    let mut s = Settings::default();
    s.studio.lip = 3;
    s.set_path(14, "sh.png".into());
    s.voice_samples = vec!["0.5 ".repeat(32); 5];
    let xml = quick_xml::se::to_string(&s).unwrap();
    let loaded: Settings = quick_xml::de::from_str(&xml).unwrap();
    assert_eq!(loaded.studio.lip, 2);
    let engine = Engine::new(&loaded);
    assert_eq!(engine.profiles.iter().flatten().count(), 5);
    assert_eq!(engine.next_sound(&loaded), 14);
    assert_eq!(resolve(&loaded, 14), 14);
}
use super::*;
// Profile order is persisted. Slot 10 is the accessory, never a speech frame.
const SOUND_SLOTS: [usize; 9] = [5, 6, 7, 8, 9, 11, 12, 13, 14];
const BANDS: usize = 48;
type Spectrum = [f32; BANDS];

// 20 ms at 48 kHz. Keep the original 32 vowel bands and add 16 wider
// bands up to 8.1 kHz to distinguish fricatives such as С and Ш.
fn features(samples: &[i16]) -> Spectrum {
    let mut bands = [0f32; BANDS];
    for bin in 2..162 {
        let c = 2. * (std::f32::consts::TAU * bin as f32 / 960.).cos();
        let (mut a, mut b) = (0., 0.);
        for &sample in samples {
            let x = sample as f32 / 32768. + c * a - b;
            b = a;
            a = x;
        }
        let band = if bin < 66 {
            (bin - 2) / 2
        } else {
            32 + (bin - 66) / 6
        };
        bands[band] += (a * a + b * b - c * a * b).max(0.);
    }
    let sum = bands.iter().sum::<f32>().max(1e-8);
    bands.map(|x| (1. + 1000. * x / sum).ln())
}
fn profile(s: &str) -> Option<Spectrum> {
    let mut values = s
        .split_whitespace()
        .map(str::parse::<f32>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if values.len() == 32 {
        values.resize(BANDS, 0.);
    }
    if values.iter().all(|v| v.is_finite()) {
        values.try_into().ok()
    } else {
        None
    }
}
struct Training {
    idx: usize,
    until: u64,
    count: u32,
    sum: Spectrum,
}
pub struct Engine {
    last_voice: u64,
    held: Vec<u64>,
    manual: Option<usize>,
    cry_until: u64,
    sound_frame: usize,
    updated: u64,
    profiles: [Option<Spectrum>; SOUND_SLOTS.len()],
    training: Option<Training>,
}
impl Engine {
    fn next_sound(&self, s: &Settings) -> usize {
        let paths = s.paths();
        let i = (0..SOUND_SLOTS.len())
            .min_by_key(|&i| (self.profiles[i].is_some(), paths[SOUND_SLOTS[i]].is_empty()))
            .unwrap();
        SOUND_SLOTS[i]
    }
    pub(super) fn begin_training(&mut self, idx: usize, now: u64) {
        self.training = Some(Training {
            idx,
            until: now + 2000,
            count: 0,
            sum: [0.; BANDS],
        });
    }
    pub fn new(s: &Settings) -> Self {
        Self {
            last_voice: 0,
            held: vec![],
            manual: None,
            cry_until: 0,
            sound_frame: 1,
            updated: 0,
            training: None,
            profiles: std::array::from_fn(|i| s.voice_samples.get(i).and_then(|v| profile(v))),
        }
    }
    pub fn reset_audio(&mut self) {
        self.updated = 0;
        self.sound_frame = 1;
        self.cry_until = 0;
        self.held.clear();
    }
    pub fn sample(&mut self, s: &Settings, samples: &[i16], rms: f32, now: u64) {
        if rms < s.threshold as f32 / 100. {
            return;
        }
        let classify = s.studio.lip == 2
            && self.profiles.iter().flatten().count() >= 2
            && now >= self.updated + 40;
        if !classify && self.training.is_none() {
            return;
        }
        let spectrum = features(samples);
        if let Some(t) = &mut self.training {
            if now <= t.until {
                for (sum, v) in t.sum.iter_mut().zip(spectrum) {
                    *sum += v;
                }
                t.count += 1;
            }
        }
        if !classify {
            return;
        }
        self.updated = now;
        self.sound_frame = self
            .profiles
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let d = p
                    .as_ref()?
                    .iter()
                    .zip(spectrum)
                    .map(|(x, y)| (x - y).powi(2))
                    .sum::<f32>();
                Some((SOUND_SLOTS[i], d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(1, |p| p.0);
    }
    pub fn react(&mut self, s: &Settings, now: u64, level: f32, base: usize) -> usize {
        let cfg = &s.studio;
        if s.muted || !cfg.cry {
            self.cry_until = 0
        } else if level * 100. >= cfg.limit.max(s.threshold + 1) as f32 {
            self.cry_until = now + cfg.hold.clamp(0, 1500) as u64 + 1;
        }
        if self.last_voice == 0 || base == 1 || now < self.cry_until {
            self.last_voice = now;
        }
        let mut loud = if now < self.cry_until {
            Some((cfg.limit, 3))
        } else {
            None
        };
        let mut quiet = None;
        let silent = now.saturating_sub(self.last_voice) / 1000;
        if cfg.sleep_enabled && s.has_sleep_frame() && silent >= cfg.sleep.clamp(1, 3600) as u64 {
            quiet = Some((cfg.sleep, 4))
        }
        self.held.resize(cfg.reactions.len(), 0);
        for (i, r) in cfg.reactions.iter().enumerate() {
            let id = i + model::SLOTS;
            if !r.enabled {
                self.held[i] = 0;
                continue;
            }
            if r.trigger == 3 && self.manual == Some(id) {
                return id;
            }
            match r.trigger {
                0 if !s.muted => {
                    if level * 100. >= r.threshold as f32 {
                        self.held[i] = now + 1 + r.hold.clamp(0, 1500) as u64;
                    }
                    if now < self.held[i] {
                        loud = loud.max(Some((r.threshold, id)))
                    }
                }
                1 if silent >= r.seconds.clamp(1, 3600) as u64 => {
                    quiet = quiet.max(Some((r.seconds, id)))
                }
                2 if base == 1 => loud = loud.max(Some((0, id))),
                _ => {}
            }
        }
        if let Some((_, id)) = loud {
            return id;
        }
        if base != 1 {
            return quiet.map_or(base, |(_, id)| id);
        }
        match cfg.lip {
            1 => {
                if level * 100. >= s.threshold as f32 {
                    let amount = (level * 100. - s.threshold as f32)
                        / (cfg.limit - s.threshold).max(1) as f32;
                    self.sound_frame = if amount < 0.15 {
                        8
                    } else if amount < 0.35 {
                        7
                    } else if amount < 0.55 {
                        6
                    } else if amount < 0.75 {
                        9
                    } else {
                        5
                    };
                }
                self.sound_frame
            }
            2 => self.sound_frame,
            _ => 1,
        }
    }
}
pub fn resolve(s: &Settings, index: usize) -> usize {
    if index >= model::SLOTS {
        let r = &s.studio.reactions[index - model::SLOTS];
        return if r.png.is_empty() {
            resolve(s, r.source.min(4))
        } else {
            index
        };
    }
    if index == 10 {
        return 0;
    }
    if matches!(index, 3 | 4) && s.uses_default_model() {
        return index;
    }
    if index >= 3 && s.paths()[index].is_empty() {
        let fallback = match index {
            4 | 11 => 0,
            12 | 13 => 7,
            14 => 8,
            _ => 1,
        };
        return if fallback >= 5 && s.paths()[fallback].is_empty() {
            1
        } else {
            fallback
        };
    }
    index
}

const LABELS: [&str; 15] = [
    "Тишина",
    "Речь",
    "Моргание",
    "Крик",
    "Сон",
    "А",
    "О",
    "И",
    "У",
    "Э",
    "Аксессуар",
    "М",
    "Ф",
    "С",
    "Ш",
];
pub fn label(s: &Settings, id: usize) -> &str {
    if id < model::SLOTS {
        LABELS[id]
    } else {
        &s.studio.reactions[id - model::SLOTS].name
    }
}
fn duration(n: i32) -> String {
    if n % 60 == 0 {
        format!("{} мин", n / 60)
    } else {
        format!("{n} с")
    }
}
impl State {
    pub fn sync_studio(&self) {
        let t = &self.studio;
        let c = &self.s.studio;
        let id = t.get_selected().max(0) as usize;
        let custom = id
            .checked_sub(model::SLOTS)
            .and_then(|i| c.reactions.get(i));
        let id = if id >= model::SLOTS && custom.is_none() {
            0
        } else {
            id
        };
        let len = model::SLOTS + c.reactions.len();
        t.set_labels(strings((0..len).map(|i| label(&self.s, i).to_owned())));
        t.set_subtitles(strings((0..len).map(|i| match i {
            0 => "Основной кадр".into(),
            1 => format!("От {} %", self.s.threshold),
            2 if self.s.blink_enabled => format!("Каждые {} с", self.s.blink_interval),
            3 if c.cry => format!("От {} %", c.limit),
            4 if c.sleep_enabled && !self.s.has_sleep_frame() => "Нет PNG".into(),
            4 if c.sleep_enabled => format!("Через {}", duration(c.sleep)),
            2..=4 => "Выключено".into(),
            5..=14 => {
                if c.lip == 2
                    && SOUND_SLOTS
                        .iter()
                        .position(|&slot| slot == i)
                        .is_some_and(|idx| self.engine.profiles[idx].is_some())
                {
                    return if self.s.paths()[i].is_empty() {
                        "Обучено · Нет PNG"
                    } else {
                        "Обучено · PNG"
                    }
                    .into();
                }
                if self.s.paths()[i].is_empty() {
                    "Нет PNG".into()
                } else {
                    "PNG".into()
                }
            }
            _ => {
                let r = &c.reactions[i - model::SLOTS];
                if !r.enabled {
                    "Выключено".into()
                } else {
                    match r.trigger {
                        0 => format!("От {} %", r.threshold),
                        1 => format!("Через {}", duration(r.seconds)),
                        2 => "При речи".into(),
                        _ => "Вручную".into(),
                    }
                }
            }
        })));
        t.set_files(strings(
            self.s
                .paths()
                .iter()
                .copied()
                .chain(c.reactions.iter().map(|r| r.png.as_str()))
                .enumerate()
                .map(|(i, p)| {
                    if i < 5 && p.is_empty() && self.s.uses_default_model() {
                        return "Встроенный кадр".to_owned();
                    }
                    Path::new(p)
                        .file_name()
                        .map_or_else(String::new, |v| v.to_string_lossy().into_owned())
                }),
        ));
        t.set_effects(ModelRc::from(
            &[
                model::amplitude(&self.s, id),
                model::scale(&self.s, id),
                custom.map_or(0, |r| r.trigger),
                custom.map_or(c.limit, |r| r.threshold),
                custom.map_or(c.sleep, |r| r.seconds),
                custom.map_or(c.hold, |r| r.hold),
                self.s.speech_hold,
                self.s.blink_interval,
                self.s.blink_duration,
                custom.map_or(0, |r| r.source as i32),
                self.s.shake_speed,
            ][..],
        ));
        t.set_active(match id {
            2 => self.s.blink_enabled,
            3 => c.cry,
            4 => c.sleep_enabled,
            10 => c.decoration,
            _ => custom.is_none_or(|r| r.enabled),
        });
        t.set_pinned(self.engine.manual == Some(id));
        t.set_nums(ModelRc::from(
            &[
                self.s.threshold,
                c.limit.max(self.s.threshold + 1),
                c.force,
                c.hold,
                c.sleep,
                c.lip,
            ][..],
        ));
        t.set_flags(ModelRc::from(
            &[
                c.cry,
                c.motion,
                c.decoration,
                c.layered,
                self.s.shake_enabled,
            ][..],
        ));
        let count = self.engine.profiles.iter().flatten().count();
        t.set_next_sound(self.engine.next_sound(&self.s) as i32);
        t.set_trained(format!("Обучено звуков · {count} из {}", SOUND_SLOTS.len()).into());
    }
    pub fn open_studio(&mut self, ui: &App) -> Result<(), String> {
        self.studio.set_logo(ui.get_logo());
        self.sync_studio();
        if !self.studio.window().is_visible() {
            self.studio.show().map_err(|e| e.to_string())?;
            #[cfg(windows)]
            unsafe {
                let w = self.studio.window();
                let dpi = w.scale_factor();
                let size = w.size();
                win_frame::studio(
                    hwnd(&self.studio),
                    (size.width as f32 / dpi).round() as i32,
                    (size.height as f32 / dpi).round() as i32,
                );
            }
        }
        ui.hide().map_err(|e| e.to_string())?;
        #[cfg(windows)]
        {
            self.styled = Default::default();
        }
        self.studio.window().set_minimized(false);
        #[cfg(windows)]
        unsafe {
            SetForegroundWindow(hwnd(&self.studio));
        }
        Ok(())
    }
    pub fn close_studio(&mut self, ui: &App) -> Result<(), String> {
        ui.show().map_err(|e| e.to_string())?;
        ui.window().set_minimized(false);
        self.style(ui);
        self.studio.hide().map_err(|e| e.to_string())?;
        self.studio.set_saving(false);
        self.studio.set_mode_open(false);
        self.studio.set_renaming(false);
        self.studio.set_removing(false);
        self.engine.manual = None;
        self.studio.set_draft("".into());
        self.engine.training = None;
        self.studio.set_recording(-1);
        self.studio.set_status("".into());
        self.studio.set_preview(Default::default());
        self.studio_frames = Default::default();
        #[cfg(windows)]
        unsafe {
            SetForegroundWindow(hwnd(ui));
        }
        Ok(())
    }
    pub fn save_model(&mut self, ui: &App, name: &str, root: &Path) -> Result<(), String> {
        self.save_studio_model(ui, name, root, None)
    }
    pub fn save_studio_model(
        &mut self,
        ui: &App,
        name: &str,
        root: &Path,
        replace: Option<usize>,
    ) -> Result<(), String> {
        let item = if let Some(i) = replace {
            let old = self
                .library
                .get(i)
                .filter(|m| m.name == name)
                .ok_or("Выберите модель заново.")?;
            let item = library::save(root, name, &self.s, Some(old))?;
            self.library.remove(i);
            item
        } else {
            library::snapshot(root, name, &self.s)?
        };
        self.s = item.apply(&self.s);
        self.library.insert(0, item);
        self.library_list(ui);
        self.sync_studio();
        self.save_at = Some(Instant::now());
        Ok(())
    }
    pub fn studio_command(&mut self, ui: &App, k: &str, v: i32) -> Result<(), String> {
        let mut next = self.s.clone();
        let c = &mut next.studio;
        let slot = self.studio.get_slot();
        let id = self.studio.get_selected().max(0) as usize;
        let custom = id
            .checked_sub(model::SLOTS)
            .filter(|&i| i < c.reactions.len());
        let now = self.started.elapsed().as_millis() as u64;
        match k {
            "st-auto" => {
                self.engine.manual = None;
                self.studio.set_slot(-1);
                self.sync_studio();
                return Ok(());
            }
            "st-rename" => {
                let draft = self.studio.get_draft();
                if draft.trim().is_empty() {
                    return Err("Введите название кадра".into());
                }
                if let Some(i) = custom {
                    c.reactions[i].name = draft.trim().chars().take(40).collect();
                }
                self.studio.set_renaming(false);
            }
            "st-pick" if v >= 0 && (v as usize) < self.model.frames.len() => {
                self.studio.set_selected(v);
                self.studio.set_slot(v);
                self.studio.set_status("".into());
                self.sync_studio();
                return Ok(());
            }
            "st-new" | "st-delete" => {
                let pick = if k == "st-new" {
                    c.reactions.push(model::Reaction {
                        name: format!("Реакция {}", c.reactions.len() + 1),
                        ..Default::default()
                    });
                    model::SLOTS + c.reactions.len() - 1
                } else if let Some(i) = custom {
                    c.reactions.remove(i);
                    0
                } else {
                    return Ok(());
                };
                self.model = Model::load(&next)?;
                self.s = next.clone();
                self.images(ui);
                self.studio.set_removing(false);
                self.studio.set_selected(pick as i32);
                self.studio.set_slot(pick as i32);
                if k == "st-new" {
                    // Scroll once the list has laid out its new row.
                    let studio = self.studio.as_weak();
                    Timer::single_shot(Duration::from_millis(32), move || {
                        if let Some(t) = studio.upgrade() {
                            t.invoke_reveal_frame();
                        }
                    });
                }
            }
            "st-toggle" => match id {
                2 => next.blink_enabled = !next.blink_enabled,
                3 => c.cry = !c.cry,
                4 => c.sleep_enabled = !c.sleep_enabled,
                _ => {
                    if let Some(i) = custom {
                        let r = &mut c.reactions[i];
                        r.enabled = !r.enabled;
                        self.engine.manual = None;
                    }
                }
            },
            "st-scale" => {
                if let Some(i) = custom {
                    c.reactions[i].scale = v
                } else if id < 5 {
                    c.scales.resize(5, 100);
                    c.scales[id] = v;
                }
            }
            "st-shake" => {
                if let Some(i) = custom {
                    c.reactions[i].shake = v
                } else if id == 3 {
                    c.motion = true;
                    c.force = v
                } else if id == 1 {
                    next.shake_amount = v
                } else if id < 5 {
                    c.shakes.resize(5, 0);
                    c.shakes[id] = v
                }
            }
            "st-blink-time" => {
                next.blink_interval = v;
                self.animation = Default::default()
            }
            "st-blink-length" => next.blink_duration = v,
            "st-speech-hold" => next.speech_hold = v,
            "st-speech-shake" => next.shake_enabled = !next.shake_enabled,
            "st-speed" => next.shake_speed = v.clamp(1, 20),
            "st-pin" if custom.is_some() => {
                self.engine.manual = if self.engine.manual == Some(id) {
                    None
                } else {
                    Some(id)
                };
                self.studio.set_slot(-1);
            }
            "st-trigger" | "st-source" | "st-threshold" | "st-time" | "st-delay"
                if custom.is_some() =>
            {
                let r = &mut c.reactions[custom.unwrap()];
                match k {
                    "st-trigger" => {
                        r.trigger = v;
                        self.engine.manual = None;
                        self.engine.held.clear();
                    }
                    "st-source" => r.source = v as usize,
                    "st-threshold" => r.threshold = v,
                    "st-time" => r.seconds = v.clamp(1, 3600),
                    _ => r.hold = v,
                }
            }
            "st-min" => {
                self.studio.window().set_minimized(true);
                return Ok(());
            }
            "st-close" => return self.close_studio(ui),
            "st-save" | "st-overwrite" => {
                let name = self.studio.get_draft();
                self.save_studio_model(
                    ui,
                    &name,
                    &library::root(),
                    (k == "st-overwrite").then_some(v as usize),
                )?;
                self.studio.set_draft("".into());
                self.studio.set_saving(false);
                self.studio
                    .set_status(format!("Сохранено · {}", name.trim()).into());
                return Ok(());
            }
            "st-talk" => {
                next.threshold = v;
                c.limit = c.limit.max(v + 1);
            }
            "st-limit" => c.limit = v.max(next.threshold + 1),
            "st-force" => {
                c.force = v;
                c.motion = v > 0;
            }
            "st-hold" => c.hold = v,
            "st-sleep" => c.sleep = v.clamp(1, 3600),
            "st-cry" => {
                c.cry = !c.cry;
                self.studio.set_slot(-1);
            }
            "st-motion" => {
                c.motion = !c.motion;
                self.studio.set_slot(-1);
            }
            "st-lip" if (0..=2).contains(&v) => {
                self.studio.set_selected(match v {
                    0 => 0,
                    1 => 8,
                    _ => 5,
                });
                self.studio.set_slot(-1);
                c.lip = v;
                self.engine.training = None;
                self.studio.set_recording(-1);
                self.engine.reset_audio();
                self.studio.set_status("".into());
            }
            "st-learn" if c.lip == 2 => {
                let Some(idx) = SOUND_SLOTS.iter().position(|&slot| slot == v as usize) else {
                    return Ok(());
                };
                if self.engine.training.is_some() {
                    return Ok(());
                }
                if self.s.muted || self.mic.is_none() {
                    self.studio.set_status(
                        if self.s.muted {
                            "Включите микрофон в настройках."
                        } else {
                            "Нет сигнала. Проверьте микрофон в настройках."
                        }
                        .into(),
                    );
                    return Ok(());
                }
                self.engine.begin_training(idx, now);
                self.studio.set_recording(v);
                self.studio.set_status(
                    format!(
                        "Произнесите протяжно «{}» в течение двух секунд",
                        LABELS[SOUND_SLOTS[idx]]
                    )
                    .into(),
                );
                return Ok(());
            }
            "st-decor" | "st-layered" | "st-png" | "st-reset" => {
                match k {
                    "st-decor" => c.decoration = !c.decoration,
                    "st-layered" => c.layered = v == 1,
                    _ if (0..self.model.frames.len() as i32).contains(&v) => {
                        let path = if k == "st-png" {
                            #[cfg(windows)]
                            let path = desktop::choose(hwnd(&self.studio));
                            #[cfg(target_os = "linux")]
                            let path = desktop::choose();
                            let Some(p) = path else {
                                return Ok(());
                            };
                            model::portable::import_png(p)?
                        } else {
                            String::new()
                        };
                        if v == 10 {
                            c.decoration = true;
                        }
                        if v as usize >= model::SLOTS {
                            c.reactions[v as usize - model::SLOTS].png = path;
                        } else {
                            next.set_path(v as usize, path);
                        }
                    }
                    _ => return Ok(()),
                }
                self.model = Model::load(&next)?;
                self.s = next.clone();
                let tab = self.studio.get_tab();
                self.images(ui);
                self.studio.set_tab(tab);
                self.studio.set_selected(id as i32);
                self.studio.set_slot(if k == "st-png" || k == "st-reset" {
                    v
                } else {
                    slot
                });
            }
            _ => return Ok(()),
        }
        self.s = next;
        self.active_model(ui);
        self.sync(ui);
        self.sync_studio();
        self.save_at = Some(Instant::now() + Duration::from_millis(220));
        Ok(())
    }
    pub fn studio_tick(&mut self, now: u64, state: usize) {
        if !self.studio.window().is_visible() {
            return;
        }
        let t = &self.studio;
        let size = (32.0 * t.window().scale_factor()).round() as u32;
        if t.get_logo().size().width != size {
            let source = image::load_from_memory(include_bytes!(concat!(
                env!("OUT_DIR"),
                "/settings-logo.png"
            )))
            .unwrap()
            .into_rgba8();
            t.set_logo(model::ui_image(&model::preview_pixels(
                &source, size, size, false,
            )));
        }
        if let Some(a) = &self.engine.training {
            t.set_status(
                format!(
                    "Тяните «{}» · {:.1} с · {}",
                    LABELS[SOUND_SLOTS[a.idx]],
                    a.until.saturating_sub(now) as f32 / 1000.,
                    if a.count >= 12 {
                        "Сигнал получен"
                    } else {
                        "Жду голос выше порога речи"
                    }
                )
                .into(),
            );
        }
        if self
            .engine
            .training
            .as_ref()
            .is_some_and(|a| now >= a.until)
        {
            let a = self.engine.training.take().unwrap();
            t.set_recording(-1);
            if a.count < 12 {
                t.set_status("Слишком тихо. Проверьте порог речи и повторите.".into())
            } else {
                let p = a.sum.map(|x| x / a.count as f32);
                self.s
                    .voice_samples
                    .resize(SOUND_SLOTS.len(), String::new());
                self.s.voice_samples[a.idx] = p
                    .iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(" ");
                self.engine.profiles[a.idx] = Some(p);
                let count = self.engine.profiles.iter().flatten().count();
                t.set_status(
                    format!(
                        "«{}» готово · {} из {} · {}",
                        LABELS[SOUND_SLOTS[a.idx]],
                        count,
                        SOUND_SLOTS.len(),
                        if count < 2 {
                            "Обучите ещё один звук"
                        } else if self.s.studio.lip != 2 {
                            "Выберите «Звуки β»"
                        } else {
                            "Проверка — «Авто»"
                        }
                    )
                    .into(),
                );
                self.save_at = Some(Instant::now());
                self.sync_studio();
            }
        }
        let id = if t.get_slot() < 0 {
            state
        } else {
            t.get_slot() as usize
        };
        let frame = resolve(&self.s, id);
        self.studio_frames.resize(self.model.frames.len(), None);
        let img = self.studio_frames[frame].get_or_insert_with(|| {
            model::ui_image(&model::preview_pixels(
                &self.model.frames[frame],
                780,
                580,
                false,
            ))
        });
        t.set_preview(img.clone());
        t.set_current(id as i32);
        t.set_percent(model::scale(&self.s, id));
        let (x, y) = model::motion(&self.s, now, id);
        t.set_dx(x);
        t.set_dy(y);
    }
}
