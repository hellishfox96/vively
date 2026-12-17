use crate::model::{Model, Settings};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
const FILES: [&str; crate::model::SLOTS] = [
    "idle.png",
    "talking.png",
    "blink.png",
    "cry.png",
    "sleep.png",
    "a.png",
    "o.png",
    "i.png",
    "u.png",
    "e.png",
    "accessory.png",
    "mbp.png",
    "fv.png",
    "sz.png",
    "sh.png",
];

pub struct Entry {
    pub name: String,
    dir: PathBuf,
    mask: u16,
    config: crate::model::StudioConfig,
}

pub fn root() -> PathBuf {
    crate::model::portable::root()
        .map(|dir| dir.join("models"))
        .unwrap_or_else(|| crate::model::system_directory().join("library"))
}

impl Entry {
    pub fn apply(&self, settings: &Settings) -> Settings {
        let mut next = settings.clone();
        next.studio = self.config.clone();
        for (i, r) in next.studio.reactions.iter_mut().enumerate() {
            if !r.png.is_empty() {
                r.png = self
                    .dir
                    .join(format!("reaction-{i}.png"))
                    .to_string_lossy()
                    .into_owned();
            }
        }
        for (i, file) in FILES.iter().enumerate() {
            let path = if self.mask & (1 << i) != 0 {
                self.dir.join(file).to_string_lossy().into_owned()
            } else {
                String::new()
            };
            next.set_path(i, path);
        }
        next
    }
    pub fn thumbnail(&self) -> slint::Image {
        image::open(self.dir.join("preview.png"))
            .map(|im| crate::model::ui_image(&im.to_rgba8()))
            .unwrap_or_default()
    }
    pub fn archive(&self) -> Result<(), String> {
        fs::rename(self.dir.join("name.txt"), self.dir.join("archived.txt"))
            .map_err(|e| e.to_string())
    }
}

pub fn list(base: &Path) -> Result<Vec<Entry>, String> {
    if !base.exists() {
        return Ok(vec![]);
    }
    let mut result = vec![];
    for folder in fs::read_dir(base).map_err(|e| e.to_string())? {
        let dir = folder.map_err(|e| e.to_string())?.path();
        if !dir.is_dir() || !dir.join("name.txt").is_file() {
            continue;
        }
        let meta = fs::read_to_string(dir.join("name.txt")).map_err(|e| e.to_string())?;
        if let Some((bits, name)) = meta.split_once('\n') {
            if let Ok(mask) = bits.parse::<u16>() {
                result.push(Entry {
                    config: if dir.join("studio.xml").exists() {
                        quick_xml::de::from_str(
                            &fs::read_to_string(dir.join("studio.xml"))
                                .map_err(|e| e.to_string())?,
                        )
                        .map_err(|e| e.to_string())?
                    } else {
                        Default::default()
                    },
                    dir,
                    name: name.to_string(),
                    mask,
                });
            }
        }
    }
    result.sort_by(|a, b| b.dir.cmp(&a.dir));
    Ok(result)
}

pub fn snapshot(base: &Path, name: &str, s: &Settings) -> Result<Entry, String> {
    save(base, name, s, None)
}

pub fn save(
    base: &Path,
    name: &str,
    s: &Settings,
    replace: Option<&Entry>,
) -> Result<Entry, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 || name.contains(['\n', '\r']) {
        return Err("Введите название от 1 до 64 символов".into());
    }
    let entries = list(base)?;
    let same = entries
        .iter()
        .find(|e| e.name.to_lowercase() == name.to_lowercase());
    if let Some(old) = replace {
        if !same.is_some_and(|e| e.dir == old.dir && e.name == name) {
            return Err("Модель изменилась. Выберите её заново.".into());
        }
    } else if same.is_some() {
        return Err("Такое имя уже есть. Выберите другое.".into());
    }
    fs::create_dir_all(base).map_err(|e| e.to_string())?;
    let id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let dir = base.join(id.to_string());
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let mut entry = Entry {
        dir,
        name: name.into(),
        mask: 0,
        config: s.studio.clone(),
    };
    entry.config.extra.clear();
    for (i, r) in entry.config.reactions.iter_mut().enumerate() {
        if !r.png.is_empty() {
            let file = format!("reaction-{i}.png");
            fs::copy(&r.png, entry.dir.join(&file)).map_err(|e| format!("{}: {e}", r.png))?;
            r.png = file;
        }
    }
    fs::write(
        entry.dir.join("studio.xml"),
        quick_xml::se::to_string(&entry.config).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    for (i, source) in s.paths().iter().enumerate() {
        if !source.is_empty() {
            fs::copy(source, entry.dir.join(FILES[i])).map_err(|e| format!("{source}: {e}"))?;
            entry.mask |= 1 << i;
        }
    }
    let model = Model::load(&entry.apply(s))?;
    crate::model::preview_pixels(&model.frames[0], 64, 64, false)
        .save(entry.dir.join("preview.png"))
        .map_err(|e| e.to_string())?;
    // Only complete snapshots are visible to the library.
    let pending = entry.dir.join("pending.txt");
    fs::write(&pending, format!("{}\n{}", entry.mask, name)).map_err(|e| e.to_string())?;
    fs::rename(pending, entry.dir.join("name.txt")).map_err(|e| e.to_string())?;
    if let Some(old) = replace {
        if let Err(e) = old.archive() {
            entry
                .archive()
                .map_err(|rollback| format!("{e}. Не удалось убрать новую копию: {rollback}"))?;
            return Err(e);
        }
    }
    Ok(entry)
}
