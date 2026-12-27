import { useEffect, useRef, useState } from "react";
import { ProjectName, RemoteDetail, useRemoteProjects, type RemoteSelection, type Workspace } from "./RemoteProjects";
import { ArchiveScope, SessionActions } from "../design/sessionControls";
import { Icon, Badge, Panel } from "../design/kit";
import { useFilter, label, status } from "../features/filter";
import { mergeTasks, useSource } from "../features/tasks";
import type { Translate } from "../app/shell";
import { headers, type View } from "../transport/task";
import { canStartTask, type Server } from "../transport/read";
function goalLabel(value: string | undefined, t: Translate) {
  switch (value) {
    case "active": return t("目标进行中", "Goal in progress");
    case "paused": return t("目标已暂停", "Goal paused");
    case "blocked": return t("目标受阻", "Goal blocked");
    case "complete": return t("目标已完成", "Goal complete");
    case "usageLimited": return t("目标额度受限", "Goal usage limit");
    case "budgetLimited": return t("目标预算受限", "Goal budget limit");
  }
}

// Keep the leaf visible on narrow screens. Include parents only for namesakes.
function projectLabels(paths:string[]) {
  const suffixes = paths.map(path=>{
    const parts=path.split(/[\\/]/).filter(Boolean);
    return parts.map((_,i)=>parts.slice(-i-1).join(path.includes("\\") ? "\\" : "/"));
  });
  const counts = new Map<string, number>();
  for (const row of suffixes) {
    for (const name of row) counts.set(name,(counts.get(name) || 0)+1);
  }
  return suffixes.map((row,i)=>row.slice(0,-1).find(name=>counts.get(name)===1) ?? paths[i]);
}

type ProjectProps = {
  go: (path: string) => void;
  openTerminals: () => void;
  t: Translate;
  catalog: boolean;
  isActive: boolean;
  server: Server;
};

export function Projects(props: ProjectProps) {
  return <ProjectList key={props.server.bootId} {...props} />;
}

type ProjectTask = ReturnType<typeof mergeTasks>[number] & { remote?: Workspace };

