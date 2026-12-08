use crate::{
    contracts::*,
    http_client::CHttpClient,
    library::{CLibrary, EQuality},
};
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use url::Url;

const API: &str = "https://api.music.yandex.net";
const OAUTH: &str = "https://oauth.yandex.ru";
const ARTIST_PAGE_SIZE: &str = "48";
const RECENT_RELEASES: &str = "3";
const RECENT_ARTIST_TRACKS: usize = 12;
const TRACKS_PER_REQUEST: usize = 250;
const RECOMMENDATION_LIMIT: usize = 50;
pub const KEYCHAIN_SERVICE: &str = "dev.yclient.macos";
pub const KEYCHAIN_ACCOUNT: &str = "yandex-oauth";

#[derive(Clone, Default)]
pub struct SYandexConfig {
    pub client_id: String,
    pub client_secret: String,
    pub sign_salt: String,
    pub lyrics_key: String,
    pub liberty_lists: String,
}

impl SYandexConfig {
    pub fn load(explicit: Option<&Path>) -> Self {
        let mut files = explicit
            .map(Path::to_path_buf)
            .into_iter()
            .collect::<Vec<_>>();
        if let Ok(executable) = env::current_exe()
            && let Some(root) = executable
                .ancestors()
                .find(|path| path.join("settings.gradle.kts").is_file())
        {
            files.extend([
                root.join("local.properties"),
                root.join("gradle.properties"),
            ]);
        }
        if let Some(directory) = CLibrary::application_directory("YClient") {
            files.push(directory.join("Yandex.properties"));
        }
        Self::from_files(files)
    }

    /// Читает параметры из указанных файлов и переменных окружения.
    pub fn from_files(files: impl IntoIterator<Item = PathBuf>) -> Self {
        let contents: Vec<_> = files
            .into_iter()
            .filter_map(|file| fs::read_to_string(file).ok())
            .collect();
        Self::parse_properties(contents.iter().flat_map(|source| source.lines()))
    }

    /// Разбирает уже прочитанный файл настроек с учётом переменных окружения.
    pub fn from_properties(contents: &str) -> Self {
        Self::parse_properties(contents.lines())
    }

    fn parse_properties<'a>(lines: impl Iterator<Item = &'a str> + Clone) -> Self {
        let property = |environment: &str, key: &str| {
            env::var(environment)
                .ok()
                .filter(|value| !value.trim().is_empty())
                .or_else(|| {
                    lines.clone().find_map(|line| {
                        let (name, value) = line.split_once('=')?;
                        (name.trim() == key && !value.trim().is_empty())
                            .then(|| value.trim().to_owned())
                    })
                })
                .unwrap_or_default()
        };
        Self {
            client_id: property("YCLIENT_YANDEX_CLIENT_ID", "yclient.yandexClientId"),
            client_secret: property("YCLIENT_YANDEX_CLIENT_SECRET", "yclient.yandexClientSecret"),
            sign_salt: property("YCLIENT_YANDEX_SIGN_SALT", "yclient.yandexSignSalt"),
            lyrics_key: property("YCLIENT_YANDEX_LYRICS_KEY", "yclient.yandexLyricsSignKey"),
            liberty_lists: property("YCLIENT_LIBERTY_LIST_URLS", "yclient.libertyListUrls"),
        }
    }

    pub fn is_device_login_configured(&self) -> bool {
        !self.client_id.is_empty() && !self.client_secret.is_empty()
    }
}

#[derive(Clone)]
pub struct SYandexAccount {
    pub uid: String,
    pub login: String,
}

#[derive(Clone)]
pub struct SYandexPlaylist {
    pub s_Kind: u64,
    pub s_Title: String,
    pub s_Cover: Option<String>,
    pub s_TrackCount: usize,
}

pub struct SDeviceCode {
    pub user_code: String,
    pub verification: Url,
    code: String,
    deadline: Instant,
    interval: Duration,
    broker: Option<Url>,
}

#[derive(Clone)]
pub struct CYandex {
    pub c_Config: SYandexConfig,
    pub c_Token: Option<String>,
    pub c_Http: CHttpClient,
}

