import { useEffect, useState } from "react";
import type { ProjectTarget } from "../app/navigation";
import type { Translate } from "../app/shell";
import { Icon, Panel } from "../design/kit";
import { read } from "../transport/read";
import { drive, DrivePicker } from "../features/DrivePicker";
import "./NewDirectory.css";

export type RemoteRoot = {
  id: string;
  host: string;
  path: string;
  label: string;
  available: boolean;
  writable: boolean;
  platform: "windows" | "linux" | "unknown";
  account?: boolean;
  kind?: "ssh" | "wsl" | "wsl-unc";
};
type Root = { id?: string; path: string; remote?: RemoteRoot };
export type ProjectRoot = { path: string; remote?: RemoteRoot };
export type ProjectLaunch = { name: string; roots: ProjectRoot[] };

export type Selection = {
  cwd: string;
  directoryId?: string;
  rootId?: string;
  remote?: RemoteRoot;
};
type Page = {
  projects?: {label:string; path:string}[];
  home: string;
  roots?: Root[];
  rootId?: string;
  drives?: string[];
  current?: string;
  parent?: string | null;
  directoryId?: string;
  platform?: string;
  entries?: { name: string; path: string }[];
  suggestions: string[];
  exact?: boolean;
  hasMore?: boolean;
};

const remoteBase = "/api/jmux/codex-remote";
export const remoteUrl = (id: string) => remoteBase + "/" + encodeURIComponent(id);
const normalized = (path: string, windows: boolean) =>
  (windows ? path.replaceAll("\\", "/").toLowerCase() : path).replace(/\/+$/, "") || "/";
function contains(root: string, path: string, windows: boolean) {
  const a = normalized(root, windows), b = normalized(path, windows);
  return (windows ? !!drive(path) : path.startsWith("/")) &&
    !b.split("/").some(part => part === "." || part === "..") &&
    (b === a || b.startsWith(a === "/" ? "/" : a + "/"));
}

// 只有当前来源、路径和查询条件全部匹配的响应才能启用确认按钮。
function useQuery<T>(url: string, retry = 0) {
  const [reply, setReply] = useState<{ key: string; data?: T }>();
  const key = JSON.stringify([url, retry]);
  useEffect(() => {
    setReply(undefined);
    if (!url) return;
    const c = new AbortController();
    const remote = url.startsWith(remoteBase);
    let timer = setTimeout(load, 150);
    async function load() {
      if (remote && document.hidden) {
        timer = setTimeout(load, 4000);
        return;
      }
      try {
        const data = await read<T>(url, AbortSignal.any([c.signal, AbortSignal.timeout(remote ? 25000 : 8000)]));
        if (c.signal.aborted) return;
        setReply({key, data});
        if (url === remoteBase) timer = setTimeout(load, 6000);
      } catch {
        if (c.signal.aborted) return;
        setReply({key});
        if (remote) timer = setTimeout(load, 4000);
      }
    }
    return () => { clearTimeout(timer); c.abort(); };
  }, [url, key]);
  return reply?.key === key ? reply : undefined;
}

function directoryUrl(windows: boolean, root: Root | undefined, prefix: string, q = "", page = 0, hidden = false) {
  const params = new URLSearchParams({ prefix, q, page: String(page), hidden: hidden ? "1" : "0" });
  if (root?.id) params.set("rootId", root.id);
  if (root?.remote) return remoteUrl(root.remote.id) + "/directories?" + params;
  if (!windows) params.set("scope", "account");
  return "/api/providers/fs/dir-suggestions?" + params;
}

export function useLocalHome(enabled: boolean, windows: boolean) {
  const [retry, refresh] = useState(0);
  const result = useQuery<{data: Page}>(enabled ? directoryUrl(windows, undefined, "~") : "", retry);
  const page = result?.data?.data;
  const valid = page && typeof page.home === "string" && Array.isArray(page.suggestions);
  return { page: valid ? page : undefined, loading: !result, retry: () => refresh(n => n + 1) };
}

