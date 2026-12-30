import { useEffect, useState } from "react";
import type { Translate } from "../app/shell";
import { Conversation, type Draft } from "./Conversation";
import type { Overlay } from "../features/Tools";
import { DownloadEnabled } from "../features/WorkspaceFile";
import { Icon } from "../design/kit";
import { mergeTasks, type DesktopProject } from "../features/tasks";
import { read, type Server } from "../transport/read";
import { headers } from "../transport/task";
import { RemoteControl, RemoteMessages, messages } from "./RemoteControl";
import "./remote-projects.css";

const base = "/api/jmux/codex-remote";
export type Workspace = {
  id: string;
  label: string;
  host: string;
  hostKey?: string;
  available: boolean;
  writable?: boolean;
  conversation?: boolean;
  archiveRead?: boolean;
  archiveWrite?: boolean;
  platform?: string;
  kind?: 'ssh' | 'wsl' | 'wsl-unc';
  projectRoots?: string[] | null;
  path?: string | null;
  account?: boolean;
  showEmpty?: boolean;
  desktopProjectId?: string | null;
};
type Thread = { desktopProject?: DesktopProject; id: string; title?: string; status?: string; updatedAt?: number; cwd?: string; archiveRevision?: string };

// 仅将已列出的标识作为单个路径段使用。主机、目录、标题与消息正文只作显示。
function validId(id: unknown) {
  return (
    typeof id === "string" &&
    !!id &&
    id !== "." &&
    id !== ".." &&
    !/[\\/\x00-\x1f\x7f]/.test(id) &&
    encodeURIComponent(id).length > 0
  );
}
function workspaces(data: { workspaces: Workspace[] }) {
  const list = data.workspaces;
  if (
    !Array.isArray(list) ||
    !list.every(
      (w) =>
        validId(w.id) &&
        typeof w.label === "string" &&
        typeof w.host === "string" &&
        (w.hostKey === undefined || (typeof w.hostKey === "string" && !!w.hostKey)) &&
        typeof w.available === "boolean",
    ) ||
    new Set(list.map((w) => w.id)).size !== list.length
  )
    throw Error();
  return list;
}
function threads(data: { threads: Thread[]; hasMore: boolean; nextCursor?: string | null; archived?: boolean }) {
  const list = data.threads;
  if (
    !Array.isArray(list) ||
    !list.every(
      (row) =>
        validId(row.id) &&
        typeof row.title === "string" &&
        typeof row.status === "string" &&
        (row.cwd == null || typeof row.cwd === "string") &&
        Number.isFinite(row.updatedAt),
    ) ||
    new Set(list.map((row) => row.id)).size !== list.length ||
    typeof data.hasMore !== "boolean"
  )
    throw Error();
  return {
    threads: list.map(({ id, title, status, updatedAt, cwd, archiveRevision, desktopProject }) => ({
      id, title, status, updatedAt, cwd, desktopProject,
      archiveRevision: typeof archiveRevision === "string" && /^[a-f0-9]{64}$/.test(archiveRevision) ? archiveRevision : undefined,
    })),
    hasMore: data.hasMore,
    nextCursor: data.hasMore && typeof data.nextCursor === "string" ? data.nextCursor : undefined,
  };
}
function useRemote<T, U>(
  path: string | undefined,
  version: number,
  parse: (value: T) => U,
  mode: "directory" | "timeline",
) {
  const keepCurrent = mode === "timeline";
  const key = JSON.stringify([path, version]);
  const [result, set] = useState<{ key: string; path: string; data?: U; failed?: boolean }>();
  useEffect(() => {
    // 同一只读会话刷新时保留时间线实例及已展开页。切换目标时立即隔离旧内容。
    set(previous => keepCurrent && previous?.path === path ? previous : undefined);
    if (!path) return;
    const c = new AbortController();
    let timer: number | undefined;
    async function load(url: string) {
      if (document.hidden) {
        timer = window.setTimeout(() => load(url), 4000);
        return;
      }
      try {
        const data = parse(await read<T>(url, AbortSignal.any([c.signal, AbortSignal.timeout(25000)])));
        if (c.signal.aborted) return;
        // 同一批授权主机不重建分页队列，避免较慢的 SSH 请求被周期刷新中断。
        set(previous => !keepCurrent && previous?.key === key && JSON.stringify(previous.data) === JSON.stringify(data)
          ? previous : {key, path:url, data});
        if (!keepCurrent) timer = window.setTimeout(() => load(url), 6000);
      } catch {
        if (c.signal.aborted) return;
        set({key, path:url, failed:true});
        timer = window.setTimeout(() => load(url), 4000);
      }
    }
    void load(path);
    return () => { c.abort(); clearTimeout(timer); };
  }, [path, version, parse, keepCurrent]);
  return result?.key === key || (keepCurrent && result?.path === path && result?.data) ? result : undefined;
}

