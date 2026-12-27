import { useEffect, useState } from "react";
import type { Translate } from "../app/shell";
import { Badge, Icon } from "../design/kit";
import { Segments } from "../design/sessionControls";
import { label, status, useFilter } from "../features/filter";
import { read, type Server } from "../transport/read";
import { RemoteControl, RemoteMessages, messages } from "./RemoteControl";
import "./remote-projects.css";

const base = "/api/jmux/codex-remote";
type Workspace = {
  id: string;
  label: string;
  host: string;
  available: boolean;
  writable?: boolean;
};
type Thread = { id: string; title: string; status: string; updatedAt: number };

export function ProjectSource({
  t,
  remote,
  toggle,
  options,
  value,
  select,
  disabled,
}: {
  t: Translate;
  remote: boolean;
  toggle: () => void;
  options: Map<string, string>;
  value: string;
  select: (value: string) => void;
  disabled?: boolean;
}) {
  return (
    <div className="project-source">
      <Segments
        label={t("项目来源", "Project source")}
        options={[t("本地", "Local"), t("远程", "Remote")]}
        selected={Number(remote)}
        select={(index) => {
          if (index !== Number(remote)) toggle();
        }}
        disabled={disabled}
      />
      <label>
        <Icon name="folder" size={17} />
        <span>{t("工作区", "Workspace")}</span>
        <select
          aria-label={
            remote
              ? t("远程工作区", "Remote workspace")
              : t("本地工作区", "Local workspace")
          }
          disabled={disabled || !options.size}
          value={value}
          onChange={(e) => select(e.target.value)}
        >
          <option value="">
            {remote
              ? t("选择工作区", "Choose workspace")
              : t("全部工作区", "All workspaces")}
          </option>
          {[...options].map(([id, name]) => (
            <option key={id} value={id}>
              {name}
            </option>
          ))}
        </select>
      </label>
    </div>
  );
}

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

