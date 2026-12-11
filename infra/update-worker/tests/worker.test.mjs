import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import worker, { compareSemver, createUpdateWorker } from "../src/index.mjs";

function createMockR2(initialObjects = {}) {
  const store = new Map();
  for (const [key, spec] of Object.entries(initialObjects)) {
    const bodyBytes =
      typeof spec.body === "string"
        ? new TextEncoder().encode(spec.body)
        : spec.body instanceof Uint8Array
          ? spec.body
          : new Uint8Array(spec.body);
    store.set(key, {
      bytes: bodyBytes,
      etag: spec.etag ?? `"etag-${key}"`,
      contentType: spec.contentType,
    });
  }

  const getCalls = [];

  return {
    getCalls,
    async get(key, options = {}) {
      getCalls.push({ key, options });
      const entry = store.get(key);
      if (!entry) return null;

      const ifNoneMatch = options?.onlyIf?.get?.("If-None-Match") ?? null;
      if (ifNoneMatch && ifNoneMatch === entry.etag) {
        return {
          key,
          size: entry.bytes.byteLength,
          etag: entry.etag,
          httpEtag: entry.etag,
          httpMetadata: entry.contentType
            ? { contentType: entry.contentType }
            : {},
          body: null,
        };
      }

      const rangeHeader = options?.range?.get?.("Range") ?? null;
      if (rangeHeader) {
        const match = /^bytes=(\d+)-(\d*)$/.exec(rangeHeader.trim());
        if (match) {
          const start = Number(match[1]);
          const end =
            match[2] !== ""
              ? Math.min(Number(match[2]), entry.bytes.byteLength - 1)
              : entry.bytes.byteLength - 1;
          const slice = entry.bytes.slice(start, end + 1);
          return {
            key,
            size: entry.bytes.byteLength,
            etag: entry.etag,
            httpEtag: entry.etag,
            httpMetadata: entry.contentType
              ? { contentType: entry.contentType }
              : {},
            range: { offset: start, length: slice.byteLength },
            body: new ReadableStream({
              start(controller) {
                controller.enqueue(slice);
                controller.close();
              },
            }),
            async arrayBuffer() {
              return slice.buffer.slice(
                slice.byteOffset,
                slice.byteOffset + slice.byteLength
              );
            },
            async text() {
              return new TextDecoder().decode(slice);
            },
          };
        }
      }

      const bytes = entry.bytes;
      return {
        key,
        size: bytes.byteLength,
        etag: entry.etag,
        httpEtag: entry.etag,
        httpMetadata: entry.contentType
          ? { contentType: entry.contentType }
          : {},
        body: new ReadableStream({
          start(controller) {
            controller.enqueue(bytes);
            controller.close();
          },
        }),
        async arrayBuffer() {
          return bytes.buffer.slice(
            bytes.byteOffset,
            bytes.byteOffset + bytes.byteLength
          );
        },
        async text() {
          return new TextDecoder().decode(bytes);
        },
      };
    },
  };
}

function createMockCache() {
  const entries = new Map();
  const matchCalls = [];
  const putCalls = [];

  return {
    matchCalls,
    putCalls,
    async match(req) {
      const key = typeof req === "string" ? req : req.url;
      matchCalls.push(key);
      const stored = entries.get(key);
      return stored ? stored.clone() : undefined;
    },
    async put(req, res) {
      const key = typeof req === "string" ? req : req.url;
      putCalls.push(key);
      entries.set(key, res.clone());
    },
  };
}

function createExecutionCtx() {
  const promises = [];
  return {
    promises,
    waitUntil(p) {
      promises.push(Promise.resolve(p));
    },
    async flush() {
      await Promise.all(promises);
    },
  };
}

function captureConsoleLogs(fn) {
  const original = console.log;
  const lines = [];
  console.log = (...args) => {
    lines.push(args.map(String).join(" "));
  };
  return Promise.resolve()
    .then(fn)
    .then(
      (res) => {
        console.log = original;
        return { res, lines };
      },
      (err) => {
        console.log = original;
        throw err;
      }
    );
}