type Page = {
  data?: ReturnType<typeof threads>;
  failed?: boolean;
};
export type RemoteSelection = { workspace: Workspace; thread: Thread; archived?: boolean };

export async function updateRemoteArchive(server: Server, workspace: Workspace, thread: Thread, action: "archive" | "restore" | "delete") {
  const path = base + "/" + encodeURIComponent(workspace.id) + "/" + encodeURIComponent(thread.id) + "/archived";
  // 不复用本机控制视图，不重放结果未知的写请求。
  const response = await fetch(path, {
    method: "POST", headers: headers(server), cache: "no-store", redirect: "error", signal: AbortSignal.timeout(45000),
    body: JSON.stringify({
      action, expectedRoot: thread.cwd, archiveRevision: thread.archiveRevision, operationId: crypto.randomUUID(),
      ...(action === "delete" ? {confirmed: true} : {}),
    }),
  });
  if (response.status === 401) window.dispatchEvent(new Event("jmux:revoked"));
  if ([401, 403, 404].includes(response.status)) return "denied";
  const data = await response.json().catch(() => null);
  if (data?.code === "OUTCOME_UNKNOWN") throw Error();
  if (response.status === 409) return "changed";
  if (["CODEX_REMOTE_OFFLINE", "CODEX_REMOTE_CONFIG", "CODEX_OFFLINE"].includes(data?.code)) return "offline";
  if (!response.ok && data?.code === "CODEX_UNSUPPORTED") return "unsupported";
  if (!response.ok || data?.ok !== true) throw Error();
  return "ok";
}

type Summary = { archived?: boolean; projects: (Parameters<typeof threads>[0] & { id: string })[] };

