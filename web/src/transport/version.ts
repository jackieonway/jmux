export const revision = document.querySelector<HTMLMetaElement>(
  'meta[name="jmux-revision"]',
)!.content;
export function compatible(info: {
  assetRevision: string;
  protocolVersion: number;
  bootId: string;
}) {
  return (
    info.assetRevision === revision &&
    info.protocolVersion === 2 &&
    !!info.bootId
  );
}

export async function reloadToLatest() {
  try {
    if ("serviceWorker" in navigator) {
      const registration = await navigator.serviceWorker.getRegistration();
      await registration?.unregister();
      const keys = await caches?.keys?.() ?? [];
      await Promise.all(keys.filter((key) => key.startsWith("jmux-")).map((key) => caches.delete(key)));
    }
  } catch {
    // 清理失败时仍继续强制刷新；服务端会返回最新资源。
  }
  try {
    await fetch("/reload", { method: "POST", cache: "no-store", keepalive: true, signal: AbortSignal.timeout(5000) });
  } catch {
    // 旧版服务没有该路由时继续刷新。
  }
  const url = new URL(location.href);
  url.searchParams.set("jmux_reload", String(Date.now()));
  location.replace(url.toString());
}
