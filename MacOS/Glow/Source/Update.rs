use super::*;
use crate::{
    http_client::{CHttpClient, SHttpStatus},
    style::{self, EIcon},
    views,
};
use anyhow::{Context, Result, ensure};
use rune::{El, col, row};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    time::Duration,
};

#[cfg(target_os = "macos")]
#[path = "MacUpdate.rs"]
pub(crate) mod mac_update;
#[cfg(target_os = "macos")]
pub(crate) use mac_update::SDownloadedUpdate;
#[cfg(not(target_os = "macos"))]
pub(crate) type SDownloadedUpdate = std::path::PathBuf;

const RELEASE_API: &str = "https://api.github.com/repos/ditoxee/glow/releases/latest";
// Старые ссылки остаются действительными после переименования репозитория.
const RELEASE_DOWNLOAD_PATHS: [&str; 2] = [
    "/ditoxee/glow/releases/download/",
    "/ditoxee/flow/releases/download/",
];
const CHECK_INTERVAL: f64 = 6.0 * 60.0 * 60.0;
const MAXIMUM_ASSET_BYTES: u64 = 512 * 1024 * 1024;
const COPY_BUFFER_BYTES: usize = 64 * 1024;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Clone)]
pub(crate) struct SRelease {
    c_Version: String,
    c_Address: Url,
    c_Size: u64,
    c_Digest: String,
}

#[derive(Default)]
pub(crate) struct CUpdater {
    c_Release: Option<SRelease>,
    c_IsChecking: bool,
    c_IsDownloading: bool,
    c_IsUpToDate: bool,
    c_Error: Option<String>,
    c_HiddenVersion: Option<String>,
    c_NextCheck: f64,
}

#[derive(Deserialize)]
struct SGitHubRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<SGitHubAsset>,
}

#[derive(Deserialize)]
struct SGitHubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

impl CGlow {
    pub(super) fn poll_updates(&mut self, clock: f64, tx: &mut Tx) -> bool {
        if self.c_IsHeadless {
            return false;
        }
        let was_due = clock >= self.c_Updater.c_NextCheck;
        if was_due {
            self.c_Updater.c_NextCheck = clock + CHECK_INTERVAL;
            self.check_for_updates();
        }
        tx.wake_at(self.c_Updater.c_NextCheck);
        was_due
    }

    pub fn check_for_updates(&mut self) {
        if self.c_Updater.c_IsChecking || self.c_Updater.c_IsDownloading {
            return;
        }
        self.c_Updater.c_NextCheck = self.c_LastFrame + CHECK_INTERVAL;
        self.c_Updater.c_Error = None;
        self.c_Updater.c_IsChecking = true;
        let http = self.c_Backend.c_Yandex.c_Http.clone();
        self.c_Backend
            .send(move || EEvent::UpdateChecked(find_update(&http)));
    }

    pub(super) fn receive_update(&mut self, result: Result<Option<SRelease>>) {
        self.c_Updater.c_IsChecking = false;
        match result {
            Ok(release) => {
                self.c_Updater.c_IsUpToDate = release.is_none();
                self.c_Updater.c_Release = release;
            }
            Err(error) => {
                self.c_Updater.c_Error = Some(format!("Не удалось проверить обновления: {error}"))
            }
        }
    }

    fn apply_update(&mut self) {
        if self.c_Updater.c_IsDownloading {
            return;
        }
        let Some(release) = self.c_Updater.c_Release.clone() else {
            return;
        };
        self.c_Updater.c_Error = None;
        self.c_Updater.c_IsDownloading = true;
        let http = self.c_Backend.c_Yandex.c_Http.clone();
        self.c_Backend
            .send(move || EEvent::UpdateDownloaded(download(&http, &release)));
    }

    pub(super) fn receive_installer(&mut self, result: Result<SDownloadedUpdate>, tx: &mut Tx) {
        self.c_Updater.c_IsDownloading = false;
        match result.and_then(|installer| apply_installer(installer, tx)) {
            Ok(message) => self.status(message),
            Err(error) => {
                let message = format!("Не удалось открыть обновление: {error}");
                self.c_Updater.c_Error = Some(message.clone());
                self.status(message);
            }
        }
    }

    fn dismiss_update(&mut self) {
        self.c_Updater.c_HiddenVersion = self
            .c_Updater
            .c_Release
            .as_ref()
            .map(|release| release.c_Version.clone());
    }
}

