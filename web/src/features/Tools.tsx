import { useEffect, useState, useRef } from "react";
import { Panel, Icon } from "../design/kit";
import { validFiles, validSkills, type Extras } from "./input";
import type { Translate } from "../app/shell";
import { headers, type View } from "../transport/task";
import type { Server } from "../transport/read";
import { Suggestions } from "./Suggestions";
export type Overlay = {
  panel?: string;
  open: (key: string) => void;
  back: () => void;
};
type Skill = { name: string; id: string; scope: string; description?: string };
export type Model = { model: string; efforts: string[]; default?: boolean; defaultEffort?: string; description?: string };
export type ModelOptions = { models: Model[]; currentModel?: string; currentEffort?: string };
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
  v: View,
  signal: AbortSignal,
  body?: object,
) {
  const res = await fetch(
    "/api/jmux/codex-tasks/" + encodeURIComponent(v.id) + "/" + url,
    {
      signal,
      redirect: "error",
      cache: "no-store",
      headers: {
        "X-JMux-View": v.attachment,
        "Content-Type": "application/json",
      },
      ...(body ? { method: "POST", body: JSON.stringify(body) } : {}),
    },
  );
  if (res.status === 401 && !signal.aborted)
    window.dispatchEvent(new Event("jmux:revoked"));
  if (!res.ok) throw Error();
  const data = await res.json();
  signal.throwIfAborted();
  return data;
}
function Files({
  view,
  t,
  insert,
}: {
  view: View;
  t: Translate;
  insert: (ref: string) => void;
}) {
  const [directory, dir] = useState(view.cwd || "/"),
    [page, set] = useState(0),
    [result, show] = useState<{ entries: FileRow[]; hasMore: boolean }>(),
    [error, fail] = useState(false),
    [preview, setPreview] = useState<{path: string; content: string}>(),
    [previewError, setPreviewError] = useState(false);
  useEffect(() => {
    const c = new AbortController();
    fail(false);
    show(undefined);
    resource("files", view, c.signal, {
      attachment: view.attachment,
      expectedRoot: view.cwd,
      directory,
      page,
    })
      .then(show)
      .catch(() => {
        if (!c.signal.aborted) fail(true);
      });
    return () => c.abort();
  }, [directory, page, view.attachment, view.cwd]);
  function move(path: string) {
    show(undefined);
    dir(path);
    set(0);
  }
  async function openFile(path: string) {
    setPreviewError(false); setPreview(undefined);
    try {
      const result = await resource("file", view, new AbortController().signal, {attachment:view.attachment, expectedRoot:view.cwd, path});
      if (typeof result.content !== "string") throw Error();
      setPreview({path, content:result.content});
    } catch { setPreviewError(true); }
  }
  return (
    <>
      {preview && <section className="file-preview"><strong>{preview.path}</strong><button type="button" onClick={() => setPreview(undefined)}>{t("返回目录", "Back to files")}</button><button type="button" onClick={() => insert("@" + preview.path + " ")}>{t("插入引用", "Insert reference")}</button><pre>{preview.content}</pre></section>}
      {previewError && <p role="alert">{t("文件不可预览：仅支持 1 MiB 以内的文本文件。", "Preview unavailable: text files up to 1 MiB only.")}</p>}
      {!preview && <>
      <button
        disabled={directory === "/"}
        onClick={() => move(directory.split("/").slice(0, -1).join("/") || "/")}
      >
        ↑ {directory}
      </button>
      <button type="button" onClick={() => insert("@" + directory + " ")}>{t("插入当前文件夹", "Insert current folder")}</button>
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
            ["directory", "file"].includes(e.kind) &&
            e.name &&
            !/[\x00-\x1f\\/:]/.test(e.name) &&
            ![".", ".."].includes(e.name),
        )
        .map((e) => {
          const path = directory === "/" ? `/${e.name}` : `${directory}/${e.name}`;
          return (
            <button
              className="file"
              key={e.name}
              onClick={() =>
                e.kind === "directory" ? move(path) : void openFile(path)
              }
            >
              {e.name}
              {e.kind === "directory" ? "/" : ""}
            </button>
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
  initialTab = "model",
  initialCommand,
}: {
  view: View;
  t: Translate;
  extra: Extras;
  change: (v: Extras) => void;
  server: Server;
  initialTab?: "model" | "skills" | "commands";
  initialCommand?: string;
}) {
  const [tab, setTab] = useState<"model" | "skills" | "commands">(initialTab);
  const [objective, setObjective] = useState("");
  const [objectiveCursor, setObjectiveCursor] = useState(0);
  const objectiveEditor = useRef<HTMLTextAreaElement>(null);
  const [commandState, setCommandState] = useState("");
  const [commandLocked, setCommandLocked] = useState(false);
  const [createdThread, setCreatedThread] = useState("");
  const [skills, save] = useState<Skill[]>([]),
    [models, load] = useState<Model[]>([]),
    [error, fail] = useState(false);
  useEffect(() => {
    const c = new AbortController();
    const bad = () => {
      if (!c.signal.aborted) fail(true);
    };
    resource("skills", view, c.signal)
      .then((r) => save(r.skills ?? []))
      .catch(bad);
    resource("models", view, c.signal)
      .then((r) => load(r.models ?? []))
      .catch(bad);
    return () => c.abort();
  }, [view.attachment, view.cwd]);
  return (
    <>
      <h2>{t("模型、技能与命令", "Models, skills and commands")}</h2>
      <nav className="option-tabs" aria-label={t("输入工具类别", "Tool category")}>
        {([ ["model", t("模型", "Model")], ["skills", t("技能", "Skills")], ["commands", t("命令", "Commands")] ] as const).map(([key, label]) => <button type="button" key={key} aria-pressed={tab === key} onClick={() => setTab(key)}>{label}</button>)}
      </nav>
      {tab === "model" && <p>{t("选择下一条消息使用的模型与思考强度；发送后应用。运行中的任务不能切换。", "Select the model and reasoning effort for the next message. Changes apply on send and are unavailable during a turn.")}</p>}
      {tab === "model" && <fieldset disabled={!!view.activeTurnId}>
        <select
          aria-label={t("模型", "Model")}
          value={extra.model || ""}
          onChange={(e) => change({ model: e.target.value, effort: "" })}
        >
          <option value="">{t("沿用当前模型", "Current model")}</option>
          {models.map((m) => (
            <option key={m.model}>{m.model}</option>
          ))}
        </select>
        <select
          value={extra.effort || ""}
          aria-label={t("推理强度", "Reasoning")}
          disabled={!extra.model}
          onChange={(e) => change({ effort: e.target.value })}
        >
          <option value="">{t("默认强度", "Default effort")}{models.find(m => m.model === extra.model)?.defaultEffort ? ` · ${models.find(m => m.model === extra.model)?.defaultEffort}` : ""}</option>
          {models
            .find((m) => m.model === extra.model)
            ?.efforts.map((e) => (
              <option key={e}>{e}</option>
            ))}
        </select>
      </fieldset>}
      {tab === "model" && models.find(m => m.model === extra.model)?.description && <p>{models.find(m => m.model === extra.model)?.description}</p>}
      {tab === "skills" && <p role="status">{t("选择本条消息需要的技能，最多八项。", "Select up to eight skills for this message.")} {t("已选择", "Selected")} {extra.skills?.length || 0}/8</p>}
      {tab === "commands" && <p>{t("命令作用于当前会话；执行前请确认目标与影响。", "Commands affect this thread; check the target before running.")}</p>}
      {error && (
        <p role="alert">{t("部分选项不可用", "Some options unavailable")}</p>
      )}
      {tab === "skills" && skills.map((s) => {
        const chosen = extra.skills ?? [],
          on = chosen.some((x) => x.id === s.id);
        return (
          <label className="skill-option" data-selected={on} key={s.id}>
            <input
              type="checkbox"
              checked={on}
              disabled={!on && chosen.length >= 8}
              onChange={() => {
                const next = on
                  ? chosen.filter((x) => x.id !== s.id)
                  : [...chosen, { id: s.id, name: s.name }];
                if (validSkills(next.map((x) => x.id)))
                  change({ skills: next });
              }}
            />
            <span><strong>{s.name}</strong> · {s.scope}{s.description && <small className="option-description">{s.description}</small>}</span>
          </label>
        );
      })}
      {tab === "commands" && <div className="command-list">
        {(!initialCommand || initialCommand === "goal") && <>
        <label>{t("目标模式 /goal", "Goal mode /goal")}<textarea ref={objectiveEditor} aria-label={t("目标内容", "Goal objective")} value={objective} onSelect={e => setObjectiveCursor(e.currentTarget.selectionStart)} onChange={e => {setObjective(e.target.value); setObjectiveCursor(e.target.selectionStart);}} placeholder={t("输入希望持续完成的目标", "Enter the objective")} /></label>
        <Suggestions view={view} t={t} value={objective} cursor={objectiveCursor} pick={(start,end,item) => { const next = objective.slice(0,start) + item.value + objective.slice(end); setObjective(next); const pos = start + item.value.length; setObjectiveCursor(pos); requestAnimationFrame(() => { objectiveEditor.current?.focus(); objectiveEditor.current?.setSelectionRange(pos,pos); }); }} />
        <button type="button" disabled={!objective.trim() || commandLocked} onClick={async () => {
          setCommandLocked(true); setCommandState(t("提交中", "Submitting"));
          try {
            const response = await fetch(`/api/jmux/codex-tasks/${encodeURIComponent(view.id)}/commands`, {method:"POST", headers:headers(server), body:JSON.stringify({command:"goal", objective:objective.trim(), attachment:view.attachment, expectedTurnId:view.activeTurnId, lastStoredTurnId:view.lastStoredTurnId, operationId:crypto.randomUUID()})});
            if (!response.ok) throw Error();
            const result = await response.json();
            if (!result.result?.goal) throw Error();
            setCommandState(t("目标已设置：", "Goal set: ") + result.result.goal.objective);
            window.dispatchEvent(new Event("jmux:goal-changed"));
          } catch { setCommandState(t("目标设置未确认，请检查会话或 Codex 版本。", "Goal was not confirmed; check the session or Codex version.")); }
          finally { setCommandLocked(false); }
        }}>{t("设置目标", "Set goal")}<small>{t("为当前会话设置持续目标。", "Set a persistent objective for this thread.")}</small></button></>}
        {([ ["compact", t("压缩上下文", "Compact context"), t("压缩当前对话历史，减少上下文占用。", "Compress the current thread context.")], ["review", t("审查未提交更改", "Review changes"), t("让 Codex 审查工作区未提交的更改。", "Review uncommitted workspace changes.")], ["clear", t("新建空白会话", "Start a fresh thread"), t("为当前工作目录新建会话，不删除原会话。", "Create a fresh thread in this directory; the original is retained.")] ] as const).filter(([command]) => !initialCommand || initialCommand === command).map(([command, label, description]) => <button type="button" key={command} disabled={!!view.activeTurnId || commandLocked} onClick={async () => {
          if (!confirm(label + "？\n" + description)) return;
          setCommandLocked(true); setCreatedThread("");
          setCommandState(t("提交中", "Submitting"));
          try {
            const response = await fetch(`/api/jmux/codex-tasks/${encodeURIComponent(view.id)}/commands`, {method:"POST", headers:headers(server), body:JSON.stringify({command, attachment:view.attachment, expectedTurnId:view.activeTurnId, lastStoredTurnId:view.lastStoredTurnId, operationId:crypto.randomUUID()})});
            if (!response.ok) throw Error();
            const result = await response.json();
            if (command === "clear" && typeof result.threadId === "string") setCreatedThread(result.threadId);
            setCommandLocked(false);
            setCommandState(t("命令已受理，请查看会话。", "Command accepted; check the thread."));
          } catch { setCommandState(t("命令结果未知，请先核对会话。", "Command outcome unknown; check the thread.")); }
        }}><strong>{label}</strong><small>{description}</small></button>)}
        {commandState && <p role="status">{commandState}</p>}
        {createdThread && <a href={"/#/codex-task/" + encodeURIComponent(createdThread)}>{t("打开新会话", "Open new thread")}</a>}
      </div>}
    </>
  );
}
export function Tools({
  view,
  t,
  extra,
  change,
  menu,
  upload,
  server,
  insert,
  disabled,
}: {
  view: View;
  t: Translate;
  extra: Extras;
  change: (v: Extras) => void;
  menu: Overlay;
  upload: boolean;
  server: Server;
  insert: (s: string) => void;
  disabled: boolean;
}) {
  const input = useRef<HTMLInputElement>(null);
  const [error, fail] = useState(false);
  const files = menu.panel === "files";
  const attachments = menu.panel === "attachments";
  const commandPanel = menu.panel === "commands" || !!menu.panel?.startsWith("commands:");
  return (
    <>
      {upload && <button type="button" aria-label={t("添加文件", "Attach files")} disabled={disabled} onClick={() => menu.open("attachments")}><Icon name="plus" size={18} /></button>}
      <button
        aria-label={t("模型与技能", "Model and skills")}
        disabled={disabled}
        onClick={() => menu.open("options")}
      >
        /
      </button>
      {view.cwd && (
        <button
          aria-label={t("文件", "Files")}
          disabled={disabled}
          onClick={() => menu.open("files")}
        >
          <Icon name="folder" size={18} />
        </button>
      )}
      {error && (
        <button role="alert" onClick={() => fail(false)}>
          {t("最多 4 个文件，每个 ≤10 MiB", "4 files, ≤10 MiB each")}
        </button>
      )}
      {(files || attachments || menu.panel === "options" || commandPanel) && (
        <Panel label={t("输入工具", "Tools")} sheet close={menu.back}>
          <div className="tools">
            {files && <h2>{t("工作区", "Workspace")}</h2>}
            {attachments && <h2>{t("添加文件", "Attach files")}</h2>}
            <button className="done" onClick={menu.back}>
              {t("关闭", "Close")}
            </button>
            <fieldset disabled={disabled}>
              {attachments ? (
                <div className="attachment-picker">
                  <p>{t("选择图片或普通文件，最多 4 个，每个不超过 10 MiB。", "Choose up to four images or files, 10 MiB each.")}</p>
                  <input type="file" multiple ref={input} aria-label={t("选择文件", "Choose files")} onChange={(e) => {
                    const next = [...(extra.files ?? []), ...Array.from(e.target.files ?? [])];
                    e.target.value = "";
                    if (!validFiles(next)) { fail(true); return; }
                    fail(false); change({files: next}); menu.back();
                  }} />
                  {error && <p role="alert">{t("最多 4 个文件，每个 ≤10 MiB", "4 files, ≤10 MiB each")}</p>}
                </div>
              ) : files ? (
                view.cwd && (
                  <Files key={view.cwd} view={view} t={t} insert={insert} />
                )
              ) : (
                <Options t={t} view={view} extra={extra} change={change} server={server} initialTab={commandPanel ? "commands" : "model"} initialCommand={menu.panel?.startsWith("commands:") ? menu.panel.slice(9) : undefined} />
              )}
            </fieldset>
          </div>
        </Panel>
      )}
    </>
  );
}
