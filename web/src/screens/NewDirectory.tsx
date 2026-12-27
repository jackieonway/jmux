import { useEffect, useState } from "react";
import type { Translate } from "../app/shell";
import { Icon, Panel } from "../design/kit";
import { read } from "../transport/read";
import "./NewDirectory.css";

type RemoteRoot = {
  id: string;
  host: string;
  path: string;
  label: string;
  available: boolean;
  writable: boolean;
  platform: "windows" | "linux";
};
type Root = { id?: string; path: string; remote?: RemoteRoot; account?: boolean };
export type Selection = {
  cwd: string;
  directoryId?: string;
  rootId?: string;
  remote?: RemoteRoot;
};
type Page = {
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
const drive = (path: string) => /^[a-z]:([\\/]|$)/i.test(path) ? path[0].toUpperCase() + ":\\" : "";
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
  const [reply, setReply] = useState<{ key: string; data?: T; status?: number }>();
  const key = JSON.stringify([url, retry]);
  useEffect(() => {
    setReply(undefined);
    if (!url) return;
    const c = new AbortController();
    const timer = setTimeout(() => {
      read<T>(url, AbortSignal.any([c.signal, AbortSignal.timeout(8000)]))
        .then(data => { if (!c.signal.aborted) setReply({ key, data }); })
        .catch(error => { if (!c.signal.aborted) setReply({ key, status: error?.status }); });
    }, 150);
    return () => { clearTimeout(timer); c.abort(); };
  }, [url, key]);
  return reply?.key === key ? reply : undefined;
}

