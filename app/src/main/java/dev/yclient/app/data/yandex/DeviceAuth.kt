package dev.yclient.app.data.yandex

import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonObject
import okhttp3.FormBody
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request

/** Код входа: пользователь вводит [userCode] на странице [verificationUrl]. */
data class DeviceCode(
    val deviceCode: String,
    val userCode: String,
    val verificationUrl: String,
    val intervalMs: Long,
    val deadlineMs: Long,
)

/** Параметры OAuth-клиента для входа по коду. */
data class DeviceAuthConfig(val clientId: String, val clientSecret: String) {
    /** Оба значения заданы: вход по коду возможен. */
    val isComplete: Boolean get() = clientId.isNotBlank() && clientSecret.isNotBlank()
}

/**
 * Вход по коду устройства: запрос кода и ожидание подтверждения пользователем на ya.ru/device.
 *
 * @param clock источник текущего времени в мс, подменяется в тестах.
 */
class DeviceAuth(
    private val client: OkHttpClient,
    private val config: DeviceAuthConfig,
    private val clock: () -> Long = System::currentTimeMillis,
    private val broker: CYandexBroker? = null,
) {
    /** Вход доступен через личную конфигурацию или публичный сервер Glow. */
    val isConfigured: Boolean get() = config.isComplete || broker != null

    /** Запрашивает код у Яндекса. */
    suspend fun requestCode(deviceName: String): DeviceCode {
        val (status, response) = if (config.isComplete) {
            post(DEVICE_CODE_PATH, listOf("client_id" to config.clientId, "device_name" to "Glow ($deviceName)"))
        } else {
            requireNotNull(broker).requestCode()
        }
        if (status >= HTTP_ERROR) throw oauthError(status, DEVICE_CODE_PATH, response)
        val deviceCode = response.string("device_code")
        val userCode = response.string("user_code")
        if (deviceCode.isEmpty() || userCode.isEmpty()) {
            throw YandexApiException("POST", DEVICE_CODE_PATH, status, "no device_code or user_code in reply")
        }
        val verificationUrl = verificationAddress(response.string("verification_url"))
        val intervalSeconds = maxOf(1, response.int("interval", DEFAULT_INTERVAL_SECONDS))
        val expiresInSeconds = response.int("expires_in", DEFAULT_EXPIRES_IN_SECONDS)
        return DeviceCode(
            deviceCode = deviceCode,
            userCode = userCode,
            verificationUrl = verificationUrl,
            intervalMs = intervalSeconds * MILLIS_IN_SECOND,
            deadlineMs = clock() + expiresInSeconds * MILLIS_IN_SECOND,
        )
    }

    /**
     * Ждёт, пока пользователь подтвердит код, и возвращает OAuth-токен.
     *
     * @throws YandexApiException если код истёк или Яндекс вернул ошибку.
     */
    suspend fun awaitToken(code: DeviceCode): String {
        var intervalMs = code.intervalMs
        while (true) {
            delay(intervalMs)
            if (clock() > code.deadlineMs) throw YandexApiException("POST", TOKEN_PATH, null, "device code expired")
            val (status, response) = pollToken(code.deviceCode)
            val token = response.string("access_token")
            if (token.isNotEmpty()) return token
            when (val error = response.string("error")) {
                "authorization_pending" -> Unit
                "slow_down" -> intervalMs += SLOW_DOWN_STEP_MS
                else -> throw oauthError(status, TOKEN_PATH, response, fallback = error.ifEmpty { "no token in reply" })
            }
        }
    }

    private suspend fun pollToken(deviceCode: String): Pair<Int, JsonObject> {
        if (!config.isComplete) return requireNotNull(broker).pollToken(deviceCode)
        return post(
            TOKEN_PATH,
            listOf(
                "grant_type" to "device_code",
                "code" to deviceCode,
                "client_id" to config.clientId,
                "client_secret" to config.clientSecret,
            ),
        )
    }

    private suspend fun post(path: String, form: List<Pair<String, String>>): Pair<Int, JsonObject> =
        withContext(Dispatchers.IO) {
            val body = FormBody.Builder().apply { form.forEach { (key, value) -> add(key, value) } }.build()
            val request = Request.Builder().url(OAUTH_BASE_URL + path).post(body).build()
            try {
                client.newCall(request).execute().use { response ->
                    response.code to (parseJsonOrNull(response.body.string()) as? JsonObject ?: JsonObject(emptyMap()))
                }
            } catch (failed: IOException) {
                throw YandexApiException("POST", path, null, "network error", failed)
            }
        }

    private fun oauthError(status: Int, path: String, response: JsonObject, fallback: String = "OAuth error"): YandexApiException {
        val description = response.string("error_description").ifEmpty { response.string("error") }
        return YandexApiException("POST", path, status, description.ifEmpty { fallback })
    }

    companion object {
        /** Возвращает HTTPS-адрес Яндекса для подтверждения входа. */
        internal fun verificationAddress(text: String): String {
            val address = text.toHttpUrlOrNull() ?: return DEFAULT_VERIFICATION_URL
            val isAllowed = address.isHttps && address.port == HTTPS_PORT && address.host in VERIFICATION_HOSTS &&
                address.username.isEmpty() && address.password.isEmpty()
            return if (isAllowed) address.toString() else DEFAULT_VERIFICATION_URL
        }

        private const val HTTPS_PORT = 443
        private val VERIFICATION_HOSTS = setOf("ya.ru", "yandex.ru", "passport.yandex.ru", "oauth.yandex.ru", "oauth.yandex.com")
        private const val OAUTH_BASE_URL = "https://oauth.yandex.ru"
        private const val DEVICE_CODE_PATH = "/device/code"
        private const val TOKEN_PATH = "/token"
        private const val DEFAULT_VERIFICATION_URL = "https://ya.ru/device"
        private const val DEFAULT_INTERVAL_SECONDS = 5
        private const val DEFAULT_EXPIRES_IN_SECONDS = 300
        private const val HTTP_ERROR = 400
        private const val MILLIS_IN_SECOND = 1_000L
        // Яндекс просит увеличить интервал опроса при ошибке slow_down.
        private const val SLOW_DOWN_STEP_MS = 2_000L
    }
}