export function useRemoteProjects(enabled: boolean, polling = true, archived = false) {
  const [version, reload] = useState(0);
  const [visible, setVisible] = useState(!document.hidden);
  const directory = useRemote(enabled && visible && polling ? base : undefined, version, workspaces, "directory");
  // 锁屏时浏览器可能冻结请求和超时计时器。恢复时从授权目录开始，废弃旧队列。
  useEffect(() => {
    if (!enabled) return;
    setVisible(!document.hidden);
    function resume() {
      setVisible(!document.hidden);
      if (!document.hidden) reload(n => n + 1);
    }
    function restore(event: PageTransitionEvent) {
      if (event.persisted) resume();
    }
    document.addEventListener("visibilitychange", resume);
    window.addEventListener("pageshow", restore);
    window.addEventListener("online", resume);
    return () => {
      document.removeEventListener("visibilitychange", resume);
      window.removeEventListener("pageshow", restore);
      window.removeEventListener("online", resume);
    };
  }, [enabled]);
  // 按标签隔离结果。切换当次渲染就丢弃旧行，不能等待 effect 清空。
  const [snapshot, save] = useState({archived, pages: new Map<string, Page>()});
  const pages = snapshot.archived === archived ? snapshot.pages : new Map<string, Page>();
  const projects = (directory?.data ?? []).filter(p => !archived || (p.archiveRead === true && !!p.hostKey));
  function setPages(change: (old: Map<string, Page>) => Map<string, Page>) {
    save(old => ({archived, pages:change(old.archived === archived ? old.pages : new Map())}));
  }

  useEffect(() => {
    if (!enabled || !directory?.data || snapshot.archived !== archived) save({archived, pages:new Map()});
    if (!polling || !directory?.data) return;

    // 只按服务端标识分组。同名主机、目录和线程都可能属于不同的授权范围。
    const groups = new Map<string, Workspace[]>();
    const available = new Set(projects.filter(p => p.available).map(p => p.id));
    setPages(old => new Map([...old].filter(([id]) => available.has(id))));
    const key = (p: Workspace) => p.hostKey ? "host:" + p.hostKey : "project:" + p.id;
    for (const p of projects) {
      if (!p.available) continue;
      const group = groups.get(key(p)) ?? [];
      group.push(p);
      groups.set(key(p), group);
    }
    const queue = new Set<string>();
    const active = new Map<string, AbortController>();
    const retries = new Map<string, number>();
    // 首批标识和游标未变化时，轮询只更新近期状态，不反复下载旧会话。
    const history = new Map<string, { head: string; older: ReturnType<typeof threads>["threads"] }>();
    async function fetchGroup(group: Workspace[], signal: AbortSignal, cursor?: string) {
      const first = group[0];
      const id = encodeURIComponent(first.id);
      const result = new Map<string, ReturnType<typeof threads>>();
      if (!first.hostKey || cursor) {
        const params = new URLSearchParams();
        if (cursor) params.set("cursor", cursor);
        if (archived) params.set("archived", "true");
        const data = await read<Parameters<typeof threads>[0]>(base + "/" + id + (params.size ? "?" + params : ""), signal);
        if ((data.archived === true) !== archived) throw Error();
        return result.set(first.id, threads(data));
      }
      const data = await read<Summary>(base + "/summary/" + id + (archived ? "?archived=true" : ""), signal);
      if (!Array.isArray(data.projects) || (data.archived === true) !== archived) throw Error();
      const allowed = new Set(group.map(p => p.id));
      for (const row of data.projects) {
        if (!allowed.has(row.id) || result.has(row.id)) throw Error();
        result.set(row.id, threads(row));
      }
      return result;
    }
    async function run(name: string, group: Workspace[]) {
      const controller = new AbortController();
      active.set(name, controller);
      clearTimeout(retries.get(name));
      retries.delete(name);
      let failed = false;
      const signal = () => AbortSignal.any([controller.signal, AbortSignal.timeout(25000)]);
      const result = await fetchGroup(group, signal()).catch(() => undefined);
      if (controller.signal.aborted) return;
      for (const p of group) {
        const data = result?.get(p.id);
        function publish(page: Page) {
          if (page.failed) failed = true;
          if (!controller.signal.aborted) setPages(old => new Map(old).set(p.id, page));
        }
        if (!data || !p.account || !data.hasMore) {
          history.delete(p.id);
          publish({data, failed: !data});
          continue;
        }
        const head = JSON.stringify([data.nextCursor, data.threads.map(row => row.id)]);
        const cached = history.get(p.id);
        if (cached?.head === head) {
          publish({data:{threads:data.threads.concat(cached.older), hasMore:false, nextCursor:undefined}});
          continue;
        }
        history.delete(p.id);
        publish({data});
        const rows = new Map(data.threads.map(row => [row.id, row]));
        const seen = new Set<string>();
        let page = data;
        try {
          while (page.hasMore) {
            const cursor = page.nextCursor;
            if (!cursor || seen.has(cursor)) throw Error();
            seen.add(cursor);
            const next = (await fetchGroup([p], signal(), cursor)).get(p.id);
            if (controller.signal.aborted) return;
            if (!next) throw Error();
            for (const row of next.threads) if (!rows.has(row.id)) rows.set(row.id, row);
            page = next;
            if (page.hasMore) publish({data:{...page, threads:[...rows.values()]}});
          }
          const all = [...rows.values()];
          history.set(p.id, {head, older:all.slice(data.threads.length)});
          publish({data:{...page, threads:all}});
        } catch {
          publish({data:{...page, threads:[...rows.values()]}, failed:true});
        }
      }
      if (controller.signal.aborted) return;
      active.delete(name);
      if (failed) retries.set(name, window.setTimeout(() => {
        queue.add(name);
        drain();
      }, 4000));
      drain();
    }
    function drain() {
      if (document.hidden) return;
      for (const name of queue) {
        if (active.size >= 2) break;
        queue.delete(name);
        void run(name, groups.get(name)!);
      }
    }
    function poll() {
      if (document.hidden) return;
      for (const name of groups.keys()) {
        if (!active.has(name)) queue.add(name);
      }
      drain();
    }
    poll();
    const timer = archived ? undefined : window.setInterval(poll, 12000);
    return () => {
      clearInterval(timer);
      for (const retry of retries.values()) clearTimeout(retry);
      for (const controller of active.values()) controller.abort();
    };
  }, [enabled, polling, directory?.data, archived]);

  const tasks = projects.flatMap(workspace => {
    const list = pages.get(workspace.id)?.data?.threads ?? [];
    // 各工作区独立合并，相同线程标识也不会跨主机或并入本地数据。
    return mergeTasks(list, []).map((row) => ({
      ...row,
      projectPath: (workspace.account && row.projectPath) || workspace.label,
      alias: row.desktopProject ? workspace.host + " " + row.desktopProject.name : workspace.host,
      remote: workspace,
    }));
  });
  return {
    projects, tasks, pages,
    disconnected: [...new Set(projects.filter(p => !p.available).map(p => p.host))].join("、"),
    incomplete: [...new Set(projects.filter(p => p.available && pages.get(p.id)?.failed).map(p => p.host))].join("、"),
    failed: directory?.failed,
    loading: enabled && (!directory || projects.some(p=>p.available && !pages.get(p.id)?.data && !pages.get(p.id)?.failed)),
    refresh: () => {
      setVisible(!document.hidden);
      setPages(() => new Map());
      reload(n => n + 1);
    },
  };
}

