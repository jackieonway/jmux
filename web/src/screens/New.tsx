import { restoreCursor, ReferenceTags, useDraftReferences } from "../features/references";
import { canStartTask, hasTerminal } from "../transport/read";
import { blockedTaskCommand, validSkills } from "../features/input";
import { Suggestions } from "../features/Suggestions";
import { codexCliMissing, terminalLimitMessage } from "../features/terminalSources";
import { Icon } from "../design/kit";
import type { ProjectTarget } from "../app/navigation";
import { NewDirectory, projectDirectory, remoteUrl, useLocalHome, useProjectFolder, type ProjectLaunch, type Selection } from "./NewDirectory";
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
  project,
  shortcut,
}: {
  t: Translate;
  server: Server;
  menu: Menu;
  go: (path: string, replace?: boolean) => void;
  terminalCwd?: string;
  project?: ProjectLaunch;
  shortcut?: ProjectTarget;
}) {
  const windows = server.platform === "windows";
  const terminalOnly = terminalCwd !== undefined;
  const taskMode = !terminalOnly && !!server.capabilities.taskWrite;
  const localAllowed = !!server.capabilities.terminalWrite;
  const allowRemote = !terminalOnly && server.capabilities.remoteCodex === true;
  const [projectIndex, pickProjectRoot] = useState(0);
  const target = project?.roots[projectIndex];
  const allowed = project
    ? !!target && !!server.capabilities.taskWrite && (target.remote ? allowRemote && target.remote.writable : localAllowed && canStartTask(server))
    : localAllowed || allowRemote;
  const localAvailable = (cli:string) => localAllowed && (cli === "codex" && taskMode
    ? canStartTask(server) : hasTerminal(server, cli));
  const [manualSelection, select] = useState<Selection>();
  const home = useLocalHome(localAllowed, windows);
  const projectFolder = useProjectFolder(allowed ? target : undefined, windows, home);
  const selection = project ? projectFolder.selection : manualSelection;
  const remote = selection?.remote ?? target?.remote;
  const [probe, setProbe] = useState<"checking" | "ready" | "missing" | "error">("checking");
  const canProbe = allowRemote && localAllowed && !!remote?.writable && remote.available && remote.kind !== "wsl-unc";
  useEffect(() => {
    if (!remote || !canProbe) return;
    const c = new AbortController();
    setProbe("checking");
    read<{available:boolean}>(remoteUrl(remote.id) + "/claude", AbortSignal.any([c.signal, AbortSignal.timeout(22000)]))
      .then(result => { if (!c.signal.aborted) setProbe(result.available === true ? "ready" : result.available === false ? "missing" : "error"); })
      .catch(() => { if (!c.signal.aborted) setProbe("error"); });
    return () => c.abort();
  }, [remote?.id,canProbe]);
  const available = (cli:string) => remote && cli === "claude"
    ? canProbe && probe === "ready" : localAvailable(cli) || (cli === "codex" && allowRemote);
  const projectHome = shortcut && !shortcut.workspaceId && windows && localAllowed ? home : undefined;
  const [locating, locate] = useState(!!shortcut);
  const [projectError, setProjectError] = useState(false);
  useEffect(() => {
    if (!shortcut || !locating || projectHome?.loading) return;
    const c = new AbortController();
    projectDirectory(shortcut, windows, projectHome?.page, AbortSignal.any([c.signal, AbortSignal.timeout(25000)]))
      .then(next => { if (!c.signal.aborted) select(next); })
      .catch(() => { if (!c.signal.aborted) setProjectError(true); })
      .finally(() => { if (!c.signal.aborted) locate(false); });
    return () => c.abort();
  }, [locating, shortcut?.cwd, shortcut?.workspaceId, windows, projectHome?.page, projectHome?.loading]);
  const { claudeChat, fileRead } = server.capabilities;
  const codexControl = server.capabilities.codexControl && server.capabilities.taskModels;
  const [created, finish] = useState<{id: string; kind: string; workspaceId?: string}>();
  useEffect(() => {
    if (!created || menu.panel) return;
    const id = encodeURIComponent(created.id);
    if (created.kind === "remote" && created.workspaceId) go("codex-remote/" + encodeURIComponent(created.workspaceId) + "/" + id, true);
    else if (created.kind === "codex") go("codex-task/" + id, true);
    else go("dedicated/" + id + (created.workspaceId || form.cli === "codex" || !claudeChat ? "/terminal" : ""), true);
  }, [created, menu.panel]);
  const [form, edit] = useState({
    cli: project || shortcut || terminalOnly || available("codex") || !available("claude") ? "codex" : "claude",
    name: terminalOnly ? "codex-terminal" : "",
    permission: "restricted",
    model: "",
    effort: "",
    prompt: "",
  });
  const local = localAvailable(form.cli);
  const remoteClaude = !!remote && form.cli === "claude";
  const remoteAllowed = allowRemote && (form.cli === "codex" || localAllowed);
  const needsRemote = remoteAllowed && !local;
  const task = form.cli === "codex" && (taskMode || !!remote || needsRemote);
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
    if (locating || (remoteClaude && probe !== "ready")) return;
    if (remote ? !remoteAllowed : !local || (!codexControl && form.cli === "codex")) return;
    const url = remote ? remoteUrl(remote.id) + (remoteClaude ? "/models?cli=claude" : "/models") : form.cli === "codex" ? "/api/providers/models" : "/api/jmux/claude/models";
    read<{models: {model?: string; value?: string; displayName?: string; efforts?: string[]; default?: boolean; defaultEffort?: string}[]}>(url, c.signal)
      .then(r => { if (c.signal.aborted) return; setModelError(!r.models?.length); setModels((r.models || []).flatMap(m => { const model = m.model || m.value; return model ? [{model, displayName: form.cli === "claude" ? m.displayName : undefined, efforts: m.efforts ?? (form.cli === "claude" ? ["low", "medium", "high", "xhigh", "max"] : []), default: m.default ?? (model === "default"), defaultEffort: m.defaultEffort}] : []; })); })
      .catch(() => { if (!c.signal.aborted) setModelError(true); });
    return () => c.abort();
  }, [form.cli,local,remoteAllowed,remote?.id,codexControl,server.providers,modelRetry,locating,remoteClaude && probe]);
  const [state, set] = useState<"ready" | "busy" | "invalid" | "exited" | "unknown">("ready");
  const locked = useRef(false),
    [life] = useState(() => new AbortController());
  useEffect(() => () => life.abort(), [life]);
  const [staleDirectory, markStale] = useState(false);
  const localHome = terminalCwd && terminalCwd !== "~" ? terminalCwd : home.page?.home;
  const cwd = selection?.cwd ?? target?.path ?? (windows || needsRemote || shortcut ? "" : localHome ?? "");
  const { rootId, directoryId } = selection ?? {};
  const references = useDraftReferences(form.prompt, !!remote);
  const commands = !task || !!server.capabilities.taskGoal;
  const suggestions = !terminalOnly && !remoteClaude && remote?.kind !== "wsl-unc" && (task || fileRead);
  const ready = !staleDirectory && !!cwd && (remote
    ? remoteAllowed && available(form.cli) && remote.available && remote.writable && !!directoryId
    : local && (!windows || !!directoryId));
  const blockedCommand = task && blockedTaskCommand(form.prompt, commands);
  const canCreate = ready && !modelStale && !blockedCommand &&
    references.expanded.length <= 16000 && validSkills(selectedSkills.map(s=>s.id));
  const folderName = cwd.split(/[\\/]/).filter(Boolean).at(-1) || "";
  const name = form.name.trim() || (/^[\p{L}\p{N}][\p{L}\p{N}_. -]{0,63}$/u.test(folderName) && !/^company$/i.test(folderName) ? folderName : form.cli);
  const missingGoal = task && !blockedCommand && form.prompt.trim()==="/goal";
  const browsing = menu.panel === "directory";
  const drafts = useRef(new Map<string | undefined, string>());
  function selectTarget(next: Selection | undefined, cli = form.cli) {
    const switched = next?.remote?.id !== remote?.id;
    const changeProvider = cli !== form.cli;
    const changed = switched || changeProvider || next?.cwd !== cwd || next?.directoryId !== directoryId || next?.rootId !== rootId;
    if (next?.remote !== remote) setProbe("checking");
    select(next);
    if (next) setProjectError(false);
    markStale(false);
    setLaunchError("");
    set("ready");
    if (!changed) return;
    const plain = references.refs.slice().reverse().reduce(
      (text,r) => text.slice(0,r.start) + text.slice(r.start+r.label.length), form.prompt);
    // 各远端独立保存文本，文件位置、技能、权限和模型均绑定原始来源。
    if (switched) drafts.current.set(remote?.id, plain);
    const prompt = switched ? drafts.current.get(next?.remote?.id) ?? "" : plain;
    references.setRefs([]);
    setSelectedSkills([]);
    setCursor(prompt.length);
    if (switched || changeProvider) {
      setModels([]);
      setModelStale(false);
      setModelError(false);
    }
    edit(previous => ({
      ...previous, cli, prompt,
      ...(switched || changeProvider ? {model:"", effort:"", permission:"restricted"} : {}),
    }));
  }
  async function create() {
    if (locked.current || !allowed || !canCreate || missingGoal) return;
    locked.current = true;
    setLaunchError("");
    set("busy");
    menu.back();
    try {
      const r = await fetch(remote ? remoteUrl(remote.id) + "/start" : "/api/providers/dedicated", {
        method: "POST",
        signal: AbortSignal.any([life.signal, AbortSignal.timeout(45000)]),
        headers: headers(server),
        redirect: "error",
        body: JSON.stringify(remote ? {
          cli: remoteClaude ? "claude" : undefined,
          operationId: crypto.randomUUID(), cwd, directoryId, name,
          prompt: references.expanded, permission: form.permission, fullAccess: form.permission === "full",
          skillIds: selectedSkills.length ? selectedSkills.map(s=>s.id) : undefined,
          model: form.model, effort: form.effort,
        } : {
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
      if (remote && [400,403,404,409,503].includes(r.status)) {
        const reason = await r.json().catch(() => null);
        if (remoteClaude && reason?.code === "CLI_NOT_FOUND") {
          setProbe("missing");
          setLaunchError(t("远程主机未找到 Claude。", "Claude was not found on the remote host."));
        } else if (reason?.code === "PTY_LIMIT_REACHED") {
          setLaunchError(terminalLimitMessage(t,reason));
        } else if (reason?.code === "MODEL_UNAVAILABLE" || reason?.code === "CLAUDE_MODELS_FAILED") {
          setModelStale(true);
          refreshModels(n=>n+1);
        } else if (reason?.code === "SKILL_CHANGED") {
          setSelectedSkills([]);
          setLaunchError(t("技能已变化，请重新选择。", "Skills changed. Select again."));
        } else {
          markStale(true);
          setLaunchError(t("远程创建被拒绝，请检查主机、目录和授权后重新选择。", "Remote creation rejected. Check the host, folder and permissions, then reselect."));
        }
        locked.current = false;
        set("ready");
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
        else if (reason.code === "WORKSPACE_CHANGED") {
          markStale(true);
          setLaunchError(t("目录已变化，请重新选择。","Folder changed. Select it again."));
        }
        else if (reason.code === "CLI_NOT_FOUND") setLaunchError(t("主机未找到所选 CLI，请检查安装路径。","Selected CLI not found. Check its installation path."));
        else if (reason.code === "PTY_START_FAILED") setLaunchError(t("终端启动失败，请检查主机控制台和所选 CLI。","Terminal failed to start. Check the host console and CLI."));
        else if (reason.code === "PTY_STARTUP_EXIT") setLaunchError(t("CLI 在启动时退出，请检查登录状态和网络连接。","CLI exited during startup. Check sign-in and network connectivity."));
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
      if (remote) {
        if (data?.kind !== (remoteClaude ? "terminal" : "remote") || data.workspaceId !== remote.id || typeof data.id !== "string" || !data.id) throw Error();
        if (!life.signal.aborted) finish({id:data.id, kind:data.kind, workspaceId:remote.id});
        return;
      }
      if (!data?.id || (data.kind && (data.kind === "codex") !== task) ||
          (server.capabilities.contractVersion && data.kind !== (task ? "codex" : "terminal"))) throw Error();
      if (!life.signal.aborted) finish({id:data.id, kind:data.kind || "dedicated"});
    } catch {
      if (!life.signal.aborted) set("unknown");
    }
  }
  const claudeStatus = !localAllowed ? t("终端控制已关闭","Terminal control disabled")
    : !remote ? hasTerminal(server,"claude") ? "Anthropic" : allowRemote ? t("本机未找到 · 可选远程目录检测","Choose a remote folder to check") : t("未找到 CLI","CLI not found")
    : !canProbe ? t("不可用","Unavailable")
    : probe === "ready" ? t("远程可用","Available remotely")
    : probe === "checking" ? t("检测中…","Checking…")
    : probe === "missing" ? t("远程未找到","Not found remotely") : t("检测失败 · 重选目录重试","Check failed · Reselect folder");
  const restricted =
    form.permission === "restricted"
      ? t("受限 · Codex 只读 / Claude 计划", "Restricted · read-only / plan")
      : form.permission === "full" ? t("完全访问 · 跳过沙箱与审批", "Full access · bypass sandbox and approvals") : t("CLI 默认权限", "CLI defaults");
  return (
    <main className="launch-workspace p-4">
      {browsing && <NewDirectory t={t} windows={windows} local={local} remote={remoteAllowed}
        initialRemote={!!remote || needsRemote} initialPath={remote ? undefined : cwd} home={home}
        choose={next => { selectTarget(next); menu.back(); }} close={menu.back}/>}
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
          disabled={locating || !allowed || state === "busy" || state === "unknown"}
        >
          {project && <h2>{project.name}</h2>}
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
                  onClick={() => { if (form.cli !== cli) selectTarget(selection, cli); }}
                >
                  <span className="logo">
                    <Icon name={cli === "claude" ? "terminal" : "code"} />
                  </span>
                  <strong>{cli === "claude" ? "Claude" : "Codex"}</strong>
                  <small>{cli === "claude" ? claudeStatus : !available(cli) ? t(taskMode ? "任务服务不可用" : "未安装","Unavailable") : "OpenAI"}</small>
                </button>
              ))}
            </div>
          </div>}
          {!project && localAllowed && taskMode && !canStartTask(server) && hasTerminal(server, "codex") &&
            <button type="button" onClick={() => go("new/codex-terminal")}>
              {t("新建独立 Codex 终端", "New standalone Codex terminal")}
            </button>}
          <label>
            {t("名称", "Name")}
            <input
              required={!task && form.cli !== "claude"}
              maxLength={64}
              placeholder={task || form.cli === "claude" ? name : "project-01"}
              value={form.name}
              onChange={(e) => edit({ ...form, name: e.target.value })}
            />
          </label>
          <div className="workspace-field">
            <strong>{t("工作目录", "Working directory")}</strong>
            {project ? <>
              <select aria-label={t("项目目录", "Project folder")} value={projectIndex} onChange={e => {
                const index = Number(e.target.value);
                const next = project.roots[index];
                if (!next || index === projectIndex) return;
                selectTarget({cwd:next.path, remote:next.remote});
                pickProjectRoot(index);
              }}>
                {project.roots.map((root, index) => <option key={index} value={index}>{root.path}</option>)}
              </select>
              <code dir="ltr">{cwd}</code>
              {projectFolder.loading && <p role="status">{t("正在验证工作目录…", "Verifying working directory…")}</p>}
              {allowed && !projectFolder.loading && (!selection || staleDirectory) &&
                <button type="button" onClick={() => { markStale(false); projectFolder.retry(); }}>
                  {t("目录不可用 · 重试", "Folder unavailable · Retry")}
                </button>}
            </> : <button type="button" aria-label={t("选择目录", "Choose a directory")} onClick={() => menu.open("directory")}>
              <Icon name="folder" size={18} /><span>{remote && remote.host + " · "}{cwd || (needsRemote ? t("选择远程目录", "Choose a remote folder") : t("选择目录", "Choose a directory"))}</span><Icon name="next" size={16} />
            </button>}
          </div>
          {locating && <p role="status">{t("正在确认项目目录…","Checking project folder…")}</p>}
          {projectError && <p role="alert">{t("项目目录不可用，请重新选择目录。","Project folder unavailable. Select a folder again.")}</p>}
          {remote && !remoteAllowed && <p role="alert">{t("远程服务不可用，草稿已保留。","Remote service unavailable. Draft kept.")}</p>}
          <div className="initial-prompt">
            <label>
              {t("初始提示（可选）", "Initial prompt (optional)")}
              <textarea
                ref={promptInput}
                maxLength={16000}
                placeholder={!suggestions ? t("可选，作为启动参数发送","Optional CLI prompt")
                  : [t("$ 技能", "$ skills"), commands && t("/ 命令", "/ commands"), fileRead && t("@ 文件", "@ files")].filter(Boolean).join(" · ")}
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
            {suggestions && !cwd && <small>{t("选择工作目录后可使用输入建议。","Choose a working directory for suggestions.")}</small>}
            <ReferenceTags refs={references.refs} text={form.prompt} label={t("移除引用","Remove reference")} disabled={state==="busy"} remove={next=>{
              references.setRefs(next.refs);
              edit({...form,prompt:next.text});
              setCursor(next.cursor);
              restoreCursor(promptInput.current,next);
            }}/>
            {references.expanded.length>16000 && <small role="alert">{t("展开引用后内容过长。","Prompt too long after expanding references.")}</small>}
            {suggestions && ready && !menu.panel && <Suggestions key={JSON.stringify([remote?.id,cwd,directoryId,form.cli])} references={references.refs}
              view={{id:"new",cwd,fileRead}} initial={{cli:form.cli,server,rootId,directoryId,remoteId:remote?.id}}
              commands={commands}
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
                restoreCursor(promptInput.current,next,true);
              }}/>}
            {missingGoal && <small role="alert">{t("请在 /goal 后填写目标。","Enter an objective after /goal.")}</small>}
            {blockedCommand && <small role="alert">{t("当前服务未启用这条命令。","This command is disabled on the server.")}</small>}
          </div>
          {remoteClaude && probe === "ready" && !models.length && !modelError &&
            <p role="status">{t("正在读取远程 Claude 模型…","Loading remote Claude models…")}</p>}
          {(!!remote || (!needsRemote && (form.cli === "claude" || codexControl || models.length > 0))) && <>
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
            <select disabled={remoteClaude && !models.some(m => form.model ? m.model === form.model : m.default)} value={form.effort} onChange={(e) => chooseModel(form.model,e.target.value)}>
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
              {remote && remote.host + " · "}{cwd} · {restricted} ·{" "}
              {form.model || t("默认模型", "Default model")} · {form.effort || t("默认强度", "Default effort")}
            </p>
            <p>
              {form.cli === "claude" ? (form.prompt.trim()
                ? t("会创建 Claude 会话并提交初始提示。", "Starts Claude with your prompt.")
                : t("会创建空白 Claude 会话，等待你发送第一条消息。", "Starts Claude without sending a message.")) : t(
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