export function useProjectFolder(
  target: ProjectRoot | undefined, windows: boolean, home: ReturnType<typeof useLocalHome>,
) {
  const [attempt, refresh] = useState(0);
  const remote = target?.remote;
  const platformWindows = remote ? remote.platform === "windows" : windows;
  const path = target?.path ?? "";
  const localRoot = (home.page?.roots ?? []).filter(root => contains(root.path, path, true))
    .sort((a,b) => b.path.length - a.path.length)[0];
  const remoteRoot = remote && {id:remote.id,path,remote};
  const requestRoot = remoteRoot || localRoot;
  const enabled = !!target && (remote ? remote.writable && remote.available : !windows || !!localRoot);
  const reply = useQuery<{data:Page}>(enabled ? directoryUrl(platformWindows,requestRoot,path) : "", attempt);
  const data = reply?.data?.data;
  const current = typeof data?.current === "string" ? data.current
    : !remote && !windows && data?.suggestions?.includes(path) ? path : undefined;
  const samePath = current && (remote?.kind === "wsl-unc" ? current === path
    : normalized(current, platformWindows) === normalized(path, platformWindows));
  const found = !!current && samePath &&
    (!remote || data?.platform === remote.platform && data?.rootId === remote.id) &&
    (!localRoot || remote || data?.rootId === localRoot.id) &&
    (remote || windows ? data?.exact === true && !!data.directoryId : data?.exact !== false);
  const selection: Selection | undefined = found ? {
    cwd:current, directoryId:data?.directoryId, rootId:requestRoot?.id, remote,
  } : undefined;
  return {
    selection, loading: !!target && (enabled ? !reply : !remote && windows && home.loading),
    retry: () => { refresh(n=>n+1); if (!remote && !localRoot) home.retry(); },
  };
}

// 快捷入口只携带目录和主机标识，按当前授权重新取得目录身份。
export async function projectDirectory(target: ProjectTarget, windows: boolean, home: Page | undefined, signal: AbortSignal): Promise<Selection> {
  let root: Root | undefined;
  if (target.workspaceId) {
    const {workspaces} = await read<{workspaces: RemoteRoot[]}>(remoteBase, signal);
    const remote = workspaces.find(w => w.id === target.workspaceId && w.available && w.writable);
    if (!remote) throw Error();
    root = {id:remote.id, path:remote.path, remote};
    windows = !target.cwd.startsWith("/");
  } else if (windows) {
    root = home?.roots?.filter(r => contains(r.path, target.cwd, true)).sort((a,b) => b.path.length - a.path.length)[0];
    if (!root) throw Error();
  }
  const cwd = windows ? target.cwd.replaceAll("/", "\\") : target.cwd;
  const {data} = await read<{data: Page}>(directoryUrl(windows, root, cwd), signal);
  if (!data.exact || (root && (!data.directoryId || !data.current || data.rootId !== root.id ||
      normalized(data.current, windows) !== normalized(cwd, windows))) ||
      (root?.remote && data.platform !== (windows ? "windows" : "linux"))) throw Error();
  return {cwd:data.current ?? cwd, rootId:root?.id, directoryId:data.directoryId, remote:root?.remote};
}

function ErrorRow({ retry, t, remote }: { retry: () => void; t: Translate; remote?: boolean }) {
  return <button type="button" role="alert" onClick={retry}>
    <Icon name="refresh" size={17} />
    {remote ? t("远程目录不可用，请检查服务版本和授权 · 重试", "Remote folders unavailable. Check version and permissions · Retry")
      : t("读取失败 · 重试", "Could not read directories · Retry")}
  </button>;
}

