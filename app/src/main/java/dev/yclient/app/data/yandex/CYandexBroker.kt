package dev.yclient.app.data.yandex

import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonObject
import okhttp3.FormBody
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request

/** Публичный вход и подпись аудиопотоков через сервер Glow. */
class CYandexBroker(
    client: OkHttpClient,
    private val address: HttpUrl,
) {
    private val client = client.newBuilder().followRedirects(false).followSslRedirects(false).build()

    /** Запрашивает код для публичной Android-сборки. */
    suspend fun requestCode(): Pair<Int, JsonObject> = post("device/code", "device_name", "Glow (Android)")

    /** Передаёт подписанный билет для обмена кода на токен. */
    suspend fun pollToken(ticket: String): Pair<Int, JsonObject> = post("device/token", "code", ticket)

    /** Возвращает проверенную ссылку на CDN Яндекса по адресу метаданных трека. */
    suspend fun signStream(downloadInfoUrl: HttpUrl): String {
        val (status, reply) = post("stream", "url", downloadInfoUrl.toString())
        val stream = reply.string("url").toHttpUrlOrNull()
        if (status !in Success || stream == null || !stream.isTrustedStream()) {
            throw YandexApiException("POST", "/v1/stream", status, "stream signing failed")
        }
        return stream.toString()
    }

    private suspend fun post(path: String, key: String, value: String): Pair<Int, JsonObject> =
        withContext(Dispatchers.IO) {
            val url = address.newBuilder().addPathSegment("v1").addPathSegments(path).build()
            val request = Request.Builder().url(url).post(FormBody.Builder().add(key, value).build()).build()
            try {
                client.newCall(request).execute().use { reply ->
                    val json = parseJsonOrNull(reply.body.string()) as? JsonObject ?: JsonObject(emptyMap())
                    reply.code to json
                }
            } catch (failure: IOException) {
                throw YandexApiException("POST", "/v1/$path", null, "network error", failure)
            }
        }

    private fun HttpUrl.isTrustedStream(): Boolean =
        isHttps && port == HttpsPort && username.isEmpty() && password.isEmpty() && fragment == null &&
            (host.endsWith(".yandex.net") || host.endsWith(".yandex.ru")) && encodedPath.startsWith("/get-mp3/")

    private companion object {
        const val HttpsPort = 443
        val Success = 200..299
    }
}
