import { useEffect, useState } from "react";
import type { Translate } from "../app/shell";
type Prompt = Event & { prompt: () => Promise<void> };
const standalone = matchMedia("(display-mode: standalone)");
let offer: Prompt | undefined,
  installed =
    standalone.matches ||
    !!(navigator as Navigator & { standalone?: boolean }).standalone;
const change = () => window.dispatchEvent(new Event("jmux:install"));
window.addEventListener("beforeinstallprompt", (e) => {
  e.preventDefault();
  offer = e as Prompt;
  change();
});
window.addEventListener("appinstalled", () => {
  installed = true;
  offer = undefined;
  change();
});
export function Install({ t }: { t: Translate }) {
  const [, redraw] = useState(0);
  useEffect(() => {
    const c = new AbortController();
    for (const key of ["online", "offline", "jmux:install"])
      window.addEventListener(key, () => redraw((n) => n + 1), {
        signal: c.signal,
      });
    return () => c.abort();
  }, []);
  return (
    <div className="card">
      <h2>JMux · PWA</h2>
      {!navigator.onLine && (
        <p role="alert">{t("离线 · 无法同步", "Offline · sync unavailable")}</p>
      )}
      {installed ? (
        t("已安装", "Installed")
      ) : offer ? (
        <button
          disabled={!navigator.onLine}
          onClick={async () => {
            const event = offer;
            offer = undefined;
            change();
            try {
              await event?.prompt();
            } catch {
              change();
            }
          }}
        >
          {t("安装应用", "Install app")}
        </button>
      ) : (
        t(
          "浏览器模式 · 如支持，可从分享或浏览器菜单添加到主屏幕。",
          "Browser mode · Use Share or the browser menu to add to Home Screen if available.",
        )
      )}
    </div>
  );
}
