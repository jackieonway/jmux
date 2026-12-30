import { useSyncExternalStore } from "react";
import { inInstalledWindow } from "../app/displayMode";
import { Icon, Panel } from "../design/kit";
import type { Translate } from "../app/shell";

type Prompt = Event & { prompt: () => Promise<unknown> };
const eventName = "jmux:install";
let offer: Prompt | undefined;
let installedHere = false;
const displayMode = matchMedia("(display-mode: standalone)");
const changed = () => window.dispatchEvent(new Event(eventName));

window.addEventListener("beforeinstallprompt", event => {
  event.preventDefault();
  offer = event as Prompt;
  changed();
});
window.addEventListener("appinstalled", () => {
  installedHere = true;
  offer = undefined;
  changed();
});

function subscribe(listener: () => void) {
  const controller = new AbortController();
  for (const event of ["online", "offline", eventName]) {
    window.addEventListener(event, listener, { signal: controller.signal });
  }
  displayMode.addEventListener("change", listener, { signal: controller.signal });
  return () => controller.abort();
}
function installState() {
  if (installedHere || inInstalledWindow()) return "installed";
  if (offer) return navigator.onLine ? "ready" : "offline-ready";
  return navigator.onLine ? "manual" : "offline";
}

export function InstallEntry({ t, open }: { t: Translate; open: () => void }) {
  const state = useSyncExternalStore(subscribe, installState);
  if (state === "installed" || location.protocol !== "https:") return null;
  const label = t("安装应用", "Install app");
  return <button type="button" className="install-entry" aria-label={label} title={label} onClick={open}>
    <Icon name="phone" size={19} />
  </button>;
}

function InstallContent({ t }: { t: Translate }) {
  const state = useSyncExternalStore(subscribe, installState);
  if (state === "installed") return <p role="status">{t("已安装", "Installed")}</p>;
  const hasPrompt = state === "ready" || state === "offline-ready";
  const ios = /iPhone|iPad|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  return <div className="install-content">
    {!navigator.onLine && <p role="status">{t("离线 · 无法同步", "Offline · sync unavailable")}</p>}
    {hasPrompt && <button type="button" className="primary" disabled={state !== "ready"} onClick={async () => {
      const prompt = offer;
      offer = undefined;
      changed();
      try { await prompt?.prompt(); }
      catch { /* 浏览器可能取消原生提示，保留下方手动路径。 */ }
    }}>{t("安装应用", "Install app")}</button>}
    <ol>
      <li>{ios
        ? t("在 Safari 打开此 HTTPS 地址。", "Open this HTTPS address in Safari.")
        : t("在 Chrome 或支持安装的浏览器打开此 HTTPS 地址。", "Open this HTTPS address in Chrome or a browser that supports installation.")}</li>
      <li>{ios
        ? t("点「分享」→「添加到主屏幕」。如有「作为网页 App 打开」，请启用。", "Tap Share → Add to Home Screen. Enable Open as Web App if shown.")
        : t("打开浏览器菜单，选择「安装应用」或「添加到主屏幕」。", "Open the browser menu and choose Install app or Add to Home screen.")}</li>
      <li>{t("从主屏幕打开 JMux，按提示登录或配对。", "Open JMux from the home screen, then sign in or pair if prompted.")}</li>
    </ol>
  </div>;
}

export function InstallPanel({ t, close }: { t: Translate; close: () => void }) {
  const title = t("安装 JMux", "Install JMux");
  return <Panel sheet close={close} label={title} className="install-panel">
    <div className="workspace-panel-heading"><h2>{title}</h2><button type="button" onClick={close}>{t("关闭", "Close")}</button></div>
    <InstallContent t={t} />
  </Panel>;
}

export function Install({ t }: { t: Translate }) {
  return <div className="card install-settings">
    <h2>{t("安装 JMux", "Install JMux")}</h2>
    <InstallContent t={t} />
  </div>;
}
