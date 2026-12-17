//! Background release checks and user-initiated installation. Only the executable is replaced.
use crate::ui::{App, ReleaseRow};
use ring::digest::{digest, SHA256};
use semver::Version;
use serde::Deserialize;
use slint::ModelRc;
use std::{
    io::{Read, Write},
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = env!("CARGO_PKG_REPOSITORY");
const LIMIT: u64 = 128 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}
struct Upgrade {
    version: Version,
    asset: Asset,
}
fn asset_name(version: &Version) -> Result<String, String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok(format!("Vively-Portable-{version}-windows-x64.zip")),
        ("linux", "x86_64") => Ok(format!("Vively-Portable-{version}-linux-x86_64.tar.gz")),
        _ => Err("Платформа не поддерживается".into()),
    }
}
fn select(release: Release) -> Result<Option<Upgrade>, String> {
    let tag = release
        .tag_name
        .strip_prefix('v')
        .ok_or("Неизвестный тег")?;
    let version = Version::parse(tag).map_err(|_| "Неверная версия")?;
    if release.draft || release.prerelease || !version.pre.is_empty() || !version.build.is_empty() {
        return Err("Нужен стабильный выпуск".into());
    }
    if version <= Version::parse(VERSION).unwrap() {
        return Ok(None);
    }
    let name = asset_name(&version)?;
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name == name)
        .ok_or("Нет сборки для этой платформы")?;
    if !(1024..=LIMIT).contains(&asset.size)
        || !asset
            .digest
            .as_deref()
            .and_then(|v| v.strip_prefix("sha256:"))
            .is_some_and(|v| v.len() == 64 && v.bytes().all(|c| c.is_ascii_hexdigit()))
    {
        return Err("Нет данных для проверки сборки".into());
    }
    Ok(Some(Upgrade { version, asset }))
}
fn get(url: &str, secs: u64) -> Result<ureq::Response, ureq::Error> {
    ureq::AgentBuilder::new()
        .https_only(true)
        .timeout_connect(Duration::from_secs(8))
        .timeout(Duration::from_secs(secs))
        .user_agent(&format!("Vively/{VERSION}"))
        .build()
        .get(url)
        .call()
}
fn github<T: serde::de::DeserializeOwned>(endpoint: &str) -> Result<T, String> {
    let repo = REPO
        .strip_prefix("https://github.com/")
        .ok_or("Неизвестный репозиторий")?;
    let response = get(
        &format!("https://api.github.com/repos/{repo}/releases{endpoint}"),
        20,
    )
    .map_err(|e| match e {
        ureq::Error::Status(404, _) => "На GitHub ещё нет выпусков",
        ureq::Error::Status(403 | 429, _) => "Лимит GitHub. Повторите позже",
        _ => "Не удалось связаться с GitHub",
    })?;
    serde_json::from_reader(response.into_reader().take(2 * 1024 * 1024))
        .map_err(|_| "Не удалось прочитать данные GitHub".into())
}
fn check() -> Result<Option<Upgrade>, String> {
    select(github("/latest")?)
}
fn verify(bytes: &[u8], asset: &Asset) -> Result<(), String> {
    let hash = digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if bytes.len() as u64 != asset.size
        || asset.digest.as_deref() != Some(&format!("sha256:{hash}"))
    {
        return Err("Сборка не прошла проверку".into());
    }
    Ok(())
}
fn download(u: Upgrade) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    get(
        &format!("{REPO}/releases/download/v{}/{}", u.version, u.asset.name),
        150,
    )
    .map_err(|_| "Ошибка загрузки с GitHub")?
    .into_reader()
    .take(u.asset.size + 1)
    .read_to_end(&mut bytes)
    .map_err(|_| "Загрузка прервана")?;
    verify(&bytes, &u.asset)?;
    extract(&bytes).map_err(|_| "Не удалось прочитать программу из архива".into())
}
// Never extract arbitrary paths or overwrite user data from the archive.
fn extract(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    use std::io::ErrorKind::InvalidData;
    let mut exe = Vec::new();
    #[cfg(windows)]
    {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
        let file = archive.by_name("Vively-Portable/Vively.exe")?;
        if !file.is_file() || file.size() > LIMIT {
            return Err(InvalidData.into());
        }
        file.take(LIMIT + 1).read_to_end(&mut exe)?;
    }
    #[cfg(target_os = "linux")]
    {
        let mut archive =
            tar::Archive::new(flate2::read::GzDecoder::new(bytes).take(LIMIT + 1024 * 1024));
        for file in archive.entries()? {
            let file = file?;
            if file.path()?.as_ref() == Path::new("Vively-Portable/Vively")
                && file.header().entry_type().is_file()
            {
                if file.size() > LIMIT {
                    return Err(InvalidData.into());
                }
                file.take(LIMIT + 1).read_to_end(&mut exe)?;
                break;
            }
        }
    }
    if exe.len() as u64 > LIMIT || !exe.starts_with(if cfg!(windows) { b"MZ" } else { b"\x7fELF" })
    {
        return Err(InvalidData.into());
    }
    Ok(exe)
}
fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    file.write_all(bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o755))?;
    }
    file.as_file().sync_all()?;
    #[cfg(windows)]
    {
        // Windows locks the running image. Keep the previous version for recovery.
        let backup = path.with_extension(format!("exe.{VERSION}.old"));
        if backup.try_exists()? {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        std::fs::rename(path, &backup)?;
        if let Err(e) = file.persist_noclobber(path) {
            if !path.try_exists()? {
                std::fs::rename(backup, path)?;
            }
            return Err(e.error);
        }
    }
    #[cfg(unix)]
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}

