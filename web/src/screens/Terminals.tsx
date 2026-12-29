import { terminalLimitMessage } from "../features/terminalSources";
import { headers } from "../transport/task";
import { canStartTask, hasTerminal, type Server } from "../transport/read";
import { useRef, useState, useEffect } from "react";
import { ArchiveScope, SessionActions } from "../design/sessionControls";
import { Icon, Badge } from "../design/kit";
import { useFilter, label, status } from "../features/filter";
import { terminalPath, terminalSource, type TerminalRow } from "../features/terminalSources";
import type { Translate } from "../app/shell";
const rowKey = (row: TerminalRow) => `${row.kind}/${encodeURIComponent(row.id)}:${JSON.stringify(row.generation ?? null)}`;
export function Terminals({
  t,
  go,
  owned,
  server,
  active,
  codexOnly = false,
}: {
  t: Translate;
  go: (path: string) => void;
  server: Server;
  owned: boolean;
  active: boolean;
  codexOnly?: boolean;
}) {
  const mirrors = !!server.capabilities.mirrorRead;
  const chat = !!server.capabilities.claudeChat;
  const history = !!server.capabilities.claudeHistory;
  const [shared, save] = useState<TerminalRow[]>([]),
    [dedicated, keep] = useState<TerminalRow[]>([]),
    [error, fail] = useState(false),
    [busy, loading] = useState(true),
    [unavailable, missing] = useState(false),
    [refresh, update] = useState(0);
  const [capacity,setCapacity] = useState<{active:number;limit:number}>();
  const [open, expand] = useState("");
  const gesture = useRef<{
    x: number;
    y: number;
    key?: string;
    top: boolean;
  } | null>(null);
  const suppress = useRef(0);
  useEffect(() => {
    if (!active) return;
    const c = new AbortController();
    const { signal } = c;
    let running = false;
    async function load() {
      if (running || document.hidden) return;
      running = true;
      loading(true);
      const [a, b] = await Promise.allSettled([
        mirrors ? terminalSource(false, signal) : Promise.resolve({sessions:[], unavailable:false}),
        owned
          ? terminalSource(true, signal)
          : Promise.resolve({ sessions: [], capacity: undefined }),
      ]);
      if (signal.aborted) return;
      const ok = a.status === "fulfilled";
      const good = b.status === "fulfilled";
      if (ok) {
        save(a.value.sessions);
        missing(a.value.unavailable);
      }
      if (good) { keep(b.value.sessions); setCapacity(b.value.capacity); }
      fail(!ok || !good);
      loading(false);
      running = false;
    }
    void load();
    const timer = setInterval(load, 12000);
    document.addEventListener("visibilitychange", load, { signal });
    return () => {
      c.abort();
      clearInterval(timer);
    };
  }, [refresh, active, owned,mirrors]);
  const [archiveMode, setArchiveMode] = useState(false);
  const [saving, setSaving] = useState(false);
  const [archiveError, setArchiveError] = useState(false);
  const all = codexOnly ? dedicated.filter(row => row.provider === "codex") : [...shared,...dedicated];
  const [provider, chooseProvider] = useState("all");
  const [kind, chooseKind] = useState("all");
  const { controls, visible } = useFilter(all.filter(row => !!row.archived === archiveMode && (provider === "all" || row.provider === provider) && (kind === "all" || row.kind === kind)), t, false, archiveMode);
  const selected = visible.find(row => rowKey(row) === open);
  const canArchive = (row: TerminalRow) => (row.kind === "session" ? mirrors : history) && row.provider === "claude" && !!server.capabilities.preferences;
  async function archive(row:TerminalRow, deleting = false) {
    if (saving || !canArchive(row)) return;
    expand(""); setSaving(true); setArchiveError(false);
    const archived = !row.archived;
    try {
      const response=await fetch("/api/jmux/claude/archive",{method:"PUT",headers:headers(server),signal:AbortSignal.timeout(10000),
        body:JSON.stringify({kind:row.kind,id:row.id,generation:row.generation,archived,delete:deleting})});
      if (!response.ok || (await response.json()).archived !== archived) throw Error();
      const change=row.kind === "session" ? save : keep;
      change(old => old.flatMap(v => rowKey(v) !== rowKey(row) ? [v] : deleting || v.archiveOnly ? [] : [{...v,archived}]));
      expand(""); update(n=>n+1);
    } catch { setArchiveError(true); } finally { setSaving(false); }
  }
  const reload = () => {
    if (!busy) update((n) => n + 1);
  };
  return (
    <>
      <header className="top">
        <span className="logo">
          <Icon name={codexOnly ? "code" : "terminal"} />
        </span>
        <div className="min-w-0 flex-1">
          <h1 className="truncate">{codexOnly ? "Codex" : t("终端", "Terminals")}</h1>
          <div className="scope-label">
            ●{" "}
            {error
              ? t("发现异常", "Discovery failed")
              : busy
                ? t("同步中", "Syncing")
                : t("已连接", "Connected")}
          </div>
        </div>
        <button className="primary" disabled={!owned || (!hasTerminal(server,"codex") && (codexOnly || (!canStartTask(server) && !hasTerminal(server,"claude") && !server.capabilities.remoteCodex)))} onClick={() => go(codexOnly ? "new/codex-terminal" : "new")}>
          <Icon name="plus" size={16} />
          {t("新建", "New")}
        </button>
      </header>
      {capacity && capacity.active>=capacity.limit && <p role="alert" className="px-4">{terminalLimitMessage(t,capacity)}</p>}
      <div
        className="terminal-list"
        onTouchStart={(e) => {
          const p = e.touches[0];
          gesture.current = {
            x: p.clientX,
            y: p.clientY,
            key: (e.target as HTMLElement).closest<HTMLElement>("[data-key]")
              ?.dataset.key,
            top: window.scrollY <= 0 && e.currentTarget.parentElement!.scrollTop === 0,
          };
        }}
        onTouchCancel={() => {
          gesture.current = null;
          expand("");
        }}
        onTouchEnd={(e) => {
          const g = gesture.current;
          gesture.current = null;
          if (!g) return;
          const x = e.changedTouches[0].clientX - g.x,
            y = e.changedTouches[0].clientY - g.y;
          if (Math.max(Math.abs(x), Math.abs(y)) < 10) return;
          suppress.current = performance.now() + 350;
          if (g.key && -x > 42 && -x > Math.abs(y) * 1.5) { suppress.current = 0; expand(g.key); }
          else {
            expand("");
            if (g.top && y > 74 && y > Math.abs(x) * 1.5) reload();
          }
        }}
        onClickCapture={(e) => {
          if (
            (performance.now() < suppress.current && e.detail !== 0)
          ) {
            e.preventDefault();
            e.stopPropagation();
          }
        }}
      >
        {error && (
          <button role="alert" onClick={reload}>
            {t("发现失败，保留上次结果 · 重试", "Discovery failed · Retry")}
          </button>
        )}
        {unavailable && (
          <p className="sub px-5">{t("主机未提供 tmux", "tmux unavailable")}</p>
        )}
        {(history || mirrors) && <ArchiveScope t={t} archived={archiveMode} disabled={saving} select={mode => { setArchiveMode(mode); expand(""); setArchiveError(false); }} />}
        {controls}
        {codexOnly ? (
          <p className="sub px-5">{server.providers?.codex?.available
            ? t("仅显示本机 Codex 专用终端","Local Codex terminals")
            : t("主机未找到 Codex CLI，请检查安装目录。","Codex CLI not found on this host.")}</p>
        ) : <div className="provider-filters" role="group" aria-label={t("提供方", "Provider")}>
          {[["all",t("所有提供方", "All providers")],["claude","Claude"],["codex","Codex"]].map(([id, name]) =>
            <button type="button" key={id} aria-pressed={provider === id} onClick={() => chooseProvider(id)}>{name}</button>)}
          {mirrors && <select aria-label={t("终端类型", "Terminal type")} value={kind} onChange={event => chooseKind(event.target.value)}>
            <option value="all">{t("所有类型", "All types")}</option>
            <option value="dedicated">{t("专用终端", "Dedicated")}</option>
            <option value="session">{t("只读镜像", "Read-only mirror")}</option>
          </select>}
        </div>}
        {saving && <p role="status" className="session-progress">{t("正在更新归档…", "Updating archive…")}</p>}
        {archiveError && <p role="alert">{t("归档状态更新失败，请刷新重试。", "Archive failed. Refresh and retry.")}</p>}
        <div className="scope terminal-scope">
          <span>{archiveMode ? t("归档记录", "Archive records") : t("已加载终端", "Loaded terminals")}</span>
          <button
            aria-label={t("刷新", "Refresh")}
            disabled={busy}
            onClick={reload}
          >
            <Icon name="refresh" size={17} />
            {error
              ? t("重试", "Retry")
              : busy
                ? t("同步中", "Syncing")
                : t("刷新", "Refresh")}
          </button>
        </div>
        {!visible.length && !busy && !error && (
          <p className="sub text-center">
            {archiveMode ? t("没有匹配的已归档终端", "No matching archived terminals") : t("没有匹配的终端", "No matching terminals")}
          </p>
        )}
        {visible.map((row) => {
          const key = rowKey(row), mirror = row.kind === "session", state = status(row.status);
          return (
            <article className={`terminal-session ${archiveMode ? "swipe-compact" : ""}`} key={key} data-key={key}>
              <div className="card" data-tone={state}>
                <button className="enter" onClick={() => archiveMode ? expand(key) : go(terminalPath(row, !chat && !(history && row.provider === "claude" && row.claudeSessionId === row.id)))}>
                  <span className="row-title">
                    <span className="logo" data-provider={row.provider}>
                      <Icon
                        name={row.provider === "codex" ? "code" : "terminal"}
                      />
                    </span>
                    <span className="min-w-0 flex-1">
                      <strong className="block truncate">
                        {row.title || row.alias || row.id}
                      </strong>
                      <code className="block truncate">
                        {row.projectPath || row.provider} {row.branch}
                      </code>
                    </span>
                    {archiveMode && <span className="archive-kind" title={mirror ? t("只读镜像", "Read-only") : t("专用终端", "Dedicated")}>{mirror ? t("镜像", "Mirror") : t("专用", "Dedicated")}</span>}
                  </span>
                  {!archiveMode && <span className="row-foot">
                    <span>
                      {row.provider} ·{" "}
                      {mirror
                        ? t("只读镜像", "Read-only")
                        : t("专用终端", "Dedicated")}
                    </span>
                    <Badge state={state}>{label(t)[state]}</Badge>
                  </span>}
                </button>
                <button type="button" className="session-more" aria-haspopup="dialog"
                  aria-label={t("更多操作", "Actions")} disabled={saving} onClick={() => expand(key)}>
                  <Icon name="more" size={18} />
                </button>
              </div>
            </article>
          );
        })}
      </div>
      {active && selected && <SessionActions key={rowKey(selected)} t={t} title={selected.title || selected.alias || selected.id}
        subtitle={[selected.provider, selected.archiveOnly ? t("已离线", "Offline") : selected.kind === "session" ? t("只读镜像", "Read-only mirror") : t("专用终端", "Dedicated terminal"), selected.projectPath].filter(Boolean).join(" · ")}
        close={() => expand("")} actions={archiveMode ? canArchive(selected) ? [
          { icon:"restore", label:t("恢复", "Restore"), run:() => void archive(selected) },
          { icon:"trash", label:t("删除归档记录", "Delete archive record"), confirm:t("只移除 JMux 中的归档记录，不会终止终端或删除原始聊天文件。", "Only the JMux archive entry will be removed; the terminal and transcript will be kept."), run:() => void archive(selected, true) },
        ] : [] : [
          { icon:"terminal", label:selected.kind === "session" ? t("查看镜像", "Mirror") : t("打开终端", "Open terminal"), run:() => { expand(""); go(terminalPath(selected, true)); } },
          ...(canArchive(selected) ? [{ icon:"archive" as const, label:t("归档", "Archive"), run:() => void archive(selected) }] : []),
        ]} />}
    </>
  );
}