function Folders({ root, windows, t, back, choose, initialPath, projects }: {
  initialPath?: string;
  projects?: Page["projects"];
  root?: Root;
  windows: boolean;
  t: Translate;
  back?: () => void;
  choose: (selection: Selection) => void;
}) {
  const [prefix, setPrefix] = useState(initialPath || "~");
  const [query, search] = useState("");
  const [page, paginate] = useState(0);
  const [hidden, toggle] = useState(false);
  const [retry, refresh] = useState(0);
  const move = (value: string) => { setPrefix(value); search(""); paginate(0); };
  const inScope = (path: string) => typeof path === "string" && (!root ||
    contains(root.remote?.account ? (windows ? drive(path) : "/") : root.path, path, windows));
  const permitted = prefix === "~" || (!!prefix && inScope(prefix));
  const reply = useQuery<{data: Page}>(permitted ? directoryUrl(windows, root, prefix, query, page, hidden) : "", retry);
  const data = reply?.data?.data;
  const home = typeof data?.home === "string" ? data.home : root?.path ?? "";
  const current = typeof data?.current === "string" ? data.current : (prefix === "~" ? home : prefix.startsWith("/") ? prefix : home + "/" + prefix.replace(/^~\//, ""));
  const scoped = windows || !!root?.remote;
  const valid = !!data && typeof data.home === "string" && Array.isArray(data.suggestions) &&
    (!scoped || (typeof data.current === "string" && typeof data.directoryId === "string" && !!data.directoryId && Array.isArray(data.entries))) &&
    (!root?.remote || data.platform === root.remote.platform) &&
    (!root?.id || (!!root.remote && data.rootId === undefined) || data.rootId === root.id) &&
    inScope(current) && (prefix === "~" || !scoped || normalized(current, windows) === normalized(prefix, windows));
  const busy = permitted && !reply;
  const parent = scoped ? data?.parent : current === "/" ? null : current.replace(/\/+$/, "").split("/").slice(0, -1).join("/") || "/";
  const entries = valid && data ? (scoped ? data.entries! : data.suggestions.filter(inScope).map(path => ({path, name: path.split("/").at(-1) || path}))).filter(d => d && typeof d.name === "string" && inScope(d.path)) : [];
  const selectable = valid && !!current && (root?.remote ? data?.exact === true : data?.exact !== false);
  return <>
    {back && <button type="button" className="directory-back" onClick={back}>
      <Icon name="back" size={16}/>{windows ? t("所有盘符", "All drives") : t("授权目录", "Authorized folders")}
    </button>}
    {!!projects?.length && <label className="directory-host">
      {t("已保存的项目", "Saved projects")}
      <select value="" onChange={e => move(e.target.value)}>
        <option value="" disabled>{t("快速跳转到项目", "Jump to a project")}</option>
        {projects.map(project => <option key={project.path} value={project.path}>{project.label}</option>)}
      </select>
    </label>}
    <label className="workspace-path"><span className="sr-only">{t("目录路径", "Directory path")}</span>
      <input value={prefix === "~" ? home || "~" : prefix} onChange={e => move(e.target.value)} autoComplete="off" spellCheck={false} />
    </label>
    <label className="workspace-search">
      <Icon name="search" size={17}/>
      <input type="search" aria-label={t("搜索子目录", "Search folders")} placeholder={t("搜索当前目录", "Search current directory")}
        value={query} onChange={e => { search(e.target.value); paginate(0); }}/>
    </label>
    <div className="workspace-nav">
      <button type="button" onClick={() => move("~")}>{t("主目录", "Home")}</button>
      {!windows && (!root || root.path === "/" || root.remote?.account) && <button type="button" onClick={() => move("/")}>{t("根目录 /", "Root /")}</button>}
      <button type="button" disabled={!valid || !parent || !inScope(parent)} onClick={() => parent && move(parent)}>{t("上一级", "Parent")}</button>
      <button type="button" aria-pressed={hidden} onClick={() => { toggle(!hidden); paginate(0); }}>{t("隐藏目录", "Hidden folders")}</button>
    </div>
    <div className="workspace-results" aria-busy={busy} key={JSON.stringify([page, prefix, query, hidden])}>
      {busy ? <p role="status">{t("正在读取目录…", "Loading directories…")}</p>
        : !permitted ? <p role="alert">{t("路径不在所选授权目录内。", "Path outside the selected workspace.")}</p>
        : !valid ? <ErrorRow remote={!!root?.remote} t={t} retry={() => refresh(n => n + 1)}/>
        : entries.length ? entries.map(d => <button type="button" key={d.path} onClick={() => move(d.path)}>
          <Icon name="folder" size={18}/><span>{d.name}</span><Icon name="next" size={16}/>
        </button>) : <p>{t("没有匹配的子目录", "No matching subfolders")}</p>}
    </div>
    <div className="workspace-nav">
      {page > 0 && <button type="button" onClick={() => paginate(page-1)}>{t("上一页", "Previous")}</button>}
      {valid && data?.hasMore && <button type="button" onClick={() => paginate(page+1)}>{t("下一页", "Next")}</button>}
    </div>
    <button type="button" className="primary" disabled={!selectable} onClick={() => {
      if (selectable) choose({cwd: current, directoryId: data?.directoryId, rootId: root?.id, remote: root?.remote});
    }}>{t("使用此目录", "Use this directory")}</button>
  </>;
}

function Roots({ roots, windows, drives, t, choose }: {
  roots: Root[]; windows: boolean; drives?: string[]; t: Translate; choose: (s: Selection) => void;
}) {
  const [volume, setVolume] = useState("");
  const [root, setRoot] = useState<Root>();
  const [retry, refresh] = useState(0);
  const first = roots[0];
  const probe = windows && first?.remote && !volume && !root;
  const diskPage = useQuery<{data: Page}>(probe ? directoryUrl(true, first, "~") : "", retry);
  const reported = drives ?? diskPage?.data?.data?.drives;
  const list = windows ? roots.filter(r => drive(r.path) === volume) : roots;
  const back = () => { setRoot(undefined); setVolume(""); };
  if (root) return <Folders t={t} root={root} windows={windows} back={back} choose={choose}/>;
  if (windows && !volume) return <DrivePicker roots={roots} drives={reported} t={t} select={setRoot} partial={setVolume}
    loading={!!probe && !diskPage} error={probe && diskPage && !diskPage.data && <ErrorRow remote t={t} retry={() => refresh(n=>n+1)}/>}/>;
  return <>
    {windows && <button type="button" className="directory-back" onClick={back}>
      <Icon name="back" size={16}/>{t("所有盘符", "All drives")}
    </button>}
    <h3>{t("选择授权目录", "Select an authorized folder")}</h3>
    <div className="workspace-results">
      {list.map(r => <button type="button" key={r.id ?? r.path} onClick={() => setRoot(r)}>
        <Icon name="folder" size={18}/><span>{r.path}</span><Icon name="next" size={16}/>
      </button>)}
    </div>
  </>;
}

function RemoteAccount({ remote, t, choose }: { remote: RemoteRoot; t: Translate; choose: (s: Selection) => void }) {
  const [path, setPath] = useState("");
  const [retry, refresh] = useState(0);
  const probe = useQuery<{data: Page}>(remoteUrl(remote.id) + "/directories?view=drives", retry);
  const data = probe?.data?.data;
  if (!probe) return <p role="status">{t("正在读取目录…", "Loading directories…")}</p>;
  if (!data || (data.platform !== "windows" && data.platform !== "linux") || typeof data.home !== "string" ||
    !Array.isArray(data.drives)) return <ErrorRow remote t={t} retry={() => refresh(n => n + 1)}/>;
  const windows = data.platform === "windows";
  const root: Root = {id: remote.id, path: data.home, remote: {...remote, platform: data.platform}};
  if (!windows || path) return <Folders root={root} windows={windows} t={t} choose={choose}
    initialPath={path || "~"} projects={data.projects} back={windows ? () => setPath("") : undefined}/>;
  return <>
    <button type="button" className="directory-back" onClick={() => setPath("~")}>{t("主目录", "Home")}</button>
    <DrivePicker roots={data.drives.filter(letter => typeof letter === "string" && drive(letter)).map(letter => ({path:drive(letter)}))}
      t={t} select={disk => setPath(disk.path)} partial={setPath}/>
  </>;
}

function Remote({ t, choose }: { t: Translate; choose: (s: Selection) => void }) {
  const [host, setHost] = useState("");
  const [retry, refresh] = useState(0);
  const result = useQuery<{workspaces: RemoteRoot[]}>(remoteBase, retry);
  const rows = result?.data?.workspaces;
  if (!result) return <p role="status">{t("正在读取远程主机…", "Loading remote hosts…")}</p>;
  if (!Array.isArray(rows)) return <ErrorRow remote retry={() => refresh(n=>n+1)} t={t}/>;
  const usable = rows.filter(r => r?.available === true && r.writable === true && typeof r.id === "string" && r.id && typeof r.host === "string" && r.host &&
    (r.account === true || (typeof r.path === "string" && (r.platform === "linux" ? r.path.startsWith("/") : r.platform === "windows" && drive(r.path)))));
  const hostId = (r: RemoteRoot) => r.account === true ? r.id : r.host;
  const hosts = new Map(rows.filter(r => typeof r?.host === "string" && r.host).map(r => [hostId(r), r.host]));
  const projects = usable.filter(r => hostId(r) === host);
  return <>
    <label className="directory-host">{t("远程主机", "Remote host")}
      <select value={host} onChange={e => setHost(e.target.value)}>
        <option value="" disabled>{t("请选择主机", "Select a host")}</option>
        {Array.from(hosts, ([id, name]) => {
          const available = usable.some(r => hostId(r) === id);
          return <option key={id} value={id} disabled={!available}>{name}{available ? "" : t(" · 不可创建", " · Unavailable")}</option>;
        })}
      </select>
    </label>
    {!usable.length && <p role="status">{t("没有允许创建任务的远程工作区。请检查连接、服务版本和写入授权。", "No writable remote workspace. Check connectivity, version and permissions.")}</p>}
    {projects[0]?.account ? <RemoteAccount key={projects[0].id} remote={projects[0]} t={t} choose={choose}/>
      : projects.length > 0 && <Roots key={host} t={t} choose={choose} windows={projects[0].platform==="windows"}
        roots={projects.map(remote=>({id:remote.id, path:remote.path, remote}))}/>}
  </>;
}

export function NewDirectory({ t, local, windows, remote, initialRemote, initialPath, home, choose, close }: {
  t: Translate; local: boolean; windows: boolean; remote: boolean; initialRemote: boolean; initialPath?: string;
  home: ReturnType<typeof useLocalHome>; choose: (s: Selection) => void; close: () => void;
}) {
  const [away, setAway] = useState(initialRemote && remote);
  const data = home.page;
  const roots = data?.roots ?? (data?.home ? [{id:data.rootId,path:data.home}] : []);
  return <Panel sheet className="workspace-browser directory-dialog" label={t("选择工作目录", "Choose working directory")} close={close}>
    <header><h2>{t("选择工作目录", "Choose working directory")}</h2><button type="button" aria-label={t("关闭", "Close")} onClick={close}>×</button></header>
    {remote && <div className="directory-source" role="group" aria-label={t("目录来源", "Directory source")}>
      <button type="button" disabled={!local} aria-pressed={!away} onClick={() => setAway(false)}>{t("本地", "Local")}</button>
      <button type="button" aria-pressed={away} onClick={() => setAway(true)}>{t("远程", "Remote")}</button>
    </div>}
    {away && !remote ? <p role="alert">{t("远程服务不可用。", "Remote service unavailable.")}</p> : away ? <Remote t={t} choose={choose}/> : local && (!windows ?
      <Folders t={t} windows={false} choose={choose} initialPath={initialPath}/> :
      home.loading ? <p role="status">{t("正在读取盘符…", "Loading drives…")}</p> :
      !data || !Array.isArray(roots) || roots.some(r => !r || typeof r.path !== "string" || !drive(r.path) || (data.roots && !r.id)) ? <ErrorRow retry={home.retry} t={t}/> :
      <Roots t={t} choose={choose} roots={roots.map(({id,path})=>({id,path}))} windows drives={data.drives}/>)}
  </Panel>;
}