impl CYandex {
    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        let url = endpoint(API, path, query)?;
        let request = self.c_Http.request("GET", &url, self.c_Token.as_deref())?;
        unpack(CHttpClient::json(CHttpClient::check(request.call())?)?)
    }

    fn form(&self, path: &str, form: &[(&str, &str)]) -> Result<Value> {
        let url = endpoint(API, path, &[])?;
        let request = self.c_Http.request("POST", &url, self.c_Token.as_deref())?;
        unpack(CHttpClient::json(CHttpClient::check(
            request.send_form(form),
        )?)?)
    }

    pub fn account(&self) -> Result<SYandexAccount> {
        ensure!(self.c_Token.is_some(), "Войдите в Яндекс Музыку");
        let result = self.get("/account/status", &[])?;
        let account = &result["account"];
        let uid = value_text(&account["uid"]);
        ensure!(valid_number(&uid), "Яндекс не принял токен");
        Ok(SYandexAccount {
            uid,
            login: value_text(&account["login"]),
        })
    }

    pub fn search(&self, query: &str, page: usize) -> Result<Vec<STrack>> {
        let result = self.get(
            "/search",
            &[
                ("text", query),
                ("type", "track"),
                ("page", &page.to_string()),
            ],
        )?;
        Ok(yandex_tracks(&result["tracks"]["results"]))
    }

    /// Возвращает исполнителей из поисковой выдачи Яндекс Музыки.
    pub fn search_artists(&self, query: &str) -> Result<Vec<SArtistSearchResult>> {
        // Сервис требует явный номер страницы даже для первой выдачи.
        const FIRST_PAGE: &str = "0";
        let result = self.get(
            "/search",
            &[("text", query), ("type", "artist"), ("page", FIRST_PAGE)],
        )?;
        let mut seen = HashSet::new();
        Ok(entries(&result["artists"]["results"])
            .iter()
            .filter_map(yandex_search_artist)
            .filter(|artist| seen.insert(artist.s_Reference.s_Id.clone()))
            .collect())
    }

    pub fn album(&self, id: &str) -> Result<SAlbum> {
        ensure!(valid_number(id), "Неверный идентификатор альбома");
        let result = self.get(&format!("/albums/{id}/with-tracks"), &[])?;
        yandex_album(&result).ok_or_else(|| anyhow!("Альбом недоступен"))
    }

    /// Загружает карточку по ID исполнителя или восстанавливает его по треку либо альбому.
    pub fn artist(&self, artist_id: Option<&str>, track: &STrack) -> Result<SArtistProfile> {
        let id = match artist_id {
            Some(id) => id.to_owned(),
            None if !track.id.is_empty() => self.track_artist(&track.id)?.s_Id,
            None => {
                let album_id = track
                    .album_id
                    .as_deref()
                    .context("Альбом исполнителя недоступен")?;
                let album = self.album(album_id)?;
                album
                    .artists
                    .into_iter()
                    .next()
                    .context("Яндекс не вернул исполнителя для этого альбома")?
                    .s_Id
            }
        };
        self.artist_by_id(&id)
    }

    /// Загружает профиль и каталог исполнителя по ID из Яндекс Музыки.
    pub fn artist_by_id(&self, id: &str) -> Result<SArtistProfile> {
        ensure!(
            valid_number(id),
            "Некорректный ID исполнителя Яндекс Музыки"
        );
        thread::scope(|scope| {
            let catalog = scope.spawn(|| self.artist_tracks(id, 0));
            let recent = scope.spawn(|| self.artist_recent(id));
            let details = self.get(&format!("/artists/{id}/brief-info"), &[])?;
            Ok(SArtistProfile {
                s_Reference: yandex_artist(&details["artist"])
                    .context("Яндекс не вернул исполнителя")?,
                s_Source: ESource::Yandex,
                s_Cover: cover_url(&details["artist"]["cover"]["uri"]),
                s_Popular: yandex_tracks(&details["popularTracks"]),
                s_Recent: recent
                    .join()
                    .map_err(|_| anyhow!("Не удалось загрузить релизы исполнителя"))??,
                s_Catalog: catalog
                    .join()
                    .map_err(|_| anyhow!("Не удалось загрузить треки исполнителя"))??,
            })
        })
    }

    fn track_artist(&self, id: &str) -> Result<SArtistReference> {
        ensure!(valid_number(id), "Некорректный ID трека Яндекс Музыки");
        let tracks = self.get(&format!("/tracks/{id}"), &[])?;
        entries(&tracks[0]["artists"])
            .iter()
            .find_map(yandex_artist)
            .context("Яндекс не вернул исполнителя для этого трека")
    }

    /// Загружает одну страницу дискографии и возвращает курсор следующей страницы.
    pub fn artist_tracks(&self, id: &str, page: usize) -> Result<SArtistTracks> {
        ensure!(
            valid_number(id),
            "Некорректный ID исполнителя Яндекс Музыки"
        );
        let result = self.get(
            &format!("/artists/{id}/tracks"),
            &[("page", &page.to_string()), ("page-size", ARTIST_PAGE_SIZE)],
        )?;
        Ok(yandex_artist_page(id, page, &result))
    }

    fn artist_recent(&self, id: &str) -> Result<Vec<STrack>> {
        let releases = self.get(
            &format!("/artists/{id}/direct-albums"),
            &[
                ("page", "0"),
                ("page-size", RECENT_RELEASES),
                ("sort-by", "year"),
                ("sort-order", "desc"),
            ],
        )?;
        let mut releases = entries(&releases["albums"]).iter().collect::<Vec<_>>();
        releases.sort_by_key(|release| std::cmp::Reverse(release["releaseDate"].as_str()));
        let mut recent = Vec::new();
        let mut seen = HashSet::new();
        for release in releases {
            let album = self.album(&value_text(&release["id"]))?;
            recent.extend(
                album
                    .tracks
                    .into_iter()
                    .filter(|track| seen.insert(track.id.clone())),
            );
            if recent.len() >= RECENT_ARTIST_TRACKS {
                break;
            }
        }
        recent.truncate(RECENT_ARTIST_TRACKS);
        Ok(recent)
    }

    pub fn chart(&self) -> Result<Vec<STrack>> {
        let result = self.get("/landing3/chart", &[])?;
        Ok(yandex_tracks(&result["chart"]["tracks"]))
    }

    pub fn likes(&self, uid: &str) -> Result<Vec<STrack>> {
        ensure!(valid_number(uid), "Неверный идентификатор аккаунта");
        let result = self.get(&format!("/users/{uid}/likes/tracks"), &[])?;
        let ids: Vec<_> = entries(&result["library"]["tracks"])
            .iter()
            .map(|track| value_text(&track["id"]))
            .filter(|id| valid_number(id))
            .collect();
        self.tracks_by_id(&ids)
    }

    fn tracks_by_id(&self, ids: &[String]) -> Result<Vec<STrack>> {
        let mut tracks = Vec::new();
        for chunk in ids.chunks(TRACKS_PER_REQUEST) {
            let reply = self.form(
                "/tracks",
                &[("track-ids", &chunk.join(",")), ("with-positions", "false")],
            )?;
            tracks.extend(yandex_tracks(&reply));
        }
        Ok(tracks)
    }

    /// Загружает список плейлистов владельца из подключённого аккаунта.
    pub fn playlists(&self, uid: &str) -> Result<Vec<SYandexPlaylist>> {
        ensure!(
            valid_number(uid) && self.c_Token.is_some(),
            "Войдите в Яндекс Музыку"
        );
        let result = self.get(&format!("/users/{uid}/playlists/list"), &[])?;
        let playlists = result
            .as_array()
            .context("Яндекс вернул неожиданный список плейлистов")?;
        Ok(playlists.iter().filter_map(yandex_playlist).collect())
    }

    /// Загружает треки плейлиста, сохраняя порядок и повторы.
    pub fn playlist_tracks(&self, uid: &str, kind: u64) -> Result<Vec<STrack>> {
        ensure!(
            valid_number(uid) && self.c_Token.is_some(),
            "Войдите в Яндекс Музыку"
        );
        let result = self.get(&format!("/users/{uid}/playlists/{kind}"), &[])?;
        let tracks = entries(&result["tracks"]);
        let mut by_id: std::collections::HashMap<_, _> = yandex_tracks(&result["tracks"])
            .into_iter()
            .map(|track| (track.id.clone(), track))
            .collect();
        let ids: Vec<_> = tracks
            .iter()
            .map(|entry| {
                [value_text(&entry["id"]), value_text(&entry["track"]["id"])]
                    .into_iter()
                    .find(|id| valid_number(id))
                    .unwrap_or_default()
            })
            .collect();
        let missing: Vec<_> = ids
            .iter()
            .filter(|id| !id.is_empty() && !by_id.contains_key(*id))
            .cloned()
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        by_id.extend(
            self.tracks_by_id(&missing)?
                .into_iter()
                .map(|track| (track.id.clone(), track)),
        );
        Ok(ids.iter().filter_map(|id| by_id.get(id).cloned()).collect())
    }

    pub fn recommendations(&self, likes: &[STrack]) -> Vec<SAlbum> {
        let mut seen = HashSet::new();
        likes
            .iter()
            .take(RECOMMENDATION_LIMIT)
            .filter_map(|track| {
                let id = track.album_id.as_deref()?;
                if !seen.insert(id) {
                    return None;
                }
                Some(SAlbum {
                    id: id.to_owned(),
                    title: track
                        .album_title
                        .clone()
                        .unwrap_or_else(|| track.title.clone()),
                    artist: track.artist.clone(),
                    artists: track.artists.clone(),
                    cover: track.cover.clone(),
                    tracks: Vec::new(),
                    year: None,
                })
            })
            .take(5)
            .collect()
    }

    pub fn set_like(&self, uid: &str, id: &str, is_liked: bool) -> Result<()> {
        ensure!(
            valid_number(uid) && valid_number(id),
            "Некорректный идентификатор лайка"
        );
        let action = if is_liked { "add-multiple" } else { "remove" };
        self.form(
            &format!("/users/{uid}/likes/tracks/{action}"),
            &[("track-ids", id)],
        )?;
        Ok(())
    }

    /// Получает очередную подборку для персональной волны или станции по треку.
    pub fn wave(&self, station: &EWaveStation, last_track: Option<&str>) -> Result<SWaveBatch> {
        let mut query = vec![("settings2", "true")];
        if let Some(id) = last_track {
            query.push(("queue", id));
        }
        let result = self.get(&format!("{}/tracks", wave_station_path(station)?), &query)?;
        Ok(SWaveBatch {
            s_Id: value_text(&result["batchId"]),
            s_Tracks: yandex_tracks(&result["sequence"]),
        })
    }

    pub fn wave_feedback(
        &self,
        station: &EWaveStation,
        event: &str,
        batch: &str,
        track: Option<&STrack>,
        seconds: f64,
    ) -> Result<()> {
        let timestamp = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let origin = match station {
            EWaveStation::Personal => "mobile-radio-user-onyourwave",
            EWaveStation::Track(_) => "mobile-radio-track",
        };
        let mut payload = json!({"type": event, "timestamp": timestamp, "from": origin});
        if let Some(track) = track {
            payload["trackId"] = json!(
                track
                    .album_id
                    .as_ref()
                    .map_or_else(|| track.id.clone(), |album| format!("{}:{album}", track.id))
            );
            if matches!(event, "trackFinished" | "skip") {
                payload["totalPlayedSeconds"] = json!((seconds * 10.).round() / 10.);
            }
            if event == "trackFinished" {
                payload["trackLengthSeconds"] = json!(track.duration);
            }
        }
        let query = if batch.is_empty() {
            &[][..]
        } else {
            &[("batch-id", batch)][..]
        };
        let url = endpoint(
            API,
            &format!("{}/feedback", wave_station_path(station)?),
            query,
        )?;
        let request = self.c_Http.request("POST", &url, self.c_Token.as_deref())?;
        CHttpClient::check(request.send_json(payload))?;
        Ok(())
    }

    pub fn stream(&self, id: &str, quality: EQuality) -> Result<Url> {
        ensure!(valid_number(id), "Неверный идентификатор трека");
        let response = self.get(&format!("/tracks/{id}/download-info"), &[])?;
        let best = choose_variant(entries(&response), quality)
            .ok_or_else(|| anyhow!("Яндекс не вернул доступный аудиопоток"))?;
        let mut url = https_url(best["downloadInfoUrl"].as_str().unwrap_or_default())
            .ok_or_else(|| anyhow!("Некорректный адрес аудиопотока"))?;
        if self.c_Config.sign_salt.is_empty()
            && let Some(broker) = public_oauth_broker()
        {
            let reply = self.broker_form(&broker, "/v1/stream", &[("url", url.as_str())])?;
            return reply["url"]
                .as_str()
                .and_then(https_url)
                .context("Не удалось получить ссылку на поток Яндекс Музыки");
        }
        let mut query: Vec<_> = url
            .query_pairs()
            .into_owned()
            .filter(|(key, _)| key != "format")
            .collect();
        query.push(("format".into(), "json".into()));
        url.query_pairs_mut().clear().extend_pairs(query);
        let reply = CHttpClient::json(self.c_Http.get(&url)?)?;
        sign_stream(
            &self.c_Config.sign_salt,
            &value_text(&reply["host"]),
            &value_text(&reply["path"]),
            &value_text(&reply["s"]),
            &value_text(&reply["ts"]),
        )
    }

    pub fn lyrics(&self, id: &str) -> Result<Option<SLyrics>> {
        if self.c_Config.lyrics_key.is_empty() || !valid_number(id) {
            return Ok(None);
        }
        for format in ["LRC", "TEXT"] {
            let timestamp = chrono::Utc::now().timestamp().to_string();
            let mut signer = Hmac::<Sha256>::new_from_slice(self.c_Config.lyrics_key.as_bytes())?;
            signer.update(format!("{id}{timestamp}").as_bytes());
            let signature = STANDARD.encode(signer.finalize().into_bytes());
            let url = endpoint(
                API,
                &format!("/tracks/{id}/lyrics"),
                &[
                    ("format", format),
                    ("timeStamp", &timestamp),
                    ("sign", &signature),
                ],
            )?;
            let request = self.c_Http.request("GET", &url, self.c_Token.as_deref())?;
            let response = match request.call() {
                Err(ureq::Error::Status(400 | 404, _)) => continue,
                other => {
                    CHttpClient::check(other).context("Яндекс Музыка отклонила запрос текста")?
                }
            };
            let reply = unpack(CHttpClient::json(response)?)?;
            if let Some(url) = reply["downloadUrl"].as_str().and_then(https_url) {
                let response = self
                    .c_Http
                    .get(&url)
                    .context("Не удалось скачать файл текста Яндекс Музыки")?;
                let lyrics = parse_lyrics(&String::from_utf8(CHttpClient::bytes(response)?)?);
                if !lyrics.lines.is_empty() {
                    return Ok(Some(lyrics));
                }
            }
        }
        Ok(None)
    }

    pub fn device_code(&self) -> Result<SDeviceCode> {
        self.device_code_for("YClient (Mac)")
    }

    /// Показывает, доступен ли вход без импорта нового файла.
    pub fn can_start_device_login(&self) -> bool {
        self.c_Config.is_device_login_configured() || public_oauth_broker().is_some()
    }

    /// Запрашивает код входа, привязанный к имени приложения.
    pub fn device_code_for(&self, name: &str) -> Result<SDeviceCode> {
        let broker = if self.c_Config.is_device_login_configured() {
            None
        } else {
            Some(
                public_oauth_broker()
                    .context("Для входа по коду нужны настройки OAuth Яндекс Музыки")?,
            )
        };
        let reply = match &broker {
            Some(broker) => {
                self.broker_form(broker, "/v1/device/code", &[("device_name", name)])?
            }
            None => self.oauth(
                "/device/code",
                &[
                    ("client_id", &self.c_Config.client_id),
                    ("device_name", name),
                ],
            )?,
        };
        let code = value_text(&reply["device_code"]);
        let user_code = value_text(&reply["user_code"]);
        ensure!(
            !code.is_empty() && !user_code.is_empty(),
            "Яндекс не выдал код устройства. Проверьте настройки приложения для входа по коду"
        );
        let verification = reply["verification_url"]
            .as_str()
            .and_then(https_url)
            .filter(|url| {
                matches!(
                    url.host_str(),
                    Some("ya.ru" | "yandex.ru" | "oauth.yandex.ru")
                )
            })
            .unwrap_or(Url::parse("https://ya.ru/device")?);
        let deadline = Instant::now()
            + Duration::from_secs(reply["expires_in"].as_u64().unwrap_or(300).clamp(1, 1800));
        let interval = Duration::from_secs(reply["interval"].as_u64().unwrap_or(5).clamp(1, 60));
        Ok(SDeviceCode {
            code,
            user_code,
            verification,
            deadline,
            interval,
            broker,
        })
    }

    pub fn poll_device(
        &self,
        code: &SDeviceCode,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<String> {
        let mut interval = code.interval;
        while !is_cancelled() && Instant::now() < code.deadline {
            std::thread::sleep(interval);
            if is_cancelled() || Instant::now() >= code.deadline {
                break;
            }
            let reply = self.device_token_reply(code)?;
            if let Some(token) = reply["access_token"].as_str().and_then(normalize_token) {
                return Ok(token);
            }
            match reply["error"].as_str() {
                Some("authorization_pending") => {}
                Some("slow_down") => interval += Duration::from_secs(2),
                _ => bail!("Яндекс отклонил код устройства"),
            }
        }
        bail!("Код устройства больше не действует")
    }

    fn device_token_reply(&self, code: &SDeviceCode) -> Result<Value> {
        if let Some(broker) = &code.broker {
            return self.broker_form(broker, "/v1/device/token", &[("code", &code.code)]);
        }
        self.oauth(
            "/token",
            &[
                ("grant_type", "device_code"),
                ("code", &code.code),
                ("client_id", &self.c_Config.client_id),
                ("client_secret", &self.c_Config.client_secret),
            ],
        )
    }

    fn broker_form(&self, broker: &Url, path: &str, form: &[(&str, &str)]) -> Result<Value> {
        self.post_oauth_form(&broker.join(path)?, form)
            .context("Сервис Яндекс Музыки недоступен")
    }

    fn oauth(&self, path: &str, form: &[(&str, &str)]) -> Result<Value> {
        self.post_oauth_form(&endpoint(OAUTH, path, &[])?, form)
    }

    fn post_oauth_form(&self, url: &Url, form: &[(&str, &str)]) -> Result<Value> {
        let request = self.c_Http.request("POST", url, None)?;
        match request.send_form(form) {
            Ok(reply) | Err(ureq::Error::Status(400, reply)) => CHttpClient::json(reply),
            other => CHttpClient::json(CHttpClient::check(other)?),
        }
    }
}

