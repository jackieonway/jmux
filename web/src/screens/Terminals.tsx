import { headers } from "../transport/task";
import type { Server } from "../transport/read";
import { useRef, useState, useEffect } from "react";
import { Icon, Badge } from "../design/kit";
import { useFilter, label, status } from "../features/filter";
import { terminalPath, terminalSource, type TerminalRow } from "../features/terminalSources";
import type { Translate } from "../app/shell";
export function Terminals({
  t,
  go,
  owned,
  server,
  active,
}: {
  t: Translate;
  go: (path: string) => void;
  server: Server;
  owned: boolean;
  active: boolean;
}) {
  const [shared, save] = useState<TerminalRow[]>([]),
    [dedicated, keep] = useState<TerminalRow[]>([]),
    [error, fail] = useState(false),
    [busy, loading] = useState(true),
    [unavailable, missing] = useState(false),
    [refresh, update] = useState(0);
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
        terminalSource(false, signal),
        owned
          ? terminalSource(true, signal)
          : Promise.resolve({ sessions: [] }),
      ]);
      if (signal.aborted) return;
      const ok = a.status === "fulfilled";
      const good = b.status === "fulfilled";
      if (ok) {
        save(a.value.sessions);
        missing(a.value.unavailable);
      }
      if (good) keep(b.value.sessions);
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
  }, [refresh, active, owned]);
  const [archiveMode, setArchiveMode] = useState(false);
  const [saving, setSaving] = useState(false);
  const [archiveError, setArchiveError] = useState(false);
  const all = [...shared,...dedicated];
  const { controls, visible } = useFilter(all.filter(row => !!row.archived === archiveMode),t);
  async function archive(row:TerminalRow) {
    if (saving) return;
    setSaving(true); setArchiveError(false);
    const archived = !row.archived;
    try {
      const response=await fetch("/api/jmux/claude/archive",{method:"PUT",headers:headers(server),signal:AbortSignal.timeout(10000),
        body:JSON.stringify({kind:row.kind,id:row.id,generation:row.generation,archived})});
      if (!response.ok || (await response.json()).archived !== archived) throw Error();
      const change=row.kind === "session" ? save : keep;
      change(old => old.map(v => v.id === row.id ? {...v,archived} : v));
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
          <Icon name="terminal" />
        </span>
        <div className="min-w-0 flex-1">
          <h1 className="truncate">JMux / {t("终端", "Terminals")}</h1>
          <div className="scope-label">
            ●{" "}
            {error
              ? t("发现异常", "Discovery failed")
              : busy
                ? t("同步中", "Syncing")
                : t("已连接", "Connected")}
          </div>
        </div>
        <button className="primary" onClick={() => go("new")}>
          <Icon name="plus" size={16} />
          {t("新建", "New")}
        </button>
      </header>
      <div
        className="terminal-list"
        onTouchStart={(e) => {
          const p = e.touches[0];
          gesture.current = {
            x: p.clientX,
            y: p.clientY,
            key: (e.target as HTMLElement).closest<HTMLElement>("[data-key]")
              ?.dataset.key,
            top: e.currentTarget.parentElement!.scrollTop === 0,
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
          if (g.key && -x > 42 && -x > Math.abs(y) * 1.5) expand(g.key);
          else {
            expand("");
            if (g.top && y > 74 && y > Math.abs(x) * 1.5) reload();
          }
        }}
        onClickCapture={(e) => {
          const target = e.target as HTMLElement;
          if (
            (performance.now() < suppress.current && e.detail !== 0) ||
            (open && !target.closest("[data-action]"))
          ) {
            e.preventDefault();
            e.stopPropagation();
            if (performance.now() >= suppress.current) expand("");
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
        {controls}
        {archiveError && <p role="alert">{t("归档状态更新失败，请刷新重试。", "Archive failed. Refresh and retry.")}</p>}
        {(archiveMode || all.some(row=>row.archived)) && <button className="archive-switch" onClick={()=>{setArchiveMode(!archiveMode);expand("");}}>{archiveMode ? t("返回未归档", "Back to active") : t("已归档", "Archived") + ` (${all.filter(row=>row.archived).length})`}</button>}
        <div className="scope">
          <span>
            {t("已加载范围 · 左滑查看操作", "Loaded only · Swipe for actions")}
          </span>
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
            {t("没有匹配的终端", "No matching terminals")}
          </p>
        )}
        {visible.map((row) => {
          const key = row.kind + "/" + encodeURIComponent(row.id),
            mirror = row.kind === "session",
            canArchive = row.provider === "claude" && !!server.capabilities.preferences,
            state = status(row.status);
          return (
            <article
              className="swipe"
              key={key}
              data-key={key}
              data-open={open === key}
              data-archive={canArchive}
            >
              {open === key && (
                <button
                  data-action
                  className="action"
                  onClick={() =>
                    go(mirror ? "terminal/" + encodeURIComponent(row.id) : key)
                  }
                >
                  {mirror ? t("查看镜像", "Mirror") : t("详情", "Details")}
                </button>
              )}
              {open === key && canArchive && <button data-action className="action archive" disabled={saving} onClick={() => void archive(row)}>{archiveMode ? t("取消归档","Unarchive") : t("归档","Archive")}</button>}
              <div className="card" data-tone={state}>
                <button className="enter" onClick={() => go(terminalPath(row))}>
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
                    <Badge state={state}>{label(t)[state]}</Badge>
                  </span>
                  <span className="row-foot">
                    <span>
                      {row.provider} ·{" "}
                      {mirror
                        ? t("只读镜像", "Read-only")
                        : t("专用终端", "Dedicated")}
                    </span>
                    <Icon name="next" size={16} />
                  </span>
                </button>
                <button
                  data-action
                  aria-label={t("更多操作", "Actions")}
                  aria-expanded={open === key}
                  className="more"
                  onClick={() => expand(open === key ? "" : key)}
                >
                  •••
                </button>
              </div>
            </article>
          );
        })}
      </div>
    </>
  );
}