export function ProjectName({ name, host, kind, localPath, t }: {
  name: string; host?: string; kind?: Workspace["kind"]; localPath?: string; t: Translate;
}) {
  const tone = host && Array.from(host).reduce((n, ch) => (n * 31 + ch.charCodeAt(0)) >>> 0, 0) % 3;
  const source = host || localPath;
  return (
    <span className="project-identity">
      <span className="project-folder" aria-hidden>
        <svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinejoin="round">
          <path d="M2.5 7a3 3 0 0 1 3-3h4l2.5 2.5h6.5a3 3 0 0 1 3 3V17a3 3 0 0 1-3 3h-13a3 3 0 0 1-3-3zM3 10h18"/>
        </svg>
        {kind === "wsl-unc" || !host
          ? <span className="project-device" data-wsl={kind === "wsl-unc"}><Icon name={kind === "wsl-unc" ? "link" : "monitor"} size={12}/></span>
          : <svg className="project-globe" data-tone={kind === "wsl" ? 2 : tone} viewBox="0 0 16 16" width="13" height="13" fill="none" stroke="currentColor" strokeWidth="1.45">
            <circle cx="8" cy="8" r="6.5"/><ellipse cx="8" cy="8" rx="2.7" ry="6.5"/><path d="M2 8h12"/>
          </svg>}
      </span>
      <span className="sr-only">{kind === "wsl-unc" ? t("WSL 连接目录", "WSL linked folder") : host ? t("远程项目", "Remote project") : t("本地项目", "Local project")}</span>
      <bdi className="project-name truncate">{name}</bdi>
      {source && <bdi className="project-host truncate" title={source}>{source}</bdi>}
    </span>
  );
}

