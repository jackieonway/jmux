import { Notifications } from "../features/Notifications";
import { keyboardLayout } from "../app/viewport";
import { useState, useRef, useEffect, type ReactNode } from "react";
import type { Translate } from "../app/shell";
import { Icon, Panel } from "../design/kit";
import { Install } from "../features/Install";
import { read, type Server } from "../transport/read";
import { headers } from "../transport/task";
import type { Menu } from "./New";
const prefs = "/api/settings/notification-preferences",
  quota = "/api/jmux/status/claude-quota",
  devices = "/api/auth/devices";
type Account = { username: string };
type Device = { id: string; deviceName: string; lastUsedAt: number };
type Preference = {
  preferences: { events: { stop: boolean } };
  delivery: { enabled: boolean; registered?:boolean };
};
type Capture = { claude: { capture: string } };
export function Settings({
  t,
  server,
  active,
  menu,
  children,
  open,
}: {
  t: Translate;
  server: Server;
  active: boolean;
  menu: Menu;
  children?: ReactNode;
  open?: (path: string) => void;
}) {
  const profile = !!open;
  const [account, setAccount] = useState<Account>();
  const [list, show] = useState<Device[]>(),
    [self, identify] = useState<string>(),
    [notifications, setPrefs] = useState<Preference>(),
    [capture, setCapture] = useState<string>(),
    [busy, lock] = useState(false),
    [error, fail] = useState(false),
    [rev, refresh] = useState(0);
  const target = useRef<Device | undefined>(undefined),
    writing = useRef(false);
  const [life] = useState(() => new AbortController());
  useEffect(() => () => life.abort(), [life]);
  const can = !!server.capabilities.preferences;
  useEffect(() => {
    if (!active) return;
    const c = new AbortController(),
      s = c.signal;
    fail(false);
    setAccount(undefined);
    show(undefined);
    identify(undefined);
    setCapture(undefined);
    setPrefs(undefined);
    const unavailable = () => {
      if (!s.aborted) fail(true);
    };
    if (profile) {
      void read<{ user: Account; credentialId?: string }>("/api/auth/user", s).then(u => {
        if (s.aborted) return;
        if (!u.user?.username) throw Error();
        setAccount(u.user);
        identify(u.credentialId);
      }).catch(unavailable);
      void read<{ devices: Device[] }>(devices, s).then(d => {
        if (!Array.isArray(d.devices)) throw Error();
        if (!s.aborted) show(d.devices);
      }).catch(unavailable);
    }
    if (!profile && server.capabilities.notifications) void read<Preference>(prefs, s).then(setPrefs).catch(unavailable);
    if (!profile && server.capabilities.quota) void read<Capture>(quota, s)
      .then((r) => setCapture(r.claude.capture))
      .catch(unavailable);
    return () => c.abort();
  }, [active, rev, profile, server.capabilities.notifications, server.capabilities.quota]);
  const device = list?.find(d => d.id === self);
  const row = list?.find((d) => d.id === target.current?.id);
  const label = (d: Device) =>
    `${d.id === self ? t("本设备", "This device") : t("其他设备", "Other device")} · ${d.deviceName || "Passkey"} · ${new Date(d.lastUsedAt).toLocaleString(document.documentElement.lang)}`;
  const consent = !profile && menu.panel === "capture",
    revoke = profile && menu.panel === "revoke",
    logout = profile && menu.panel === "logout";
  const enabled = capture === "on";
  const moved = capture === "moved";
  const windows = server.platform === "windows";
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
      if (path === quota && r.status === 409 && (await r.json()).code === "CLAUDE_STATUSLINE_CHANGED") {
        setCapture("custom");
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
    if (busy || writing.current) return;
    menu.back();
    if (logout) void write("/api/auth/logout", "POST");
    else if (revoke && row)
      void write(devices + "/" + encodeURIComponent(row.id), "DELETE");
    else if (consent && ["on", "off", "moved"].includes(capture || ""))
      void write(quota, "PUT", { enabled: !enabled });
  }
  return (
    <main className="fields settings-workspace p-4">
      {error && (
        <button role="alert" onClick={() => refresh(rev + 1)}>
          {t("状态未确认，重新查询", "Unconfirmed. Reload status")}
        </button>
      )}
      {profile ? <>
        <section className="card profile-account">
          <h2>{t("绑定账户", "Paired account")}</h2>
          <strong>{account?.username || (error ? t("账户信息不可用", "Account unavailable") : t("正在读取账户…", "Loading account…"))}</strong>
          {device && <small>{t("当前设备", "This device")} · {device.deviceName || "Passkey"}</small>}
        </section>
        {(server.capabilities.taskRead || server.capabilities.claudeHistory || server.capabilities.mirrorRead) &&
          <button type="button" className="card settings-device-entry" onClick={() => open("archive")}>
            <strong>{t("已归档", "Archived")}</strong><Icon name="next" size={16} />
          </button>}
        <button type="button" className="card settings-device-entry" onClick={() => open("settings")}>
          <strong>{t("设置", "Settings")}</strong><Icon name="next" size={16} />
        </button>
      </> : <>
        <h2 className="settings-section-title">{t("偏好", "Preferences")}</h2>
        <section className="card preferences">
          <h2>{t("外观与语言", "Appearance and language")}</h2>
          {children}
        </section>
        {server.capabilities.notifications &&
        <section className="card">
          <h2>{t("通知", "Notifications")}</h2>
          <label className="settings-toggle"><span>{t("会话完成通知", "Completion preference")}</span>
            <input
              type="checkbox"
              disabled={!notifications || busy || !can}
              checked={!!notifications?.preferences?.events?.stop}
              onChange={(e) =>
                void write(prefs, "PUT", { events: { stop: e.target.checked } })
              }
            />
          </label>
          {notifications && <Notifications active={active} t={t} server={server} canPush={can && notifications.delivery?.enabled===true}
            registered={notifications.delivery?.registered} paused={!notifications.preferences?.events?.stop} onEnable={()=> {
              setPrefs({...notifications,delivery:{...notifications.delivery,registered:true}});
              if (!notifications.preferences?.events?.stop) void write(prefs,"PUT",{events:{stop:true}});
            }}/>}
        </section>}
        {server.capabilities.quota && <section className="card settings-capture">
          <div className="settings-capture-copy">
            <h2>Claude · {t("配额采集", "Quota capture")}</h2>
            <small>{!can ? t("偏好只读", "Preferences read-only")
              : capture === "custom" ? t("已有自定义状态栏，已保留。请先手动确认 Claude 的 statusLine 设置后再刷新。", "Custom status line preserved. Review Claude statusLine manually before refreshing.")
              : moved ? t("程序位置已变，需确认更新采集路径。","Program moved. Confirm the new capture path.")
              : capture === "off" ? t("未启用 · 不采集配额", "Off · no quota capture") : enabled ? t("已启用 · 在状态页显示额度", "On · quotas shown in Status") : t("采集状态未知", "Capture status unknown")}</small>
          </div>
          {(capture === "off" || enabled || moved) && <button type="button" className="capture-compact" disabled={busy || !can} onClick={() => menu.open("capture")}>
            {enabled ? t("停用采集", "Disable capture") : moved ? t("修复采集路径","Update path") : t("启用采集", "Enable capture")}<Icon name="next" size={14}/>
          </button>}
        </section>}
      </>}
      {profile && <>
        <button type="button" className="card settings-device-entry" onClick={() => menu.open("devices")}>
          <span><strong>{t("设备管理", "Devices")}</strong><small>{list ? t(`${list.length} 台已绑定设备`, `${list.length} devices paired`) : t("查看已绑定设备", "View paired devices")}</small></span><Icon name="next" size={16}/>
        </button>
        {active && menu.panel === "devices" && <Panel sheet className="settings-devices" label={t("设备管理", "Devices")} close={menu.back}>
          <h2>{t("设备管理", "Devices")}</h2>
          {list?.slice().sort((a,b) => Number(b.id === self) - Number(a.id === self)).map(d => <div className="settings-device" key={d.id}>
            <div><strong>{d.deviceName || "Passkey"}</strong><small>{label(d)}</small></div>
            <button data-state="error" disabled={busy} onClick={() => {target.current=d;menu.open("revoke");}}>{t("撤销", "Revoke")}</button>
          </div>)}
          {!list?.length && <p>{t("暂无设备信息", "No device information")}</p>}
          <button type="button" onClick={menu.back}>{t("关闭", "Close")}</button>
        </Panel>}
      </>}
      {!profile && <>
        {active && (
          <details className="card">
            <summary>{t("键盘布局诊断", "Keyboard layout")}</summary>
            <small>{t("上次输入时：窗口高度 / 可见高度 / 顶部偏移 / 键盘报告高度 / 输入栏下沿 / 文本框下沿", "Last edit: window / viewport / offset / keyboard / bar bottom / input bottom")}</small>
            <code>{keyboardLayout() ? `${keyboardLayout()} px` : t("暂无测量", "No measurements yet")}</code>
          </details>
        )}
        <Install t={t} />
        <section className="card">
          {t("关于", "About")} · JMux {server.serverVersion}
        </section>
      </>}
      {profile && <button
        className="settings-logout"
        data-state="error"
        disabled={busy}
        onClick={() => menu.open("logout")}
      >
        {t("退出登录", "Sign out")}
      </button>}
      {active && (consent || logout || revoke) && (
        <Panel label={t("确认操作", "Confirm action")} close={menu.back}>
          <div className="fields">
            {consent ? (
              <p>
                {enabled
                  ? t(
                      "停止采集并尝试恢复先前的状态栏。",
                      "Stop capture and try restoring the prior status line.",
                    )
                  : windows ? t("确认将本机 JMux 设为 Claude 状态栏命令，仅在本机保存配额和重置时间？已有自定义命令会保留。","Use local JMux to record only quota and reset times from Claude? Custom status lines are preserved.")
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
                (consent && (!can || !["on", "off", "moved"].includes(capture || "")))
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
