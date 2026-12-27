import { useEffect, useRef, useState } from "react";
import type { Translate } from "../app/shell";
import { Icon } from "../design/kit";
import { mergeTasks } from "../features/tasks";
import { read, type Server } from "../transport/read";
import { RemoteControl, RemoteMessages, messages } from "./RemoteControl";
import "./remote-projects.css";

const base = "/api/jmux/codex-remote";
export type Workspace = {
  id: string;
  label: string;
  host: string;
  available: boolean;
  writable?: boolean;
};
type Thread = { id: string; title?: string; status?: string; updatedAt?: number };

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
        typeof w.available === "boolean",
    ) ||
    new Set(list.map((w) => w.id)).size !== list.length
  )
    throw Error();
  return list;
}
function threads(data: { threads: Thread[]; hasMore: boolean }) {
  const list = data.threads;
  if (
    !Array.isArray(list) ||
    !list.every(
      (row) =>
        validId(row.id) &&
        typeof row.title === "string" &&
        typeof row.status === "string" &&
        Number.isFinite(row.updatedAt),
    ) ||
    new Set(list.map((row) => row.id)).size !== list.length ||
    typeof data.hasMore !== "boolean"
  )
    throw Error();
  return data;
}
function useRemote<T, U>(
  path: string | undefined,
  version: number,
  parse: (value: T) => U,
) {
  const key = JSON.stringify([path, version]);
  const [result, set] = useState<{ key: string; data?: U; failed?: boolean }>();
  useEffect(() => {
    // 即便快速切回同一个工作区，也只展示本次读取的结果。
    set(undefined);
    if (!path) return;
    const c = new AbortController();
    const signal = AbortSignal.any([c.signal, AbortSignal.timeout(25000)]);
    read<T>(path, signal)
      .then(parse)
      .then((data) => {
        if (!c.signal.aborted) set({ key, data });
      })
      .catch(() => {
        if (!c.signal.aborted) set({ key, failed: true });
      });
    return () => c.abort();
  }, [path, version, parse]);
  return result?.key === key ? result : undefined;
}

type Page = { open: boolean; data?: ReturnType<typeof threads>; failed?: boolean };
export type RemoteSelection = { workspace: Workspace; thread: Thread };

export function useRemoteProjects(enabled: boolean) {
  const [version, reload] = useState(0);
  const directory = useRemote(enabled ? base : undefined, version, workspaces);
  const [pages, setPages] = useState(new Map<string, Page>());
  const requests = useRef(new Map<string, AbortController>());
  const projects = directory?.data ?? [];

  function setPage(id: string, page: Page) {
    setPages(previous => new Map(previous).set(id, page));
  }

  // 列出桌面上的授权项目不建立 SSH 连接。只有展开项目才读取会话。
  function load(project: Workspace) {
    const id = project.id;
    requests.current.get(id)?.abort();
    setPage(id, { open: true });
    if (!project.available) return;
    const c = new AbortController();
    requests.current.set(id, c);
    const signal = AbortSignal.any([c.signal, AbortSignal.timeout(25000)]);
    read<Parameters<typeof threads>[0]>(base + "/" + encodeURIComponent(id), signal)
      .then(threads)
      .then(data => {
        if (!c.signal.aborted) setPage(id, { open: true, data });
      })
      .catch(() => {
        if (!c.signal.aborted) setPage(id, { open: true, failed: true });
      })
      .finally(() => {
        if (requests.current.get(id) === c) requests.current.delete(id);
      });
  }

  function toggle(project: Workspace) {
    const page = pages.get(project.id);
    if (!page?.open) return load(project);
    requests.current.get(project.id)?.abort();
    setPage(project.id, { ...page, open: false });
  }

  useEffect(() => {
    if (!enabled) setPages(new Map());
    if (directory?.data) {
      for (const p of directory.data) if (pages.get(p.id)?.open) load(p);
    }
    return () => {
      for (const c of requests.current.values()) c.abort();
      requests.current.clear();
    };
  }, [enabled, directory?.data]);

  const tasks = projects.flatMap(workspace => {
    const list = pages.get(workspace.id)?.data?.threads ?? [];
    // 各工作区独立合并，相同线程标识也不会跨主机或并入本地数据。
    return mergeTasks(list, []).map((row) => ({
      ...row,
      projectPath: workspace.label,
      alias: workspace.host,
      remote: workspace,
    }));
  });
  return {
    projects, tasks, pages, toggle, load,
    failed: directory?.failed,
    loading: enabled && !directory,
    refresh: () => {
      setPages(old => new Map([...old].filter(([, p]) => p.open).map(([id]) => [id, { open: true }])));
      reload(n => n + 1);
    },
  };
}