type ConversationProps = {
  fromAgent?: boolean;
  drafts: Map<string, Draft>;
  menu: Overlay;
  go: (path: string, replace?: boolean) => void;
};
export function RemoteDetail({ selection, server, t, back, controls }: {
  controls?: ConversationProps;
  selection: RemoteSelection; server: Server; t: Translate; back: () => void;
}) {
  const { workspace, thread, archived } = selection;
  const scope = (cwd?: string) => <ProjectName name={thread.desktopProject?.name || (workspace.account && cwd) || workspace.label} host={workspace.host} kind={workspace.kind} t={t}/>;
  const [version, refresh] = useState(0);
  const [released, leave] = useState(false);
  const detail = base + "/" + encodeURIComponent(workspace.id) + "/" + encodeURIComponent(thread.id) + (archived ? "?archived=true" : "");
  const allowed = !archived && server.capabilities.remoteCodex === true && server.capabilities.taskWrite === true &&
    workspace.available === true && workspace.writable === true;
  const controlling = allowed && !released;
  // 可控会话直接取接入快照；只读加载不申请控制凭据。
  const timeline = useRemote(controlling ? undefined : detail, version, messages, "timeline");
  const heading = <>
    <button type="button" aria-label={t("返回会话列表", "Back to sessions")} onClick={back}>
      <Icon name="back" size={18} />
    </button>
    <span className="logo"><Icon name="code" size={16} /></span>
    <div className="min-w-0 flex-1">
      <h1 className="truncate">{thread.title || t("未命名会话", "Untitled session")}</h1>
      <div className="scope-label">
        {scope(thread.cwd)}
      </div>
    </div>
  </>;
  if (controlling && workspace.conversation === true && controls) {
    return <DownloadEnabled.Provider value={false}>
      <Conversation key={detail} id={thread.id} server={server} t={t} back={back} {...controls}
        remote={{workspace:workspace.id, platform:workspace.platform, label:workspace.label, host:workspace.host,
          fromAgent:controls.fromAgent,
          scope}} />
    </DownloadEnabled.Provider>;
  }
  if (controlling) return (
    <RemoteControl key={server.bootId + detail} url={detail + "/control"} server={server}
      heading={heading} id={thread.id} t={t} exit={() => leave(true)} />
  );
  const retry = () => refresh(n => n + 1);
  return (
    <section className="detail conversation remote-detail" data-phase={timeline?.data ? "live" : "sync"}>
      <header className="top compact">
        {heading}
        <button type="button" aria-label={t("刷新", "Refresh")} onClick={retry}>
          <Icon name="refresh" />
        </button>
      </header>
      {timeline?.data ? <RemoteMessages key={detail} detail={detail} data={timeline.data} id={thread.id} t={t} /> : (
        <main className="remote-empty">
          {timeline?.failed ? <div role="alert">
            <p>{t("远程内容加载失败，正在自动重试。", "Could not load remote data. Retrying automatically.")}</p>
            <button type="button" onClick={retry}>{t("重试", "Retry")}</button>
          </div> : <p role="status">{t("正在读取…", "Loading…")}</p>}
        </main>
      )}
      <footer className="remote-readonly">
        <small role="status">{archived ? t("已归档 · 只读", "Archived · Read only") : t("远程会话 · 只读", "Remote session · Read only")}</small>
        {allowed && <button type="button" onClick={() => leave(false)}>{t("重新接入", "Reattach")}</button>}
      </footer>
    </section>
  );
}

// 新建完成后直接进入远端会话。即使目录索引暂时未更新，也不转到本机。
export function CreatedRemote({ server, t, ws, id, back, ...controls }: ConversationProps & {
  server: Server; t: Translate; ws: string; id: string; back: () => void;
}) {
  const [version, retry] = useState(0);
  const directory = useRemote(base, version, workspaces, "directory");
  const workspace = directory?.data?.find(p => p.id === ws && p.available);
  if (!workspace) return <section className="detail">
    <header className="top compact"><button type="button" onClick={back}><Icon name="back" /></button>Codex</header>
    {directory ? <button onClick={() => retry(n=>n+1)}>{t("远程工作区不可用，重试","Remote workspace unavailable. Retry")}</button>
      : <p role="status">{t("正在读取…","Loading…")}</p>}
  </section>;
  return <RemoteDetail selection={{workspace, thread:{id,title:workspace.label}}} controls={controls} server={server} t={t} back={back}/>;
}
