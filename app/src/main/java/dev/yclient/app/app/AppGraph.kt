package dev.yclient.app.app

import android.content.Context
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.PreferenceDataStoreFactory
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.preferencesDataStoreFile
import dev.yclient.app.BuildConfig
import dev.yclient.app.accent.AccentResolver
import dev.yclient.app.core.domain.MusicCatalog
import dev.yclient.app.core.domain.OfficialStreams
import dev.yclient.app.core.usecases.TrackLikes
import dev.yclient.app.data.auth.SessionManager
import dev.yclient.app.data.catalog.CombinedCatalog
import dev.yclient.app.data.auth.TokenCipher
import dev.yclient.app.data.auth.TokenStore
import dev.yclient.app.data.auth.YandexConfigurationStore
import dev.yclient.app.data.auth.YandexConfiguration
import dev.yclient.app.data.liberty.LibertyDatabase
import dev.yclient.app.data.liberty.LibertyHostPolicy
import dev.yclient.app.data.settings.AppSettings
import dev.yclient.app.data.settings.SettingsStore
import dev.yclient.app.data.update.AndroidReleases
import dev.yclient.app.data.yandex.CYandexBroker
import dev.yclient.app.data.yandex.DeviceAuth
import dev.yclient.app.data.yandex.DeviceAuthConfig
import dev.yclient.app.data.yandex.CYandexChart
import dev.yclient.app.data.yandex.OfficialStreamSource
import dev.yclient.app.data.yandex.TrackUrlSigner
import dev.yclient.app.data.yandex.YandexApi
import dev.yclient.app.data.yandex.YandexArtistCatalog
import dev.yclient.app.data.yandex.YandexCatalog
import dev.yclient.app.data.yandex.YandexWaveStation
import dev.yclient.app.data.youtube.YouTubeCatalog
import dev.yclient.app.data.offline.OfflineDownloads
import dev.yclient.app.data.offline.ImportedAudio
import dev.yclient.app.data.offline.AudioFileDownloader
import dev.yclient.app.data.youtube.YouTubeHttpClientFactory
import dev.yclient.app.data.lyrics.LrclibLyrics
import dev.yclient.app.data.lyrics.LyricsRepository
import dev.yclient.app.data.offline.CatalogSnapshot
import dev.yclient.app.data.offline.CLibraryCollections
import dev.yclient.app.data.yandex.YandexLyrics
import dev.yclient.app.data.yandex.CYandexPlaylists
import dev.yclient.app.playback.engine.CurrentLyrics
import dev.yclient.app.data.offline.LocalLibraryStore
import dev.yclient.app.data.offline.OfflineFallbackCatalog
import dev.yclient.app.data.youtube.YouTubeMusicApi
import dev.yclient.app.data.youtube.YouTubeStreams
import dev.yclient.app.playback.cache.PlaybackCache
import dev.yclient.app.playback.engine.PlaybackController
import dev.yclient.app.playback.engine.PlaybackDataSourceFactory
import dev.yclient.app.playback.engine.TrackDataSpecResolver
import dev.yclient.app.playback.engine.WaveSession
import dev.yclient.app.playback.resolver.StreamResolver
import dev.yclient.app.playback.resolver.StreamSourceRegistry
import dev.yclient.app.playback.resolver.PlaybackStreamResolver
import dev.yclient.app.playback.resolver.StreamRequest
import dev.yclient.app.playback.resolver.YouTubeStreamResolver
import dev.yclient.app.playback.cache.CachedTrackIds
import dev.yclient.app.playback.cache.PlaybackCacheIndex
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import dev.yclient.app.core.domain.YouTubeTrackId
import dev.yclient.app.util.HttpClientFactory
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import okhttp3.HttpUrl.Companion.toHttpUrl

/** Ручной граф зависимостей приложения: один экземпляр на процесс. */
@OptIn(ExperimentalCoroutinesApi::class)
class AppGraph(context: Context) {
    private val appContext: Context = context.applicationContext

    /** Область корутин уровня приложения. */
    val appScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    val httpClient: OkHttpClient = HttpClientFactory.create()

    val androidReleases = AndroidReleases(httpClient, BuildConfig.VERSION_NAME)