export function ProjectName({ name, host, t }: { name: string; host?: string; t: Translate }) {
  const tone = host && Array.from(host).reduce((n, ch) => (n * 31 + ch.charCodeAt(0)) >>> 0, 0) % 3;
  return (
    <span className="project-identity">
      <span className="project-folder" aria-hidden>
        <svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinejoin="round">
          <path d="M2.5 7a3 3 0 0 1 3-3h4l2.5 2.5h6.5a3 3 0 0 1 3 3V17a3 3 0 0 1-3 3h-13a3 3 0 0 1-3-3zM3 10h18"/>
        </svg>
        {host && <svg className="project-globe" data-tone={tone} viewBox="0 0 16 16" width="13" height="13" fill="none" stroke="currentColor" strokeWidth="1.45">
          <circle cx="8" cy="8" r="6.5"/><ellipse cx="8" cy="8" rx="2.7" ry="6.5"/><path d="M2 8h12"/>
        </svg>}
      </span>
      <span className="sr-only">{host ? t("远程项目", "Remote project") : t("本地项目", "Local project")}</span>
      <bdi className="project-name truncate">{name}</bdi>
      {host && <bdi className="project-host truncate">{host}</bdi>}
    </span>
  );
}

export function RemoteDetail({ selection, server, t, back }: {
  selection: RemoteSelection; server: Server; t: Translate; back: () => void;
}) {
  const { workspace, thread } = selection;
  const [version, refresh] = useState(0);
  const [released, leave] = useState(false);
  const detail = base + "/" + encodeURIComponent(workspace.id) + "/" + encodeURIComponent(thread.id);
  const allowed = server.capabilities.remoteCodex === true && server.capabilities.taskWrite === true &&
    workspace.available === true && workspace.writable === true;
  const controlling = allowed && !released;
  // 可控会话直接取接入快照；只读加载不申请控制凭据。
  const timeline = useRemote(controlling ? undefined : detail, version, messages);
  const heading = <>
    <button type="button" aria-label={t("返回会话列表", "Back to sessions")} onClick={back}>
      <Icon name="back" size={18} />
    </button>
    <span className="logo"><Icon name="code" size={16} /></span>
    <div className="min-w-0 flex-1">
      <h1 className="truncate">{thread.title || t("未命名会话", "Untitled session")}</h1>
      <div className="scope-label">
        <ProjectName name={workspace.label} host={workspace.host} t={t} />
      </div>
    </div>
  </>;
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
      {timeline?.data ? <RemoteMessages data={timeline.data} id={thread.id} t={t} /> : (
        <main className="remote-empty">
          {timeline?.failed ? <div role="alert">
            <p>{t("远程内容加载失败，请检查连接。", "Could not load remote data. Check the connection.")}</p>
            <button type="button" onClick={retry}>{t("重试", "Retry")}</button>
          </div> : <p role="status">{t("正在读取…", "Loading…")}</p>}
        </main>
      )}
      <footer className="remote-readonly">
        <small role="status">{t("远程会话 · 只读", "Remote session · Read only")}</small>
        {allowed && <button type="button" onClick={() => leave(false)}>{t("重新接入", "Reattach")}</button>}
      </footer>
    </section>
  );
}
