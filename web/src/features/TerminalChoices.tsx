import { useEffect, useState } from "react";
import type { Translate } from "../app/shell";
import { Icon, Panel } from "../design/kit";
import { terminalPath, terminalSource } from "./terminalSources";

function useTerminals(dedicated: boolean, enabled: boolean) {
  const [result, set] = useState<Awaited<ReturnType<typeof terminalSource>> | null>();
  const [attempt, retry] = useState(0);
  useEffect(() => {
    if (!enabled) return;
    const controller = new AbortController();
    set(undefined);
    terminalSource(dedicated, controller.signal).then(set).catch(() => {
      if (!controller.signal.aborted) set(null);
    });
    return () => controller.abort();
  }, [dedicated, enabled, attempt]);
  return { result, retry: () => retry(n => n + 1) };
}

export function TerminalChoices({ canCreate, mirrorRead, owned, t, go, close }: {
  canCreate: boolean;
  mirrorRead: boolean;
  owned: boolean;
  t: Translate;
  go: (path: string, replace?: boolean, terminalCwd?: string) => void;
  close: () => void;
}) {
  const mirrors = useTerminals(false, mirrorRead);
  const dedicated = useTerminals(true, owned);
  const loading = (mirrorRead && mirrors.result === undefined) || (owned && dedicated.result === undefined);
  const rows = [
    ...(owned ? dedicated.result?.sessions ?? [] : []),
    ...(mirrorRead ? mirrors.result?.sessions ?? [] : []),
  ].filter(row => !row.archived);
  const title = t("选择终端", "Choose terminal");
  return <Panel label={title} close={close} sheet>
    <div className="terminal-choices">
      <h2>{title}</h2>
      <p className="sub">{t("专用终端可连接并输入，镜像仅供查看。", "Dedicated terminals allow input. Mirrors are read-only.")}</p>
      {owned && <button disabled={!canCreate} className="primary" onClick={() => go("new/codex-terminal")}>
        <Icon name="plus" size={16} />{t("新建独立 Codex 终端", "New standalone Codex terminal")}
      </button>}
      {mirrors.result === null && <button onClick={mirrors.retry}>{t("镜像加载失败 · 重试", "Mirror discovery failed · Retry")}</button>}
      {owned && dedicated.result === null && <button onClick={dedicated.retry}>{t("专用终端加载失败 · 重试", "Dedicated terminals unavailable · Retry")}</button>}
      {mirrors.result?.unavailable && <small>{t("主机未提供 tmux", "tmux unavailable")}</small>}
      {loading && <small role="status">{t("正在查找终端…", "Looking for terminals…")}</small>}
      {!loading && !rows.length && (!mirrorRead || mirrors.result) && (!owned || dedicated.result) && <p>
        {owned ? t("没有正在运行的终端。", "No running terminals.") : t("没有可用的镜像，且未启用终端控制。", "No mirrors. Terminal control is disabled.")}
      </p>}
      {rows.map(row => {
        const path = terminalPath(row, true);
        return <button className="file" key={path} onClick={() => go(path)}>
          <strong>{row.title || row.alias || row.id}</strong>
          <small>{row.provider} · {row.kind === "dedicated" ? t("专用终端", "Dedicated") : t("只读镜像", "Read-only mirror")}</small>
          {row.projectPath && <code>{row.projectPath}</code>}
        </button>;
      })}
      <button onClick={close}>{t("关闭", "Close")}</button>
    </div>
  </Panel>;
}
