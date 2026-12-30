import { useEffect, useRef, useState, type ReactNode } from "react";
import type { ProjectLaunch, ProjectRoot, RemoteRoot } from "./NewDirectory";
import { ProjectName, RemoteDetail, updateRemoteArchive, useRemoteProjects, type RemoteSelection, type Workspace } from "./RemoteProjects";
import { SessionActions } from "../design/sessionControls";
import { Icon, Badge, Panel } from "../design/kit";
import { useFilter, label, status } from "../features/filter";
import { mergeTasks, useSource } from "../features/tasks";
import type { ProjectTarget } from "../app/navigation";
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
function withinProject(root: string, path: string) {
  const normalize = (value: string) => {
    const plain = value.replaceAll("\\", "/").replace(/^\/\/\?\/UNC\//i, "//").replace(/^\/\/\?\//, "");
    return (/^[a-z]:/i.test(plain) ? plain.toLowerCase() : plain).replace(/\/+$/, "");
  };
  const base = normalize(root);
  const cwd = normalize(path);
  return cwd === base || cwd.startsWith(base + "/");
}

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
  go: (path: string, replace?: boolean, target?: ProjectTarget) => void;
  openTerminals: () => void;
  openProject: (project: ProjectLaunch) => void;
  t: Translate;
  catalog: boolean;
  isActive: boolean;
  server: Server;
  archiveMode?: boolean;
  archiveRevision?: number;
  onArchiveChange?: () => void;
  refreshCapabilities: () => void;
  install?: ReactNode;
};

export function Projects(props: ProjectProps) {
  return <ProjectList key={props.server.bootId} {...props} />;
}

type ProjectTask = ReturnType<typeof mergeTasks>[number] & { remote?: Workspace };

// 多台主机和本机可能出现相同的线程 ID。确认框只绑定用户实际选中的版本。
function selectionKey(row: ProjectTask) {
  return row.remote
    ? JSON.stringify([row.remote.id, row.id, row.cwd, row.archiveRevision])
    : JSON.stringify([row.id]);
}

