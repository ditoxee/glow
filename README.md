# Glow

Неофициальный музыкальный плеер для Android, macOS и Windows. Android-клиент использует Kotlin, Jetpack Compose и Media3, настольный клиент — Rust и Rune. [Rune](https://github.com/anomalyco/rune)

- Поиск треков и исполнителей в Яндекс Музыке и YouTube Music.
- «Моя волна», избранное и плейлисты аккаунта Яндекс Музыки.
- Локальные аудиофайлы, загрузки, подборки, история, очередь воспроизведения и тексты песен.
- Потоковое воспроизведение и предзагрузка двух следующих треков.
- Оригинальные версии треков из каталога F_ckCensor с переходом на Яндекс Музыку при недоступности.

## Установка

Скачайте файл для своей системы из раздела Assets нужного релиза. Теги `android-v…` относятся к телефону, теги `v…` — к настольному клиенту. [Все релизы](https://github.com/ditoxee/flow/releases)

| Система | Файл | Действие |
| --- | --- | --- |
| Android 8.0 и новее | `Glow-Android.apk` | Откройте APK и подтвердите установку Android. |
| Mac с Apple Silicon | `Glow-macOS-arm64.dmg` | Откройте образ и перетащите `Glow.app` в «Программы». |
| Mac с Intel | `Glow-macOS-x64.dmg` | Откройте образ и перетащите `Glow.app` в «Программы». |
| Windows x64 | `Glow-Windows-x64.exe` | Запустите установщик, затем откройте Glow из меню «Пуск». |

В установщики уже входят `yt-dlp` и Deno для воспроизведения YouTube Music. Сборки macOS подписаны ad hoc и выпускаются без нотариализации. Установщик Windows выпускается без подписи Authenticode.

Android использует собственный клиент YouTube Music. Пакет `dev.glow.music` можно установить рядом со старым `dev.yclient.app`. Для Android Auto выберите Glow в списке медиаприложений. Обложки и метаданные текущего трека передаются автомобильному интерфейсу через Media3.

## Обновления

Откройте «Настройки» → «Обновления» → «Проверить обновления». Через «Обновить» Glow скачивает установщик для вашей системы и сверяет его SHA-256.

- **macOS, переход с 0.2.1.** Нажмите «Обновить» или скачайте новый DMG из Releases. Закройте Glow, замените `Glow.app` в папке «Программы» и запустите его снова.
- **macOS, начиная с 0.2.2.** Glow заменяет установленное приложение и запускает новую версию. Если встроенная установка недоступна, воспользуйтесь DMG из Releases.
- **Windows.** Glow открывает обычный установщик. Выполните его шаги и снова запустите приложение.
- **Android.** Glow проверяет релизы `android-v…` и открывает ссылку на APK. Установку подтверждает Android.

## Подключение Яндекс Музыки

Откройте «Настройки» → «Войти по коду». Glow показывает код устройства и открывает страницу Яндекса. Введите на ней код из Glow.

Публичный Glow на Windows, macOS и Android входит по коду без импорта настроек. Сервис на Cloudflare Workers передаёт код напрямую в приложение, а Яндекс открывается в браузере. Если в сети недоступен `workers.dev`, подключите VPN для входа и получения ссылок на треки. Текущие параметры Яндекса из личной сборки по-прежнему поддерживаются.

Для сборки со своим сервисом задайте его HTTPS-адрес переменной `GLOW_YANDEX_OAUTH_URL`. Сервис из `OAuthBroker` использует секреты Cloudflare `YANDEX_CLIENT_ID`, `YANDEX_CLIENT_SECRET` и `YANDEX_SIGN_SALT`.

| Ключ в `.properties` | Назначение |
| --- | --- |
| `yclient.yandexClientId` и `yclient.yandexClientSecret` | OAuth приложения для входа по коду. Интерфейс импорта проверяет наличие обоих значений. |
| `yclient.yandexSignSalt` | Ключ для воспроизведения потока Яндекс Музыки. |
| `yclient.yandexLyricsSignKey` | Необязательный ключ для загрузки текстов песен. |

На ПК ключ потока можно задать через переменную окружения `YCLIENT_YANDEX_SIGN_SALT` или в файле `Yandex.properties`. Для личной Android-сборки Gradle читает `GLOW_YANDEX_CLIENT_ID`, `GLOW_YANDEX_CLIENT_SECRET`, `GLOW_YANDEX_SIGN_SALT` и необязательную `GLOW_YANDEX_LYRICS_SIGN_KEY` из окружения. Такую сборку храните у себя, поскольку Android помещает значения в APK.

Glow хранит OAuth-токен в Связке ключей macOS или Диспетчере учётных данных Windows. Библиотека, подборки, загрузки и `Yandex.properties` находятся в `~/Library/Application Support/Glow` на macOS и `%APPDATA%\Glow` на Windows. Храните свой файл конфигурации вне репозитория.

На Android полученный токен шифруется ключом из Android Keystore. YouTube Music, чарт и локальные аудиофайлы доступны без аккаунта Яндекса.

## Сборка из исходников

### Android

Для Android понадобятся JDK 21 и Android SDK с платформой API 37. Из корня репозитория выполните:

```sh
./gradlew :app:testDebugUnitTest :app:assembleDebug
```

Debug APK появится в `app/build/outputs/apk/debug`. Задача `:app:assembleRelease` собирает APK без подписи для последующей подписи ключом владельца релиза.

### macOS и Windows

Понадобятся Git и Rust через `rustup`. GitHub Actions использует Rust 1.99.0. На macOS установите Xcode Command Line Tools, на Windows используйте MSVC и Visual Studio Build Tools с компонентами C++ и Windows SDK.

```sh
git clone https://github.com/ditoxee/flow.git
cd flow/MacOS/Glow
rustup toolchain install 1.99.0 --profile minimal
rustup run 1.99.0 cargo run --locked
rustup run 1.99.0 cargo test --locked
```

Команда `rustup run 1.99.0 cargo build --release --locked` создаёт `target/release/Glow` на macOS или `target\release\Glow.exe` на Windows. Для YouTube Music в локальной сборке положите `yt-dlp` и `deno` в `.Tools` в корне репозитория. На Windows нужны файлы `yt-dlp.exe` и `deno.exe`.

Интерфейс находится в [`MacOS/Glow/Source`](MacOS/Glow/Source), общие интеграции и сервисы в [`MacOS/Source`](MacOS/Source). Сборку DMG и Windows-установщика описывает [релизный workflow](.github/workflows/Release.yml).
