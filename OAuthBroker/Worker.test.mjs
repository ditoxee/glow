import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { test } from "node:test";
import worker from "./Worker.mjs";

const Allow = { limit: async () => ({ success: true }) };
const Env = {
    YANDEX_CLIENT_ID: "fixture-client",
    YANDEX_CLIENT_SECRET: "fixture-device-secret",
    YANDEX_SIGN_SALT: "fixture-cdn-salt",
    CodeLimit: Allow,
    RequestLimit: Allow,
};

function request(path, fields) {
    return new Request("https://glow.example" + path, { method: "POST", body: new URLSearchParams(fields) });
}

test("выдаёт код и обменивает подлинный билет, сохраняя секрет на сервере", async (context) => {
    let hasUserConfirmed = false;
    const calls = context.mock.method(globalThis, "fetch", async (url, options) => {
        assert.equal(options.redirect, "manual");
        if (url === "https://oauth.yandex.ru/device/code") {
            assert.equal(new URLSearchParams(options.body).get("device_name"), "Glow (Windows)");
            return Response.json({ device_code: "device_fixture", user_code: "Code1234", expires_in: 300, interval: 5 });
        }
        assert.equal(url, "https://oauth.yandex.ru/token");
        const form = new URLSearchParams(options.body);
        assert.equal(form.get("code"), "device_fixture");
        assert.equal(form.get("client_secret"), Env.YANDEX_CLIENT_SECRET);
        return hasUserConfirmed
            ? Response.json({ access_token: "fixture_access_token", refresh_token: "fixture_refresh_token" })
            : Response.json({ error: "authorization_pending" }, { status: 400 });
    });
    const started = await worker.fetch(request("/v1/device/code", { device_name: "Glow (Windows)" }), Env);
    assert.equal(started.headers.get("Cache-Control"), "no-store");
    const fields = await started.json();
    assert.equal(fields.user_code, "Code1234");
    assert.equal(fields.verification_url, "https://oauth.yandex.ru/device");
    const corrupted = fields.device_code.replace(/^./, fields.device_code.startsWith("A") ? "B" : "A");
    const rejected = await worker.fetch(request("/v1/device/token", { code: corrupted }), Env);
    assert.equal(rejected.status, 400);
    assert.equal(calls.mock.callCount(), 1);
    const poll = () => worker.fetch(request("/v1/device/token", { code: fields.device_code }), Env);
    assert.deepEqual(await (await poll()).json(), { error: "authorization_pending" });
    hasUserConfirmed = true;
    assert.deepEqual(await (await poll()).json(), { access_token: "fixture_access_token" });
});

test("подписывает только поток из адреса Яндекса", async (context) => {
    const calls = context.mock.method(globalThis, "fetch", async (url, options) => {
        assert.equal(options.redirect, "manual");
        assert.equal(url.href, "https://storage.mds.yandex.net/file-download-info/track?format=json");
        return Response.json({ host: "music.yandex.net", path: "/track.mp3", s: "stream", ts: "100" });
    });
    const sign = (url) => worker.fetch(request("/v1/stream", { url }), Env);
    assert.equal((await sign("https://storage.mds.yandex.net.example/file-download-info/track")).status, 400);
    assert.equal(calls.mock.callCount(), 0);
    const signed = await sign("https://storage.mds.yandex.net/file-download-info/track");
    const digest = createHash("md5").update(Env.YANDEX_SIGN_SALT + "track.mp3stream").digest("hex");
    assert.deepEqual(await signed.json(), { url: `https://music.yandex.net/get-mp3/${digest}/100/track.mp3` });
});

test("ограничивает частоту запросов до обращения к Яндексу", async () => {
    const blocked = { limit: async () => ({ success: false }) };
    const reply = await worker.fetch(request("/v1/device/code", { device_name: "Glow (Windows)" }), { ...Env, CodeLimit: blocked });
    assert.deepEqual(await reply.json(), { error: "rate_limit" });
});

test("принимает публичный Android-клиент", async (context) => {
    context.mock.method(globalThis, "fetch", async (_, options) => {
        assert.equal(new URLSearchParams(options.body).get("device_name"), "Glow (Android)");
        return Response.json({ device_code: "device_fixture", user_code: "Code1234" });
    });
    const reply = await worker.fetch(request("/v1/device/code", { device_name: "Glow (Android)" }), Env);
    assert.equal(reply.status, 200);
});
