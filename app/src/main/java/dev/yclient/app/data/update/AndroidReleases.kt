package dev.yclient.app.data.update

import dev.yclient.app.data.yandex.arrayOrEmpty
import dev.yclient.app.data.yandex.boolean
import dev.yclient.app.data.yandex.objectOrEmpty
import dev.yclient.app.data.yandex.parseJsonOrNull
import dev.yclient.app.data.yandex.string
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request

sealed interface EAndroidUpdate {
    data object Idle : EAndroidUpdate
    data object Checking : EAndroidUpdate
    data object Current : EAndroidUpdate
    data object Failed : EAndroidUpdate
    data class Available(val version: String, val url: String) : EAndroidUpdate
}

/** Проверяет Android-релизы, не меняя канал настольных обновлений. */
class AndroidReleases(private val client: OkHttpClient, private val installed: String) {
    private val checkLock = Mutex()
    private val mutableState = MutableStateFlow<EAndroidUpdate>(EAndroidUpdate.Idle)
    val state = mutableState.asStateFlow()

    /** Сверяет канал Android на GitHub с установленной версией. */
    suspend fun check() {
        if (!checkLock.tryLock()) return
        try {
            mutableState.value = EAndroidUpdate.Checking
            mutableState.value = withContext(Dispatchers.IO) {
                val request = Request.Builder().url(RELEASES)
                    .header("Accept", "application/vnd.github+json").header("User-Agent", "Glow-Android").build()
                client.newCall(request).execute().use { reply ->
                    if (!reply.isSuccessful) throw IOException("GitHub Releases HTTP ${reply.code}")
                    findUpdate(reply.body.string(), installed) ?: EAndroidUpdate.Current
                }
            }
        } catch (error: IOException) {
            android.util.Log.w("Glow", "Проверка обновления: ${error.javaClass.simpleName}")
            mutableState.value = EAndroidUpdate.Failed
        } finally {
            checkLock.unlock()
        }
    }

    companion object {
        private const val RELEASES = "https://api.github.com/repos/ditoxee/glow/releases?per_page=20"
        private val DownloadOrigins = listOf(
            "https://github.com/ditoxee/glow/releases/download/",
            "https://github.com/ditoxee/flow/releases/download/",
        )
        private const val APK_NAME = "Glow-Android.apk"
        private const val TAG_PREFIX = "android-v"
        private val VERSION = Regex("(0|[1-9][0-9]{0,5})\\.(0|[1-9][0-9]{0,5})\\.(0|[1-9][0-9]{0,5})")

        /** Принимает опубликованный APK проекта, адрес которого соответствует тегу. */
        internal fun findUpdate(body: String, installed: String): EAndroidUpdate.Available? {
            val current = versionNumber(installed) ?: throw IOException("Invalid installed version")
            val releases = parseJsonOrNull(body) as? kotlinx.serialization.json.JsonArray
                ?: throw IOException("Invalid GitHub Releases response")
            return releases.mapNotNull { element ->
                val entry = element.objectOrEmpty
                if (entry.boolean("draft", true) || entry.boolean("prerelease", true)) return@mapNotNull null
                val tag = entry.string("tag_name")
                if (!tag.startsWith(TAG_PREFIX)) return@mapNotNull null
                val version = tag.removePrefix(TAG_PREFIX)
                val number = versionNumber(version)?.takeIf { it > current } ?: return@mapNotNull null
                val allowed = DownloadOrigins.map { origin -> "$origin$tag/$APK_NAME" }
                val address = entry["assets"].arrayOrEmpty.firstNotNullOfOrNull { asset ->
                    val file = asset.objectOrEmpty
                    file.string("browser_download_url").takeIf { it in allowed && file.string("name") == APK_NAME }
                } ?: return@mapNotNull null
                number to EAndroidUpdate.Available(version, address)
            }.maxByOrNull { it.first }?.second
        }

        private fun versionNumber(value: String): Long? =
            VERSION.matchEntire(value)?.groupValues?.drop(1)?.fold(0L) { prior, part -> prior * 1_000_000 + part.toLong() }
    }
}