const RAW_MANIFEST = `{
  "schema_version":   1,
  "version": "1.0.0",
  "tag": "v1.0.0",
  "channel": "stable",
  "published_at": "2026-12-11T00:00:00Z",
  "release_url": "https://github.com/JsonLee12138/Tuulik/releases/tag/v1.0.0",
  "notes": "### Features\\n- Ship **Tuulik 1.0.0**",
  "assets": {
    "macos-aarch64-app_zip": {
      "filename": "tuulik-1.0.0-aarch64-macos.zip",
      "path": "releases/v1.0.0/tuulik-1.0.0-aarch64-macos.zip",
      "fallback_url": "https://github.com/JsonLee12138/Tuulik/releases/download/v1.0.0/tuulik-1.0.0-aarch64-macos.zip",
      "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "size": 1024
    },
    "linux-x86_64-tarball": {
      "filename": "tuulik-1.0.0-x86_64-linux.tar.gz",
      "path": "releases/v1.0.0/tuulik-1.0.0-x86_64-linux.tar.gz",
      "fallback_url": "https://github.com/JsonLee12138/Tuulik/releases/download/v1.0.0/tuulik-1.0.0-x86_64-linux.tar.gz",
      "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
      "size": 2048
    },
    "windows-x86_64-portable_zip": {
      "filename": "tuulik-1.0.0-x86_64-windows.zip",
      "path": "releases/v1.0.0/tuulik-1.0.0-x86_64-windows.zip",
      "fallback_url": "https://github.com/JsonLee12138/Tuulik/releases/download/v1.0.0/tuulik-1.0.0-x86_64-windows.zip",
      "sha256": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
      "size": 4096
    }
  }
}
`;

test("GET /health returns 200 ok json", async () => {
  const req = new Request("https://tuulik-updates.jsonlee12138.com/health");
  const res = await worker.fetch(req, {}, createExecutionCtx());
  assert.equal(res.status, 200);
  assert.match(res.headers.get("Content-Type") ?? "", /application\/json/);
  assert.deepEqual(await res.json(), {
    ok: true,
    service: "tuulik-update-worker",
  });
});

test("non-GET requests return 405", async () => {
  const req = new Request("https://tuulik-updates.jsonlee12138.com/v1/check", {
    method: "POST",
  });
  const res = await worker.fetch(req, {}, createExecutionCtx());
  assert.equal(res.status, 405);
});

test("GET /v1/check rejects invalid channel with 400", async () => {
  const req = new Request(
    "https://tuulik-updates.jsonlee12138.com/v1/check?channel=nightly"
  );
  const res = await worker.fetch(
    req,
    { RELEASES_BUCKET: createMockR2() },
    createExecutionCtx()
  );
  assert.equal(res.status, 400);
});

test("GET /v1/check returns 204 when empty and 502 on incomplete publication", async () => {
  const emptyBucket = createMockR2();
  globalThis.caches = { default: createMockCache() };

  const reqEmpty = new Request(
    "https://tuulik-updates.jsonlee12138.com/v1/check?channel=stable&os=macos&arch=aarch64&pkg=app_zip&ver=1.0.0&lang=zh&entry=gui",
    {
      headers: {
        "X-Tuulik-Client-Id": "cid-empty",
        "CF-Connecting-IP": "203.0.113.99",
      },
    }
  );
  reqEmpty.cf = { country: "US" };

  const { res: resEmpty, lines: logsEmpty } = await captureConsoleLogs(() =>
    worker.fetch(reqEmpty, { RELEASES_BUCKET: emptyBucket }, createExecutionCtx())
  );
  assert.equal(resEmpty.status, 204);
  assert.equal(resEmpty.headers.get("X-Tuulik-Channel"), "stable");
  assert.equal(resEmpty.headers.get("Cache-Control"), "public, max-age=60");
  assert.equal(logsEmpty.length, 1);
  assert.equal(logsEmpty[0].includes("203.0.113.99"), false);

  const bucketOnlyManifest = createMockR2({
    "channels/beta/manifest.json": { body: RAW_MANIFEST },
  });
  const resOnlyManifest = await worker.fetch(
    new Request("https://tuulik-updates.jsonlee12138.com/v1/check?channel=beta"),
    { RELEASES_BUCKET: bucketOnlyManifest },
    createExecutionCtx()
  );
  assert.equal(resOnlyManifest.status, 502);
  assert.deepEqual(await resOnlyManifest.json(), {
    error: "incomplete manifest publication",
  });
});