function ProjectList({ go, openTerminals, t, catalog, isActive, server }: ProjectProps) {
  const [detail, openDetail] = useState<RemoteSelection>();
  const [archiveMode, setArchiveMode] = useState(false);
  const remoteEnabled = server.capabilities.remoteCodex === true && !archiveMode && isActive;
  const remote = useRemoteProjects(remoteEnabled, !detail);
  const compact = !catalog && (remote.loading || remote.projects.length > 0);
  const online = !!server.capabilities.codexControl;
  const canArchive = online && server.capabilities.taskWrite && server.capabilities.taskArchive;
  const active = useSource(online ? "/api/jmux/codex-tasks" : null, isActive && !archiveMode && !detail),
    saved = useSource(online ? "/api/jmux/codex-tasks/catalog" : null),
    library = useSource(online && archiveMode ? "/api/jmux/codex-tasks/catalog?archived=true" : null);
  const [localOpen, setLocalOpen] = useState(new Map<string, boolean>());
  const [revealed, reveal] = useState("");
  const [archiving, setArchiving] = useState("");
  const [archiveError, setArchiveError] = useState("");
  const [archived, setArchived] = useState<Set<string>>(() => new Set());
  const touch = useRef<{x:number; y:number; id:string} | null>(null);
  const suppressClick = useRef(false);
  async function archive(id: string) {
    if (archiving || !canArchive) return;
    reveal(""); setArchiving(id); setArchiveError("");
    let attachment = "";
    try {
      const base = `/api/jmux/codex-tasks/${encodeURIComponent(id)}`;
      const response = await fetch(base, {cache:"no-store"});
      if (!response.ok) throw Error();
      const view: View = await response.json();
      if (view.id !== id || !view.attachment) throw Error();
      attachment = view.attachment;
      if (view.externalRunning) throw Error();
      const result = await fetch(base + "/commands", {method:"POST", headers:headers(server), body:JSON.stringify({command:"archive", expectedRoot:view.cwd, attachment:view.attachment, expectedTurnId:view.activeTurnId, lastStoredTurnId:view.lastStoredTurnId, operationId:crypto.randomUUID()})});
      if (!result.ok) throw Error();
      setArchived(previous => new Set(previous).add(id));
      reveal(""); await Promise.all([active.load(), saved.load()]);
    } catch { setArchiveError(t("归档未确认，请检查会话是否正在运行后重试。", "Archive was not confirmed; check whether the thread is running.")); }
    finally { if (attachment) void fetch(`/api/jmux/codex-tasks/${encodeURIComponent(id)}/release`, {method:"POST",headers:headers(server),body:JSON.stringify({attachment})}).catch(() => {}); setArchiving(""); }
  }
  async function manage(id: string, action: "restore" | "delete") {
    if (archiving || !canArchive || !selected || selected.id !== id) return;
    reveal(""); setArchiving(id); setArchiveError("");
    try {
      const response = await fetch(`/api/jmux/codex-tasks/${encodeURIComponent(id)}/archived`, {
        method:"POST", headers:headers(server), body:JSON.stringify({action,
          ...(selected.archiveRevision ? {expectedRoot:selected.projectPath, archiveRevision:selected.archiveRevision,
            confirmed:action==="delete",operationId:crypto.randomUUID()} : {})}),
      });
      if (!response.ok) {
        if ((await response.json()).code === "CODEX_HOME_CONFLICT") {
          setArchiveError(t("工作区位于 Codex 配置目录内，请在本机管理此会话。", "The workspace is inside the Codex configuration directory. Manage this session locally."));
          return;
        }
        throw Error();
      }
      setArchived(previous => { const next = new Set(previous); if (action === "restore") next.delete(id); return next; });
      await Promise.all([library.load(), active.load(), saved.load()]);
    } catch {
      setArchiveError(action === "delete"
        ? t("删除结果未确认，请核对本机会话和归档列表。", "Deletion not confirmed. Check local sessions and the archive.")
        : t("操作失败，请刷新归档列表后重试。", "Could not update archive. Refresh and retry."));
      if (action === "delete") await Promise.all([library.load(), active.load(), saved.load()]);
    }
    finally { setArchiving(""); }
  }
  const activity = server.platform === "windows" && server.capabilities.contractVersion === 1
    ? active.failed || active.busy ? "unavailable" : "complete"
    : undefined;
  const rows = archiveMode ? mergeTasks([], library.rows)
    : mergeTasks(active.rows, saved.rows, activity).filter(row => !archived.has(row.id));
  const { controls, visible, includeProject } = useFilter<ProjectTask>(
    [...rows, ...remote.tasks], t, true, archiveMode,
  );
  useEffect(() => {
    if (!isActive) reveal("");
    if (!remoteEnabled) openDetail(undefined);
  }, [isActive, remoteEnabled]);
  const selected = visible.find(row => !row.remote && row.id === revealed);
  const localGroups = new Map<string, ProjectTask[]>();
  const remoteGroups = new Map<string, ProjectTask[]>();
  for (const row of visible) {
    const groups = row.remote ? remoteGroups : localGroups;
    const key = row.remote?.id ?? row.projectId;
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key)!.push(row);
  }
  const names = projectLabels([...localGroups].map(([key, group]) => group[0].projectPath || key));
  type Group = { key: string; name: string; rows: ProjectTask[]; workspace?: Workspace };
  const groups: Group[] = [...localGroups].map(([key, rows], index) => ({
    key, rows, name: names[index] || t("未分组", "Ungrouped"),
  }));
  for (const workspace of remote.projects) {
    const rows = remoteGroups.get(workspace.id) ?? [];
    if (rows.length || includeProject({ id: workspace.id, title: workspace.label, alias: workspace.host }))
      groups.push({ key: workspace.id, name: workspace.label, rows, workspace });
  }
  const firstSaved = archiveMode ? undefined : visible.find(item => !item.remote && item.stored);
  const first = useRef<HTMLButtonElement | null>(null);
  const located = useRef(false);
  useEffect(() => {
    if (!catalog || archiveMode) located.current = false;
    else if (!located.current && first.current) {
      first.current.scrollIntoView({ block: "nearest" });
      located.current = true;
    }
  }, [catalog, saved.rows, active.rows, archiveMode]);
  const busy = archiveMode ? library.busy : active.busy || saved.busy;
  const failed = !online || (archiveMode ? library.failed : active.failed || saved.failed);
  const unavailable = !online || (archiveMode ? library.failed : active.failed && saved.failed);
  const partial = busy || failed || remote.failed || remote.loading || remote.projects.some(p => {
    const page = remote.pages.get(p.id);
    return !page?.data || page.data.hasMore;
  });
  if (remoteEnabled && detail) {
    return <RemoteDetail key={JSON.stringify([server.bootId, detail.workspace.id, detail.thread.id])} selection={detail} server={server} t={t} back={() => {
      openDetail(undefined);
    }} />;
  }
  return (
    <>
      <header className="top">
        <button type="button" className="logo" aria-label={t("打开终端", "Open terminal")} onClick={openTerminals}>
          <Icon name="terminal" />
        </button>
        <div className="min-w-0 flex-1">
          <h1>
            Codex{" "}
            <span className="badge">
              {!online ? t("服务离线", "Offline") : busy
                ? t("同步中", "Syncing")
                : failed
                  ? t("部分不可用", "Partial")
                  : t("已连接", "Connected")}
            </span>
          </h1>
          <div className="scope-label">
            {partial
              ? t("按项目 · 部分统计", "By project · Partial counts")
              : archiveMode ? t("按项目 · 已归档", "By project · Archived") : t("按项目 · 未归档", "By project · Unarchived")}
          </div>
        </div>
        {((server.capabilities.terminalWrite && canStartTask(server)) || remote.projects.some(p=>p.writable && p.available)) &&
          <button type="button" aria-label={t("新建 Codex 任务", "New Codex task")} onClick={() => go("new")}>
            <Icon name="plus" />
          </button>}
        <button
          onClick={() => {
            if (remoteEnabled) remote.refresh();
            if (!online) { if (!remoteEnabled) window.location.reload(); return; }
            if (archiveMode) void library.load();
            else { void active.load(); void saved.load(); }
          }}
          aria-label={t("刷新", "Refresh")}
        >
          <Icon name="refresh" />
        </button>
      </header>
      {unavailable && <div className="notice" role="status">
        <p>{t("Codex 控制服务不可用，恢复后请刷新。", "Codex control is unavailable. Refresh when the service is back.")}</p>
        {server.capabilities.terminalWrite && <button type="button" onClick={openTerminals}>
          {t("查看独立终端", "View standalone terminals")}
        </button>}
      </div>}
      <ArchiveScope t={t} archived={archiveMode} disabled={!online || !!archiving}
        select={value => { setLocalOpen(new Map()); setArchiveMode(value); reveal(""); setArchiveError(""); }} />
      {controls}
      {archiving && <p role="status" className="session-progress">{t("正在更新归档…", "Updating archive…")}</p>}
      {archiveError && <p role="alert">{archiveError}</p>}
      {remote.failed && <button className="notice" onClick={remote.refresh}>
        {t("远程项目加载失败 · 重试", "Remote projects unavailable · Retry")}
      </button>}
      {!busy && !remote.loading && !groups.length && !failed && !remote.failed && (
        <p className="sub text-center">{t("没有匹配的任务", "No matches")}</p>
      )}
      {groups.map(({ key, name, rows, workspace }) => {
        const page = workspace ? remote.pages.get(key) : undefined;
        const expanded = workspace ? page?.open === true : localOpen.get(key) ?? !compact;
        const states = rows.map(row => status(row.status));
        const signal = states.includes("wait") ? "wait" : states.includes("run") ? "run" : undefined;
        const count = workspace && !page?.data
          ? page?.failed ? t("未知", "Unknown") : workspace.hostKey ? "…" : null
          : page?.data?.hasMore ? rows.length + "+" : rows.length;
        return (
        <section className={workspace ? "project remote-project" : "project"} key={(workspace ? "remote:" : "local:") + key}>
          <h3><button type="button" className="project-toggle"
            title={workspace ? workspace.label + " · " + workspace.host : rows[0].projectPath || key}
            aria-expanded={expanded} onClick={() => {
              reveal("");
              if (workspace) remote.toggle(workspace);
              else setLocalOpen(previous => new Map(previous).set(key, !expanded));
            }}>
            <ProjectName name={name} host={workspace?.host} t={t} />
            <span className="project-summary">
              {signal && <span className="project-activity" data-state={signal} role="img" aria-label={label(t)[signal]} />}
              {workspace && !workspace.available ? t("未连接", "Disconnected") : count}
              <Icon name="next" size={15} />
            </span>
          </button></h3>
          {expanded && workspace && (
            !workspace.available ? <p className="sub" role="status">{t("此主机未连接，请在连接恢复后刷新。", "Host disconnected. Refresh after reconnecting.")}</p>
            : page?.failed ? <div role="alert">
              {t("远程内容加载失败，请检查连接。", "Could not load remote data. Check the connection.")}
              <button type="button" onClick={() => remote.load(workspace)}>{t("重试", "Retry")}</button>
            </div>
            : !page?.data ? <p className="sub" role="status">{t("正在读取…", "Loading…")}</p>
            : !rows.length ? <p className="sub">{t("暂无会话", "No sessions yet")}</p>
            : page.data.hasMore ? <p className="sub">{t("仅展示最近的会话。", "Showing recent sessions only.")}</p> : null
          )}
          {expanded && rows.map((row) => {
            const state = status(row.status);
            const goal = goalLabel(row.goalStatus, t);
            const showGoal = row.goalOnly || (goal && state === "ready");
            const badge = row.externalRunning ? t("外部运行中", "Running externally")
              : showGoal ? goal : label(t)[state];
            return (
              <div className="task-swipe" key={row.id} onTouchStart={e => { if (workspace || !canArchive || row.externalRunning) return; const p = e.touches[0]; touch.current = {x:p.clientX,y:p.clientY,id:row.id}; }} onTouchEnd={e => { const start = touch.current; touch.current = null; if (workspace || !start || start.id !== row.id) return; const p = e.changedTouches[0]; const dx = p.clientX - start.x, dy = p.clientY - start.y; if (Math.abs(dx) > 55 && Math.abs(dx) > Math.abs(dy) * 1.4) { reveal(dx < 0 ? row.id : ""); suppressClick.current = true; setTimeout(() => { suppressClick.current = false; }, 350); } }}>
              <button
                className="task-card"
                data-id={row.id}
                ref={row === firstSaved ? first : null}
                onClick={() => {
                  if (suppressClick.current) return;
                  if (workspace) {
                    if (workspace.conversation === true && workspace.writable === true && server.capabilities.taskWrite)
                      go("codex-remote/" + encodeURIComponent(workspace.id) + "/" + encodeURIComponent(row.id));
                    else openDetail({ workspace, thread: row });
                  } else if (archiveMode) reveal(row.id);
                  else go("codex-task/" + encodeURIComponent(row.id));
                }}
              >
                <span className="row-title">
                  <span className="logo">
                    <Icon name="code" size={18} />
                  </span>
                  <span className="min-w-0 flex-1">
                    <strong className="truncate block">
                      {row.agentNickname || row.title || row.id}
                    </strong>
                    <code className="project-location truncate block" title={row.projectPath}>
                      <bdi dir="ltr">{row.projectPath || "—"}</bdi>
                    </code>
                    {goal && !showGoal && <small className="block truncate">{goal}</small>}
                  </span>
                  {row.parentThreadId && <small>{t("子智能体", "Sub-agent")}</small>}

                </span>
                <span className="row-foot">
                  <span>
                    {archiveMode ? t("已归档", "Archived") : row.stored
                      ? t("已保存", "Saved")
                      : t("活动线程", "Loaded thread")}
                  </span>
                  <code>{row.id.slice(-8)}</code>
                  {!archiveMode && <Badge state={state}>{badge}</Badge>}
                </span>
              </button>
              {!workspace && canArchive && !row.externalRunning && <button type="button" className="session-more"
                aria-label={t("更多操作", "Actions")} aria-haspopup="dialog" disabled={!!archiving}
                onClick={() => reveal(row.id)}><Icon name="more" size={18} /></button>}
              </div>
            );
          })}
        </section>
        );
      })}
      {isActive && selected && archiveMode && !canArchive && <Panel sheet label={t("归档详情","Archive details")} close={() => reveal("")}>
        <h2>{selected.title || selected.id}</h2>
        <p>{selected.projectPath}</p>
        <code>{selected.id}</code>
        <p>{t("已归档 · 只读", "Archived · Read only")}</p>
        <button onClick={() => reveal("")}>{t("关闭","Close")}</button>
      </Panel>}
      {isActive && selected && !selected.externalRunning && canArchive && <SessionActions key={selected.id} t={t}
        title={selected.agentNickname || selected.title || selected.id} subtitle={selected.projectPath || "—"}
        close={() => reveal("")} actions={archiveMode ? [
          { icon:"restore", label:t("恢复", "Restore"), run:() => void manage(selected.id, "restore") },
          { icon:"trash", label:t("删除", "Delete"), confirm:t("永久删除这条 Codex 会话？此操作无法撤销。", "Permanently delete this Codex session?"), run:() => void manage(selected.id, "delete") },
        ] : [{ icon:"archive", label:t("归档", "Archive"), run:() => void archive(selected.id) }]} />}
      {(archiveMode ? [library] : [active, saved]).map(
        (source, i) =>
          source.failed && (
            <button className="notice" key={i} onClick={source.load}>
              {archiveMode || i
                ? t("目录加载失败", "Catalog unavailable")
                : t("活动列表失败", "Active list unavailable")}{" "}
              · {t("重试", "Retry")}
            </button>
          ),
      )}
    </>
  );
}
