const cacheName = "jmux-__VERSION__-__REV__";
const files = __FILES__;
self.addEventListener("install", (event) =>
  event.waitUntil(
    (async () => {
      const cache = await caches.open(cacheName);
      try {
        await cache.addAll(
          files.map(
            (f) =>
              new Request(f.path, {
                cache: "reload",
                credentials: "omit",
                redirect: "error",
              }),
          ),
        );
        for (const file of files) {
          const res = await cache.match(file.path);
          const digest = await crypto.subtle.digest(
            "SHA-256",
            await res.arrayBuffer(),
          );
          if (
            Array.from(new Uint8Array(digest), (v) =>
              v.toString(16).padStart(2, "0"),
            ).join("") !== file.sha256
          )
            throw Error("静态资源不一致");
        }
      } catch (e) {
        await caches.delete(cacheName);
        throw e;
      }
      await self.skipWaiting();
    })(),
  ),
);
self.addEventListener("activate", (event) =>
  event.waitUntil(
    (async () => {
      await self.clients.claim();
      for (const name of await caches.keys())
        if (name.startsWith("jmux-") && name !== cacheName)
          await caches.delete(name);
    })(),
  ),
);
self.addEventListener("fetch", (event) => {
  const req = event.request,
    url = new URL(req.url);
  if (req.method !== "GET" || url.origin !== location.origin || url.search)
    return;
  const path = url.pathname === "/" ? "/index.html" : url.pathname;
  if (files.some((f) => f.path === path))
    event.respondWith(
      caches
        .open(cacheName)
        .then(async (c) => (await c.match(path)) || Response.error()),
    );
});
