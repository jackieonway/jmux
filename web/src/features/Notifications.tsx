import { useEffect, useState } from "react";
import type { Translate } from "../app/shell";
import type { Server } from "../transport/read";
import { headers } from "../transport/task";

const localKey = "jmux.ui.local-notifications";
const pushApi = "/api/settings/push/";
async function worker() {
  let timer: number | undefined;
  try {
    return await Promise.race([
      navigator.serviceWorker.ready,
      new Promise<never>((_, reject) => {
        timer = window.setTimeout(reject, 8000);
      }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}

export function Notifications({
  server,
  active,
  canPush,
  registered,
  t,
  paused,
  onEnable,
}: {
  server: Server;
  active: boolean;
  canPush: boolean;
  registered?: boolean;
  paused: boolean;
  t: Translate;
  onEnable: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [message, report] = useState("");
  const [mode, setMode] = useState<"off" | "local" | "push" | "retry">("off");
  const ios =
    /iP(ad|hone|od)/.test(navigator.userAgent) ||
    (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  const install =
    ios &&
    !matchMedia("(display-mode: standalone)").matches &&
    !(navigator as Navigator & { standalone?: boolean }).standalone;
  const support =
    isSecureContext && "Notification" in window && "serviceWorker" in navigator;
  useEffect(() => {
    if (!active || !support || busy) return;
    let cancelled = false;
    void worker()
      .then(async (registration) => {
        const sub = await registration.pushManager?.getSubscription();
        if (!cancelled)
          setMode(
            sub
              ? registered === false || Notification.permission !== "granted"
                ? "retry"
                : "push"
              : localStorage.getItem(localKey) === "1"
                ? "local"
                : "off",
          );
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [active, support, busy, registered]);
  async function api(path: string, data?: object) {
    const r = await fetch(pushApi + path, {
      method: data ? "POST" : "GET",
      headers: headers(server),
      body: data ? JSON.stringify(data) : undefined,
      redirect: "error",
      cache: "no-store",
      signal: AbortSignal.timeout(15000),
    });
    if (!r.ok) throw Error();
    return r.json();
  }
  async function enable() {
    setBusy(true);
    report("");
    try {
      const permission =
        Notification.permission === "default"
          ? await Notification.requestPermission()
          : Notification.permission;
      if (permission !== "granted") {
        report(
          t(
            "请在系统和浏览器设置中允许 JMux 通知。",
            "Allow JMux notifications in system and browser settings.",
          ),
        );
        return;
      }
      const reg = await worker();
      if (!canPush || !reg.pushManager) {
        await reg.showNotification("JMux", {
          body: t("本机测试通知", "Local test notification"),
          tag: "jmux-test",
        });
        localStorage.setItem(localKey, "1");
        setMode("local");
        report(t("测试通知已发出", "Test notification sent"));
        return;
      }
      const { publicKey } = await api("vapid-public-key");
      const key = Uint8Array.from(
        atob(publicKey.replace(/-/g, "+").replace(/_/g, "/")),
        (c) => c.charCodeAt(0),
      );
      let sub = await reg.pushManager.getSubscription();
      const previous = sub?.options?.applicationServerKey;
      if (
        sub &&
        previous &&
        (previous.byteLength !== key.length ||
          !new Uint8Array(previous).every((b, i) => b === key[i]))
      ) {
        await api("unsubscribe", { endpoint: sub.endpoint });
        await sub.unsubscribe();
        sub = null;
      }
      sub ??= await reg.pushManager.subscribe({
        userVisibleOnly: true,
        applicationServerKey: key,
      });
      const saved = await api("subscribe", sub.toJSON());
      if (!saved.device?.registered) throw Error();
      localStorage.removeItem(localKey);
      setMode("push");
      onEnable();
      try {
        const result = await api("test", { endpoint: sub.endpoint });
        if (!result.sent) throw Error();
        report(
          t(
            "推送服务已接收测试通知，请查看系统通知栏。",
            "Push service accepted the test. Check your notifications.",
          ),
        );
      } catch {
        report(
          t(
            "测试推送失败，请检查服务器到推送服务的网络后重试。",
            "Test push failed. Check server connectivity and retry.",
          ),
        );
      }
    } catch {
      report(
        t(
          "通知启用失败，请检查浏览器权限、网络和站点设置。",
          "Could not enable notifications. Check permissions, network and site settings.",
        ),
      );
    } finally {
      setBusy(false);
    }
  }
  async function disable() {
    setBusy(true);
    report("");
    try {
      const sub = await (await worker()).pushManager?.getSubscription();
      if (sub) {
        if (server.capabilities.preferences)
          await api("unsubscribe", { endpoint: sub.endpoint });
        await sub.unsubscribe();
      }
      localStorage.removeItem(localKey);
      setMode("off");
      report(t("已停用本机通知", "Device notifications disabled"));
    } catch {
      report(t("停用失败，请重试。", "Unable to disable. Retry."));
    } finally {
      setBusy(false);
    }
  }
  if (install)
    return (
      <small>
        {t(
          "请用 Safari 将 JMux 添加到主屏幕，再从主屏幕打开并启用通知。",
          "Add JMux to the Home Screen in Safari, then open it there to enable notifications.",
        )}
      </small>
    );
  if (!support)
    return (
      <small>
        {t(
          "请通过 HTTPS 使用支持通知的浏览器。",
          "Use a browser with notification support over HTTPS.",
        )}
      </small>
    );
  return (
    <>
      <button
        className="primary"
        type="button"
        disabled={busy}
        onClick={() => void enable()}
      >
        {busy
          ? t("处理中…", "Working…")
          : t("启用并测试本机通知", "Enable and test notifications")}
      </button>
      {mode !== "off" && (
        <button type="button" disabled={busy} onClick={() => void disable()}>
          {t("停用本机通知", "Disable device notifications")}
        </button>
      )}
      <small>
        {mode === "retry"
          ? t(
              "本设备需重新启用通知。",
              "Re-enable notifications on this device.",
            )
          : mode === "local"
            ? t(
                "仅限打开的 Codex 会话，后台推送尚不可用。",
                "Open Codex conversation only; background push unavailable.",
              )
            : mode === "push"
              ? t(
                  "本设备已订阅后台推送。",
                  "Device subscribed to background push.",
                )
              : t(
                  "首次使用需要授权本设备接收通知。",
                  "Allow notifications on this device to get started.",
                )}
      </small>
      {paused && mode !== "off" && (
        <small>
          {t(
            "完成通知已暂停，请打开上方开关。",
            "Completion notifications are paused. Turn on the switch above.",
          )}
        </small>
      )}
      {message && <small role="status">{message}</small>}
    </>
  );
}
