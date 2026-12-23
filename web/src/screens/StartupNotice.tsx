import { useEffect, useState } from "react";
import type { Translate } from "../app/shell";
import { Icon } from "../design/kit";
import { reloadToLatest } from "../transport/version";

function TerminalIllustration({ offline }: { offline: boolean }) {
  return (
    <div className="startup-art" aria-hidden="true">
      <svg viewBox="0 0 280 170" fill="none" strokeLinecap="round" strokeLinejoin="round">
        <g stroke="currentColor" strokeWidth="2.5">
          <path d="M49 66h12m-6-6v12m160-40v14m-7-7h14M70 133h8m-4-4v8" />
          <circle cx="227" cy="91" r="3" />
        </g>
        <rect x="87" y="42" width="122" height="89" rx="16" fill="currentColor" opacity=".18" transform="rotate(9 148 86)" />
        <g transform="rotate(-6 137 84)">
          <rect x="73" y="35" width="128" height="96" rx="16" fill="#11233e" stroke="#48617b" strokeWidth="2" />
          <path d="M74 58h126" stroke="#415878" />
          <circle cx="89" cy="47" r="3" fill="#66e8ce" />
          <path d="M100 47h0m11 0h0" stroke="#7491ab" strokeWidth="6" />
          <path d="m104 77 15 14-15 14" stroke="#f5f7ff" strokeWidth="7" />
          <path d="M132 74h23v26a14 14 0 0 1-23 10" stroke="#65e6cb" strokeWidth="7" />
        </g>
        <circle cx="193" cy="120" r="29" fill="#63ebcb" stroke="#11233e" strokeWidth="4" />
        <path d={offline ? "M183 116a14 14 0 0 1 20 0m-15 6a7 7 0 0 1 10 0m-5 7h0m-11-21 22 23" : "M193 132v-24m-11 11 11-11 11 11"} stroke="#11233e" strokeWidth="4.5" />
      </svg>
    </div>
  );
}

export function ReloadButton({ t, warnDraft }: { t: Translate; warnDraft?: boolean }) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  async function reload() {
    if (busy || (warnDraft && !confirm(t("重新加载会清除未发送的草稿和附件，继续吗？", "Reloading will discard unsent drafts and attachments. Continue?")))) return;
    setBusy(true);
    setFailed(false);
    try {
      if (!navigator.onLine) throw Error();
      await reloadToLatest();
    } catch {
      setFailed(true);
      setBusy(false);
    }
  }
  return <>
    <button type="button" className="primary reload-button" onClick={reload} disabled={busy} aria-busy={busy}>
      <Icon name="refresh" size={19} />
      {busy ? t("正在重新加载…", "Reloading…") : t("重新加载", "Reload page")}
    </button>
    {failed && <small role="alert">{t("加载失败，请检查网络后重试。", "Check your connection and try again.")}</small>}
  </>;
}

export function StartupNotice({ retry }: { retry?: () => void }) {
  const zh = (() => {
    try { return (localStorage.getItem("jmux.ui.locale") ?? navigator.language).startsWith("zh"); }
    catch { return true; }
  })();
  const t: Translate = (cn, en) => zh ? cn : en;
  useEffect(() => { document.documentElement.lang = zh ? "zh-CN" : "en"; }, [zh]);
  return (
    <main className="startup-notice">
      <section aria-labelledby="notice-title">
        <TerminalIllustration offline={!!retry} />
        <h1 id="notice-title" aria-live="assertive">
          {retry ? t("暂时无法连接 JMux", "Can’t reach JMux") : t("JMux 版本已更新", "JMux update available")}
        </h1>
        <p>{retry
          ? t("请检查网络和服务器状态，然后重试。", "Check your network and server, then try again.")
          : t("重新加载即可使用新版本，正在运行的任务不会中断。", "Reload to use the new version. Your running tasks will continue.")}</p>
        {retry ? <button type="button" className="primary" onClick={retry}>
          <Icon name="refresh" size={19} />{t("重新连接", "Reconnect")}
        </button> : <ReloadButton t={t} />}
      </section>
    </main>
  );
}
