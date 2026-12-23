import { useEffect, useState } from "react";
import { Panel } from "../design/kit";
import { read, type Server } from "../transport/read";
import { headers } from "../transport/task";
import type { Translate } from "../app/shell";
type Skill = {id:string; name:string; scope:string; description?:string};
type Row = {name:string; kind:string};
export function ClaudeTools({base, cwd, model, server, t, insert, disabled, canSwitch, switchModel}: {base:string; cwd:string; model?:string; server:Server; t:Translate; insert:(text:string)=>void; disabled:boolean; canSwitch:boolean; switchModel:(model:string)=>void}) {
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<"files"|"skills"|"commands"|"models">("files");
  const [directory, setDirectory] = useState(cwd || "/");
  const [page, setPage] = useState(0);
  const [files, setFiles] = useState<{entries:Row[];hasMore:boolean}>();
  const [skills, setSkills] = useState<Skill[]>([]);
  const [models, setModels] = useState<{value?:string;model?:string;label?:string;displayName?:string;description?:string}[]>([{value:"default"},{value:"sonnet"},{value:"opus"},{value:"haiku"}]);
  const [preview, setPreview] = useState<{path:string; content:string}>();
  const [error, setError] = useState("");
  function move(path:string) { setDirectory(path); setPage(0); setPreview(undefined); }
  useEffect(() => { setDirectory(cwd || "/"); setPage(0); setPreview(undefined); }, [cwd]);
  useEffect(() => {
    if (!open) return;
    const c = new AbortController(); setError("");
    if (tab === "files") {
      setFiles(undefined);
      fetch(base + "/files", {method:"POST", headers:headers(server), signal:c.signal, body:JSON.stringify({expectedRoot:cwd,path:directory,page})}).then(r => {if (!r.ok) throw Error(); return r.json();}).then(setFiles).catch(() => {if (!c.signal.aborted) setError(t("目录不可用", "Directory unavailable"));});
    } else if (tab === "skills") {
      read<{skills:Skill[]}>(base + "/skills", c.signal).then(r => setSkills(r.skills || [])).catch(() => {if (!c.signal.aborted) setError(t("技能不可用", "Skills unavailable"));});
    } else if (tab === "models") {
      read<{models:typeof models}>("/api/jmux/claude/models", c.signal).then(r => setModels(r.models?.length ? r.models : [{value:"default"},{value:"sonnet"},{value:"opus"},{value:"haiku"}])).catch(() => {if (!c.signal.aborted) setError(t("模型列表不可用", "Models unavailable"));});
    }
    return () => c.abort();
  }, [open,tab,directory,page,base,cwd]);
  async function show(path:string) {
    try {
      const response = await fetch(base + "/files", {method:"POST", headers:headers(server), body:JSON.stringify({expectedRoot:cwd,path,kind:"file"})});
      if (!response.ok) throw Error();
      const result = await response.json(); setPreview({path,content:result.content});
    } catch { setError(t("仅支持预览 1 MiB 以内的文本文件。", "Only text files up to 1 MiB can be previewed.")); }
  }
  function choose(text:string) { insert(text); setOpen(false); }
  return <><button type="button" disabled={disabled} onClick={() => setOpen(true)}>{t("工具", "Tools")}</button>
    {open && <Panel sheet label={t("会话工具", "Conversation tools")} close={() => setOpen(false)}>
      <h2>{t("会话工具", "Conversation tools")}</h2>
      <nav className="option-tabs">{([["files",t("文件", "Files")],["skills",t("技能", "Skills")],["commands",t("命令", "Commands")],["models",t("模型", "Models")]] as const).map(([key,label]) => <button type="button" key={key} aria-pressed={tab === key} onClick={() => setTab(key)}>{label}</button>)}</nav>
      {error && <p role="alert">{error}</p>}
      {tab === "files" && <><p>{t("浏览文件并插入路径引用。", "Browse files and insert a path reference.")}</p>{preview ? <section className="file-preview"><strong>{preview.path}</strong><button onClick={() => setPreview(undefined)}>{t("返回目录", "Back to files")}</button><button onClick={() => choose(`@${preview.path} `)}>{t("插入引用", "Insert reference")}</button><pre>{preview.content}</pre></section> : <><button disabled={directory === "/"} onClick={() => move(directory.split("/").slice(0,-1).join("/") || "/")}>↑ {directory}</button>{files?.entries.filter(e => ["directory","file"].includes(e.kind) && e.name && !/[\x00-\x1f\\/:]/.test(e.name)).map(e => { const path = directory === "/" ? `/${e.name}` : `${directory}/${e.name}`; return <button className="file" key={e.name} onClick={() => e.kind === "directory" ? move(path) : void show(path)}>{e.name}{e.kind === "directory" ? "/" : ""}</button>; })}{page > 0 && <button onClick={() => setPage(page - 1)}>{t("上一页", "Previous")}</button>}{files?.hasMore && <button onClick={() => setPage(page + 1)}>{t("下一页", "Next")}</button>}</>}</>}
      {tab === "skills" && <><p>{t("选择技能后，将调用命令插入输入框。", "Select a skill to insert its invocation.")}</p>{skills.filter(s => /^[\w.-]+$/.test(s.name)).map(s => <button className="file" key={s.id} onClick={() => choose(`/${s.name} `)}><strong>{s.name}</strong> · {s.scope}<small>{s.description}</small></button>)}{!skills.length && <p>{t("暂无技能", "No skills found")}</p>}</>}
      {tab === "commands" && <><p>{t("选择命令后，请在输入框确认并发送。", "Review and send the command from the composer.")}</p>{([["/help",t("查看帮助", "Help")],["/compact",t("压缩当前上下文", "Compact context")],["/model",t("打开模型选择", "Choose a model")],["/cost",t("查看使用情况", "Show usage")]] as const).map(([cmd,description]) => <button className="file" key={cmd} onClick={() => choose(cmd + " ")}><strong>{cmd}</strong><small>{description}</small></button>)}</>}
      {tab === "models" && <><p>{t("当前模型", "Current model")}：{model || t("CLI 默认（尚未记录）", "CLI default (not yet recorded)")}</p><p>{t("选择后会向 Claude 发送切换命令，并以 Claude 返回结果为准。", "Select a model to send the switch command; check Claude's response.")}</p>{models.map(m => {const name=m.value || m.model; return name && /^[\w.:[\]-]+$/.test(name) ? <button className="file" key={name} disabled={!canSwitch} onClick={() => { switchModel(name); setOpen(false); }}><strong>{m.displayName || m.label || name}</strong><small>{m.description}</small></button> : null;})}</>}
      <button type="button" onClick={() => setOpen(false)}>{t("关闭", "Close")}</button>
    </Panel>}
  </>;
}