function directoryUrl(windows: boolean, root: Root | undefined, prefix: string, q = "", page = 0, hidden = false) {
  const params = new URLSearchParams({ prefix, q, page: String(page), hidden: hidden ? "1" : "0" });
  if (root?.id) params.set("rootId", root.id);
  if (root?.remote) return remoteUrl(root.remote.id) + "/directories?" + params;
  if (root?.account) params.set("drive", root.path.slice(0, 2));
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

function ErrorRow({ retry, t, remote, status }: { retry: () => void; t: Translate; remote?: boolean; status?: number }) {
  return <button type="button" role="alert" onClick={retry}>
    <Icon name="refresh" size={17} />
    {remote ? t("远程目录不可用，请检查服务版本和授权 · 重试", "Remote folders unavailable. Check version and permissions · Retry")
      : status === 409 ? t("目录已变化 · 重新读取", "Folder changed · Reload")
      : status === 403 ? t("无权访问此目录 · 重试", "Access denied · Retry")
      : status === 503 ? t("盘符暂时无响应 · 重试", "Drive busy · Retry")
      : status === 404 ? t("盘符离线或无介质 · 重试", "Drive unavailable · Retry")
      : t("读取失败 · 重试", "Could not read directories · Retry")}
  </button>;
}

function Folders({ root: configured, windows, t, back, choose, initialPath, accountHome }: {
  accountHome?: string;
  initialPath?: string;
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
  const account = accountHome !== undefined;
  const [pinned, pin] = useState<string>();
  const volume = account ? drive(prefix) : "";
  const root: Root | undefined = account ? { path: volume, id: pinned, account: true } : configured;
  function move(value: string) {
    if (account) pin(valid && drive(value) === volume ? data?.rootId : undefined);
    setPrefix(value);
    search("");
    paginate(0);
  }
  const inScope = (path: string) => typeof path === "string" && (!root || contains(root.path, path, windows));
  const permitted = account ? !!volume && inScope(prefix) : prefix === "~" || (!!prefix && inScope(prefix));
  const reply = useQuery<{data: Page}>(permitted ? directoryUrl(windows, root, prefix, query, page, hidden) : "", retry);
  const data = reply?.data?.data;
  const home = typeof data?.home === "string" ? data.home : root?.path ?? "";
  const current = typeof data?.current === "string" ? data.current : (prefix === "~" ? home : prefix.startsWith("/") ? prefix : home + "/" + prefix.replace(/^~\//, ""));
  const scoped = windows || !!root?.remote;
  const valid = !!data && typeof data.home === "string" && Array.isArray(data.suggestions) &&
    (!scoped || (typeof data.current === "string" && typeof data.directoryId === "string" && !!data.directoryId && Array.isArray(data.entries))) &&
    (!account || (!!data.rootId && drive(data.home) === volume)) &&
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
    <label className="workspace-path"><span className="sr-only">{t("目录路径", "Directory path")}</span>
      <input value={prefix === "~" ? home || "~" : prefix} onChange={e => move(e.target.value)} autoComplete="off" spellCheck={false} />
    </label>
    <label className="workspace-search">
      <Icon name="search" size={17}/>
      <input type="search" aria-label={t("搜索子目录", "Search folders")} placeholder={t("搜索当前目录", "Search current directory")}
        value={query} onChange={e => { search(e.target.value); paginate(0); }}/>
    </label>
    <div className="workspace-nav">
      <button type="button" disabled={account && !accountHome} onClick={() => move(accountHome ?? "~")}>{t("主目录", "Home")}</button>
      {!windows && (!root || root.path === "/") && <button type="button" onClick={() => move("/")}>{t("根目录 /", "Root /")}</button>}
      <button type="button" disabled={!valid || !parent || !inScope(parent)} onClick={() => parent && move(parent)}>{t("上一级", "Parent")}</button>
      <button type="button" aria-pressed={hidden} onClick={() => { toggle(!hidden); paginate(0); }}>{t("隐藏目录", "Hidden folders")}</button>
    </div>
    <div className="workspace-results" aria-busy={busy} key={JSON.stringify([page, prefix, query, hidden])}>
      {busy ? <p role="status">{t("正在读取目录…", "Loading directories…")}</p>
        : !permitted ? <p role="alert">{t("路径不在所选授权目录内。", "Path outside the selected workspace.")}</p>
        : !valid ? <ErrorRow remote={!!root?.remote} status={account ? reply?.status : undefined} t={t}
          retry={() => { if (account) pin(undefined); refresh(n => n + 1); }}/>
        : entries.length ? entries.map(d => <button type="button" key={d.path} onClick={() => move(d.path)}>
          <Icon name="folder" size={18}/><span>{d.name}</span><Icon name="next" size={16}/>
        </button>) : <p>{t("没有匹配的子目录", "No matching subfolders")}</p>}
    </div>
    <div className="workspace-nav">
      {page > 0 && <button type="button" onClick={() => paginate(page-1)}>{t("上一页", "Previous")}</button>}
      {valid && data?.hasMore && <button type="button" onClick={() => paginate(page+1)}>{t("下一页", "Next")}</button>}
    </div>
    {account && selectable && !parent && <p className="text-sm">{t("选择盘根后，此会话可访问该盘中账号有权读取的项目文件。", "This session can access project files readable by your account on this drive.")}</p>}
    <button type="button" className="primary" disabled={!selectable} onClick={() => {
      if (selectable) choose({cwd: current, directoryId: data?.directoryId, rootId: account ? data.rootId : root?.id, remote: root?.remote});
    }}>{t("使用此目录", "Use this directory")}</button>
  </>;
}

function AccountDrives({ t, choose, initialPath }: {
  t: Translate; choose: (selection: Selection) => void; initialPath?: string;
}) {
  const [current, setCurrent] = useState(initialPath || "");
  const [retry, refresh] = useState(0);
  const reply = useQuery<{data: Page}>("/api/providers/fs/dir-suggestions?view=drives", retry);
  const data = reply?.data?.data;
  if (!reply) return <p role="status">{t("正在读取盘符…", "Loading drives…")}</p>;
  if (!data || !Array.isArray(data.drives) || typeof data.home !== "string") {
    return <ErrorRow t={t} retry={() => refresh(n => n+1)}/>;
  }
  if (current) return <Folders windows t={t} initialPath={current} accountHome={data.home} choose={choose}
    back={() => { setCurrent(""); refresh(n => n+1); }}/>;
  const letters = [...new Set(data.drives.filter(s => typeof s === "string").map(drive).filter(Boolean))].sort();
  return <>
    <div className="workspace-nav">
      <button type="button" disabled={!drive(data.home)} onClick={() => setCurrent(data.home)}>{t("主目录", "Home")}</button>
      <button type="button" onClick={() => refresh(n => n+1)}><Icon name="refresh" size={15}/>{t("刷新盘符", "Refresh drives")}</button>
    </div>
    <h3>{t("选择盘符", "Select a drive")}</h3>
    <div className="workspace-results directory-drives">
      {letters.map(letter => <button type="button" key={letter} aria-label={letter} onClick={() => setCurrent(letter)}>
        <Icon name="folder" size={19}/><span>{letter}</span><Icon name="next" size={16}/>
      </button>)}
    </div>
    {!letters.length && <p role="alert">{t("没有可用的盘符。", "No available drives.")}</p>}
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
  const letters = Array.from(new Set([...(Array.isArray(reported) ? reported : []), ...roots.map(r => r.path)]
    .filter(p => typeof p === "string").map(drive).filter(Boolean))).sort();
  const list = windows ? roots.filter(r => drive(r.path) === volume) : roots;
  const back = () => { setRoot(undefined); setVolume(""); };
  if (root) return <Folders t={t} root={root} windows={windows} back={back} choose={choose}/>;
  if (windows && !volume) return <>
    <h3>{t("选择盘符", "Select a drive")}</h3>
    {probe && !diskPage && <p role="status">{t("正在读取盘符…", "Loading drives…")}</p>}
    {probe && diskPage && !diskPage.data && <ErrorRow remote t={t} retry={() => refresh(n=>n+1)}/>}
    <div className="workspace-results directory-drives">
      {letters.map(letter => {
        const authorized = roots.filter(r => drive(r.path) === letter);
        const full = authorized.find(r => normalized(r.path, true) === normalized(letter, true));
        return <button type="button" key={letter} aria-label={letter} disabled={!authorized.length}
          onClick={() => full ? setRoot(full) : setVolume(letter)}>
          <Icon name="folder" size={19}/><span>{letter}</span>
          <small>{full ? t("可访问", "Available") : authorized.length ? t("部分授权", "Limited") : t("未授权", "Not authorized")}</small>
          {authorized.length > 0 && <Icon name="next" size={16}/>}
        </button>;
      })}
    </div>
    {!letters.length && !probe && <p role="alert">{t("没有可用的盘符。", "No available drives.")}</p>}
  </>;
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

function Remote({ t, choose }: { t: Translate; choose: (s: Selection) => void }) {
  const [host, setHost] = useState("");
  const [retry, refresh] = useState(0);
  const result = useQuery<{workspaces: RemoteRoot[]}>(remoteBase, retry);
  const rows = result?.data?.workspaces;
  if (!result) return <p role="status">{t("正在读取远程主机…", "Loading remote hosts…")}</p>;
  if (!Array.isArray(rows)) return <ErrorRow remote retry={() => refresh(n=>n+1)} t={t}/>;
  const usable = rows.filter(r => r?.available === true && r.writable === true && typeof r.id === "string" && r.id && typeof r.host === "string" && r.host &&
    typeof r.path === "string" && (r.platform === "linux" ? r.path.startsWith("/") : r.platform === "windows" && drive(r.path)));
  const hosts = Array.from(new Set(rows.map(r=>r?.host).filter(name => typeof name === "string" && name)));
  const projects = usable.filter(r => r.host === host);
  return <>
    <label className="directory-host">{t("远程主机", "Remote host")}
      <select value={host} onChange={e => setHost(e.target.value)}>
        <option value="" disabled>{t("请选择主机", "Select a host")}</option>
        {hosts.map(name => {
          const available = usable.some(r => r.host === name);
          return <option key={name} value={name} disabled={!available}>{name}{available ? "" : t(" · 不可创建", " · Unavailable")}</option>;
        })}
      </select>
    </label>
    {!usable.length && <p role="status">{t("没有允许创建任务的远程工作区。请检查连接、服务版本和写入授权。", "No writable remote workspace. Check connectivity, version and permissions.")}</p>}
    {projects.length > 0 && <Roots key={host} t={t} choose={choose} windows={projects[0].platform==="windows"}
      roots={projects.map(remote=>({id:remote.id, path:remote.path, remote}))}/>}
  </>;
}

export function NewDirectory({ t, account, local, windows, remote, initialRemote, initialPath, home, choose, close }: {
  t: Translate; account: boolean; local: boolean; windows: boolean; remote: boolean; initialRemote: boolean; initialPath?: string;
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
      account ? <AccountDrives t={t} choose={choose} initialPath={initialPath}/> :
      home.loading ? <p role="status">{t("正在读取盘符…", "Loading drives…")}</p> :
      !data || !Array.isArray(roots) || roots.some(r => !r || typeof r.path !== "string" || !drive(r.path) || (data.roots && !r.id)) ? <ErrorRow retry={home.retry} t={t}/> :
      <Roots t={t} choose={choose} roots={roots.map(({id,path})=>({id,path}))} windows drives={data.drives}/>)}
  </Panel>;
}