    /** Проверяет новый Android APK, не блокируя экраны. */
    fun checkAndroidUpdate() {
        appScope.launch { androidReleases.check() }
    }

    val settingsStore = SettingsStore(dataStore(SETTINGS_STORE))

    /** Снимок настроек для кода вне Compose (резолвер потоков). */
    val settings: StateFlow<AppSettings> = settingsStore.settings.stateIn(appScope, SharingStarted.Eagerly, AppSettings())

    val session = SessionManager(TokenStore(dataStore(TOKEN_STORE), TokenCipher()), accountLoader = { catalog.accountStatus() })

    private val yandexApi = YandexApi(httpClient, session::currentToken)
    val yandexChart = CYandexChart(yandexApi)
    val yandexArtists = YandexArtistCatalog(yandexApi)

    private val youTubeInnerTube = YouTubeHttpClientFactory.createInnerTube(httpClient)

    // Путь файла остался от первой версии, где библиотека была только для YouTube: так сохраняются лайки.
    private val localLibrary = LocalLibraryStore(File(appContext.filesDir, LOCAL_LIBRARY_FILE))
    val importedAudio = ImportedAudio(appContext, localLibrary)

    /** Песни YouTube Music: поиск и локальные лайки. */
    val youTubeMusic = YouTubeMusicApi(youTubeInnerTube)
    val youTubeCatalog = YouTubeCatalog(youTubeMusic, localLibrary)

    private val youTubeStreams = YouTubeStreams(youTubeInnerTube)

    /** Яндекс с подмешанными лайками YouTube; без сети лайки и их метаданные берутся из снимка на диске. */
    val catalog: MusicCatalog =
        OfflineFallbackCatalog(
            CombinedCatalog(YandexCatalog(yandexApi, session::currentUid), youTubeCatalog, importedAudio) { session.currentUid() != null },
            CatalogSnapshot(File(appContext.filesDir, CATALOG_SNAPSHOT_FILE)),
        )

    /** Лайки треков с оптимистичным обновлением. */
    val trackLikes = TrackLikes(catalog, appScope)
    val libraryCollections = CLibraryCollections(File(appContext.filesDir, "LibraryCollections.json"))
    val yandexPlaylists = CYandexPlaylists(yandexApi, session::currentUid, catalog::tracks)

    val yandexConfiguration = YandexConfigurationStore(
        dataStore("yandex_configuration"),
        YandexConfiguration(
            DeviceAuthConfig(BuildConfig.YANDEX_CLIENT_ID, BuildConfig.YANDEX_CLIENT_SECRET),
            BuildConfig.YANDEX_SIGN_SALT,
            BuildConfig.YANDEX_LYRICS_SIGN_KEY,
        ),
    )

    private val yandexConfigurationReady =
        appScope.launch(Dispatchers.IO) {
            try {
                yandexConfiguration.restore()
            } catch (error: java.security.GeneralSecurityException) {
                android.util.Log.w("Glow", "Не удалось применить защищённые параметры Яндекса: ${error.javaClass.simpleName}")
            } catch (error: java.io.IOException) {
                android.util.Log.w("Glow", "Не удалось прочитать или сохранить параметры Яндекса: ${error.javaClass.simpleName}")
            }
        }

    private val yandexBroker = CYandexBroker(httpClient, BuildConfig.YANDEX_OAUTH_URL.toHttpUrl())

    /** Вход использует личные параметры Яндекса или публичный сервер Glow. */
    val deviceAuth get() = DeviceAuth(httpClient, yandexConfiguration.current.device, broker = yandexBroker)

    val libertyDatabase =
        LibertyDatabase(
            client = httpClient,
            listUrls = listOf(LibertyHostPolicy.PUBLIC_LIST_URL),
            cacheFile = File(appContext.cacheDir, LIBERTY_CACHE_FILE),
        )

    /** id треков из Liberty для значка в списках; пусто, пока тумблер выключен. */
    val libertyTrackIds: StateFlow<Set<String>> =
        settings
            .flatMapLatest { current ->
                if (current.libertyEnabled) flow { emit(libertyDatabase.load().keys) } else flowOf(emptySet())
            }.stateIn(appScope, SharingStarted.Eagerly, emptySet())

    val streamSources = StreamSourceRegistry()

