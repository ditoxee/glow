use super::*;
use crate::credentials::{forget_credentials, store_credentials};
use crate::yandex::SDeviceCode;
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    sync::atomic::Ordering,
};

const MAXIMUM_CONFIG_BYTES: u64 = 64 * 1024;

impl CGlow {
    pub fn start_device_login(&mut self, tx: &mut Tx) {
        if self.c_IsSigningIn {
            return;
        }
        if !self
            .c_Backend
            .c_Yandex
            .c_Config
            .is_device_login_configured()
        {
            self.select_auth_config(tx, Self::request_device_code);
            return;
        }
        self.request_device_code();
    }

    fn request_device_code(&mut self) {
        self.begin_login();
        self.c_Backend.device_code(self.c_AuthRequest);
    }

    pub fn sign_in(&mut self) {
        if self.c_IsSigningIn {
            return;
        }
        let Some(token) = normalize_token(self.c_Token.text.trim()) else {
            self.c_LoginError = Some("Вставьте OAuth-токен Яндекс Музыки".into());
            return;
        };
        self.begin_login();
        self.c_Token = TextEdit::default();
        self.c_Backend.account(self.c_AuthRequest, Some(token));
    }

    fn begin_login(&mut self) {
        self.cancel_login();
        self.c_CancelLogin = Arc::default();
        self.c_LoginError = None;
        self.c_IsSigningIn = true;
    }

    pub fn cancel_login(&mut self) {
        self.c_CancelLogin.store(true, Ordering::Relaxed);
        self.c_AuthRequest += 1;
        self.c_IsSigningIn = false;
        self.c_LoginCode = None;
    }

    pub(super) fn receive_device_code(&mut self, result: Result<SDeviceCode>, tx: &mut Tx) {
        let code = match result {
            Ok(code) => code,
            Err(error) => {
                self.c_IsSigningIn = false;
                self.c_LoginError = Some(error.to_string());
                return;
            }
        };
        self.c_LoginCode = Some((code.user_code.clone(), code.verification.clone()));
        self.open_device_page(tx);
        self.c_Backend
            .wait_for_device(self.c_AuthRequest, code, self.c_CancelLogin.clone());
    }

    pub fn open_device_page(&mut self, tx: &mut Tx) {
        let Some((_, address)) = &self.c_LoginCode else {
            return;
        };
        let opened = tx.open_url_then(address.as_str(), |state: &mut Self, result, _| {
            if let Err(error) = result {
                state.c_LoginError = Some(format!("Не удалось открыть браузер: {error}"));
            }
        });
        if let Err(error) = opened {
            self.c_LoginError = Some(format!("Не удалось открыть браузер: {error}"));
        }
    }

    pub(super) fn receive_account(
        &mut self,
        request: u64,
        result: Result<Option<(String, SYandexAccount)>>,
    ) {
        self.c_IsSigningIn = false;
        self.c_LoginCode = None;
        let (token, account) = match result {
            Ok(Some(session)) => session,
            Ok(None) => return,
            Err(error) => {
                self.c_LoginError = Some(format!("Не удалось войти: {error}"));
                return;
            }
        };
        self.c_LoginError = None;
        if request != 0
            && let Err(error) = store_credentials(&token)
        {
            self.c_LoginError = Some(format!(
                "Вход выполнен. Не удалось сохранить сессию: {error}"
            ));
        }
        self.activate_account(token, account);
    }

    fn activate_account(&mut self, token: String, account: SYandexAccount) {
        if self.c_Library.yandex_uid.as_ref() != Some(&account.uid) {
            self.c_Library.yandex_likes.clear();
            self.c_Library.yandex_uid = Some(account.uid.clone());
            self.rebuild_favorites();
            self.save_library();
        }
        self.c_Backend.c_Yandex.c_Token = Some(token);
        self.c_Account = Some(account);
        self.refresh_likes();
        self.refresh_playlists();
    }

    pub fn sign_out(&mut self) {
        if let Err(error) = forget_credentials() {
            self.status(format!("Не удалось выйти: {error}"));
            return;
        }
        self.cancel_login();
        self.c_Account = None;
        self.c_Backend.c_Yandex.c_Token = None;
        self.c_Library.yandex_uid = None;
        self.c_Library.yandex_likes.clear();
        self.c_AreLikesPending = false;
        self.c_LikesError = None;
        self.clear_playlists();
        self.c_LikeRequests.clear();
        self.stop_wave();
        self.rebuild_favorites();
        self.save_library();
    }

    pub fn choose_auth_config(&mut self, tx: &mut Tx) {
        self.select_auth_config(tx, |state| {
            state.status("Настройки Яндекс Музыки подключены")
        });
    }

    fn select_auth_config(&mut self, tx: &mut Tx, on_configured: fn(&mut Self)) {
        let options = FileDialogOptions {
            title: "Выберите файл настроек Яндекс Музыки".into(),
            ..Default::default()
        }
        .filter("Настройки Яндекс Музыки", &["properties"]);
        tx.open_file(options, move |state: &mut Self, result, _| match result {
            Ok(Some(path)) => match state.import_auth_config(&path) {
                Ok(()) => on_configured(state),
                Err(error) => state.c_LoginError = Some(error.to_string()),
            },
            Err(error) => state.c_LoginError = Some(error.to_string()),
            Ok(None) => {}
        });
    }

    fn import_auth_config(&mut self, path: &Path) -> Result<()> {
        let config_path = self
            .c_UserFile
            .as_ref()
            .context("Каталог настроек Glow недоступен")?
            .with_file_name("Yandex.properties");
        let mut properties = String::new();
        fs::File::open(path)?
            .take(MAXIMUM_CONFIG_BYTES + 1)
            .read_to_string(&mut properties)
            .context("Не удалось прочитать настройки")?;
        ensure!(
            properties.len() as u64 <= MAXIMUM_CONFIG_BYTES,
            "Файл настроек слишком большой"
        );
        let configuration = SYandexConfig::from_properties(&properties);
        ensure!(
            configuration.is_device_login_configured(),
            "В файле нужны идентификатор и секрет OAuth"
        );
        save_private_config(&config_path, properties.as_bytes())?;
        self.cancel_login();
        self.c_LoginError = None;
        self.c_Backend.c_Yandex.c_Config = configuration;
        Ok(())
    }
}

fn save_private_config(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("Каталог настроек Glow недоступен")?;
    let mut file =
        tempfile::NamedTempFile::new_in(parent).context("Не удалось создать файл настроек Glow")?;
    file.write_all(bytes)
        .and_then(|()| file.as_file().sync_all())
        .context("Не удалось записать настройки Glow")?;
    file.persist(path)
        .context("Не удалось сохранить настройки Glow")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_settings_are_available_on_next_launch() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("Glow-Yandex.properties");
        fs::write(
            &source,
            "yclient.yandexClientId=test-client\nyclient.yandexClientSecret=test-secret\n",
        )?;
        let mut glow = CGlow::default();
        glow.c_UserFile = Some(directory.path().join("Collections.json"));

        glow.import_auth_config(&source)?;

        assert!(
            glow.c_Backend
                .c_Yandex
                .c_Config
                .is_device_login_configured()
        );
        let saved = directory.path().join("Yandex.properties");
        assert!(SYandexConfig::from_files([saved]).is_device_login_configured());
        Ok(())
    }
}