fn public_oauth_broker() -> Option<Url> {
    let url = https_url(option_env!("GLOW_YANDEX_OAUTH_URL")?)?;
    (url.path() == "/" && url.query().is_none() && url.fragment().is_none()).then_some(url)
}

fn valid_number(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn yandex_playlist(value: &Value) -> Option<SYandexPlaylist> {
    let title = value["title"].as_str()?.trim();
    if title.is_empty() {
        return None;
    }
    Some(SYandexPlaylist {
        s_Kind: value_text(&value["kind"]).parse().ok()?,
        s_Title: title.to_owned(),
        s_Cover: cover_url(&value["cover"]["uri"])
            .or_else(|| cover_url(&value["cover"]["items"][0]))
            .or_else(|| cover_url(&value["ogImage"])),
        s_TrackCount: value["trackCount"]
            .as_u64()
            .and_then(|count| count.try_into().ok())
            .unwrap_or_default(),
    })
}

fn yandex_search_artist(value: &Value) -> Option<SArtistSearchResult> {
    Some(SArtistSearchResult {
        s_Reference: yandex_artist(value)?,
        s_Cover: cover_url(&value["cover"]["uri"]).or_else(|| cover_url(&value["ogImage"])),
    })
}

fn yandex_artist_page(id: &str, page: usize, result: &Value) -> SArtistTracks {
    let pager = &result["pager"];
    let next_page = page.checked_add(1).filter(|next| {
        let per_page = pager["perPage"].as_u64().unwrap_or_default();
        let total = pager["total"].as_u64().unwrap_or_default();
        per_page != 0 && (*next as u64).saturating_mul(per_page) < total
    });
    SArtistTracks {
        s_Tracks: yandex_tracks(&result["tracks"]),
        s_Next: next_page.map(|page| EArtistCursor::Yandex {
            artist_id: id.to_owned(),
            page,
        }),
    }
}

fn wave_station_path(station: &EWaveStation) -> Result<String> {
    match station {
        EWaveStation::Personal => Ok("/rotor/station/user:onyourwave".to_owned()),
        EWaveStation::Track(id) => {
            ensure!(valid_number(id), "Некорректный ID трека для Моей волны");
            Ok(format!("/rotor/station/track:{id}"))
        }
    }
}

fn endpoint(origin: &str, path: &str, query: &[(&str, &str)]) -> Result<Url> {
    let mut url = Url::parse(&format!("{origin}{path}"))?;
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    Ok(url)
}

fn unpack(reply: Value) -> Result<Value> {
    reply
        .get("result")
        .cloned()
        .ok_or_else(|| anyhow!("Яндекс Музыка вернула неожиданный ответ"))
}

fn choose_variant(variants: &[Value], quality: EQuality) -> Option<&Value> {
    variants
        .iter()
        .filter(|variant| variant["codec"] == "mp3")
        .min_by_key(|variant| {
            let bitrate = variant["bitrateInKbps"].as_u64().unwrap_or_default();
            (
                variant["preview"] == true,
                bitrate > quality.bitrate(),
                bitrate.abs_diff(quality.bitrate()),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn читает_пагинацию_исполнителя() {
        let reply = json!({"pager": {"page": 1, "perPage": 48, "total": 97}});
        assert!(matches!(
            yandex_artist_page("73", 1, &reply).s_Next,
            Some(EArtistCursor::Yandex { page: 2, .. })
        ));
        assert!(yandex_artist_page("73", 2, &reply).s_Next.is_none());
    }

    #[test]
    fn строит_станцию_трека_с_числовым_id() {
        assert_eq!(
            wave_station_path(&EWaveStation::Track("10994777".into())).unwrap(),
            "/rotor/station/track:10994777"
        );
        assert!(wave_station_path(&EWaveStation::Track("a/b".into())).is_err());
    }

    #[test]
    fn читает_карточку_исполнителя_из_поиска() {
        let artist = yandex_search_artist(&json!({
            "id": 13905,
            "name": "Daft Punk",
            "cover": {"uri": "avatars.yandex.net/get-music-content/123/image/%%"},
        }))
        .unwrap();
        assert_eq!(artist.s_Reference.s_Id, "13905");
        assert_eq!(
            artist.s_Cover.as_deref(),
            Some("https://avatars.yandex.net/get-music-content/123/image/400x400")
        );
        assert!(yandex_search_artist(&json!({"id": "invalid", "name": "Daft Punk"})).is_none());
    }

    #[test]
    #[ignore = "Обращается к живому каталогу Яндекс Музыки"]
    fn проверяет_карточку_в_яндексе() -> Result<()> {
        let yandex = CYandex {
            c_Config: SYandexConfig::default(),
            c_Token: None,
            c_Http: CHttpClient::default(),
        };
        let profile = yandex.artist(Some("41109"), &STrack::default())?;
        assert_eq!(profile.s_Reference.s_Id, "41109");
        assert!(!profile.s_Recent.is_empty() && !profile.s_Popular.is_empty());
        assert!(!profile.s_Catalog.s_Tracks.is_empty());
        let Some(EArtistCursor::Yandex { artist_id, page }) = profile.s_Catalog.s_Next else {
            panic!("Каталог должен содержать следующую страницу");
        };
        let next = yandex.artist_tracks(&artist_id, page)?;
        assert!(!next.s_Tracks.is_empty());
        assert_ne!(profile.s_Catalog.s_Tracks[0].id, next.s_Tracks[0].id);
        assert!(!yandex.track_artist("10994777")?.s_Name.is_empty());
        Ok(())
    }

    #[test]
    fn предпочитает_полный_трек_даже_при_лучшем_битрейте_превью() {
        let variants = [
            json!({"codec":"mp3","bitrateInKbps":320,"preview":true}),
            json!({"codec":"mp3","bitrateInKbps":192,"preview":false}),
            json!({"codec":"flac","bitrateInKbps":900,"preview":false}),
        ];
        assert_eq!(
            choose_variant(&variants, EQuality::High),
            Some(&variants[1])
        );
        assert_eq!(
            choose_variant(&variants[..1], EQuality::High),
            Some(&variants[0])
        );
    }
}
