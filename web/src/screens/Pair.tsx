import { useEffect, useRef, useState } from "react";
import { authenticate, supported, type Auth } from "../transport/passkey";
import { Icon } from "../design/kit";
import { InstallEntry, InstallPanel } from "../features/Install";
export function Pair({
  auth,
  initial,
  revoked,
}: {
  auth: Auth;
  initial: string;
  revoked: boolean;
}) {
  const [zh, setZh] = useState(() => {
    try {
      return (
        localStorage.getItem("jmux.ui.locale") ?? navigator.language
      ).startsWith("zh");
    } catch {
      return true;
    }
  });
  const t = (cn: string, en: string) => (zh ? cn : en);
  const [register, setMode] = useState(!!initial || !auth.hasBoundDevices);
  const [code, setCode] = useState(initial);
  const [name, setName] = useState("JMux Mobile");
  const [error, setError] = useState(revoked ? "revoked" : "");
  const [busy, setBusy] = useState(false);
  const [installing, showInstall] = useState(false);
  const request = useRef<AbortController | null>(null);
  useEffect(() => () => request.current?.abort(), []);
  const errors: Record<string, string> = {
    invalid: t(
      "配对码无效、已使用或已过期。请在主机重新生成。",
      "Code invalid, used or expired. Generate another on the host.",
    ),
    cancel: t("已取消验证。可重试。", "Verification cancelled. Try again."),
    failure: t(
      "验证未完成，请检查设备与主机连接。",
      "Verification failed. Check the connection.",
    ),
    revoked: t(
      "设备授权已失效，请重新登录。",
      "Session revoked. Sign in again.",
    ),
  };
  const notice = (!supported() || error) && (
    <div role="alert" className="card">
      {!supported()
        ? t(
            "当前环境不能使用通行密钥。请用系统浏览器通过 HTTPS 打开，并启用设备锁。",
            "Passkeys unavailable. Open HTTPS in the system browser with a screen lock.",
          )
        : errors[error]}
    </div>
  );
  return (
    <main className="screen gate">
      <header className="top">
        <span className="logo">
          <Icon name="terminal" />
        </span>
        <h1 className="flex-1">JMux</h1>
        <InstallEntry t={t} open={() => showInstall(true)} />
        <button
          onClick={() => {
            try {
              localStorage.setItem("jmux.ui.locale", zh ? "en" : "zh");
            } catch {}
            setZh(!zh);
          }}
        >
          {zh ? "中文 / EN" : "EN / 中文"}
        </button>
      </header>
      {installing && <InstallPanel t={t} close={() => showInstall(false)} />}
      <div className="intro">
        <b>{t("自托管终端", "PRIVATE WORKSPACE")}</b>
        <h2>
          {t("从手机接续", "Pick up work")}
          <br />
          {t("你的终端任务", "on your phone")}
        </h2>
        <p>
          {t(
            "查看主机上的 Codex 与 Claude 任务，随时接着上次的进度工作。",
            "Connect to your host to follow tasks and reply.",
          )}
        </p>
      </div>
      <div className="card host">
        <Icon name="terminal" />
        <div className="min-w-0 flex-1">
          <code className="block truncate">{location.hostname}</code>
          <small>
            {t("已绑定设备", "Devices")} · {auth.deviceCount ?? 0}
          </small>
        </div>
        {location.protocol === "https:" && (
          <b className="badge">
            <Icon name="shield" size={14} /> HTTPS
          </b>
        )}
      </div>
      {register && notice}
      <form
        className="card"
        onSubmit={async (e) => {
          e.preventDefault();
          if (!supported() || request.current) return;
          const c = new AbortController();
          request.current = c;
          setBusy(true);
          setError("");
          try {
            await authenticate(register, code.trim(), name.trim(), c.signal);
            history.replaceState(null, "", "/#/list");
            location.reload();
          } catch (err) {
            setError(
              c.signal.aborted ||
                (err instanceof DOMException && err.name === "NotAllowedError")
                ? "cancel"
                : err instanceof Error && err.message === "invalid"
                  ? "invalid"
                  : "failure",
            );
            setCode("");
          } finally {
            request.current = null;
            setBusy(false);
          }
        }}
      >
        <div className="modes">
          {[false, true].map((mode, i) => (
            <button
              type="button"
              key={i}
              disabled={busy || (!mode && !auth.hasBoundDevices)}
              aria-pressed={mode === register}
              onClick={() => {
                setMode(mode);
                setCode("");
                setError("");
              }}
            >
              {mode ? t("配对设备", "Pair device") : t("通行密钥", "Passkey")}
            </button>
          ))}
        </div>
        <h2>
          {register
            ? t("连接新设备", "Connect a device")
            : t("登录这台主机", "Sign in to host")}
        </h2>
        <p>
          {register
            ? t(
                "在主机运行 jmux pair，输入一次性配对码。",
                "Run jmux pair on your host and enter the temporary code.",
              )
            : t(
                "使用本机保存的通行密钥验证身份。",
                "Verify with your saved passkey.",
              )}
        </p>
        {register && (
          <>
            <label>
              {t("配对码", "Pairing code")}
              <input
                id="pair-code"
                type="password"
                required
                autoComplete="off"
                value={code}
                onChange={(e) => setCode(e.target.value)}
                disabled={busy}
              />
            </label>
            <small>{t("有效期 5 分钟", "Valid for 5 minutes")}</small>
            <label>
              {t("设备名", "Device name")}
              <input
                required
                maxLength={60}
                value={name}
                onChange={(e) => setName(e.target.value)}
                disabled={busy}
              />
            </label>
          </>
        )}
        <button
          id="pair-go"
          className="primary w-full"
          disabled={!supported() || busy}
        >
          <Icon name="shield" size={16} />
          {register
            ? t("验证并绑定", "Verify and pair")
            : t("使用通行密钥登录", "Sign in with passkey")}
        </button>
        {busy && (
          <button type="button" onClick={() => request.current?.abort()}>
            {t("取消", "Cancel")}
          </button>
        )}
        {!register && (
          <div className="alternate">
            <small>{t("首次使用这台设备？", "New device?")}</small>
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                setMode(true);
                setError("");
              }}
            >
              {t("改用配对码", "Pair instead")} <Icon name="next" size={14} />
            </button>
          </div>
        )}
      </form>
      {!register && notice}
      <small className="block text-center">
        {t("请核对主机名后再继续", "Check the host name before continuing")}
      </small>
    </main>
  );
}