#[cfg(target_os = "macos")]
fn apply_installer(installer: SDownloadedUpdate, tx: &mut Tx) -> Result<&'static str> {
    mac_update::start_helper(installer)?;
    tx.quit();
    Ok("Glow перезапускается для установки обновления")
}

#[cfg(not(target_os = "macos"))]
fn apply_installer(installer: SDownloadedUpdate, tx: &mut Tx) -> Result<&'static str> {
    tx.open_path(&installer)
        .context("Не удалось открыть установщик")?;
    Ok("Установщик Glow проверен")
}

fn find_update(http: &CHttpClient) -> Result<Option<SRelease>> {
    let response = match http.get(&Url::parse(RELEASE_API)?) {
        Ok(response) => response,
        Err(error)
            if error
                .downcast_ref::<SHttpStatus>()
                .is_some_and(|status| status.0 == 404) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let release = serde_json::from_slice(&CHttpClient::bytes(response)?)?;
    parse_release(release, env!("CARGO_PKG_VERSION"), asset_name())
}

fn parse_release(release: SGitHubRelease, installed: &str, name: &str) -> Result<Option<SRelease>> {
    let tag = release.tag_name;
    let Some(version) = tag
        .strip_prefix('v')
        .filter(|version| parse_version(version).is_some())
    else {
        return Ok(None);
    };
    if release.draft || release.prerelease || parse_version(version) <= parse_version(installed) {
        return Ok(None);
    }
    let asset = release
        .assets
        .into_iter()
        .find(|asset| asset.name == name)
        .context("Для этой платформы установщик ещё недоступен")?;
    let address =
        https_url(&asset.browser_download_url).context("Некорректный адрес установщика")?;
    ensure!(
        address.host_str() == Some("github.com")
            && address.port().is_none()
            && RELEASE_DOWNLOAD_PATHS
                .iter()
                .any(|prefix| address.path() == format!("{prefix}{tag}/{name}"))
            && address.query().is_none()
            && address.fragment().is_none(),
        "Установщик опубликован по неожиданному адресу"
    );
    ensure!(
        (1..=MAXIMUM_ASSET_BYTES).contains(&asset.size),
        "Некорректный размер установщика"
    );
    let digest = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|digest| digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .context("GitHub не предоставил контрольную сумму установщика")?;
    Ok(Some(SRelease {
        c_Version: version.into(),
        c_Address: address,
        c_Size: asset.size,
        c_Digest: digest.into(),
    }))
}

fn parse_version(version: &str) -> Option<(u32, u32, u32)> {
    let mut components = version.split('.');
    let mut next = || {
        let digits = components.next()?;
        if digits.is_empty()
            || (digits.len() > 1 && digits.starts_with('0'))
            || !digits.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        digits.parse().ok()
    };
    let number = (next()?, next()?, next()?);
    components.next().is_none().then_some(number)
}

fn asset_name() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "Glow-macOS-arm64.dmg",
        ("macos", "x86_64") => "Glow-macOS-x64.dmg",
        ("windows", "x86_64") => "Glow-Windows-x64.exe",
        _ => "",
    }
}

fn download(http: &CHttpClient, release: &SRelease) -> Result<SDownloadedUpdate> {
    let file_name = asset_name();
    ensure!(
        !file_name.is_empty(),
        "Автообновление для этой платформы недоступно"
    );
    let directory = tempfile::Builder::new().prefix("GlowUpdate-").tempdir()?;
    let file_path = directory.path().join(file_name);
    let response = http.get_with_timeout(&release.c_Address, DOWNLOAD_TIMEOUT)?;
    let mut installer = File::create(&file_path)?;
    verify_download(response.into_reader(), &mut installer, release)?;
    installer.sync_all()?;
    drop(installer);

    #[cfg(target_os = "macos")]
    return mac_update::stage(&file_path, &release.c_Version);

    #[cfg(not(target_os = "macos"))]
    Ok(directory.keep().join(file_name))
}

fn verify_download(
    mut reader: impl Read,
    mut writer: impl Write,
    release: &SRelease,
) -> Result<()> {
    let mut remaining = release.c_Size;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; COPY_BUFFER_BYTES];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        remaining = remaining
            .checked_sub(count as u64)
            .context("Размер скачанного файла превышает указанный GitHub")?;
        digest.update(&buffer[..count]);
        writer.write_all(&buffer[..count])?;
    }
    ensure!(
        remaining == 0
            && format!("{:x}", digest.finalize()).eq_ignore_ascii_case(&release.c_Digest),
        "Размер или SHA-256 файла не совпадает с данными GitHub"
    );
    Ok(())
}

