package dev.yclient.app.data.yandex

import kotlinx.coroutines.test.runTest
import okhttp3.FormBody
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class DeviceAuthTest {
    @Test
    fun publicBuildRequestsAndExchangesCodeWithoutClientSecrets() =
        runTest {
            val paths = mutableListOf<String>()
            val client = OkHttpClient.Builder().addInterceptor { chain ->
                val request = chain.request()
                val form = request.body as FormBody
                val path = request.url.encodedPath
                paths += path
                val reply = when (path) {
                    "/v1/device/code" -> {
                        assertEquals(mapOf("device_name" to "Glow (Android)"), form.fields())
                        """{"device_code":"test-ticket","user_code":"ABCD1234","verification_url":"https://oauth.yandex.ru/device","interval":1}"""
                    }
                    "/v1/device/token" -> {
                        assertEquals(mapOf("code" to "test-ticket"), form.fields())
                        """{"access_token":"test-access-token"}"""
                    }
                    else -> error("Unexpected request path")
                }
                Response.Builder().request(request).protocol(Protocol.HTTP_1_1).code(200).message("OK")
                    .body(reply.toResponseBody()).build()
            }.build()
            val broker = CYandexBroker(client, "https://glow.example".toHttpUrl())
            val subject = DeviceAuth(client, DeviceAuthConfig("", ""), clock = { 0L }, broker = broker)

            assertTrue(subject.isConfigured)
            val code = subject.requestCode("Test Android")
            assertEquals("ABCD1234", code.userCode)
            assertEquals("test-access-token", subject.awaitToken(code))
            assertEquals(listOf("/v1/device/code", "/v1/device/token"), paths)
        }

    private fun FormBody.fields(): Map<String, String> = (0 until size).associate { name(it) to value(it) }

    @Test
    fun takesVerificationLinkFromYandexOAuth() {
        assertEquals(
            "https://oauth.yandex.ru/device",
            DeviceAuth.verificationAddress("https://oauth.yandex.ru/device"),
        )
    }

    @Test
    fun unexpectedHostOrSchemeUsesYandexFallback() {
        val fallback = "https://ya.ru/device"
        assertEquals(fallback, DeviceAuth.verificationAddress("https://oauth.yandex.ru.example.org/device"))
        assertEquals(fallback, DeviceAuth.verificationAddress("http://oauth.yandex.ru/device"))
    }
}
