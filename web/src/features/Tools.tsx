import { ReferenceTags, useDraftReferences } from "./references";
import {inWorkspace, childPath, leaf, parentPath, windowsPath} from "./workspacePath";
import { drive, DrivePicker } from "./DrivePicker";
import {HtmlPreview,PdfPreview} from "./RichPreview";
import {DownloadEnabled, Download, FileDownloads, usePreview, ZoomImage} from "./WorkspaceFile";
import { inInstalledWindow } from "../app/displayMode";
import { createPortal } from "react-dom";
import { useContext, useEffect, useState, useRef } from "react";
import { Panel, Icon } from "../design/kit";
import { validFiles, type Extras } from "./input";
import type { Translate } from "../app/shell";
import { taskBase, taskPost, type View } from "../transport/task";
import type { Server } from "../transport/read";
import { Suggestions } from "./Suggestions";
export type Overlay = {
  panel?: string;
  open: (key: string) => void;
  back: () => void;
};
export type ToolView = Pick<View, "id"|"remote"|"cwd"|"attachment"|"activeTurnId"|"lastStoredTurnId"> & {
  claudeBase?:string;
  fileRead?:boolean;
  objective?:string;
  execute?:(command:string, objective?:string)=>Promise<void>;
};
type Skill = { name: string; id: string; scope: string; description?: string };
export type Model = { model: string; gatewayModel?: string; displayName?: string; efforts: string[]; default?: boolean; defaultEffort?: string; description?: string };
export type ModelOptions = { loading?: boolean; models: Model[]; currentModel?: string; currentEffort?: string };
type BrowseRoot = {id:string; path:string};
type FileRow = { name: string; kind: string };
function Thumbnail({ file }: { file: File }) {
  const [src, set] = useState("");
  useEffect(() => {
    const url = URL.createObjectURL(file);
    set(url);
    return () => URL.revokeObjectURL(url);
  }, [file]);
  return src ? <img src={src} alt={file.name} /> : null;
}
export function Selection({
  extra,
  t,
  change,
  disabled,
}: {
  extra: Extras;
  t: Translate;
  change: (e: Extras) => void;
  disabled: boolean;
}) {
  return (
    <div className="selection">
      {extra.files?.map((f, i) => (
        <button
          key={i}
          disabled={disabled}
          aria-label={t("移除", "Remove") + f.name}
          onClick={() =>
            change({ files: extra.files!.filter((_, n) => n !== i) })
          }
        >
          {/^image\/(png|jpeg|gif|webp)$/.test(f.type) ? <Thumbnail file={f} /> : <span>{f.name}</span>} ×
        </button>
      ))}
      {extra.skills?.map((s) => (
        <button
          key={s.id}
          disabled={disabled}
          onClick={() =>
            change({ skills: extra.skills!.filter((item) => item.id !== s.id) })
          }
        >
          {s.name} ×
        </button>
      ))}
      {extra.model && (
        <button
          disabled={disabled}
          onClick={() => change({ model: "", effort: "" })}
        >
          {extra.model} {extra.effort} ×
        </button>
      )}
    </div>
  );
}
export async function resource(
  url: string,
  v: ToolView,
  signal: AbortSignal,
  body?: object,
) {
  const base = v.claudeBase ?? taskBase(v);
  if (v.claudeBase && (url === "files" || url === "file")) {
    const params = body as {directory?:string;path?:string;page?:number;browseRootId?:string;browse?:boolean};
    body = {browse:params.browse,browseRootId:params.browseRootId,expectedRoot:v.cwd,path:params.path ?? params.directory,page:params.page,kind:url === "file" ? "file" : undefined};
    url = "files";
  }
  const res = await fetch(base + "/" + url,
    {
      signal,
      redirect: "error",
      cache: "no-store",
      headers: {
        ...v.remote?.headers,
        ...(v.claudeBase ? {} : {"X-JMux-View": v.attachment}),
        "Content-Type": "application/json",
      },
      ...(body ? { method: "POST", body: JSON.stringify({...body,revision:v.remote?.revision}) } : {}),
    },
  );
  if (res.status === 401 && !signal.aborted)
    window.dispatchEvent(new Event("jmux:revoked"));
  if (!res.ok) throw Error();
  const data = await res.json();
  signal.throwIfAborted();
  return data;
}
export function Files({
  view,
  t,
  insert,
  scoped = false,
  initialPath = "",
}: {
  view: ToolView;
  t: Translate;
  insert?: (ref: string,directory:boolean) => void;
  scoped?: boolean;
  initialPath?: string;
}) {
  const [directory, dir] = useState(view.cwd || "/"),
    [page, set] = useState(0),
    [result, show] = useState<{ entries: FileRow[]; hasMore: boolean }>(),
    [error, fail] = useState(false),
    [path, setPath] = useState(initialPath);
  const download = useContext(DownloadEnabled);
  const [roots, setRoots] = useState<BrowseRoot[]>([]);
  const [drives, setDrives] = useState<string[]>();
  const [volume, setVolume] = useState("");
  const windows = windowsPath(view.cwd);
  const root = roots.find(r => inWorkspace(r.path,directory));
  const boundary = root?.path ?? view.cwd!;
  const outside = windows && !inWorkspace(view.cwd,directory);
  const browseRootId = outside ? root?.id : undefined;
  const above = parentPath(directory,boundary);
  const parent = (!scoped && !view.remote) || inWorkspace(boundary,above) ? above : undefined;
  const {image,content,failed,pdf,size,unavailable} = usePreview({...view,browseRootId,browseRoot:root?.path},path);
  useEffect(() => {
    const c = new AbortController();
    fail(false);
    show(undefined);
    if (!directory) return;
    if ((outside && !browseRootId) || (view.remote && !inWorkspace(boundary,directory))) { fail(true); return; }
    resource("files", view, c.signal, {
      attachment: view.attachment,
      expectedRoot: view.cwd,
      browse: windows && !scoped,
      browseRootId,
      directory,
      page,
    })
      .then(data => {
        if (c.signal.aborted) return;
        if (windows && Array.isArray(data.fileRoots)) {
          // 重叠根选可达范围最大的一个，原工作目录仍随每次请求一起校验。
          const next = data.fileRoots.filter((r:BrowseRoot) => r && typeof r.id==="string" && r.id &&
            typeof r.path==="string" && windowsPath(r.path) && inWorkspace(r.path,r.path))
            .sort((a:BrowseRoot,b:BrowseRoot)=>a.path.length-b.path.length);
          setRoots(next);
          setDrives(data.fileDrives);
        }
        show(data);
      })
      .catch(() => {
        if (!c.signal.aborted) fail(true);
      });
    return () => c.abort();
  }, [directory, page, view.attachment, view.cwd, browseRootId]);
  function move(path: string) {
    show(undefined);
    setVolume("");
    dir(path);
    set(0);
  }
  if (!directory) return volume ? <>
    <button type="button" onClick={() => setVolume("")}>↑ {t("所有盘符","All drives")}</button>
    <h3>{t("选择授权目录","Select an authorized folder")}</h3>
    {roots.filter(r=>drive(r.path)===volume).map(r=>
      <button type="button" className="file" key={r.id} onClick={()=>move(r.path)}>{r.path}</button>)}
  </> : <DrivePicker roots={roots} drives={drives} t={t} select={r=>move(r.path)} partial={setVolume}/>;
  return (
    <>
      {path ? <section className="file-preview">
        <strong>{path}</strong>
        <div className="file-actions">
          <button type="button" onClick={() => setPath("")}>{t("返回目录", "Back to files")}</button>
          {insert && <button type="button" onClick={() => insert("@" + path + " ",false)}>{t("插入引用", "Insert reference")}</button>}
        </div>
        {!outside && <FileDownloads view={view} path={path} t={t} size={size}/>}
        {failed ? <p role="alert">{t("无法打开文档，请检查路径和访问权限。", "Cannot open document. Check the path and permissions.")}</p>
          : unavailable ? <p>{/\.apk$/i.test(path) ? t("Android 安装包，不支持在线预览。", "Android package. Preview unavailable.") : t("无法预览，仅支持 5 MiB 以内的文本、图片和 PDF。", "Preview supports text, images and PDF up to 5 MiB.")}</p>
          : pdf ? <PdfPreview file={pdf} t={t}/> : content !== undefined && /\.html?$/i.test(path) ? <HtmlPreview content={content} t={t}/> : image ? <ZoomImage src={image} t={t} name={leaf(path)}/>
          : content !== undefined ? <pre>{content}</pre> : t("加载中…","Loading…")}
      </section> : <>
      <button
        type="button" disabled={!parent && !roots.length}
        onClick={() => move(parent ?? "")}
      >
        ↑ {directory}
      </button>
      {insert && <button type="button" disabled={outside && !result} onClick={() => insert("@" + directory + " ",true)}>{t("插入当前文件夹", "Insert current folder")}</button>}
      {error && (
        <p role="alert">
          {t(
            "授权目录已变更或不可用，请重新打开",
            "Root changed or unavailable. Reopen.",
          )}
        </p>
      )}
      {result?.entries
        .filter(
          (e) =>
            (windowsPath(view.cwd) || e.name !== ".env" || directory === view.cwd || directory.startsWith(view.cwd + "/") || view.cwd === "/") &&
            ["directory", "file"].includes(e.kind) &&
            e.name &&
            !/[\x00-\x1f\\/:]/.test(e.name) &&
            ![".", ".."].includes(e.name),
        )
        .map((e) => {
          const path = childPath(directory,e.name,boundary,e.kind==="file");
          if(!path)return null;
          return (
            <div className="file-row" key={e.name}>
            <button type="button" className="file"
              onClick={() =>
                e.kind === "directory" ? move(path) : setPath(path)
              }
            >
              {e.name}
              {e.kind === "directory" ? "/" : ""}
            </button>
            {download && !outside && !view.remote && e.kind === "file" && (windowsPath(view.cwd) || view.cwd === "/" || path.startsWith(view.cwd + "/")) && <Download view={view} path={path} t={t}/>}
            </div>
          );
        })}
      {page > 0 && (
        <button onClick={() => set(page - 1)}>{t("上一页", "Previous")}</button>
      )}
      {result?.hasMore && (
        <button onClick={() => set(page + 1)}>{t("下一页", "Next")}</button>
      )}
      </>}
    </>
  );
}
function Options({
  view,
  t,
  extra,
  change,
  server,
  initialCommand,
  paletteClose,
  openCommand,
}: {
  view: ToolView;
  t: Translate;
  extra: Extras;
  change: (v: Extras) => void;
  server: Server;
  initialCommand?: string;
  paletteClose?: () => void;
  openCommand?: (command:string) => void;
}) {
  const canCommand = !!view.claudeBase || !!server.capabilities.taskGoal;
  const [selectedTab, setTab] = useState<"skills" | "commands">("skills");
  const tab = canCommand ? selectedTab : "skills";
  const [query, search] = useState("");
  const [objective, setObjective] = useState(view.objective || "");
  const references=useDraftReferences(objective);
  const [objectiveCursor, setObjectiveCursor] = useState(0);
  const objectiveEditor = useRef<HTMLTextAreaElement>(null);
  const [commandState, setCommandState] = useState("");
  const [commandLocked, setCommandLocked] = useState(false);
  const [createdThread, setCreatedThread] = useState("");
  const [goalSaved, setGoalSaved] = useState(false);
  const [skills, save] = useState<Skill[]>([]), [error, fail] = useState(false);
  useEffect(() => {
    if (!paletteClose) return;
    const c = new AbortController();
    const bad = () => {
      if (!c.signal.aborted) fail(true);
    };
    resource("skills", view, c.signal)
      .then((r) => save((r.skills ?? []).filter((s:Skill) => !view.claudeBase || /^[\w.:-]+$/.test(s.name))))
      .catch(bad);
    return () => c.abort();
  }, [view.attachment, view.cwd, !!paletteClose]);
  const matching = (...parts:(string | undefined)[]) => parts.some(s => s?.toLowerCase().includes(query.trim().toLowerCase()));
  const commands = [
    ...(view.claudeBase ? [] : [["clear",t("在当前工作目录新建空白会话，不删除原会话。", "Start a fresh thread in this directory without deleting the original.")]]),
    ["compact",t("压缩当前会话历史，释放上下文空间。", "Compress the current conversation to free context space.")],
    ["review",t("审查当前工作区未提交的改动。", "Review uncommitted workspace changes.")],
    ...(view.claudeBase ? [["model",t("选择模型", "Choose model")],["effort",t("调整思考强度", "Adjust effort")],["cost",t("查看用量", "Usage")],["help",t("查看帮助", "Help")]] : []),
    ["goal",t("为当前会话设置持续目标。", "Set a persistent objective for this thread.")],
  ];
  if (paletteClose) {
    const filteredSkills = skills.filter(s => matching(s.name, s.description));
    const filteredCommands = commands.filter(([name,description]) => matching(name,description));
    return <section className="command-palette" aria-label={t("技能与命令", "Skills and commands")}>
      <div className="palette-head">
        <button type="button" aria-pressed={tab === "skills"} onClick={() => setTab("skills")}>{t("技能", "Skills")} <b>{skills.length}</b></button>
        {canCommand && <button type="button" aria-pressed={tab === "commands"} onClick={() => setTab("commands")}>{t("内置命令", "Commands")} <b>{commands.length}</b></button>}
        <button type="button" aria-label={t("关闭", "Close")} onClick={paletteClose}>×</button>
      </div>
      <label className="palette-search"><Icon name="search" size={16}/><input type="search" value={query} onChange={e => search(e.target.value)} placeholder={canCommand ? t("搜索技能或内置命令…", "Search skills or commands…") : t("搜索技能…", "Search skills…")} aria-label={canCommand ? t("搜索技能或内置命令", "Search skills or commands") : t("搜索技能","Search skills")} /></label>
      <div className="palette-results">
        {tab === "skills" ? filteredSkills.map(s => {
          const chosen = extra.skills || [], on = chosen.some(x => x.id === s.id);
          return <button type="button" className="palette-row" key={s.id} aria-pressed={on} disabled={!on && chosen.length >= 8} onClick={() => change({skills:on ? chosen.filter(x => x.id !== s.id) : [...chosen,{id:s.id,name:s.name}]})}>
            <strong>/{s.name}</strong><span>{on ? t("已选", "Selected") : s.scope === "user" ? t("全局", "Global") : s.scope === "project" ? t("项目", "Project") : s.scope}</span>{s.description && <small>{s.description}</small>}
          </button>;
        }) : filteredCommands.map(([name,description]) => <button type="button" className="palette-row" key={name} onClick={() => openCommand?.(name)}><strong>/{name}</strong><span>{t("内置", "Built-in")}</span><small>{description}</small></button>)}
        {!(tab === "skills" ? filteredSkills.length : filteredCommands.length) && <p>{error ? t("选项加载失败", "Options unavailable") : t("没有匹配项", "No matches")}</p>}
      </div>
    </section>;
  }
  return (
    <>
      <div className={initialCommand === "goal" ? "goal-command" : undefined}>
      <h2>{initialCommand === "goal" ? t("设置持续目标", "Set a persistent goal") : initialCommand ? `/${initialCommand}` : t("内置命令", "Built-in commands")}</h2>
      <p className="sub">{initialCommand === "goal" ? t("目标保存到当前会话。建议写明要完成什么、如何判断完成，以及不能做什么。", "The goal is saved to this thread. Describe the outcome, completion criteria, and limits.") : t("命令作用于当前会话；执行前请确认目标与影响。", "Commands affect this thread; check the target before running.")}</p>
      <div className="command-list">
        {(!initialCommand || initialCommand === "goal") && <>
        <label className="goal-command-field"><strong>{t("目标内容", "Goal objective")}</strong><textarea ref={objectiveEditor} aria-label={t("目标内容", "Goal objective")} rows={4} maxLength={4000} value={objective} onSelect={e => setObjectiveCursor(e.currentTarget.selectionStart)} onChange={e => {setGoalSaved(false);setCommandState("");references.edit(e.target.value);setObjective(e.target.value);setObjectiveCursor(e.target.selectionStart);}} placeholder={t("例如：修复移动端输入栏遮挡，验证键盘弹出和收起，不更改消息发送协议。", "Example: Fix mobile composer overlap, verify opening and closing the keyboard, and leave message transport unchanged.")} /></label>
        <ReferenceTags refs={references.refs} text={objective} label={t("移除引用","Remove reference")} disabled={commandLocked} remove={next=>{
          references.setRefs(next.refs);setObjective(next.text);setObjectiveCursor(next.cursor);
        }}/>
        <small className="goal-count">{references.expanded.length} / 4000</small>
        <Suggestions references={references.refs} view={view} t={t} value={objective} cursor={objectiveCursor} pick={(start,end,item) => { const next=references.select(start,end,item.value,item.directory); setObjective(next.text); const pos = next.cursor; setObjectiveCursor(pos); requestAnimationFrame(() => { objectiveEditor.current?.focus(); objectiveEditor.current?.setSelectionRange(pos,pos); }); }} />
        <button type="button" className="primary goal-submit" disabled={!objective.trim() || references.expanded.length>4000 || commandLocked || goalSaved} onClick={async () => {
          setCommandLocked(true); setCommandState(t("提交中", "Submitting"));
          try {
            if (view.execute) {
              await view.execute("goal", references.expanded.trim());
              setGoalSaved(true); setCommandState(t("目标已设置：", "Goal set: ") + objective.trim()); return;
            }
            const response = await taskPost(server, view, "/commands", {
              command:"goal", objective:references.expanded.trim(), expectedTurnId:view.activeTurnId,
              lastStoredTurnId:view.lastStoredTurnId,
            });
            if (!response.ok) throw Error();
            const result = await response.json();
            const saved = result.result?.goal;
            if (saved?.objective !== references.expanded.trim() || (saved.threadId && saved.threadId !== view.id)) throw Error();
            setGoalSaved(true);
            setCommandState(t("目标已设置：", "Goal set: ") + objective.trim());
            window.dispatchEvent(new Event("jmux:goal-changed"));
          } catch { setCommandState(t("目标设置未确认，请检查会话或客户端版本。", "Goal was not confirmed; check the session or client version.")); }
          finally { setCommandLocked(false); }
        }}>{commandLocked ? t("正在保存…", "Saving…") : goalSaved ? t("已保存", "Saved") : t("设置目标", "Set goal")}</button></>}
        {view.execute && initialCommand && initialCommand !== "goal" && commands.filter(([key]) => key === initialCommand).map(([key,description]) =>
          <button key={key} type="button" disabled={commandLocked} onClick={async()=>{
            if (!confirm(`/${key} · ${description}`)) return;
            setCommandLocked(true);
            try { await view.execute!(key); setCommandState(t("已提交，请查看会话或终端。", "Submitted. Check the conversation or terminal.")); }
            catch { setCommandState(t("命令未确认，请检查终端。", "Check terminal for command status.")); setCommandLocked(false); }
          }}><strong>/{key}</strong><small>{description}</small></button>)}
        {!view.claudeBase && ([ ["compact", t("压缩上下文", "Compact context"), t("压缩当前对话历史，减少上下文占用。", "Compress the current thread context.")], ["review", t("审查未提交更改", "Review changes"), t("让 Codex 审查工作区未提交的更改。", "Review uncommitted workspace changes.")], ["clear", t("新建空白会话", "Start a fresh thread"), t("为当前工作目录新建会话，不删除原会话。", "Create a fresh thread in this directory; the original is retained.")] ] as const).filter(([command]) => !initialCommand || initialCommand === command).map(([command, label, description]) => <button type="button" key={command} disabled={!!view.activeTurnId || commandLocked || (command === "clear" && !view.remote && server.platform === "windows" && !server.capabilities.terminalWrite)} onClick={async () => {
          if (!confirm(label + "？\n" + description)) return;
          setCommandLocked(true); setCreatedThread("");
          setCommandState(t("提交中", "Submitting"));
          try {
            const response = await taskPost(server, view, "/commands", {
              command, expectedTurnId:view.activeTurnId, lastStoredTurnId:view.lastStoredTurnId,
            });
            if (!response.ok) throw Error();
            const result = await response.json();
            if (command === "clear") {
              if (typeof result.threadId !== "string" || !result.threadId) throw Error();
              if (view.remote) view.remote.open(result.threadId);
              else setCreatedThread(result.threadId);
            }
            setCommandLocked(false);
            setCommandState(t("命令已受理，请查看会话。", "Command accepted; check the thread."));
          } catch { setCommandState(t("命令结果未知，请先核对会话。", "Command outcome unknown; check the thread.")); }
        }}><strong>{label}</strong><small>{description}</small></button>)}
        {commandState && <p role="status">{commandState}</p>}
        {createdThread && <a href={"/#/codex-task/" + encodeURIComponent(createdThread)}>{t("打开新会话", "Open new thread")}</a>}
      </div>
      </div>
    </>
  );
}
export function AttachmentPicker({ t, extra, change, disabled }: {
  t: Translate;
  extra: Extras;
  change: (v: Extras) => void;
  disabled: boolean;
}) {
  const [error, fail] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const direct = inInstalledWindow();
  const fileLabel = t("添加文件", "Attach files");
  return (
    <>
      <div className={`native-file-picker${direct ? " native-file-direct" : ""}`}>
        {direct ? <Icon name="plus" size={18} /> : <button type="button" disabled={disabled} aria-label={fileLabel} onClick={() => {
          const file = input.current;
          if (!file) return;
          try { if (file.showPicker) file.showPicker(); else file.click(); }
          catch { file.click(); }
        }}><Icon name="plus" size={18} /></button>}
        <input
          ref={input}
          type="file"
          tabIndex={direct ? undefined : -1}
          multiple
          disabled={disabled}
          aria-label={direct ? fileLabel : undefined}
          aria-hidden={direct ? undefined : true}
          onChange={(e) => {
            const next = [...(extra.files ?? []), ...Array.from(e.currentTarget.files ?? [])];
            e.currentTarget.value = "";
            if (!validFiles(next)) { fail(true); return; }
            fail(false);
            change({files: next});
          }}
        />
      </div>
      {error && (
        <button type="button" role="alert" onClick={() => fail(false)}>
          {t("最多 4 个文件，每个 ≤10 MiB", "4 files, ≤10 MiB each")}
        </button>
      )}
    </>
  );
}
export function Tools({
  view,
  t,
  extra,
  change,
  menu,
  server,
  insert,
  disabled,
  fileShortcut = true,
}: {
  view: ToolView;
  t: Translate;
  extra: Extras;
  change: (v: Extras) => void;
  menu: Overlay;
  server: Server;
  insert: (s: string,directory:boolean) => void;
  disabled: boolean;
  fileShortcut?: boolean;
}) {
  const files = menu.panel === "files" && view.fileRead !== false;
  const palette = menu.panel === "palette" ? document.getElementById("task-palette") : null;
  useEffect(() => {
    if (!palette) return;
    const close = (event: KeyboardEvent) => { if (event.key === "Escape") { event.preventDefault(); menu.back(); } };
    document.addEventListener("keydown", close);
    return () => document.removeEventListener("keydown", close);
  }, [palette, menu.back]);
  const canCommand = !!view.claudeBase || !!server.capabilities.taskGoal;
  const commandPanel = canCommand && (menu.panel === "commands" || !!menu.panel?.startsWith("commands:"));
  return (
    <>
      <button
        aria-label={canCommand ? t("技能与命令", "Skills and commands") : t("技能", "Skills")}
        aria-expanded={!!palette}
        disabled={disabled}
        onClick={() => palette ? menu.back() : menu.open("palette")}
      >
        /
      </button>
      {fileShortcut && view.fileRead !== false && view.cwd && (
        <button
          aria-label={t("文件", "Files")}
          disabled={disabled}
          onClick={() => menu.open("files")}
        >
          <Icon name="folder" size={18} />
        </button>
      )}
      {palette && !disabled && createPortal(<Options t={t} view={view} extra={extra} change={change} server={server} paletteClose={menu.back} openCommand={command => menu.open(view.claudeBase && ["model","effort"].includes(command) ? "model-picker" : "commands:" + command)} />, palette)}
      {(files || commandPanel) && (
        <Panel label={files ? t("工作区", "Workspace") : t("内置命令", "Built-in commands")} sheet close={menu.back} className={commandPanel ? `command-detail${menu.panel === "commands:goal" ? " goal-dialog" : ""}` : undefined}>
          <div className="tools">
            {files && <h2>{t("工作区", "Workspace")}</h2>}
            <button className="done" onClick={menu.back}>
              {t("关闭", "Close")}
            </button>
            <fieldset disabled={disabled}>
              {files ? (
                view.cwd && (
                  <Files key={JSON.stringify([view.id,view.attachment,view.cwd])} view={view} t={t} insert={insert} />
                )
              ) : (
                <Options t={t} view={view} extra={extra} change={change} server={server} initialCommand={menu.panel?.startsWith("commands:") ? menu.panel.slice(9) : undefined} />
              )}
            </fieldset>
          </div>
        </Panel>
      )}
    </>
  );
}
