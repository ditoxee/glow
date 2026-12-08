import { Buffer } from "node:buffer";
import { createHash, createHmac, timingSafeEqual } from "node:crypto";

// Секреты и подписи отправляются только Яндексу.
const OAuthOrigin = "https://oauth.yandex.ru";
const DownloadOrigin = "https://storage.mds.yandex.net";
// Тайм-аут сервиса короче тайм-аута настольного клиента.
const UpstreamTimeoutMs = 9000;
const MaximumFormBytes = 8192;
const DeviceNames = new Set(["Glow (Windows)", "Glow (Mac)", "Glow (Android)"]);
const PendingErrors = new Set(["authorization_pending", "slow_down", "access_denied"]);

function json(reply, status = 200) {
    return Response.json(reply, { status, headers: { "Cache-Control": "no-store" } });
}

async function readForm(request) {
    const type = request.headers.get("Content-Type")?.split(";")[0].trim();
    if (type !== "application/x-www-form-urlencoded" || !request.body) return null;
    const reader = request.body.getReader();
    const chunks = [];
    let length = 0;
    try {
        while (true) {
            const chunk = await reader.read();
            if (chunk.done) return new URLSearchParams(Buffer.concat(chunks).toString("utf8"));
            length += chunk.value.byteLength;
            if (length > MaximumFormBytes) {
                await reader.cancel();
                return null;
            }
            chunks.push(chunk.value);
        }
    } finally {
        reader.releaseLock();
    }
}

async function oauth(path, fields) {
    const response = await fetch(OAuthOrigin + path, {
        method: "POST",
        headers: {
            "Content-Type": "application/x-www-form-urlencoded",
            "Accept": "application/json",
            "User-Agent": "Glow/0.2",
        },
        body: new URLSearchParams(fields).toString(),
        redirect: "manual",
        signal: AbortSignal.timeout(UpstreamTimeoutMs),
    });
    if (!response.ok && response.status !== 400) return { upstream_status: response.status };
    return response.json();
}

function ticketSignature(payload, secret) {
    return createHmac("sha256", secret).update("glow-device-v1\0").update(payload).digest();
}

function issueTicket(code, expiresAt, secret) {
    const payload = Buffer.from(JSON.stringify([code, expiresAt])).toString("base64url");
    return payload + "." + ticketSignature(payload, secret).toString("base64url");
}

function readTicket(ticket, secret) {
    if (!ticket || !/^[\w-]{1,2048}\.[\w-]{43}$/.test(ticket)) return null;
    const [payload, digest] = ticket.split(".");
    if (!timingSafeEqual(ticketSignature(payload, secret), Buffer.from(digest, "base64url"))) return null;
    const [code, expiresAt] = JSON.parse(Buffer.from(payload, "base64url").toString("utf8"));
    return Date.now() < expiresAt ? code : null;
}

async function issueCode(form, env) {
    const deviceName = form.get("device_name");
    if (!DeviceNames.has(deviceName)) return json({ error: "invalid_request" }, 400);
    const reply = await oauth("/device/code", { client_id: env.YANDEX_CLIENT_ID, device_name: deviceName });
    if (!/^[\w-]{6,512}$/.test(reply.device_code ?? "") || !/^[\w-]{4,20}$/.test(reply.user_code ?? "")) {
        const upstreamStatus = reply.upstream_status ?? (reply.error === "invalid_client" ? 401 : 400);
        return json({ error: "unavailable", upstream_status: upstreamStatus }, 502);
    }
    const lifetime = Math.min(1800, Math.max(1, Number(reply.expires_in) || 300));
    const interval = Math.min(60, Math.max(1, Number(reply.interval) || 5));
    return json({
        device_code: issueTicket(reply.device_code, Date.now() + lifetime * 1000, env.YANDEX_CLIENT_SECRET),
        user_code: reply.user_code,
        verification_url: "https://oauth.yandex.ru/device",
        expires_in: lifetime,
        interval,
    });
}

async function pollToken(form, env) {
    const code = readTicket(form.get("code"), env.YANDEX_CLIENT_SECRET);
    if (!code) return json({ error: "invalid_grant" }, 400);
    const reply = await oauth("/token", {
        client_id: env.YANDEX_CLIENT_ID,
        client_secret: env.YANDEX_CLIENT_SECRET,
        grant_type: "device_code",
        code,
    });
    if (typeof reply.access_token === "string" && reply.access_token) {
        return json({ access_token: reply.access_token });
    }
    return json({ error: PendingErrors.has(reply.error) ? reply.error : "invalid_grant" }, 400);
}

async function signStream(form, env) {
    const address = URL.parse(form.get("url") ?? "");
    if (!address || address.origin !== DownloadOrigin || address.username || address.password ||
        address.hash || !address.pathname.startsWith("/file-download-info/")) {
        return json({ error: "invalid_request" }, 400);
    }
    if (!env.YANDEX_SIGN_SALT) return json({ error: "unavailable" }, 503);
    address.searchParams.set("format", "json");
    const response = await fetch(address, { redirect: "manual", signal: AbortSignal.timeout(UpstreamTimeoutMs) });
    if (!response.ok) return json({ error: "unavailable" }, 502);
    const { host, path, s: streamKey, ts: timestamp } = await response.json();
    if (!/^[\w.-]+\.yandex\.(net|ru)$/.test(host ?? "") ||
        typeof path !== "string" || !/^\/[^/\s][^\s#]*$/.test(path) ||
        typeof streamKey !== "string" || !streamKey || !/^[\w-]+$/.test(timestamp ?? "")) {
        return json({ error: "unavailable" }, 502);
    }
    const digest = createHash("md5").update(env.YANDEX_SIGN_SALT + path.slice(1) + streamKey).digest("hex");
    return json({ url: `https://${host}/get-mp3/${digest}/${timestamp}${path}` });
}

const Handlers = new Map([
    ["/v1/device/code", issueCode],
    ["/v1/device/token", pollToken],
    ["/v1/stream", signStream],
]);

export default {
    async fetch(request, env) {
        const handler = Handlers.get(new URL(request.url).pathname);
        if (!handler) return json({ error: "not_found" }, 404);
        if (request.method !== "POST") return json({ error: "method_not_allowed" }, 405);
        try {
            const key = request.headers.get("CF-Connecting-IP") ?? "unknown";
            const limiter = handler === issueCode ? env.CodeLimit : env.RequestLimit;
            if (!(await limiter.limit({ key })).success) {
                return json({ error: handler === pollToken ? "slow_down" : "rate_limit" }, 400);
            }
            if (!env.YANDEX_CLIENT_ID || !env.YANDEX_CLIENT_SECRET) return json({ error: "unavailable" }, 503);
            const form = await readForm(request);
            return form ? await handler(form, env) : json({ error: "invalid_request" }, 400);
        } catch {
            // Сторонние ответы могут содержать токены и ссылки с подписью.
            return json({ error: "unavailable" }, 502);
        }
    },
};
