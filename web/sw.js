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
self.addEventListener("push", (event) => {
  let payload;
  try { payload = event.data?.json(); } catch {}
  const {kind, id} = payload || {};
  const session = ["codex-task", "session", "dedicated"].includes(kind) && typeof id === "string" && /^[\w-]{1,160}$/.test(id);
  const zh = self.navigator.language.toLowerCase().startsWith("zh");
  const provider = kind === "codex-task" ? "Codex" : "Claude";
  event.waitUntil(self.registration.showNotification("JMux", {
    body: session ? provider + (zh ? " 会话已完成一轮回复" : " turn completed") : (zh ? "本设备测试通知" : "Test notification"),
    icon: "/icon-192.png",
    tag: session ? `jmux-${kind}-${id}` : "jmux-test",
    data: {path: session ? `/#/${kind}/${id}` : "/#/settings"},
  }));
});
self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const path = event.notification.data?.path;
  const url = new URL(typeof path === "string" && path.startsWith("/#/") ? path : "/", self.location.origin);
  event.waitUntil((async () => {
    const windows = await self.clients.matchAll({type:"window",includeUncontrolled:true});
    const existing = windows.find(client=>client.url===url.href);
    if (existing) return existing.focus();
    return self.clients.openWindow(url.href);
  })());
});