test("GET /v1/check preserves raw manifest bytes, trims signature, and caches cleanly", async () => {
  const bucket = createMockR2({
    "channels/stable/manifest.json": { body: RAW_MANIFEST },
    "channels/stable/manifest.json.sig": { body: "  deadbeefsig==\r\n  " },
  });
  const cache = createMockCache();
  globalThis.caches = { default: cache };

  const ctx1 = createExecutionCtx();
  const req1 = new Request(
    "https://tuulik-updates.jsonlee12138.com/v1/check?os=macos&arch=aarch64&pkg=app_zip&ver=0.1.0-beta.4&lang=zh&entry=gui",
    {
      headers: {
        "X-Tuulik-Client-Id": "uuid-1111-2222",
        "CF-Connecting-IP": "203.0.113.42",
      },
    }
  );
  req1.cf = { country: "JP" };

  const { res: res1, lines: logs1 } = await captureConsoleLogs(() =>
    worker.fetch(req1, { RELEASES_BUCKET: bucket }, ctx1)
  );
  await ctx1.flush();

  assert.equal(res1.status, 200);
  assert.equal(res1.headers.get("X-Tuulik-Signature"), "deadbeefsig==");
  assert.equal(res1.headers.get("X-Tuulik-Channel"), "stable");
  assert.equal(await res1.text(), RAW_MANIFEST);
  assert.deepEqual(cache.matchCalls, [
    "https://cache.tuulik.internal/v1/manifest/stable",
  ]);
  assert.equal(bucket.getCalls.length, 2);
  assert.equal(logs1[0].includes("203.0.113.42"), false);

  const ctx2 = createExecutionCtx();
  const res2 = await worker.fetch(
    new Request(
      "https://tuulik-updates.jsonlee12138.com/v1/check?channel=stable&os=/Users/alice/.ssh/id_rsa"
    ),
    { RELEASES_BUCKET: bucket },
    ctx2
  );
  assert.equal(res2.status, 200);
  assert.equal(bucket.getCalls.length, 2);
});

test("GET /v1/download streams asset, supports Range and ETag, and blocks traversal", async () => {
  const payload = "0123456789abcdef";
  const bucket = createMockR2({
    "releases/v1.0.0/tuulik-1.0.0-aarch64-macos.zip": {
      body: payload,
      etag: '"zip-etag-1"',
    },
  });

  const resFull = await worker.fetch(
    new Request(
      "https://tuulik-updates.jsonlee12138.com/v1/download/releases/v1.0.0/tuulik-1.0.0-aarch64-macos.zip"
    ),
    { RELEASES_BUCKET: bucket },
    createExecutionCtx()
  );
  assert.equal(resFull.status, 200);
  assert.equal(await resFull.text(), payload);
  assert.equal(
    resFull.headers.get("Content-Disposition"),
    'attachment; filename="tuulik-1.0.0-aarch64-macos.zip"'
  );

  const resRange = await worker.fetch(
    new Request(
      "https://tuulik-updates.jsonlee12138.com/v1/download/releases/v1.0.0/tuulik-1.0.0-aarch64-macos.zip",
      { headers: { Range: "bytes=4-7" } }
    ),
    { RELEASES_BUCKET: bucket },
    createExecutionCtx()
  );
  assert.equal(resRange.status, 206);
  assert.equal(resRange.headers.get("Content-Range"), "bytes 4-7/16");
  assert.equal(await resRange.text(), "4567");

  const resEtag = await worker.fetch(
    new Request(
      "https://tuulik-updates.jsonlee12138.com/v1/download/releases/v1.0.0/tuulik-1.0.0-aarch64-macos.zip",
      { headers: { "If-None-Match": '"zip-etag-1"' } }
    ),
    { RELEASES_BUCKET: bucket },
    createExecutionCtx()
  );
  assert.equal(resEtag.status, 304);

  const badPaths = [
    "/v1/download/",
    "/v1/download/releases/../channels/stable/manifest.json",
    "/v1/download/releases/%2e%2e/channels/stable/manifest.json",
    "/v1/download/releases/%252e%252e/secret",
    "/v1/download/channels/stable/manifest.json",
  ];
  for (const p of badPaths) {
    const resBad = await worker.fetch(
      new Request(`https://tuulik-updates.jsonlee12138.com${p}`),
      { RELEASES_BUCKET: bucket },
      createExecutionCtx()
    );
    assert.equal(resBad.status, 400, `expected 400 for ${p}`);
  }
});

