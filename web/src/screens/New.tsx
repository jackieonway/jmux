import { ReferenceTags, useDraftReferences } from "../features/references";
import { canStartTask, hasTerminal } from "../transport/read";
import { blockedTaskCommand, validSkills } from "../features/input";
import { Suggestions } from "../features/Suggestions";
import { codexCliMissing, terminalLimitMessage } from "../features/terminalSources";
import { Icon } from "../design/kit";
import { useState, useEffect, useRef } from "react";
import { Panel } from "../design/kit";
import type { Translate } from "../app/shell";
import { headers } from "../transport/task";
import { read, type Server } from "../transport/read";
export type Menu = {
  open: (key: string) => void;
  panel?: string;
  back: () => void;
};
export function NewSession({
  t,
  server,
  menu,
  go,
  terminalCwd,
}: {
  t: Translate;
  server: Server;
  menu: Menu;
  go: (path: string, replace?: boolean) => void;
  terminalCwd?: string;
}) {
  const windows = server.platform === "windows";
  const terminalOnly = terminalCwd !== undefined;
  const taskMode = !terminalOnly && !!server.capabilities.taskWrite;
  const available = (cli:string) => cli === "codex" && taskMode
    ? canStartTask(server) : hasTerminal(server, cli);
  const { claudeChat, fileRead } = server.capabilities;
  const codexControl = server.capabilities.codexControl && server.capabilities.taskModels;
  const [created, finish] = useState<{id: string; kind: string}>();
  useEffect(() => {
    if (!created || menu.panel) return;
    const id = encodeURIComponent(created.id);
    if (created.kind === "codex") go("codex-task/" + id, true);
    else go("dedicated/" + id + (form.cli === "codex" || !claudeChat ? "/terminal" : ""), true);
  }, [created, menu.panel]);
  const allowed = !!server.capabilities.terminalWrite;
  const [form, edit] = useState({
    cli: terminalOnly || available("codex") || !available("claude") ? "codex" : "claude",
    cwd: windows || terminalCwd === "~" ? undefined : terminalCwd,
    directoryId: undefined as string | undefined,
    name: terminalOnly ? "codex-terminal" : "",
    permission: "restricted",
    model: "",
    effort: "",
    prompt: "",
  });
  const task = taskMode && form.cli === "codex";
  const [launchError,setLaunchError] = useState("");
  const [cursor,setCursor] = useState(0);
  const promptInput = useRef<HTMLTextAreaElement>(null);
  const [selectedSkills,setSelectedSkills] = useState<{id:string;name:string}[]>([]);
  const [models, setModels] = useState<{model: string; displayName?: string; efforts: string[]; default?: boolean; defaultEffort?: string}[]>([]);
  const [modelError, setModelError] = useState(false);
  const [modelStale, setModelStale] = useState(false);
  const [modelRetry, refreshModels] = useState(0);
  function chooseModel(model: string, effort = "") {
    setModelStale(false);
    edit(previous => ({...previous, model, effort}));
  }
  useEffect(() => {
    const c = new AbortController();
    setModels([]); setModelError(false);
    if (!allowed || !available(form.cli) || (!codexControl && form.cli === "codex")) return;
    const url = form.cli === "codex" ? "/api/providers/models" : "/api/jmux/claude/models";
    read<{models: {model?: string; value?: string; displayName?: string; efforts?: string[]; default?: boolean; defaultEffort?: string}[]}>(url, c.signal)
      .then(r => { if (c.signal.aborted) return; setModelError(!r.models?.length); setModels((r.models || []).flatMap(m => { const model = m.model || m.value; return model ? [{model, displayName: form.cli === "claude" ? m.displayName : undefined, efforts: m.efforts ?? (form.cli === "claude" ? ["low", "medium", "high", "xhigh", "max"] : []), default: m.default ?? (model === "default"), defaultEffort: m.defaultEffort}] : []; })); })
      .catch(() => { if (!c.signal.aborted) setModelError(true); });
    return () => c.abort();
  }, [form.cli,allowed,codexControl,server.providers,modelRetry]);
  type Directory = {name:string;path:string};
  type Workspace = {id:string; path:string};
  type DirectoryPage = {home:string;roots?:Workspace[];rootId?:string;suggestions:string[];hasMore?:boolean;exact?:boolean;current?:string;parent?:string|null;entries?:Directory[];directoryId?:string};
  const [page,setPage] = useState<DirectoryPage>();
  const [roots,setRoots] = useState<Workspace[]>([]);
  const [selectedRoot,setSelectedRoot] = useState<string>();
  const rootId = selectedRoot ?? roots[0]?.id;
  const [homeId,setHomeId] = useState<string>();
  const [dirs, show] = useState<Directory[]>([]),
    [state, set] = useState<"ready" | "busy" | "invalid" | "exited" | "unknown">("ready");
  const locked = useRef(false),
    [life] = useState(() => new AbortController());
  useEffect(() => () => life.abort(), [life]);
  const [dirState, setDirState] = useState<"loading" | "error" | "ready">("loading");
  const [home, setHome] = useState("");
  const [hidden, setHidden] = useState(false);
  const [dirPage, setDirPage] = useState(0);
  const [hasMore, setMore] = useState(false);
  const [validated, setValidated] = useState("");
  const [retry, reload] = useState(0);
  const cwd = form.cwd ?? home;
  const directoryId = form.cwd ? form.directoryId : homeId;
  const references=useDraftReferences(form.prompt);
  const ready = !!cwd && available(form.cli) && (!windows || !!directoryId);
  const blockedCommand = task && blockedTaskCommand(form.prompt, server.capabilities.taskGoal);
  const canCreate = ready && references.expanded.length <= 16000 && !modelStale && !blockedCommand && validSkills(selectedSkills.map(s=>s.id));
  const folderName = cwd.split(/[\\/]/).filter(Boolean).at(-1) || "";
  const name = form.name.trim() || (/^[\p{L}\p{N}][\p{L}\p{N}_. -]{0,63}$/u.test(folderName) && !/^company$/i.test(folderName) ? folderName : form.cli);
  const missingGoal = task && !blockedCommand && form.prompt.trim()==="/goal";
  useEffect(() => {
    setSelectedSkills([]); setLaunchError("");
    if (references.refs.length) {
      const plain=references.refs.slice().reverse().reduce((text,r)=>text.slice(0,r.start)+text.slice(r.start+r.label.length),form.prompt);
      references.setRefs([]);
      edit(previous=>({...previous,prompt:plain}));
    }
  }, [cwd,directoryId,form.cli]);
  const [browse, setBrowse] = useState("~");
  const [query, search] = useState("");
  const browsing = menu.panel === "directory";
  const prefix = browsing ? browse : "~";
  function move(path: string) { setBrowse(path); search(""); setDirPage(0); }
  function changeRoot(id:string) {
    const root = roots.find(item => item.id === id);
    if (!root || id === rootId) return;
    setSelectedRoot(id);
    edit(previous => ({...previous, cwd:undefined, directoryId:undefined}));
    setHome(root.path);
    setHomeId(undefined);
    setPage(undefined);
    setDirState("loading");
    setValidated("");
    move("~");
  }
  useEffect(() => {
    if (!allowed) return;
    setPage(undefined); show([]); setMore(false); setDirState("loading");
    const c = new AbortController();
    const timer = setTimeout(async () => {
      try {
        const params = new URLSearchParams({prefix,...(windows ? {} : {scope:"account"}),q:browsing ? query : "",page:String(dirPage),hidden:hidden ? "1" : "0"});
        if (selectedRoot) params.set("rootId",selectedRoot);
        const {data} = await read<{data:DirectoryPage}>(
          `/api/providers/fs/dir-suggestions?${params}`, AbortSignal.any([c.signal,AbortSignal.timeout(8000)]));
        if (!Array.isArray(data?.suggestions) || typeof data.home !== "string") throw Error();
        if (c.signal.aborted) return;
        if (windows && (!data.current || !data.directoryId || !Array.isArray(data.entries))) throw Error();
        if (selectedRoot && data.rootId !== selectedRoot) throw Error();
        if (data.roots !== undefined) {
          if (!Array.isArray(data.roots) || !data.roots.some(r => r.id === data.rootId && r.path === data.home)) throw Error();
          setRoots(data.roots);
        }
        setPage(data);
        if (prefix === "~") setHomeId(data.directoryId);
        setHome(data.home);
        setValidated(data.exact === false ? "" : prefix);
        show(data.entries ?? data.suggestions.map(path=>({path,name:path.split("/").at(-1) || path})));
        setMore(!!data.hasMore); setDirState("ready");
      } catch { if (!c.signal.aborted) setDirState("error"); }
    }, 150);
    return () => {clearTimeout(timer); c.abort();};
  }, [prefix, browsing, query, allowed, hidden, dirPage, retry, windows, selectedRoot]);
  const absolute = windows ? page?.current ?? "" : browse.startsWith("/") ? browse : home && (browse === "~" ? home : `${home}/${browse.replace(/^~\//, "")}`);
  const current = absolute.replace(/\/+/g, "/").replace(/\/+$/, "");
  const parent = windows ? page?.parent : current ? current.slice(0, current.lastIndexOf("/")) || "/" : undefined;
  async function create() {
    if (locked.current || !allowed || !canCreate || missingGoal) return;
    locked.current = true;
    setLaunchError("");
    set("busy");
    menu.back();
    try {
      const r = await fetch("/api/providers/dedicated", {
        method: "POST",
        signal: AbortSignal.any([life.signal, AbortSignal.timeout(45000)]),
        headers: headers(server),
        redirect: "error",
        body: JSON.stringify({
          ...form,
          prompt:references.expanded,
          name, cwd, rootId, directoryId,
          kind: task ? "codex" : "terminal",
          skillIds: task ? selectedSkills.map(s=>s.id) : undefined,
          fullAccess: form.permission === "full",
          operationId: crypto.randomUUID(),
        }),
      });
      if (r.status === 401) {
        window.dispatchEvent(new Event("jmux:revoked"));
        return;
      }
      if (r.status === 409 || r.status === 503) {
        const reason = await r.json();
        if (reason.code === "MODEL_UNAVAILABLE") {
          setModelStale(true);
          refreshModels(n=>n+1);
        }
        else if (reason.code === "PTY_LIMIT_REACHED") setLaunchError(terminalLimitMessage(t,reason));
        else if (reason.code === "CODEX_CLI_NOT_FOUND") setLaunchError(codexCliMissing(t));
        else if (reason.code === "WORKSPACE_CHANGED") setLaunchError(t("目录已变化，请重新选择。","Folder changed. Select it again."));
        else if (reason.code === "CLI_NOT_FOUND" || reason.code === "PTY_START_FAILED") setLaunchError(t("启动失败，请检查主机控制台和所选 CLI。","Check the host console and CLI."));
        else if (reason.code !== "CLAUDE_STARTUP_EXIT") throw Error();
        locked.current=false;
        set(reason.code === "CLAUDE_STARTUP_EXIT" ? "exited" : "ready");
        return;
      }
      if (r.status === 400 || r.status === 403) {
        locked.current = false;
        set("invalid");
        return;
      }
      if (r.status !== 201) throw Error();
      const { data } = await r.json();
      if (!data?.id || (data.kind && (data.kind === "codex") !== task) ||
          (server.capabilities.contractVersion && data.kind !== (task ? "codex" : "terminal"))) throw Error();
      if (!life.signal.aborted) finish({id:data.id, kind:data.kind || "dedicated"});
    } catch {
      if (!life.signal.aborted) set("unknown");
    }
  }
  const restricted =
    form.permission === "restricted"
      ? t("受限 · Codex 只读 / Claude 计划", "Restricted · read-only / plan")
      : form.permission === "full" ? t("完全访问 · 跳过沙箱与审批", "Full access · bypass sandbox and approvals") : t("CLI 默认权限", "CLI defaults");
  return (
    <main className="launch-workspace p-4">
      {browsing && <Panel sheet className="workspace-browser" label={t("选择工作目录", "Choose working directory")} close={menu.back}>
        <header><h2>{t("选择工作目录", "Choose working directory")}</h2><button type="button" aria-label={t("关闭", "Close")} onClick={menu.back}>×</button></header>
        {roots.length > 1 && <label className="workspace-path">
          {t("工作区", "Workspace")}
          <select className="w-full min-w-0" value={rootId} onChange={event => changeRoot(event.target.value)}>
            {roots.map(root => <option key={root.id} value={root.id}>{root.path}</option>)}
          </select>
        </label>}
        <label className="workspace-path"><span className="sr-only">{t("目录路径", "Directory path")}</span><input value={browse === "~" ? (home || "~") : browse} onChange={e => move(e.target.value)} autoComplete="off" spellCheck={false} /></label>
        <label className="workspace-search"><Icon name="search" size={17} /><input type="search" aria-label={t("搜索子目录", "Search folders")} placeholder={t("搜索当前目录", "Search current directory")} value={query} onChange={e => {search(e.target.value);setDirPage(0);}} /></label>
        <div className="workspace-nav"><button type="button" onClick={() => move("~")}>{t("主目录", "Home")}</button><button type="button" disabled={!parent} onClick={() => parent && move(parent)}>{t("上一级", "Parent")}</button><button type="button" aria-pressed={hidden} onClick={() => {setHidden(!hidden);setDirPage(0);}}>{t("隐藏目录", "Hidden folders")}</button></div>
        <div className="workspace-results" aria-busy={dirState === "loading"}>
          {dirState === "loading" ? <p role="status">{t("正在读取目录…", "Loading directories…")}</p> : dirState === "error" ? <button type="button" role="alert" onClick={() => reload(n=>n+1)}>{t("读取失败 · 重试", "Could not read directories · Retry")}</button> : dirs.length ? dirs.map(d => <button type="button" key={d.path} onClick={() => move(d.path)}><Icon name="folder" size={18}/><span>{d.name}</span><Icon name="next" size={16}/></button>) : <p>{t("没有匹配的子目录", "No matching subfolders")}</p>}
        </div>
        <div className="workspace-nav">{dirPage > 0 && <button type="button" onClick={() => setDirPage(dirPage-1)}>{t("上一页", "Previous")}</button>}{hasMore && <button type="button" onClick={() => setDirPage(dirPage+1)}>{t("下一页", "Next")}</button>}</div>
        <button type="button" className="primary" disabled={!absolute || dirState !== "ready" || validated !== prefix} onClick={() => {edit(previous => ({...previous,cwd:absolute,directoryId:page?.directoryId})); menu.back();}}>{t("使用此目录", "Use this directory")}</button>
      </Panel>}
      {!allowed && (
        <p role="alert">{t("未启用终端控制", "Terminal control disabled")}</p>
      )}
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (allowed && canCreate && !missingGoal && !locked.current) {
            set("ready");
            menu.open("create");
          }
        }}
      >
        <fieldset
          className="fields launch"
          disabled={!allowed || state === "busy" || state === "unknown"}
        >
          {terminalOnly ? <>
            <h2>{t("新建独立 Codex 终端", "New standalone Codex terminal")}</h2>
            <p>{t("启动新的 Codex CLI，不会接管当前任务或发送对话内容。", "Starts a new Codex CLI without attaching to the task or sending its messages.")}</p>
          </> : <div role="group" aria-label={t("提供方", "Provider")}>
            <h2>{t("选择提供方", "Select a provider")}</h2>
            <div className="providers">
              {["claude", "codex"].map((cli) => (
                <button
                  key={cli}
                  disabled={!available(cli)}
                  type="button"
                  aria-pressed={form.cli === cli}
                  onClick={() => { setModelStale(false); edit({ ...form, cli, model: "", effort: "" }); }}
                >
                  <span className="logo">
                    <Icon name={cli === "claude" ? "terminal" : "code"} />
                  </span>
                  <strong>{cli === "claude" ? "Claude" : "Codex"}</strong>
                  <small>{!available(cli) ? t(cli === "codex" && taskMode ? "任务服务不可用" : "未安装","Unavailable") : cli === "claude" ? "Anthropic" : "OpenAI"}</small>
                </button>
              ))}
            </div>
          </div>}
          {taskMode && !canStartTask(server) && hasTerminal(server, "codex") &&
            <button type="button" onClick={() => go("new/codex-terminal")}>
              {t("新建独立 Codex 终端", "New standalone Codex terminal")}
            </button>}
          <label>
            {t("名称", "Name")}
            <input
              required={!task}
              maxLength={64}
              placeholder={task ? name : "project-01"}
              value={form.name}
              onChange={(e) => edit({ ...form, name: e.target.value })}
            />
          </label>
          <div className="workspace-field">
            <strong>{t("工作目录", "Working directory")}</strong>
            <button type="button" aria-label={t("选择目录", "Choose a directory")} onClick={() => { move(cwd || "~"); menu.open("directory"); }}>
              <Icon name="folder" size={18} /><span>{cwd || t("选择目录", "Choose a directory")}</span><Icon name="next" size={16} />
            </button>
          </div>
          <div className="initial-prompt">
            <label>
              {t("初始提示", "Initial prompt")}
              <textarea
                ref={promptInput}
                maxLength={16000}
                placeholder={terminalOnly || (!task && !fileRead) ? t("可选，作为启动参数发送","Optional CLI prompt")
                  : [t("$ 技能", "$ skills"), (!task || server.capabilities.taskGoal) && t("/ 命令", "/ commands"), fileRead && t("@ 文件", "@ files")].filter(Boolean).join(" · ")}
                value={form.prompt}
                onSelect={e=>setCursor(e.currentTarget.selectionStart)}
                onChange={e=>{
                  const prompt=e.target.value;
                  setLaunchError("");
                  references.edit(prompt);
                  edit({...form,prompt});
                  setCursor(e.target.selectionStart);
                  setSelectedSkills(old=>old.filter(s=>prompt.split(/\s+/).includes("$"+s.name)));
                }}
              />
            </label>
            <ReferenceTags refs={references.refs} text={form.prompt} label={t("移除引用","Remove reference")} disabled={state==="busy"} remove={next=>{
              references.setRefs(next.refs);
              edit({...form,prompt:next.text});
              setCursor(next.cursor);
              requestAnimationFrame(()=>promptInput.current?.setSelectionRange(next.cursor,next.cursor));
            }}/>
            {references.expanded.length>16000 && <small role="alert">{t("展开引用后内容过长。","Prompt too long after expanding references.")}</small>}
            {!terminalOnly && (task || fileRead) && ready && !menu.panel && <Suggestions references={references.refs}
              view={{id:"new",cwd,fileRead}} initial={{cli:form.cli,server,rootId,directoryId}}
              commands={!task || !!server.capabilities.taskGoal}
              value={form.prompt} cursor={cursor} t={t}
              pick={(start,end,item)=>{
                const before=form.prompt.slice(0,start);
                let value=item.value;
                if (!windows && item.directory) value="@"+item.value.slice(1).trimEnd().replace(/\/?$/, "/");
                if (item.skill && form.cli==="claude" && !before.trim()) value="/"+item.skill.name+" ";
                if (item.skill && task) {
                  const skill=item.skill;
                  const next=[...selectedSkills.filter(s=>s.name!==skill.name && s.id!==skill.id),skill];
                  if (next.length > 8) {
                    setLaunchError(t("最多选择 8 项技能，请先移除一项。","Choose up to 8 skills. Remove one first."));
                    return;
                  }
                  setLaunchError("");
                  setSelectedSkills(next);
                }
                const next=references.select(start,end,value,item.directory);
                const pos=next.cursor;
                edit({...form,prompt:next.text});
                setCursor(pos);
                requestAnimationFrame(()=>{
                  promptInput.current?.focus({preventScroll:true});
                  promptInput.current?.setSelectionRange(pos,pos);
                });
              }}/>}
            {missingGoal && <small role="alert">{t("请在 /goal 后填写目标。","Enter an objective after /goal.")}</small>}
            {blockedCommand && <small role="alert">{t("当前服务未启用这条命令。","This command is disabled on the server.")}</small>}
          </div>
          {(form.cli === "claude" || codexControl || models.length > 0) && <>
          <label>
            {t("模型", "Model")}{models.length > 0 && ` (${models.length})`}
            <select value={form.model} onChange={(e) => chooseModel(e.target.value)}>
              {form.model && !models.some(m=>m.model===form.model) && <option value={form.model} disabled>{form.model}</option>}
              <option value="">{t("CLI 默认", "CLI default")}{models.find(m => m.default) ? ` · ${models.find(m => m.default)?.model}` : ""}</option>
              {models.map(m => <option key={m.model} value={m.model}>{m.displayName || m.model}</option>)}
            </select>
          </label>
          <label>
            {t("思考强度", "Reasoning effort")}
            <select value={form.effort} onChange={(e) => chooseModel(form.model,e.target.value)}>
              <option value="">{t("默认强度", "Default effort")}</option>
              {(models.find(m => m.model === form.model || (!form.model && m.default))?.efforts || (form.cli === "claude" ? ["low", "medium", "high", "xhigh", "max"] : [])).map(e => <option key={e} value={e}>{e === "ultra" ? "Ultra" : e}</option>)}
              {!models.find(m => m.model === form.model || (!form.model && m.default))?.efforts.includes("ultra") && <option disabled value="ultra">Ultra · {t("不支持", "Unavailable")}</option>}
            </select>
          </label>
          </>}
          {modelStale && <div role="alert">
            {t("模型或强度已失效，草稿已保留。请重新选择。","Model or effort unavailable. Draft kept. Choose again.")}
            <button type="button" onClick={()=>chooseModel("")}>{t("使用默认模型","Use default model")}</button>
          </div>}
          {modelError && <p role="status">{t("模型列表暂不可用，可使用 CLI 默认模型。", "Model list unavailable; CLI default remains available.")}</p>}
          <label>
            {t("权限", "Permissions")}
            <select
              value={form.permission}
              onChange={(e) => edit({ ...form, permission: e.target.value })}
            >
              <option value="restricted">{t("受限", "Restricted")}</option>
              <option value="default">
                {t("CLI 默认权限", "CLI defaults")}
              </option>
              <option value="full">{t("完全访问", "Full access")}</option>
            </select>
          </label>
          {launchError && <p role="alert">{launchError}</p>}
          <button className="primary" disabled={!canCreate || missingGoal}>
            {task ? t("创建 Codex 任务","Create Codex task") : t("创建专用会话", "Create dedicated session")}
          </button>
        </fieldset>
      </form>
      {menu.panel === "create" && (
        <Panel close={menu.back} label={t("确认创建", "Confirm creation")}>
          <div className="fields">
            <h2>
              {form.cli} · {name}
            </h2>
            <p>
              {cwd} · {restricted} ·{" "}
              {form.model || t("默认模型", "Default model")} · {form.effort || t("默认强度", "Default effort")}
            </p>
            <p>
              {t(
                task ? form.prompt.trim() ? "会创建 Codex 任务并提交初始提示。" : "会创建空白 Codex 任务，等待你发送第一条消息。" : "会启动独立终端进程；断开不会结束进程。",
                task ? form.prompt.trim() ? "Creates a Codex task and submits your prompt." : "Creates a blank Codex task without sending a message." : "Starts a dedicated terminal process; disconnecting leaves it running.",
              )}
            </p>
            {!task && server.capabilities.terminalRecovery === false && <p>{t("主机退出、升级或注销后，终端将结束。","Exiting, upgrading or signing out ends these terminals.")}</p>}
            {form.permission === "full" && <p role="alert">{t("完全访问允许 CLI 以当前账号权限修改工作区外的文件并运行命令。","Full access allows commands and changes outside the workspace with your account permissions.")}</p>}
            {state === "ready" && (
              <button className="primary" onClick={create}>
                {t("确认创建", "Confirm creation")}
              </button>
            )}

            <button
              onClick={() => {
                if (state === "invalid") set("ready");
                menu.back();
              }}
            >
              {t("返回", "Back")}
            </button>
          </div>
        </Panel>
      )}
      {state === "exited" && <p role="alert">{t("Claude 启动后立即退出。请检查 JMux 服务使用的 Claude 登录状态、网关和网络连接后重试。", "Claude exited during startup. Check the JMux service’s Claude sign-in, gateway and network, then retry.")}</p>}
      {state === "invalid" && (
        <p role="alert">
          {t(
            "创建被拒绝，请检查名称、工作目录路径和权限。",
            "Rejected. Check the name, working directory and permissions.",
          )}
        </p>
      )}
      {(state === "busy" || state === "unknown") && (
        <p role="status">
          {state === "busy"
            ? t("创建中", "Creating")
            : t(
                task ? "结果未知，请先查看 Codex 任务列表。" : "结果未知，请先查看终端列表。",
                task ? "Unknown result. Check Codex tasks first." : "Unknown result. Check terminal list first.",
              )}
        </p>
      )}
      {state === "unknown" && (
        <button onClick={() => go(task ? "codex" : "list", true)}>
          {task ? t("查看 Codex 任务列表", "Check Codex tasks") : t("查看终端列表", "Check terminal list")}
        </button>
      )}
    </main>
  );
}