fn iso_date(s: &str) -> String {
    let d = s.get(..10).unwrap_or("");
    let p: Vec<&str> = d.split('-').collect();
    if p.len() == 3 {
        format!("{}.{}.{}", p[2], p[1], p[0])
    } else {
        String::new()
    }
}

/// Описание выпуска (Markdown) → пункты: строки «- …» / «* …»; служебное GitHub («Full Changelog»,
/// заголовки, «by @… in #…») убираем. Нет пунктов — берём обычные строки.
fn release_notes(body: &str) -> Vec<String> {
    let body = body.split("## Скачать").next().unwrap_or(body);
    let clean = |l: &str| -> Option<String> {
        let l = l.trim();
        if l.is_empty()
            || l.starts_with('#')
            || l.contains("Full Changelog")
            || l.starts_with("**Full")
        {
            return None;
        }
        let l = l.split(" by @").next().unwrap_or(l).trim();
        Some(l.replace("**", "").replace('`', ""))
    };
    let bullets: Vec<String> = body
        .lines()
        .filter_map(|l| {
            let t = l.trim_start();
            t.strip_prefix("- ")
                .or_else(|| t.strip_prefix("* "))
                .and_then(clean)
        })
        .collect();
    if !bullets.is_empty() {
        return bullets;
    }
    body.lines().filter_map(clean).collect()
}

#[derive(Deserialize)]
struct HistoryEntry {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    published_at: Option<String>,
    body: Option<String>,
}
fn rows(entries: Vec<HistoryEntry>) -> ModelRc<ReleaseRow> {
    let current = Version::parse(VERSION).unwrap();
    let rows: Vec<_> = entries
        .into_iter()
        .filter(|e| !e.draft && !e.prerelease)
        .filter_map(|e| {
            let v = Version::parse(e.tag_name.strip_prefix('v')?).ok()?;
            if !v.pre.is_empty() || !v.build.is_empty() {
                return None;
            }
            let mut notes = release_notes(e.body.as_deref().unwrap_or_default());
            if notes.is_empty() {
                notes.push("Без описания".into());
            }
            Some(ReleaseRow {
                version: v.to_string().into(),
                installed: v == current,
                is_new: v > current,
                date: iso_date(e.published_at.as_deref().unwrap_or_default()).into(),
                notes: crate::strings(notes),
            })
        })
        .collect();
    ModelRc::from(rows.as_slice())
}

const REFRESH: Duration = Duration::from_secs(600);
fn stale(last: Option<Instant>) -> bool {
    last.is_none_or(|t| t.elapsed() >= REFRESH)
}
fn checked_at(elapsed: Duration) -> String {
    match elapsed.as_secs() / 60 {
        0 => "Проверено только что".into(),
        m @ 1..=59 => format!("Проверено {m} мин назад"),
        m => format!("Проверено {} ч назад", m / 60),
    }
}
pub fn after_update() -> bool {
    std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--after-update"))
}