pub(crate) fn banner(state: &CGlow) -> Option<El> {
    let updater = &state.c_Updater;
    let release = updater.c_Release.as_ref()?;
    if updater.c_HiddenVersion.as_ref() == Some(&release.c_Version) {
        return None;
    }
    Some(
        row()
            .key("update-banner")
            .w_full()
            .h(40.0)
            .px(17.0)
            .gap(12.0)
            .items_center()
            .justify_center()
            .fill(style::color(style::CONTROL))
            .child(style::icon(EIcon::Download, 16.0, style::PRIMARY))
            .child(style::label(
                format!("Доступен Glow {}", release.c_Version),
                13.0,
                600.0,
                style::PRIMARY,
            ))
            .child(update_button(updater))
            .child(
                style::glyph("dismiss-update", "Скрыть уведомление", EIcon::Close, false)
                    .on_press(CGlow::dismiss_update),
            ),
    )
}

pub(crate) fn settings(state: &CGlow) -> El {
    let updater = &state.c_Updater;
    let mut pane = col()
        .gap(8.0)
        .child(style::label("Обновления", 17.0, 620.0, style::PRIMARY))
        .child(style::label(
            format!("Установленная версия {}", env!("CARGO_PKG_VERSION")),
            12.0,
            480.0,
            style::SECONDARY,
        ))
        .child(
            row()
                .gap(8.0)
                .child(
                    views::pill(
                        "check-update",
                        if updater.c_IsChecking {
                            "Проверяем…"
                        } else {
                            "Проверить обновления"
                        },
                        EIcon::Repeat,
                    )
                    .on_press(CGlow::check_for_updates),
                )
                .children(updater.c_Release.is_some().then(|| update_button(updater))),
        );
    if let Some(error) = &updater.c_Error {
        pane = pane.child(style::label(error.clone(), 12.0, 480.0, style::SECONDARY).wrap());
    } else if updater.c_IsUpToDate && !updater.c_IsChecking {
        pane = pane.child(style::label(
            "Установлена последняя версия",
            12.0,
            480.0,
            style::SECONDARY,
        ));
    }
    pane
}

fn update_button(updater: &CUpdater) -> El {
    views::pill(
        "get-update",
        if updater.c_IsDownloading {
            "Загружаем…"
        } else {
            "Обновить"
        },
        EIcon::Download,
    )
    .on_press(CGlow::apply_update)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> SGitHubRelease {
        SGitHubRelease {
            tag_name: "v0.10.0".into(),
            draft: false,
            prerelease: false,
            assets: vec![SGitHubAsset {
                name: "Glow-Windows-x64.exe".into(),
                browser_download_url:
                    "https://github.com/ditoxee/glow/releases/download/v0.10.0/Glow-Windows-x64.exe"
                        .into(),
                size: 3,
                digest: Some(format!("sha256:{:x}", Sha256::digest(b"abc"))),
            }],
        }
    }

    #[test]
    fn принимает_старый_адрес_и_отклоняет_чужой_репозиторий() {
        let name = "Glow-Windows-x64.exe";
        let mut legacy = fixture();
        legacy.assets[0].browser_download_url = legacy.assets[0]
            .browser_download_url
            .replace("/ditoxee/glow/", "/ditoxee/flow/");
        assert!(parse_release(legacy, "0.9.0", name).unwrap().is_some());

        let mut foreign = fixture();
        foreign.assets[0].browser_download_url = foreign.assets[0]
            .browser_download_url
            .replace("/ditoxee/glow/", "/foreign/glow/");
        assert!(parse_release(foreign, "0.9.0", name).is_err());
    }

    #[test]
    fn выбирает_свежий_релиз_для_платформы() {
        let name = "Glow-Windows-x64.exe";
        assert!(parse_release(fixture(), "0.9.0", name).unwrap().is_some());
        assert!(parse_release(fixture(), "0.10.0", name).unwrap().is_none());
        assert!(parse_release(fixture(), "0.9.0", "Glow-macOS-arm64.dmg").is_err());
    }

    #[test]
    fn сверяет_размер_и_хеш_установщика() {
        let release = parse_release(fixture(), "0.9.0", "Glow-Windows-x64.exe")
            .unwrap()
            .unwrap();
        assert!(verify_download(&b"abc"[..], Vec::new(), &release).is_ok());
        assert!(verify_download(&b"xyz"[..], Vec::new(), &release).is_err());
        assert!(verify_download(&b"abcd"[..], Vec::new(), &release).is_err());
    }
}
