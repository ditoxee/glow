package dev.yclient.app.data.update

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AndroidReleasesTest {
    @Test
    fun принимает_новый_адрес_репозитория() {
        val address = "https://github.com/ditoxee/glow/releases/download/android-v0.2.7/Glow-Android.apk"
        val body = "[${release("android-v0.2.7", address)}]"
        assertEquals(address, AndroidReleases.findUpdate(body, "0.2.6")?.url)
    }

    @Test
    fun сравнивает_числа_и_пропускает_настольные_релизы() {
        val body = "[${release("v9.0.0")},${release("android-v0.10.0")},${release("android-v0.2.3")}]"
        assertEquals("0.10.0", AndroidReleases.findUpdate(body, "0.2.2")?.version)
    }

    @Test
    fun отклоняет_чужой_апк_предрелиз_и_установленную_версию() {
        val body = """[
            ${release("android-v0.3.0", address = "https://example.com/Glow-Android.apk")},
            ${release("android-v0.3.1", isPrerelease = true)},
            ${release("android-v0.2.2")}
        ]"""
        assertNull(AndroidReleases.findUpdate(body, "0.2.2"))
    }

    private fun release(
        tag: String,
        address: String = "https://github.com/ditoxee/flow/releases/download/$tag/Glow-Android.apk",
        isPrerelease: Boolean = false,
    ): String = """{
        "tag_name":"$tag", "draft":false, "prerelease":$isPrerelease,
        "assets":[{"name":"Glow-Android.apk","browser_download_url":"$address"}]
    }"""
}