    private val officialYandexStreams =
        OfficialStreamSource(yandexApi, TrackUrlSigner { yandexConfiguration.current.signSalt }, yandexBroker)

    private val streamResolver =
        StreamResolver(
            official = OfficialStreams { trackId ->
                yandexConfigurationReady.join()
                officialYandexStreams.resolve(trackId)
            },
            liberty = libertyDatabase,
            settings = { settings.value },
            sources = streamSources,
        )

    private val youTubeResolver = YouTubeStreamResolver(youTubeStreams, streamSources)

    /** Скачанные для офлайна треки (filesDir: система не чистит их, в отличие от кэша). */
    val offlineDownloads =
        OfflineDownloads(
            store = localLibrary,
            streams = { trackId ->
                if (YouTubeTrackId.isYouTube(trackId)) youTubeResolver.resolveStream(trackId) else streamResolver.resolveStream(StreamRequest(trackId, forceOfficial = false))
            },
            downloader = AudioFileDownloader(httpClient, File(appContext.filesDir, OFFLINE_DIR)),
            scope = appScope,
        )

    /** Кэш прослушанного; SimpleCache на папку один на процесс, открывается при первом обращении. */
    private val playbackCache by lazy { PlaybackCache.open(appContext) }

    val playbackController = PlaybackController(appContext, appScope)

    private val playbackCacheIndex = PlaybackCacheIndex { playbackCache }

    /** Треки, полностью лежащие в кэше прослушанного. */
    val cachedTrackIds =
        CachedTrackIds(
            cache = { playbackCache },
            index = playbackCacheIndex,
            scope = appScope,
            triggers = playbackController.state.map { it.current?.id }.distinctUntilChanged(),
        )

    private val playbackStreamResolver =
        PlaybackStreamResolver(
            yandex = streamResolver,
            youTube = youTubeResolver,
            local = PlaybackStreamResolver.LocalAudio(offlineDownloads, playbackCacheIndex, importedAudio::uriFor),
            sources = streamSources,
        )

    /** Фабрика источников для ExoPlayer. */
    val playbackDataSourceFactory by lazy {
        PlaybackDataSourceFactory.create(appContext, httpClient, playbackCache, TrackDataSpecResolver(playbackStreamResolver::resolve))
    }

    /** Подготовка следующих треков пользуется тем же кэшем и не объявляет источник текущего аудио. */
    val prefetchDataSourceFactory by lazy {
        PlaybackDataSourceFactory.create(appContext, httpClient, playbackCache, TrackDataSpecResolver(playbackStreamResolver::resolveForPrefetch))
    }

    /** Сбрасывает сетевую ссылку после ошибки Media3. */
    fun invalidatePlaybackStream(trackId: String) = playbackStreamResolver.invalidate(trackId)

    /** Текст текущего трека: свой каталог Яндекса, затем LRCLIB; найденное хранится на диске для офлайна. */
    val currentLyrics =
        CurrentLyrics(
            player = playbackController.state,
            source =
                LyricsRepository(
                    sources = listOf(YandexLyrics(yandexApi, { yandexConfiguration.current.lyricsKey }), LrclibLyrics(httpClient)),
                    directory = File(appContext.filesDir, LYRICS_DIR),
                ),
            scope = appScope,
        )

    /** «Моя волна»: очередь и обратная связь Ротора. */
    val waveSession = YandexWaveStation(yandexApi).let { station ->
        WaveSession(station, playbackController, appScope, station::forTrack)
    }

    val accentResolver = AccentResolver(appContext)

    private fun dataStore(name: String): DataStore<Preferences> =
        PreferenceDataStoreFactory.create(produceFile = { appContext.preferencesDataStoreFile(name) })

    private companion object {
        const val SETTINGS_STORE = "settings"
        const val TOKEN_STORE = "session"
        const val LIBERTY_CACHE_FILE = "liberty/list-v2.json"
        const val LOCAL_LIBRARY_FILE = "youtube/library.json"
        const val CATALOG_SNAPSHOT_FILE = "library/snapshot.json"
        const val LYRICS_DIR = "lyrics"
        // Папка от первой версии (только YouTube): уже скачанные файлы остаются на месте.
        const val OFFLINE_DIR = "youtube/offline"
    }
}
