use super::{Settings, SLOTS};
use std::{
    fs,
    path::{Component, Path, PathBuf},
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

// Decide once, so removing the marker mid-session cannot redirect a pending save.
pub fn root() -> Option<&'static PathBuf> {
    static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
    ROOT.get_or_init(|| {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        dir.join("portable.txt").is_file().then(|| dir.join("data"))
    })
    .as_ref()
}

fn map_images(
    s: &mut Settings,
    mut f: impl FnMut(&Path) -> Result<PathBuf, String>,
) -> Result<(), String> {
    let mut convert = |name: &str| -> Result<String, String> {
        if name.is_empty() {
            return Ok(String::new());
        }
        f(Path::new(name))?
            .into_os_string()
            .into_string()
            .map_err(|_| "Путь к PNG не в UTF-8".into())
    };
    for i in 0..SLOTS {
        let path = convert(s.paths()[i])?;
        s.set_path(i, path);
    }
    for reaction in &mut s.studio.reactions {
        reaction.png = convert(&reaction.png)?;
    }
    Ok(())
}
pub(super) fn resolve(s: &mut Settings, dir: &Path) -> Result<(), String> {
    map_images(s, |path| {
        if !path.components().all(|c| matches!(c, Component::Normal(_)))
            || !(path.starts_with("models") || path.starts_with("frames"))
        {
            return Err(format!("Недопустимый путь к кадру: {}", path.display()));
        }
        // Keep the same native separators as library::Entry::apply for active model matching.
        Ok(dir.join(path.components().collect::<PathBuf>()))
    })
}
fn copy_png(path: &Path, dir: &Path) -> Result<PathBuf, String> {
    if let Ok(rel) = path.strip_prefix(dir) {
        if (rel.starts_with("models") || rel.starts_with("frames"))
            && rel.components().all(|c| matches!(c, Component::Normal(_)))
        {
            return Ok(path.to_owned());
        }
    }
    let frames = dir.join("frames");
    fs::create_dir_all(&frames).map_err(|e| e.to_string())?;
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if image::guess_format(&bytes).ok() != Some(image::ImageFormat::Png) {
        return Err("Выберите файл PNG".into());
    }
    let id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let dest = frames.join(format!("{id}.png"));
    let mut out = fs::File::create_new(&dest).map_err(|e| e.to_string())?;
    std::io::Write::write_all(&mut out, &bytes).map_err(|e| e.to_string())?;
    Ok(dest)
}
pub fn import_png(path: String) -> Result<String, String> {
    let Some(dir) = root() else { return Ok(path) };
    Ok(copy_png(Path::new(&path), dir)?
        .to_string_lossy()
        .into_owned())
}
pub(super) fn save(s: &Settings, dir: &Path) -> Result<(), String> {
    let mut local = s.clone();
    map_images(&mut local, |path| {
        let file = copy_png(path, dir)?;
        let rel = file.strip_prefix(dir).map_err(|e| e.to_string())?;
        Ok(PathBuf::from(rel.to_string_lossy().replace('\\', "/")))
    })?;
    local.write_to(dir, "settings.xml")
}

// Import only complete, visible snapshots. Never write into the original profile.
fn import(source: &Path, dest: &Path) -> Result<(), String> {
    if dest.exists() {
        return Err("Папка data уже существует. Импорт отменён.".into());
    }
    let mut settings = Settings::read_from(source, false)?;
    let staging = dest.with_file_name("data.import");
    fs::create_dir(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    let models = staging.join("models");
    let library = source.join("library");
    let copy = || -> std::io::Result<()> {
        fs::create_dir(&models)?;
        if !library.is_dir() {
            return Ok(());
        }
        for entry in fs::read_dir(&library)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() || !entry.path().join("name.txt").is_file() {
                continue;
            }
            let to = models.join(entry.file_name());
            fs::create_dir(&to)?;
            for item in fs::read_dir(entry.path())? {
                let item = item?;
                let name = item.file_name();
                if item.file_type()?.is_file()
                    && (name == "name.txt"
                        || name == "studio.xml"
                        || item
                            .path()
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("png")))
                {
                    fs::copy(item.path(), to.join(name))?;
                }
            }
        }
        Ok(())
    };
    copy().map_err(|e| e.to_string())?;
    map_images(&mut settings, |p| {
        if let Ok(rel) = p.strip_prefix(&library) {
            let target = models.join(rel);
            if target.is_file() {
                return Ok(target);
            }
        }
        copy_png(p, &staging)
    })?;
    save(&settings, &staging)?;
    fs::rename(staging, dest).map_err(|e| e.to_string())
}
pub fn handle_import() {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new("--import-profile")) {
        return;
    }
    let result = root()
        .ok_or_else(|| "Нужен файл portable.txt рядом с Vively".to_string())
        .and_then(|dest| import(&super::system_directory(), dest));
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1)
    }
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn move_portable_profile() {
        let base = std::env::temp_dir().join(format!(
            "vively-portable-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let source = base.join("system");
        let lib = source.join("library");
        let dir = base.join("data");
        let moved = base.join("новая папка");
        let orig = base.join("a.png");
        fs::create_dir_all(&lib).unwrap();
        let png = include_bytes!("../default/Idle.PNG");
        fs::write(&orig, png).unwrap();
        let mut profile = Settings::default();
        profile.set_path(0, orig.to_string_lossy().into());
        profile.studio.reactions.push(crate::model::Reaction {
            png: orig.to_string_lossy().into(),
            ..Default::default()
        });
        let entry = crate::library::snapshot(&lib, "A", &profile).unwrap();
        crate::library::snapshot(&lib, "B", &profile)
            .unwrap()
            .archive()
            .unwrap();
        let mut profile = entry.apply(&profile);
        profile.set_path(14, orig.to_string_lossy().into());
        profile.write_to(&source, "settings-rust.xml").unwrap();
        import(&source, &dir).unwrap();
        assert!(import(&source, &dir).is_err());
        let xml = fs::read_to_string(dir.join("settings.xml")).unwrap();
        assert!(
            xml.contains("models/") && xml.contains("frames/") && !xml.contains("vively-portable-")
        );
        fs::rename(&dir, &moved).unwrap();
        fs::remove_file(orig).unwrap();
        fs::remove_dir_all(&source).unwrap();
        let mut s = Settings::read_from(&moved, true).unwrap();
        let entries = crate::library::list(&moved.join("models")).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].apply(&s).idle_png, s.idle_png);
        for f in [
            &s.idle_png,
            &s.studio.reactions[0].png,
            &s.paths()[14].to_string(),
        ] {
            assert_eq!(fs::read(f).unwrap(), png);
        }
        crate::model::Model::load(&s).unwrap();
        save(&s, &moved).unwrap();
        assert_eq!(fs::read_dir(moved.join("frames")).unwrap().count(), 1);
        s.idle_png = "frames/../outside.png".into();
        assert!(resolve(&mut s, &moved).is_err());
        fs::remove_dir_all(base).unwrap();
    }
}