export function RemoteProjects({
  t,
  local,
  server,
}: {
  t: Translate;
  local: () => void;
  server: Server;
}) {
  const [version, refresh] = useState(0);
  const [selected, choose] = useState("");
  const [thread, open] = useState<Thread>();
  const [control, setControl] = useState(false);
  const directory = useRemote(base, version, workspaces);
  const options = new Map(
    (directory?.data || []).map((w) => [
      w.id,
      [w.label, w.host, !w.available && t("未连接", "Disconnected")]
        .filter(Boolean)
        .join(" · "),
    ]),
  );
  const workspace = directory?.data?.find((w) => w.id === selected);
  const path = workspace?.available
    ? base + "/" + encodeURIComponent(workspace.id)
    : undefined;
  const list = useRemote(path, version, threads);
  const current = list?.data?.threads.find((row) => row.id === thread?.id);
  const detail = path && current ? path + "/" + encodeURIComponent(current.id) : undefined;
  const timeline = useRemote(detail, version, messages);
  const allowed = workspace?.writable === true && server.capabilities.taskWrite === true;
  const controlling = !!(control && allowed && detail);
  useEffect(() => { if (!allowed) setControl(false); }, [allowed]);
  const retry = () => refresh((n) => n + 1);
  const failed = directory?.failed || list?.failed || timeline?.failed;
  const busy = !directory || (path && !list) || (current && !timeline);
  return (
    <>
      <header className="top">
        {thread ? (
          <button
            type="button"
            aria-label={t("返回会话列表", "Back to sessions")}
            onClick={() => { setControl(false); open(undefined); }}
          >
            <Icon name="back" />
          </button>
        ) : (
          <span className="logo">
            <Icon name="code" />
          </span>
        )}
        <div className="min-w-0 flex-1">
          <h1>
            Codex{" "}
            <span className="badge">{controlling ? t("远程控制", "Remote control") : t("远程只读", "Remote · Read only")}</span>
          </h1>
          {!controlling && <div className="scope-label truncate">
            {current?.title ||
              workspace?.host ||
              t("远程工作区", "Remote workspace")}
          </div>}
        </div>
        {!controlling && <button type="button" aria-label={t("刷新", "Refresh")} onClick={retry}>
          <Icon name="refresh" />
        </button>}
      </header>
      <ProjectSource
        t={t}
        remote
        toggle={local}
        options={options}
        value={workspace?.id || ""}
        select={(id) => {
          setControl(false);
          choose(id);
          open(undefined);
        }}
      />
      <section className="project remote-project">
        {failed ? (
          <div role="alert">
            <p>
              {t(
                "远程内容加载失败，请检查连接。",
                "Could not load remote data. Check the connection.",
              )}
            </p>
            <button type="button" onClick={retry}>
              {t("重试", "Retry")}
            </button>
          </div>
        ) : busy ? (
          <p role="status">{t("正在读取…", "Loading…")}</p>
        ) : !options.size ? (
          <p>
            {t("没有可用的远程工作区。", "No remote workspaces are available.")}
          </p>
        ) : !workspace ? (
          <p>
            {t(
              "选择远程工作区以查看会话。",
              "Choose a remote workspace to view sessions.",
            )}
          </p>
        ) : !workspace.available ? (
          <p role="status">
            {t(
              "此主机未连接，请在连接恢复后刷新。",
              "Host disconnected. Refresh after reconnecting.",
            )}
          </p>
        ) : thread && !current ? (
          <p>
            {t(
              "此会话已不在最近的列表中。",
              "This session is no longer in the recent list.",
            )}
          </p>
        ) : current ? (
          <>
            <h2 dir="auto">
              {current.title || t("未命名会话", "Untitled session")}
            </h2>
            {controlling && detail ? (
              <RemoteControl key={detail} url={detail + "/control"} server={server} t={t}
                exit={() => {setControl(false); retry();}} />
            ) : <>
              {allowed && <button type="button" className="primary remote-attach"
                onClick={() => setControl(true)}>{t("接入控制", "Attach control")}</button>}
              {timeline?.data && <RemoteMessages data={timeline.data} t={t} />}
            </>}
          </>
        ) : (
          <>
            <h2 dir="auto">{workspace.label}</h2>
            {list?.data?.hasMore && (
              <p className="sub">
                {t("仅展示最近的会话。", "Showing recent sessions only.")}
              </p>
            )}
            <RemoteThreads
              key={workspace.id}
              t={t}
              rows={list?.data?.threads ?? []}
              open={open}
            />
          </>
        )}
      </section>
    </>
  );
}

function RemoteThreads({ t, rows, open }: {
  t: Translate;
  rows: Thread[];
  open: (row: Thread) => void;
}) {
  const { controls, visible } = useFilter(rows, t, true);
  const date = new Intl.DateTimeFormat(t("zh-CN", "en"), {
    dateStyle: "medium",
    timeStyle: "short",
  });
  return (
    <>
      {rows.length > 0 && controls}
      {!visible.length && (
        <p>{t("暂无会话", "No sessions yet")}</p>
      )}
      {visible.map((row) => {
        const state = status(row.status);
        const time = new Date(
          row.updatedAt < 1e12 ? row.updatedAt * 1000 : row.updatedAt,
        );
        return (
          <button
            type="button"
            className="task-card"
            key={row.id}
            onClick={() => open(row)}
          >
            <span className="row-title">
              <span className="logo">
                <Icon name="code" size={18} />
              </span>
              <strong dir="auto" className="truncate flex-1">
                {row.title || t("未命名会话", "Untitled session")}
              </strong>
              <Icon name="next" size={16} />
            </span>
            <span className="row-foot">
              <span>
                {row.updatedAt > 0 && Number.isFinite(time.getTime())
                  ? date.format(time)
                  : "—"}
              </span>
              <Badge state={state}>{label(t)[state]}</Badge>
            </span>
          </button>
        );
      })}
    </>
  );
}
