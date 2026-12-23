import { useEffect, useRef, useState } from "react";
import { Icon, Badge } from "../design/kit";
import { useFilter, label, status } from "../features/filter";
import { mergeTasks, useSource } from "../features/tasks";
import type { Translate } from "../app/shell";
import { headers, type View } from "../transport/task";
import type { Server } from "../transport/read";
export function Projects({
  go,
  t,
  catalog,
  isActive,
  server,
}: {
  go: (path: string) => void;
  t: Translate;
  catalog: boolean;
  isActive: boolean;
  server: Server;
}) {
  const active = useSource("/api/jmux/codex-tasks"),
    saved = useSource("/api/jmux/codex-tasks/catalog");
  const [collapsed, setCollapsed] = useState<Set<string>>(() => new Set());
  const [revealed, reveal] = useState("");
  const [archiving, setArchiving] = useState("");
  const [archiveError, setArchiveError] = useState("");
  const [archived, setArchived] = useState<Set<string>>(() => new Set());
  const touch = useRef<{x:number; y:number; id:string} | null>(null);
  const suppressClick = useRef(false);
  async function archive(id: string) {
    if (archiving || !server.capabilities.taskWrite) return;
    setArchiving(id); setArchiveError("");
    let attachment = "";
    try {
      const base = `/api/jmux/codex-tasks/${encodeURIComponent(id)}`;
      const response = await fetch(base, {cache:"no-store"});
      if (!response.ok) throw Error();
      const view: View = await response.json();
      if (view.id !== id || !view.attachment) throw Error();
      attachment = view.attachment;
      const result = await fetch(base + "/commands", {method:"POST", headers:headers(server), body:JSON.stringify({command:"archive", attachment:view.attachment, expectedTurnId:view.activeTurnId, lastStoredTurnId:view.lastStoredTurnId, operationId:crypto.randomUUID()})});
      if (!result.ok) throw Error();
      setArchived(previous => new Set(previous).add(id));
      reveal(""); await Promise.all([active.load(), saved.load()]);
    } catch { setArchiveError(t("归档未确认，请检查会话是否正在运行后重试。", "Archive was not confirmed; check whether the thread is running.")); }
    finally { if (attachment) void fetch(`/api/jmux/codex-tasks/${encodeURIComponent(id)}/release`, {method:"POST",headers:headers(server),body:JSON.stringify({attachment})}).catch(() => {}); setArchiving(""); }
  }
  const { controls, visible } = useFilter(
    mergeTasks(active.rows, saved.rows).filter(row => !archived.has(row.id)),
    t,
    true,
  );
  const wasHidden = useRef(false);
  useEffect(() => {
    if (!isActive) wasHidden.current = true;
    else if (wasHidden.current) {
      wasHidden.current = false;
      void active.load(); void saved.load();
    }
  }, [isActive]);
  const groups = new Map<string, typeof visible>();
  for (const row of visible) {
    if (!groups.has(row.projectId)) groups.set(row.projectId, []);
    groups.get(row.projectId)!.push(row);
  }
  const firstSaved = visible.find((item) => item.stored);
  const first = useRef<HTMLButtonElement | null>(null);
  const located = useRef(false);
  useEffect(() => {
    if (!catalog) located.current = false;
    else if (!located.current && first.current) {
      first.current.scrollIntoView({ block: "nearest" });
      located.current = true;
    }
  }, [catalog, saved.rows, active.rows]);
  const busy = active.busy || saved.busy;
  return (
    <>
      <header className="top">
        <span className="logo">
          <Icon name="terminal" />
        </span>
        <div className="min-w-0 flex-1">
          <h1>
            Codex{" "}
            <span className="badge">
              {busy
                ? t("同步中", "Syncing")
                : active.failed || saved.failed
                  ? t("部分不可用", "Partial")
                  : t("已连接", "Connected")}
            </span>
          </h1>
          <div className="scope-label">
            {t("按项目 · 仅已加载", "By project · Loaded only")}
          </div>
        </div>
        <button
          onClick={() => {
            void active.load();
            void saved.load();
          }}
          aria-label={t("刷新", "Refresh")}
        >
          <Icon name="refresh" />
        </button>
      </header>
      {controls}
      {archiveError && <p role="alert">{archiveError}</p>}
      {!busy && !visible.length && !active.failed && !saved.failed && (
        <p className="sub text-center">{t("没有匹配的任务", "No matches")}</p>
      )}
      {[...groups].map(([key, rows]) => (
        <section className="project" key={key}>
          <h3><button type="button" className="project-toggle" title={key} aria-expanded={!collapsed.has(key)} onClick={() => setCollapsed(previous => { const next = new Set(previous); if (next.has(key)) next.delete(key); else next.add(key); return next; })}>
            <span className="truncate">{key || t("未分组", "Ungrouped")}</span>
            <span>{rows.length} {collapsed.has(key) ? "▸" : "▾"}</span>
          </button></h3>
          {!collapsed.has(key) && rows.map((row) => {
            const state = status(row.status);
            return (
              <div className="task-swipe" key={row.id} onTouchStart={e => { const p = e.touches[0]; touch.current = {x:p.clientX,y:p.clientY,id:row.id}; }} onTouchEnd={e => { const start = touch.current; touch.current = null; if (!start || start.id !== row.id) return; const p = e.changedTouches[0]; const dx = p.clientX - start.x, dy = p.clientY - start.y; if (Math.abs(dx) > 55 && Math.abs(dx) > Math.abs(dy) * 1.4) { reveal(dx < 0 ? row.id : ""); suppressClick.current = true; setTimeout(() => { suppressClick.current = false; }, 350); } }}>
              {revealed === row.id && server.capabilities.taskWrite && <button className="archive-action" type="button" disabled={!!archiving} onClick={() => void archive(row.id)}>{archiving === row.id ? t("归档中", "Archiving") : t("归档", "Archive")}</button>}
              <button
                className="task-card"
                data-id={row.id}
                ref={row === firstSaved ? first : null}
                onClick={() => { if (!suppressClick.current) go("codex-task/" + encodeURIComponent(row.id)); }}
              >
                <span className="row-title">
                  <span className="logo">
                    <Icon name="code" size={18} />
                  </span>
                  <span className="min-w-0 flex-1">
                    <strong className="truncate block">
                      {row.agentNickname || row.title || row.id}
                    </strong>
                    <code className="truncate block">
                      {row.projectPath || "—"}
                    </code>
                  </span>
                  {row.parentThreadId && <small>{t("子智能体", "Sub-agent")}</small>}
                  <Badge state={state}>{label(t)[state]}</Badge>
                </span>
                <span className="row-foot">
                  <span>
                    {row.stored
                      ? t("已保存", "Saved")
                      : t("活动线程", "Loaded thread")}
                  </span>
                  <code>{row.id.slice(-8)}</code>
                  <Icon name="next" size={16} />
                </span>
              </button>
              </div>
            );
          })}
        </section>
      ))}
      {[active, saved].map(
        (source, i) =>
          source.failed && (
            <button className="notice" key={i} onClick={source.retry}>
              {i
                ? t("目录加载失败", "Catalog unavailable")
                : t("活动列表失败", "Active list unavailable")}{" "}
              · {t("重试", "Retry")}
            </button>
          ),
      )}
      {[active, saved].map(
        (source, i) =>
          source.next &&
          !source.failed && (
            <button
              className="w-full"
              disabled={source.busy}
              key={i}
              onClick={() => source.load(source.next)}
            >
              {i
                ? t("更多目录项", "More saved")
                : t("更多活动项", "More active")}
            </button>
          ),
      )}
    </>
  );
}
