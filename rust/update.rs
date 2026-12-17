//! Manual GitHub Releases updates. Only the executable is replaced.
use crate::ui::App;
use ring::digest::{digest, SHA256};
use semver::Version;
use serde::Deserialize;
use std::{
    io::{Read, Write},
    path::Path,
    sync::mpsc,
    time::Duration,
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
fn check() -> Result<Option<Upgrade>, String> {
    let repo = REPO
        .strip_prefix("https://github.com/")
        .ok_or("Неизвестный репозиторий")?;
    let response = get(
        &format!("https://api.github.com/repos/{repo}/releases/latest"),
        20,
    )
    .map_err(|e| match e {
        ureq::Error::Status(404, _) => "На GitHub ещё нет выпусков",
        ureq::Error::Status(403 | 429, _) => "Лимит GitHub. Повторите позже",
        _ => "Не удалось связаться с GitHub",
    })?;
    select(
        serde_json::from_reader(response.into_reader().take(2 * 1024 * 1024))
            .map_err(|_| "Не удалось прочитать выпуск")?,
    )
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

enum Reply {
    Checked(Option<Upgrade>),
    Downloaded(Vec<u8>),
}
#[derive(Default)]
pub struct Updater {
    ready: Option<Upgrade>,
    pending: Option<mpsc::Receiver<Result<Reply, String>>>,
    installed: bool,
}
impl Updater {
    pub fn click(&mut self, ui: &App) {
        if self.pending.is_some() || self.installed {
            return;
        }
        let upgrade = self.ready.take();
        ui.set_update_busy(true);
        ui.set_update_title(
            if upgrade.is_some() {
                "Загружаем обновление…"
            } else {
                "Проверяем обновления…"
            }
            .into(),
        );
        ui.set_update_note("GitHub Releases".into());
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(match upgrade {
                None => check().map(Reply::Checked),
                Some(u) => download(u).map(Reply::Downloaded),
            });
        });
    }
    pub fn poll(&mut self, ui: &App) {
        let Some(rx) = &self.pending else { return };
        let reply = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("Проверка прервана".into()),
        };
        self.pending = None;
        let mut title = "Проверить обновления".to_string();
        let note = match reply {
            Ok(Reply::Checked(None)) => "Установлена последняя версия".into(),
            Ok(Reply::Checked(Some(u))) => {
                title = format!("Установить Vively {}", u.version);
                self.ready = Some(u);
                "Настройки и модели сохранятся".into()
            }
            Ok(Reply::Downloaded(bytes)) => {
                match std::env::current_exe().and_then(|p| replace(&p, &bytes)) {
                    Ok(()) => {
                        self.installed = true;
                        title = "Обновление установлено".into();
                        "Выйдите из Vively и откройте снова".into()
                    }
                    Err(e) => {
                        eprintln!("Vively update: {e}");
                        "Проверьте права на запись в папку".into()
                    }
                }
            }
            Err(e) => e,
        };
        ui.set_update_title(title.into());
        ui.set_update_note(note.into());
        ui.set_update_busy(self.installed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