function ProjectList({
  go, openTerminals, openProject, t, catalog, isActive, server,
  archiveMode = false, archiveRevision, onArchiveChange, refreshCapabilities, install,
}: ProjectProps) {
  const [detail, openDetail] = useState<RemoteSelection>();
  const remoteEnabled = server.capabilities.remoteCodex === true && isActive;
  const remote = useRemoteProjects(remoteEnabled, !detail, archiveMode);
  const compact = !catalog && (remote.loading || remote.projects.length > 0);
  const online = !!server.capabilities.codexControl;
  const canArchive = online && server.capabilities.taskWrite && server.capabilities.taskArchive;
  const active = useSource(online && !archiveMode ? "/api/jmux/codex-tasks" : null, isActive && !detail),
    saved = useSource(online && !archiveMode ? "/api/jmux/codex-tasks/catalog" : null),
    library = useSource(online && archiveMode ? "/api/jmux/codex-tasks/catalog?archived=true" : null);
  const [opened, setOpened] = useState(new Map<string, boolean>());
  const [revealed, reveal] = useState("");
  const [archiving, setArchiving] = useState("");
  const [archiveError, setArchiveError] = useState("");
  useEffect(() => {
    if (!archiveError) return;
    const timer = window.setTimeout(() => setArchiveError(""), 10000);
    return () => clearTimeout(timer);
  }, [archiveError]);
  const [archived, setArchived] = useState<Set<string>>(() => new Set());
  const touch = useRef<{x:number; y:number; id:string} | null>(null);
  const suppressClick = useRef(false);
  const writingRemote = useRef(false);
  function canManage(row: ProjectTask) {
    if (row.externalRunning) return false;
    const ws = row.remote;
    if (!ws) return canArchive;
    return remoteEnabled && server.capabilities.taskWrite === true &&
      ws.available && ws.writable === true && ws.account === true && ws.archiveRead === true && ws.archiveWrite === true &&
      !!row.archiveRevision && !!row.cwd && (row.status === "idle" || row.status === "notLoaded");
  }
  async function changeArchive(row: ProjectTask, action: "archive" | "restore" | "delete") {
    if (archiving || writingRemote.current || !canManage(row) || selectionKey(row) !== revealed ||
      archiveMode !== (action !== "archive")) return;
    if (!row.remote) return action === "archive" ? archive(row.id) : manage(row.id, action);
    writingRemote.current = true;
    reveal(""); setArchiving(row.id); setArchiveError("");
    try {
      const result = await updateRemoteArchive(server, row.remote, row, action);
      if (result === "changed") {
        setArchiveError(t("远程会话已变化或正在运行，请核对列表后重试。", "Remote session changed or is running. Check the list and retry."));
      } else if (result === "denied") {
        setArchiveError(t("远程会话不可用，请检查连接和写入权限。", "Remote session unavailable. Check connectivity and write access."));
      } else if (result === "offline") {
        setArchiveError(t("远程连接不可用，操作未发送。连接恢复后请重试。", "Remote host offline. No change sent. Retry after reconnecting."));
      } else if (result === "unsupported") {
        setArchiveError(t("此远程 Codex 版本不支持该操作。", "This version of remote Codex does not support this operation."));
      }
    } catch {
      setArchiveError(action === "delete"
        ? t("删除结果未确认，请核对远程会话和归档列表。", "Deletion not confirmed. Check remote sessions and the archive.")
        : t("远程操作结果未确认，请核对会话和归档列表。", "Remote change not confirmed. Check sessions and the archive."));
    } finally {
      remote.refresh();
      setArchiving("");
      writingRemote.current = false;
    }
  }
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
      onArchiveChange?.();
      await library.load();
    } catch {
      setArchiveError(action === "delete"
        ? t("删除结果未确认，请核对本机会话和归档列表。", "Deletion not confirmed. Check local sessions and the archive.")
        : t("操作失败，请刷新归档列表后重试。", "Could not update archive. Refresh and retry."));
      if (action === "delete") {
        onArchiveChange?.();
        await library.load();
      }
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
  const previousArchiveRevision = useRef(archiveRevision);
  useEffect(() => {
    if (previousArchiveRevision.current === archiveRevision) return;
    previousArchiveRevision.current = archiveRevision;
    setArchived(new Set());
    void saved.load();
  }, [archiveRevision]);
  const selected = revealed ? visible.find(row => selectionKey(row) === revealed) : undefined;
  const staleSelection = !!revealed && (!selected || (!!selected.remote && !canManage(selected)));
  useEffect(() => {
    if (staleSelection) reveal("");
  }, [staleSelection]);
  const localGroups = new Map<string, ProjectTask[]>();
  const remoteGroups = new Map<string, ProjectTask[]>();
  for (const row of visible) {
    const groups = row.remote ? remoteGroups : localGroups;
    const key = row.remote?.id ?? (row.desktopProject ? 'desktop:' + row.desktopProject.id : row.projectId);
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key)!.push(row);
  }
  const names = projectLabels([...localGroups].map(([key, group]) => group[0].projectPath || key));
  type Group = { key: string; name: string; rows: ProjectTask[]; workspace?: Workspace; linked?: Workspace[] };
  const groups: Group[] = [...localGroups].map(([key, rows], index) => ({
    key, rows, name: rows[0].desktopProject?.name || names[index] || t("未分组", "Ungrouped"),
  }));
  for (const workspace of remote.projects) {
    const rows = remoteGroups.get(workspace.id) ?? [];
    const showEmpty = workspace.showEmpty && !archiveMode &&
      includeProject({id: workspace.id, title: workspace.label, alias: workspace.host});
    if (!workspace.account && (rows.length || showEmpty)) {
      const key = workspace.desktopProjectId ? 'desktop:' + workspace.desktopProjectId : workspace.id;
      const existing = workspace.desktopProjectId && groups.find(group => group.key === key);
      if (existing) {
        existing.rows.push(...rows);
        if (existing.workspace) (existing.linked ??= []).push(workspace);
        else existing.workspace = workspace;
      } else groups.push({ key, name: workspace.label, rows, workspace });
    } else if (workspace.account) {
      const byPath = new Map<string, ProjectTask[]>();
      for (const row of rows) {
        if (!byPath.has(row.projectId)) byPath.set(row.projectId, []);
        byPath.get(row.projectId)!.push(row);
      }
      const labels = projectLabels([...byPath.values()].map(project => project[0].projectPath || workspace.label));
      let index = 0;
      for (const [path, project] of byPath) {
        groups.push({key:JSON.stringify([workspace.id, path]), name:project[0].desktopProject?.name || labels[index], rows:project, workspace});
        index++;
      }
    }
  }
  // 本地和远程共用桌面侧边栏顺序。未保存的项目保留原有相对顺序。
  const order = (group: Group) => group.rows[0]?.desktopProject?.order ?? Number.MAX_SAFE_INTEGER;
  groups.sort((a, b) => order(a) - order(b));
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
      <header className={archiveMode ? "top archive-projects-header" : "top"}>
        {!archiveMode && <button type="button" className="logo" aria-label={t("打开终端", "Open terminal")} onClick={openTerminals}>
          <Icon name="terminal" />
        </button>}
        <div className="min-w-0 flex-1">
          <h1>
            Codex{" "}
            <span className="badge">
              {!online ? t("本机服务离线", "Local service offline") : busy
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
        {!archiveMode && ((server.capabilities.terminalWrite && canStartTask(server)) || remote.projects.some(p=>p.writable && p.available)) &&
          <button type="button" aria-label={t("新建 Codex 任务", "New Codex task")} onClick={() => go("new")}>
            <Icon name="plus" />
          </button>}
        {install}
        <button
          onClick={() => {
            setArchiveError("");
            if (remoteEnabled) remote.refresh();
            if (!online) { refreshCapabilities(); return; }
            if (archiveMode) void library.load();
            else { void active.load(); void saved.load(); }
          }}
          aria-label={t("刷新", "Refresh")}
        >
          <Icon name="refresh" />
        </button>
      </header>
      {unavailable && <div className="notice" role="status">
        <p>{t("本机 Codex 控制服务暂不可用，正在自动检测连接。", "Local Codex control is unavailable. Checking the connection automatically.")}</p>
        {!archiveMode && server.capabilities.terminalWrite && <button type="button" onClick={openTerminals}>
          {t("查看独立终端", "View standalone terminals")}
        </button>}
      </div>}
      {controls}
      {archiving && <p role="status" className="session-progress">{t("正在更新归档…", "Updating archive…")}</p>}
      {archiveError && <div className="notice" role="alert">
        <span>{archiveError}</span>
        <button type="button" onClick={() => setArchiveError("")}>{t("关闭", "Dismiss")}</button>
      </div>}
      {remote.failed && <button className="notice" onClick={remote.refresh}>
        {t("远程项目加载失败 · 重试", "Remote projects unavailable · Retry")}
      </button>}
      {remote.disconnected && <p className="notice" role="status"><bdi>{remote.disconnected}</bdi> · {t("此主机未连接，正在自动重连。", "Host disconnected. Reconnecting automatically.")}</p>}
      {remote.incomplete && <div className="notice" role="alert">
        <bdi>{remote.incomplete}</bdi> · {t("远程内容加载失败，正在自动重试。", "Could not load remote data. Retrying automatically.")}
        <button type="button" onClick={remote.refresh}>{t("重试", "Retry")}</button>
      </div>}
      {!busy && !remote.loading && !groups.length && !failed && !remote.failed && !remote.incomplete && !remote.disconnected && (
        <p className="sub text-center">{t("没有匹配的任务", "No matches")}</p>
      )}
      {groups.map(group => {
        const { key, name, rows, workspace } = group;
        const page = workspace ? remote.pages.get(workspace.id) : undefined;
        const remoteGroup = workspace && !workspace.desktopProjectId;
        const section = (remoteGroup ? "remote:" : "local:") + key;
        const expanded = opened.get(section) ?? (!workspace && !compact);
        const states = rows.map(row => status(row.status));
        const signal = states.includes("wait") ? "wait" : states.includes("run") ? "run" : undefined;
        const count = workspace?.showEmpty && !page?.data && !rows.length ? "—"
          : !workspace?.account && page?.data?.hasMore ? rows.length + "+" : rows.length;
        const local = rows.find(row => !row.remote);
        const localRoot = local?.desktopProject?.root;
        const savedRoots = local?.desktopProject?.roots ?? (localRoot ? [localRoot] : []);
        const targetRoots: ProjectRoot[] = [];
        const paths = new Set(savedRoots);
        if (server.capabilities.terminalWrite && canStartTask(server)) {
          const choices = local?.desktopProject ? savedRoots : local?.projectPath ? [local.projectPath] : [];
          for (const path of choices) {
            if (server.platform === "windows" ? /^[a-z]:[\\/]/i.test(path) : path.startsWith("/")) {
              targetRoots.push({path});
            }
          }
        }
        for (const source of workspace ? [workspace, ...(group.linked ?? [])] : []) {
          const row = rows.find(row => row.remote?.id === source.id);
          const current = row?.desktopProject?.root ?? row?.cwd;
          const choices = source.projectRoots ?? (source.path ? [source.path] : source.account && current ? [current] : []);
          for (const path of choices) {
            paths.add(path);
            if (source.available && source.writable) {
              const platform = source.platform === "unknown" || !source.platform
                ? path.startsWith("/") ? "linux" : "windows" : source.platform;
              if (platform !== "windows" && platform !== "linux") continue;
              const remote: RemoteRoot = {...source, path, platform, writable:true};
              targetRoots.push({path, remote});
            }
          }
        }
        const toggle = () => {
          reveal("");
          setOpened(previous => new Map(previous).set(section, !expanded));
        };
        const create = t("新建会话", "New session");
        const launch = () => {
          const first = targetRoots[0];
          if (!first) return;
          if (targetRoots.length > 1 || workspace?.projectRoots?.length || local?.desktopProject?.roots?.length) {
            openProject({name,roots:targetRoots});
          } else {
            go("new", false, {cwd:first.path, workspaceId:first.remote?.id});
          }
        };
        return (
        <section className={workspace ? "project remote-project" : "project"} key={section}>
          <h3 className="project-heading">
            <button type="button" className="project-toggle"
              title={paths.size ? [...paths].join("\n") : rows[0]?.projectPath || name}
              aria-expanded={expanded} onClick={toggle}>
              <ProjectName name={name} host={workspace?.host} kind={workspace?.kind}
                localPath={localRoot || local?.projectPath || t("本地", "Local")} t={t} />
              <span className="project-summary">
                {!archiveMode && signal && <span className="project-activity" data-state={signal} role="img" aria-label={label(t)[signal]} />}
                {count}
              </span>
            </button>
            {!archiveMode && <button type="button" className="project-create project-new" title={create}
              aria-label={create + " · " + name} disabled={!targetRoots.length}
              onClick={launch}><Icon name="compose" size={17}/></button>}
            <button type="button" className="project-chevron" aria-expanded={expanded}
              aria-label={(expanded ? t("收起项目", "Collapse project") : t("展开项目", "Expand project")) + " · " + name}
              onClick={toggle}><Icon name="next" size={15}/></button>
          </h3>
          {expanded && paths.size > 0 && <ul className="project-directories" aria-label={t("项目目录", "Project folders")}>
            {[...paths].map(path => <li key={path}><Icon name="folder" size={15}/><code dir="ltr">{path}</code></li>)}
          </ul>}
          {expanded && page?.data?.hasMore && !page.data.nextCursor && <p className="sub">{t("仅展示最近的会话。", "Showing recent sessions only.")}</p>}
          {expanded && workspace?.showEmpty && !rows.length && page?.data && (
            <p className="sub">{t("没有匹配的任务", "No matches")}</p>
          )}
          {expanded && rows.map((row) => {
            const state = status(row.status);
            const actions = canManage(row);
            const selection = selectionKey(row);
            const historicalDirectory = !row.remote && paths.size > 0 &&
              ![...paths].some(root => withinProject(root, row.projectPath ?? ""));
            const goal = goalLabel(row.goalStatus, t);
            const showGoal = row.goalOnly || (goal && state === "ready");
            const badge = row.externalRunning ? t("外部运行中", "Running externally")
              : showGoal ? goal : label(t)[state];
            return (
              <div className="task-swipe" key={selection} onTouchStart={e => {
                if (!actions || archiving) return;
                const p = e.touches[0];
                touch.current = {x:p.clientX,y:p.clientY,id:selection};
              }} onTouchEnd={e => {
                const start = touch.current; touch.current = null;
                if (!actions || archiving || !start || start.id !== selection) return;
                const p = e.changedTouches[0];
                const dx = p.clientX - start.x, dy = p.clientY - start.y;
                if (Math.abs(dx) > 55 && Math.abs(dx) > Math.abs(dy) * 1.4) {
                  reveal(dx < 0 ? selection : "");
                  suppressClick.current = true;
                  setTimeout(() => { suppressClick.current = false; }, 350);
                }
              }}>
              <button
                className="task-card"
                data-id={row.id}
                ref={row === firstSaved ? first : null}
                onClick={() => {
                  if (suppressClick.current || archiving) return;
                  const source = row.remote;
                  if (source) {
                    if (!archiveMode && source.conversation === true && source.writable === true && server.capabilities.taskWrite)
                      go("codex-remote/" + encodeURIComponent(source.id) + "/" + encodeURIComponent(row.id));
                    else openDetail({ workspace: source, thread: row, archived: archiveMode });
                  } else if (archiveMode) reveal(selection);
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
                    {historicalDirectory && <small className="block">{t("原会话目录", "Original session folder")}</small>}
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
              {actions && <button type="button" className="session-more"
                aria-label={t("更多操作", "Actions")} aria-haspopup="dialog" disabled={!!archiving}
                onClick={() => reveal(selection)}><Icon name="more" size={18} /></button>}
              </div>
            );
          })}
        </section>
        );
      })}
      {isActive && selected && !selected.remote && archiveMode && !canArchive && <Panel sheet label={t("归档详情","Archive details")} close={() => reveal("")}>
        <h2>{selected.title || selected.id}</h2>
        <p>{selected.projectPath}</p>
        <code>{selected.id}</code>
        <p>{t("已归档 · 只读", "Archived · Read only")}</p>
        <button onClick={() => reveal("")}>{t("关闭","Close")}</button>
      </Panel>}
      {isActive && selected && canManage(selected) && <SessionActions key={revealed} t={t}
        title={selected.agentNickname || selected.title || selected.id}
        subtitle={selected.remote ? selected.remote.host + " · " + selected.cwd : selected.projectPath || "—"}
        close={() => reveal("")} actions={archiveMode ? [
          { icon:"restore", label:t("恢复", "Restore"), run:() => void changeArchive(selected, "restore") },
          { icon:"trash", label:t("删除", "Delete"), confirm:t("永久删除这条 Codex 会话？此操作无法撤销。", "Permanently delete this Codex session?"), run:() => void changeArchive(selected, "delete") },
        ] : [{ icon:"archive", label:t("归档", "Archive"), run:() => void changeArchive(selected, "archive") }]} />}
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
