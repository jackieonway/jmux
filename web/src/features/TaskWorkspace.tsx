import "./TaskWorkspace.css";
import { useEffect, useState, type ReactNode } from "react";
import { Icon, Panel } from "../design/kit";
import type { Translate } from "../app/shell";
import type { View } from "../transport/task";
import { taskBase } from "../transport/task";
import { Files, resource, type Overlay } from "./Tools";
import { Picture } from "./Timeline";
import { childPath, leaf } from "./workspacePath";

type Change = { path: string; scope: "staged" | "unstaged" | "untracked"; added?: number | null; removed?: number | null };
type Changes = { repository: boolean; branch?: string | null; files?: Change[]; truncated?: boolean };
type Patch = { patch: string; truncated: boolean };

export function TaskWorkspace({
  t, view, menu, project, host, live, git, fileRead, terminal, terminalDisabled,
  openTerminal, terminalError, terminalOpening, newProject, insert, draftFiles,
}: {
  t: Translate;
  view: View & { cwd: string };
  menu: Overlay;
  project?: ReactNode;
  host?: string;
  live: boolean;
  git: boolean;
  fileRead: boolean;
  terminal: boolean;
  terminalDisabled: boolean;
  openTerminal: () => void;
  terminalError: string;
  terminalOpening: boolean;
  newProject?: () => void;
  insert?: (ref: string, directory: boolean, close: () => void) => void;
  draftFiles?: File[];
}) {
  const [changes, setChanges] = useState<Changes>();
  const [failed, setFailed] = useState(false);
  const [refresh, setRefresh] = useState(0);
  const [selected, select] = useState<Change>();
  const [patch, setPatch] = useState<Patch>();
  const [patchFailed, setPatchFailed] = useState(false);
  const [retry, retryPatch] = useState(0);
  const panel = menu.panel?.split(":");
  const inWorkspace = panel?.[0] === "workspace";
  const page = inWorkspace ? panel[1] : undefined;
  const visibleChange = page === "patch" ? selected : undefined;
  const readChanges = live && git && inWorkspace;

  useEffect(() => {
    if (!readChanges) return;
    const controller = new AbortController();
    setFailed(false);
    resource("changes", view, AbortSignal.any([controller.signal, AbortSignal.timeout(40000)]), {
      attachment: view.attachment,
      expectedRoot: view.cwd,
    }).then(value => {
      if (!controller.signal.aborted) setChanges(value);
    }).catch(() => {
      if (controller.signal.aborted) return;
      setChanges(undefined);
      setFailed(true);
    });
    return () => controller.abort();
  }, [readChanges, refresh]);

  useEffect(() => {
    if (!visibleChange || !readChanges) return;
    const controller = new AbortController();
    setPatch(undefined);
    setPatchFailed(false);
    resource("changes", view, AbortSignal.any([controller.signal, AbortSignal.timeout(40000)]), {
      attachment: view.attachment,
      expectedRoot: view.cwd,
      path: visibleChange.path,
      scope: visibleChange.scope,
    }).then(value => {
      if (!controller.signal.aborted) setPatch(value);
    }).catch(() => {
      if (!controller.signal.aborted) setPatchFailed(true);
    });
    return () => controller.abort();
  }, [visibleChange, readChanges, retry]);

  const branch = live && changes?.repository ? changes.branch ?? t("分离的 HEAD", "Detached HEAD") : "";
  const title = page === "files" || page === "untracked" ? t("文件", "Files")
    : page === "attachments" ? t("会话附件", "Attachments")
    : page === "changes" || page === "patch" ? t("变更", "Changes")
    : t("工作区", "Workspace");
  const pictures = fileRead ? [...new Set(view.messages.flatMap(message => (message.images ?? [])
    .filter(image => ["user", "user-recorded"].includes(image.kind) && Number.isSafeInteger(image.index) && image.index >= 0)
    .map(image => taskBase(view) + "/item-image?" + new URLSearchParams({
      item: message.turnId + "/" + message.id,
      kind: image.kind,
      index: String(image.index),
    }))))] : [];
  const groups = [
    { key: "unstaged", title: t("未暂存", "Unstaged") },
    { key: "staged", title: t("已暂存", "Staged") },
    { key: "untracked", title: t("未跟踪", "Untracked") },
  ] as const;

  return <>
    <button type="button" className="workspace-trigger" aria-label={t("打开工作区", "Open workspace")}
      aria-haspopup="dialog" aria-expanded={inWorkspace} onClick={() => menu.open("workspace")}>
      {!project && <Icon name="folder" size={16} />}
      <span className="truncate">{project ?? leaf(view.cwd)}</span>
      {branch && <small className="workspace-trigger-branch truncate">{branch}</small>}
      <Icon name="next" size={14} />
    </button>
    {inWorkspace && <Panel label={title} sheet className="workspace-panel" close={menu.back}>
      <div className="workspace-panel-heading">
        <h2>{title}</h2>
        <button type="button" onClick={menu.back}>{page ? t("返回", "Back") : t("关闭", "Close")}</button>
      </div>
      {!page && <>
        <div className="workspace-identity">
          <div><strong>{project ?? leaf(view.cwd)}</strong></div>
          {host && <span>{host}</span>}
          {branch && <bdi>{branch}</bdi>}
          <code>{view.cwd}</code>
        </div>
        <div className="workspace-actions">
          {git && <button type="button" disabled={!live} onClick={() => menu.open("workspace:changes")}>
            <Icon name="changes" size={20} />{t("变更", "Changes")}
          </button>}
          {fileRead && <button type="button" disabled={!live} onClick={() => menu.open("workspace:files")}>
            <Icon name="folder" size={20} />{t("文件", "Files")}
          </button>}
          {terminal && <button type="button" disabled={terminalDisabled} onClick={openTerminal}>
            <Icon name="terminal" size={20} />{terminalOpening ? t("正在连接", "Connecting") : terminalDisabled ? t("终端不可用", "Terminal unavailable") : t("终端", "Terminal")}
          </button>}
        </div>
        {terminalError && <p role="alert">{terminalError}</p>}
        {(fileRead || !!draftFiles?.length) && <button type="button" className="workspace-row" onClick={() => menu.open("workspace:attachments")}>
          {t("会话附件", "Attachments")}<Icon name="next" size={16} />
        </button>}
        {newProject && <button type="button" className="workspace-row" onClick={newProject}>
          {t("在其他项目新建会话", "New session in another project")}<Icon name="next" size={16} />
        </button>}
      </>}
      {page && !live && page !== "attachments" && <p role="status">{t("等待会话重新连接。", "Waiting for the session to reconnect.")}</p>}
      {page === "files" && live && fileRead && <div className="tools">
        <Files view={view} t={t} scoped insert={insert && ((value, directory) => insert(value, directory, () => history.go(-2)))} />
      </div>}
      {page === "untracked" && live && fileRead && selected && <div className="tools">
        <Files key={selected.path} view={view} t={t} scoped initialPath={childPath(view.cwd, selected.path, view.cwd, true)} />
      </div>}
      {page === "attachments" && <>
        {!!draftFiles?.length && <ul className="workspace-draft-files">
          {draftFiles.map((file, index) => <li key={index}>{file.name} <small>{t("待发送", "Draft")}</small></li>)}
        </ul>}
        {live && !!pictures.length && <div className="workspace-pictures">
          {pictures.map(url => <Picture key={url} url={url} attachment={view.attachment} t={t}/>)}
        </div>}
        {!draftFiles?.length && (!live || !pictures.length) &&
          <p role="status">{t("当前加载的消息中没有可预览的附件。", "No previewable attachments in the loaded messages.")}</p>}
      </>}
      {page === "changes" && live && <>
        <div className="workspace-change-heading">
          <span>{branch || t("工作区", "Workspace")}</span>
          <button type="button" onClick={() => { setChanges(undefined); setFailed(false); setRefresh(n => n + 1); }}>
            <Icon name="refresh" size={16} />{t("刷新", "Refresh")}
          </button>
        </div>
        {failed ? <p role="alert">{t("无法读取 Git 变更，请检查主机连接和 Git。", "Could not read Git changes. Check the host connection and Git.")}</p>
          : !changes ? <p role="status">{t("正在读取变更…", "Loading changes…")}</p>
          : !changes.repository ? <p>{t("当前目录没有可用的 Git 仓库。", "No Git repository is available for this directory.")}</p>
          : !changes.files?.length ? <p>{t("当前目录没有未提交的变更。", "There are no uncommitted changes in this directory.")}</p>
          : <>
            {groups.map(group => {
              const files = changes.files?.filter(row => row.scope === group.key) ?? [];
              if (!files.length) return null;
              const totals = files.reduce(([added, removed], row) => [added + (row.added ?? 0), removed + (row.removed ?? 0)], [0, 0]);
              return <div key={group.key} className="workspace-change-group">
                <div className="workspace-change-summary">
                  <h3>{group.title} · {files.length}</h3>
                  {group.key !== "untracked" && <span className="workspace-counts">
                    <b className="workspace-added">+{totals[0]}</b>
                    <b className="workspace-removed">−{totals[1]}</b>
                  </span>}
                </div>
                {files.map(row => {
                  const content = <><code>{row.path}</code><span className="workspace-counts">
                    {row.added != null && <b className="workspace-added">+{row.added}</b>}
                    {row.removed != null && <b className="workspace-removed">−{row.removed}</b>}
                  </span></>;
                  return row.scope === "untracked" && !fileRead ? <div key={row.path} className="workspace-row">{content}</div>
                    : <button type="button" className="workspace-row" key={row.path} onClick={() => {
                      setPatch(undefined);
                      setPatchFailed(false);
                      select(row);
                      menu.open(row.scope === "untracked" ? "workspace:untracked" : "workspace:patch");
                    }}>{content}<Icon name="next" size={16}/></button>;
                })}
              </div>;
            })}
            {changes.truncated && <p>{t("变更较多，仅显示部分文件。", "Only some changed files are shown.")}</p>}
          </>}
      </>}
      {page === "patch" && live && (visibleChange ? <>
        <code className="workspace-patch-path">{visibleChange.path}</code>
        {patchFailed ? <>
          <p role="alert">{t("无法读取差异。", "Could not read the diff.")}</p>
          <button type="button" onClick={() => retryPatch(n => n + 1)}>{t("重试", "Retry")}</button>
        </> : !patch ? <p role="status">{t("正在读取差异…", "Loading diff…")}</p>
          : !patch.patch ? <p>{t("此文件已没有该项变更。", "This change is no longer present.")}</p>
          : <>
            <pre className="workspace-patch">{patch.patch.split("\n").map((line, index) =>
              <span key={index} data-line={line.charAt(0)}>{line}{"\n"}</span>
            )}</pre>
            {patch.truncated && <p>{t("差异超过大小上限。", "This diff exceeds the preview limit.")}</p>}
          </>}
      </> : <p>{t("请返回变更列表选择文件。", "Return to the changes list and select a file.")}</p>)}
    </Panel>}
  </>;
}
