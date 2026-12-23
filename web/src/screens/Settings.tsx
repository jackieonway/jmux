import { useState, useRef, useEffect, type ReactNode } from "react";
import type { Translate } from "../app/shell";
import { Panel } from "../design/kit";
import { Install } from "../features/Install";
import { read, type Server } from "../transport/read";
import { headers } from "../transport/task";
import type { Menu } from "./New";
const prefs = "/api/settings/notification-preferences",
  quota = "/api/jmux/status/claude-quota",
  devices = "/api/auth/devices";
type Device = { id: string; deviceName: string; lastUsedAt: number };
type Preference = {
  preferences: { events: { stop: boolean } };
  delivery: { enabled: boolean };
};
type Capture = { claude: { capture: string } };
export function Settings({
  t,
  server,
  active,
  menu,
  children,
}: {
  t: Translate;
  server: Server;
  active: boolean;
  menu: Menu;
  children: ReactNode;
}) {
  const [list, show] = useState<Device[]>(),
    [self, identify] = useState<string>(),
    [notifications, setPrefs] = useState<Preference>(),
    [capture, setCapture] = useState<string>(),
    [busy, lock] = useState(false),
    [error, fail] = useState(false),
    [rev, refresh] = useState(0);
  const target = useRef<Device | undefined>(undefined),
    writing = useRef(false);
  const [notificationPermission, setNotificationPermission] = useState(() => typeof Notification === "undefined" ? "unsupported" : Notification.permission);
  const [notificationMessage, setNotificationMessage] = useState("");
  const [localNoticeEnabled, setLocalNoticeEnabled] = useState(() => { try { return localStorage.getItem("jmux.ui.local-notifications") === "1"; } catch { return false; } });
  const [life] = useState(() => new AbortController());
  useEffect(() => () => life.abort(), [life]);
  const can = !!server.capabilities.preferences;
  useEffect(() => {
    if (!active) return;
    const c = new AbortController(),
      s = c.signal;
    fail(false);
    show(undefined);
    identify(undefined);
    setCapture(undefined);
    setPrefs(undefined);
    const unavailable = () => {
      if (!s.aborted) fail(true);
    };
    void Promise.all([
      read<{ devices: Device[] }>(devices, s),
      read<{ credentialId: string }>("/api/auth/user", s),
    ])
      .then(([d, u]) => {
        if (s.aborted) return;
        if (
          !Array.isArray(d.devices) ||
          !d.devices.some((row) => row.id === u.credentialId)
        )
          throw Error();
        show(d.devices);
        identify(u.credentialId);
      })
      .catch(unavailable);
    void read<Preference>(prefs, s).then(setPrefs).catch(unavailable);
    void read<Capture>(quota, s)
      .then((r) => setCapture(r.claude.capture))
      .catch(unavailable);
    return () => c.abort();
  }, [active, rev]);
  const row = list?.find((d) => d.id === target.current?.id);
  const label = (d: Device) =>
    `${d.id === self ? t("本设备", "This device") : t("其他设备", "Other device")} · ${d.deviceName || "Passkey"} · ${new Date(d.lastUsedAt).toLocaleString(document.documentElement.lang)}`;
  const consent = menu.panel === "capture",
    revoke = menu.panel === "revoke",
    logout = menu.panel === "logout";
  const enabled = capture === "on";
  async function write(path: string, method: string, patch: object = {}) {
    if (writing.current || (!can && method === "PUT")) return;
    writing.current = true;
    lock(true);
    fail(false);
    try {
      const r = await fetch(path, {
        method,
        headers: headers(server),
        redirect: "error",
        signal: AbortSignal.any([life.signal, AbortSignal.timeout(12000)]),
        body: JSON.stringify({ operationId: crypto.randomUUID(), ...patch }),
      });
      if (r.status === 401) {
        window.dispatchEvent(new Event("jmux:revoked"));
        return;
      }
      if (!r.ok) throw Error();
      const result = await r.json();
      if (result.sessionRevoked || path === "/api/auth/logout") {
        window.dispatchEvent(new Event("jmux:revoked"));
        return;
      }
      if (path === prefs) setPrefs(result);
      else if (path === quota) setCapture(result.claude.capture);
      else refresh((n) => n + 1);
    } catch {
      fail(true);
    } finally {
      lock(false);
      writing.current = false;
    }
  }
  function confirm() {
    if (busy) return;
    menu.back();
    if (logout) void write("/api/auth/logout", "POST");
    else if (revoke && row)
      void write(devices + "/" + encodeURIComponent(row.id), "DELETE");
    else if (consent && ["on", "off"].includes(capture || ""))
      void write(quota, "PUT", { enabled: !enabled });
  }
  return (
    <main className="fields p-4">
      {error && (
        <button role="alert" onClick={() => refresh(rev + 1)}>
          {t("状态未确认，重新查询", "Unconfirmed. Reload status")}
        </button>
      )}
      <section className="card">
        <h2>{t("通知", "Notifications")}</h2>
        <label className="flex gap-2 items-center min-h-11">
          <input
            type="checkbox"
            disabled={!notifications || busy || !can}
            checked={!!notifications?.preferences?.events?.stop}
            onChange={(e) =>
              void write(prefs, "PUT", { events: { stop: e.target.checked } })
            }
          />
          {t("完成通知偏好", "Completion preference")}
        </label>
        <button type="button" onClick={async () => {
          if (!("Notification" in window) || !("serviceWorker" in navigator)) { setNotificationMessage(t("此浏览器不支持通知", "Notifications unavailable")); return; }
          try {
            const permission = await Notification.requestPermission();
            setNotificationPermission(permission);
            if (permission === "granted") {
              const registration = await navigator.serviceWorker.ready;
              await registration.showNotification("JMux", {body:t("本设备通知已启用", "Notifications enabled on this device"), tag:"jmux-test"});
              try { localStorage.setItem("jmux.ui.local-notifications", "1"); setLocalNoticeEnabled(true); } catch { setNotificationMessage(t("本机偏好保存失败", "Could not save notification preference")); return; }
              setNotificationMessage(t("测试通知已发出", "Test notification sent"));
            } else setNotificationMessage(t("系统未授权通知", "Notification permission not granted"));
          } catch { setNotificationMessage(t("通知不可用，请检查系统和浏览器设置", "Notification unavailable; check browser settings")); }
        }}>{t("启用并测试本机通知", "Enable and test notifications")}</button>
        {localNoticeEnabled && <button type="button" onClick={() => { try { localStorage.removeItem("jmux.ui.local-notifications"); } catch {} setLocalNoticeEnabled(false); }}>{t("停用本机通知", "Disable local notifications")}</button>}
        <small>{t("仅监视当前打开的会话；关闭页面后的后台推送尚不可用。", "Only the open conversation is monitored; background push is unavailable.")} · {notificationPermission}</small>
        {notificationMessage && <small role="status">{notificationMessage}</small>}
        <small>
          {notifications?.delivery?.enabled === false
            ? t("推送未启用，仅保存偏好", "Push disabled. Preferences only.")
            : t("送达状态未知", "Delivery unknown")}
        </small>
      </section>
      <section className="card">
        <h2>Claude · {t("配额采集", "Quota capture")}</h2>
        {capture === "off" || enabled ? (
          <button disabled={busy || !can} onClick={() => menu.open("capture")}>
            {enabled
              ? t("停用采集", "Disable capture")
              : t("启用采集", "Enable capture")}
          </button>
        ) : (
          t("未知", "Unknown")
        )}
        {!can && <small>{t("偏好只读", "Preferences read-only")}</small>}
      </section>
      <section className="card preferences">
        <h2>{t("外观与语言", "Appearance and language")}</h2>
        {children}
      </section>
      <section className="card fields">
        <h2>{t("设备", "Devices")}</h2>
        {list?.map((d) => (
          <div key={d.id}>
            <p>{label(d)}</p>
            <button
              data-state="error"
              disabled={busy}
              onClick={() => {
                target.current = d;
                menu.open("revoke");
              }}
            >
              {t("撤销", "Revoke")}
            </button>
          </div>
        ))}
      </section>
      <Install t={t} />
      <section className="card">
        {t("关于", "About")} · JMux {server.serverVersion}
      </section>
      <button
        data-state="error"
        disabled={busy}
        onClick={() => menu.open("logout")}
      >
        {t("退出登录", "Sign out")}
      </button>
      {(consent || logout || revoke) && (
        <Panel label={t("确认操作", "Confirm action")} close={menu.back}>
          <div className="fields">
            {consent ? (
              <p>
                {enabled
                  ? t(
                      "停止采集并尝试恢复先前的状态栏。",
                      "Stop capture and try restoring the prior status line.",
                    )
                  : t(
                      "将修改主机 Claude 状态栏配置，运行本地脚本保存用量和重置时间，替换现有状态栏。是否同意？",
                      "Replace the host Claude status line with a local script recording usage and reset times?",
                    )}
              </p>
            ) : logout ? (
              <p>
                {t(
                  "退出本设备，清除当前私有视图和未提交草稿。",
                  "Sign out this device and clear private views and unsent drafts.",
                )}
              </p>
            ) : (
              <p>
                {row && label(row)} ·{" "}
                {t(
                  "撤销会断开目标设备，需要重新配对。",
                  "Revocation disconnects this device and requires pairing again.",
                )}
              </p>
            )}
            <button onClick={menu.back}>{t("取消", "Cancel")}</button>
            <button
              className="primary"
              disabled={
                busy ||
                (revoke && !row) ||
                (consent && (!can || !["on", "off"].includes(capture || "")))
              }
              onClick={confirm}
            >
              {t("确认", "Confirm")}
            </button>
          </div>
        </Panel>
      )}
    </main>
  );
}
