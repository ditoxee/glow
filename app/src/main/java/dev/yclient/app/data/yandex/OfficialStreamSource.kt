package dev.yclient.app.data.yandex

import dev.yclient.app.core.domain.OfficialStreams
import okhttp3.HttpUrl.Companion.toHttpUrl

/** Официальный поток: download-info → лучший MP3 → файл download-info → подписанная ссылка. */
class OfficialStreamSource(
    private val api: YandexApi,
    private val signer: TrackUrlSigner,
    private val broker: CYandexBroker? = null,
) : OfficialStreams {
    /**
     * Подписанная ссылка на MP3 трека.
     *
     * @param trackId id трека; часть после «:» (id альбома) отбрасывается.
     * @throws java.io.IOException при ошибке сети, ответа или отсутствии параметров.
     */
    override suspend fun resolve(trackId: String): String {
        val id = trackId.substringBefore(':')
        require(id.isNotBlank()) { "trackId must not be blank" }
        val path = "/tracks/$id/download-info"
        if (!signer.isConfigured && broker == null) throw YandexStreamUnconfiguredException()
        val variant =
            DownloadVariants.pickBest(DownloadVariants.parse(api.getResult(path)))
                ?: throw YandexApiException("GET", path, null, "no mp3 variant")
        val infoUrl = variant.downloadInfoUrl.toHttpUrl().newBuilder().setQueryParameter("format", "json").build()
        if (!signer.isConfigured) return requireNotNull(broker).signStream(infoUrl)
        val info =
            DownloadVariants.parseInfo(api.getExternalText(infoUrl, INFO_LABEL))
                ?: throw YandexApiException("GET", INFO_LABEL, null, "no host, path or s")
        return signer.signedUrl(info)
    }

    private companion object {
        /** Подпись запроса файла download-info в ошибках: сама ссылка содержит подпись. */
        const val INFO_LABEL = "download-info file"
    }
}