enum Reply {
    Checked(Option<Upgrade>),
    Downloaded(Vec<u8>),
}
#[derive(Default)]
pub struct Updater {
    ready: Option<Upgrade>,
    pending: Option<mpsc::Receiver<Result<Reply, String>>>,
    history: Option<mpsc::Receiver<Result<Vec<HistoryEntry>, String>>>,
    history_at: Option<Instant>,
    checked: Option<Instant>,
    shown_minute: Option<u64>,
    installed: Option<std::path::PathBuf>,
}
impl Updater {
    pub fn setup(&mut self, ui: &App, auto: bool) {
        ui.set_auto_check(auto);
        if auto {
            self.start(ui, false);
        }
    }
    pub fn open(&mut self, ui: &App, manual: bool) {
        if self.installed.is_some() || (!manual && !ui.get_auto_check()) {
            return;
        }
        if manual || stale(self.checked) {
            self.start(ui, false);
        }
        if self.history.is_none() && (manual || stale(self.history_at)) {
            let (tx, rx) = mpsc::channel();
            self.history = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(github("?per_page=10"));
            });
        }
    }
    pub fn start(&mut self, ui: &App, install: bool) {
        if self.pending.is_some() || self.installed.is_some() {
            return;
        }
        let upgrade = if install {
            let Some(u) = self.ready.take() else { return };
            Some(u)
        } else {
            None
        };
        ui.set_installing(install);
        ui.set_update_busy(true);
        ui.set_update_status("".into());
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(match upgrade {
                None => check().map(Reply::Checked),
                Some(u) => download(u).map(Reply::Downloaded),
            });
        });
    }
    pub fn restart(&self, s: &crate::Settings) -> Result<(), String> {
        s.save()?;
        self.launch()
    }
    fn launch(&self) -> Result<(), String> {
        if let Some(exe) = &self.installed {
            std::process::Command::new(exe)
                .arg("--after-update")
                .spawn()
                .map_err(|e| format!("Не удалось перезапустить Vively. {e}"))?;
            let _ = slint::quit_event_loop();
        }
        Ok(())
    }
    pub fn poll(&mut self, ui: &App, s: &crate::Settings) {
        if let Some(rx) = &self.history {
            match rx.try_recv() {
                Ok(Ok(items)) => {
                    ui.set_history_error(false);
                    ui.set_releases(rows(items));
                    self.history_at = Some(Instant::now());
                    self.history = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                _ => {
                    ui.set_history_error(true);
                    self.history = None;
                }
            }
        }
        if let Some(t) = self.checked {
            let minute = t.elapsed().as_secs() / 60;
            if self.shown_minute != Some(minute) {
                ui.set_update_checked(checked_at(t.elapsed()).into());
                self.shown_minute = Some(minute);
            }
        }
        let Some(rx) = &self.pending else { return };
        let reply = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("Проверка прервана".into()),
        };
        self.pending = None;
        ui.set_update_busy(false);
        ui.set_installing(false);
        let result = match reply {
            Ok(Reply::Checked(latest)) => {
                self.ready = latest;
                self.checked = Some(Instant::now());
                self.shown_minute = None;
                Ok(())
            }
            Ok(Reply::Downloaded(bytes)) => self.install(s, &bytes).and_then(|_| self.launch()),
            Err(e) => Err(e),
        };
        ui.set_installed(self.installed.is_some());
        ui.set_update_latest(
            self.ready
                .as_ref()
                .map(|u| u.version.to_string())
                .unwrap_or_default()
                .into(),
        );
        if let Err(e) = result {
            ui.set_update_status(e.into());
        }
    }
    fn install(&mut self, s: &crate::Settings, bytes: &[u8]) -> Result<(), String> {
        s.save()?;
        // On Linux current_exe() may point at a deleted inode after replacement.
        let path = std::env::current_exe().map_err(|e| e.to_string())?;
        replace(&path, bytes).map_err(|e| format!("Не удалось установить обновление. {e}"))?;
        self.installed = Some(path);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_history() {
        use slint::Model;
        let entries = [
            ("v999.0.0", false),
            ("v1.0.0", true),
            ("v2.0.0-beta.1", false),
            ("broken", false),
        ]
        .map(|(tag, prerelease)| HistoryEntry {
            tag_name: tag.into(),
            prerelease,
            draft: false,
            published_at: Some("2026-12-17T10:00:00Z".into()),
            body: Some("## Changes\n- **Fixed** `thing`\n## Скачать\n- [zip](url)".into()),
        });
        let result = rows(entries.into());
        assert_eq!(result.row_count(), 1);
        let row = result.row_data(0).unwrap();
        assert_eq!(row.date, "17.12.2026");
        assert!(row.is_new && !row.installed);
        assert_eq!(row.notes.row_count(), 1);
        assert_eq!(row.notes.row_data(0).unwrap(), "Fixed thing");
    }
    #[test]
    fn check_schedule_and_preferences() {
        assert!(stale(None));
        assert!(!stale(Some(Instant::now())));
        assert!(stale(Some(Instant::now() - REFRESH)));
        let old: crate::Settings =
            quick_xml::de::from_str("<Settings><CloseAction>1</CloseAction></Settings>").unwrap();
        assert!(old.auto_check);
        let disabled = crate::Settings {
            auto_check: false,
            ..old
        };
        let xml = quick_xml::se::to_string(&disabled).unwrap();
        assert!(
            !quick_xml::de::from_str::<crate::Settings>(&xml)
                .unwrap()
                .auto_check
        );
    }
    #[test]
    #[ignore = "Interactive Windows preview with a read-only GitHub request"]
    #[cfg(windows)]
    fn update_page() {
        use slint::{ComponentHandle, Model, Timer, TimerMode};
        let ui = App::new().unwrap();
        ui.set_page(2);
        ui.set_version(VERSION.into());
        ui.set_close_action(1);
        ui.set_settings_logo(crate::model::ui_image(
            &image::load_from_memory(include_bytes!(concat!(
                env!("OUT_DIR"),
                "/settings-logo.png"
            )))
            .unwrap()
            .into_rgba8(),
        ));
        let (send, events) = mpsc::channel();
        ui.on_action(move |key| send.send(key.to_string()).unwrap());
        let mut updater = Updater::default();
        updater.setup(&ui, false);
        updater.open(&ui, false);
        assert!(updater.pending.is_none() && updater.history.is_none());
        updater.setup(&ui, true);
        let mut opened = false;
        let settings = crate::Settings::default();
        ui.show().unwrap();
        let timer = Timer::default();
        let mut started = None;
        let mut preview = false;
        timer.start(TimerMode::Repeated, Duration::from_millis(40), move || {
            while let Ok(event) = events.try_recv() {
                assert_eq!(event, "open-updates");
                updater.open(&ui, false);
            }
            updater.poll(&ui, &settings);
            if updater.pending.is_some() || updater.history.is_some() {
                return;
            }
            let start = started.get_or_insert_with(Instant::now);
            if start.elapsed() < Duration::from_millis(350) {
                return;
            }
            let shot = ui.window().take_snapshot().unwrap();
            if !opened {
                crate::tests::click(&ui, 90., 365.);
                assert!(ui.get_updates_open());
                opened = true;
                started = None;
                return;
            }
            assert!(ui.get_updates_open());
            let name = if preview {
                "target/updates-available.png"
            } else {
                "target/updates.png"
            };
            image::save_buffer(
                name,
                shot.as_bytes(),
                shot.width(),
                shot.height(),
                image::ColorType::Rgba8,
            )
            .unwrap();
            assert!(
                ui.get_update_status().is_empty(),
                "{}",
                ui.get_update_status()
            );
            assert!(ui.get_releases().row_count() > 0);
            if !preview {
                ui.set_update_latest("1.2.3".into());
                preview = true;
                started = None;
                return;
            }
            crate::tests::click(&ui, 50., 45.);
            assert!(!ui.get_updates_open());
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop_until_quit().unwrap();
    }
    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: asset_name(&Version::parse(tag.trim_start_matches('v')).unwrap()).unwrap(),
                size: 1024,
                digest: Some(format!("sha256:{}", "a".repeat(64))),
            }],
        }
    }
    #[test]
    #[ignore = "Requires a packaged release"]
    fn packaged_update() {
        let archive =
            Path::new("release").join(asset_name(&Version::parse(VERSION).unwrap()).unwrap());
        let binary = std::env::var_os("VIVELY_RELEASE_BINARY").unwrap();
        assert_eq!(
            extract(&std::fs::read(archive).unwrap()).unwrap(),
            std::fs::read(binary).unwrap()
        );
    }
    #[test]
    fn stable_matching_release_only() {
        assert!(select(release("v999.10.0")).unwrap().is_some());
        assert!(select(release(&format!("v{VERSION}"))).unwrap().is_none());
        assert!(select(release("v0.0.1")).unwrap().is_none());
        assert!(select(release("v999.1.0-beta.1")).is_err());
        let mut r = release("v999.1.0");
        r.assets[0].digest = None;
        assert!(select(r).is_err());
        let mut r = release("v999.1.0");
        r.assets[0].name = "elsewhere".into();
        assert!(select(r).is_err());
    }
    #[test]
    fn integrity_and_profile() {
        assert!(extract(b"invalid archive").is_err());
        let bytes: &[u8] = if cfg!(windows) {
            b"MZexample"
        } else {
            b"\x7fELFexample"
        };
        let hash = digest(&SHA256, bytes)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let asset = Asset {
            name: String::new(),
            size: bytes.len() as u64,
            digest: Some(format!("sha256:{hash}")),
        };
        verify(bytes, &asset).unwrap();
        let mut bad = bytes.to_vec();
        *bad.last_mut().unwrap() ^= 1;
        assert!(verify(&bad, &asset).is_err());
        let root = tempfile::tempdir().unwrap();
        let exe = root.path().join("Vively.exe");
        let marker = root.path().join("data/settings.xml");
        std::fs::create_dir(root.path().join("data")).unwrap();
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(&marker, b"keep").unwrap();
        replace(&exe, bytes).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), bytes);
        assert_eq!(std::fs::read(marker).unwrap(), b"keep");
        #[cfg(windows)]
        assert_eq!(
            std::fs::read(exe.with_extension(format!("exe.{VERSION}.old"))).unwrap(),
            b"old"
        );
    }
}