test("GET /install.sh returns valid POSIX script for Tuulik", async () => {
  const req = new Request("https://tuulik-updates.jsonlee12138.com/install.sh");
  const res = await worker.fetch(
    req,
    { GITHUB_REPO: "JsonLee12138/Tuulik" },
    createExecutionCtx()
  );
  assert.equal(res.status, 200);
  const script = await res.text();
  assert.match(script, /^#!\/bin\/sh/);
  assert.ok(script.includes("TUULIK_UPDATE_BASE_URL"));
  assert.ok(script.includes("TUULIK_INSTALL_DIR"));
  assert.ok(script.includes("Tuulik.app/Contents/MacOS/tuulik"));
  assert.ok(script.includes("Tuulik.app/Contents/MacOS/tuulik-daemon"));
  assert.ok(script.includes("sha256"));
  execFileSync("sh", ["-n"], { input: script, encoding: "utf8" });

  const fnMatch = script.match(/extract_json_field\(\) \{[\s\S]*?\n\}/);
  assert.ok(fnMatch);
  const extractedVersion = execFileSync(
    "sh",
    ["-c", `${fnMatch[0]}\nprintf '%s' "$MANIFEST" | extract_json_field "" "version"`],
    { env: { ...process.env, MANIFEST: RAW_MANIFEST }, encoding: "utf8" }
  );
  assert.equal(extractedVersion, "1.0.0");
});

test("GET /install.ps1 returns PowerShell installer with Tuulik binaries", async () => {
  const req = new Request("https://tuulik-updates.jsonlee12138.com/install.ps1");
  const res = await worker.fetch(
    req,
    { GITHUB_REPO: "JsonLee12138/Tuulik" },
    createExecutionCtx()
  );
  assert.equal(res.status, 200);
  const script = await res.text();
  assert.ok(script.includes("TUULIK_UPDATE_BASE_URL"));
  assert.ok(script.includes("tuulik.exe"));
  assert.ok(script.includes("tuulik-app.exe"));
  assert.ok(script.includes("tuulik-daemon.exe"));
  assert.ok(script.includes("Programs\\tuulik\\bin"));
});

test("compareSemver and beta graduation prefer newer stable release", async () => {
  assert.equal(compareSemver("1.0.0", "0.1.0-beta.4"), 1);
  assert.equal(compareSemver("0.1.0", "0.1.0-beta.4"), 1);
  assert.equal(compareSemver("1.1.0-beta.1", "1.0.0"), 1);

  const makeRaw = (version, channel) =>
    JSON.stringify({
      schema_version: 1,
      version,
      tag: `v${version}`,
      channel,
      published_at: "2026-12-11T00:00:00Z",
      release_url: `https://github.com/JsonLee12138/Tuulik/releases/tag/v${version}`,
      notes: `Release ${version}`,
      assets: {},
    });

  const bucket = createMockR2({
    "channels/stable/manifest.json": { body: makeRaw("1.0.0", "stable") },
    "channels/stable/manifest.json.sig": { body: "sig-stable-100" },
    "channels/beta/manifest.json": { body: makeRaw("1.0.0-beta.1", "beta") },
    "channels/beta/manifest.json.sig": { body: "sig-beta-100" },
  });
  globalThis.caches = { default: createMockCache() };

  const res = await worker.fetch(
    new Request("https://tuulik-updates.jsonlee12138.com/v1/check?channel=beta"),
    { RELEASES_BUCKET: bucket },
    createExecutionCtx()
  );
  assert.equal(res.status, 200);
  assert.equal(res.headers.get("X-Tuulik-Channel"), "stable");
  assert.equal(res.headers.get("X-Tuulik-Channel-Policy"), "include-beta");
  assert.equal(res.headers.get("X-Tuulik-Signature"), "sig-stable-100");
});

test("createUpdateWorker isolates custom app settings", async () => {
  const custom = createUpdateWorker({ appName: "acme", macosAppBundle: "Acme.app" });
  const res = await custom.fetch(
    new Request("https://updates.acme.dev/health"),
    {},
    createExecutionCtx()
  );
  assert.deepEqual(await res.json(), { ok: true, service: "acme-update-worker" });
});
