import { inWorkspace, childPath, slash, windowsPath, windowsTarget } from "./workspacePath";
import { useEffect, useState } from "react";
import type { Translate } from "../app/shell";
import { headers, taskBase, type View } from "../transport/task";
import type { Server } from "../transport/read";

type Skill = { id: string; name: string; description?: string };
type Entry = { name: string; kind: string; path?: string };
type Item = {
  label: string;
  value: string;
  skill?: Skill;
  command?: string;
  directory?: boolean;
};
export function Suggestions({
  view,
  references,
  initial,
  commands = true,
  value,
  cursor,
  t,
  pick,
}: {
  view: Pick<View, "id" | "cwd" | "remote"> & { attachment?: string; claudeBase?: string; fileRead?:boolean };
  references?: {start:number}[];
  initial?: {cli: string; server: Server; rootId?:string; directoryId?:string; remoteId?:string};
  commands?: boolean;
  value: string;
  cursor: number;
  t: Translate;
  pick: (start: number, end: number, item: Item) => void;
}) {
  const initialCli = initial?.cli;
  const server = initial?.server;
  const remoteId = initial?.remoteId;
  const remote = !!remoteId || !!view.remote;
  const claude = initialCli === "claude" || !!view.claudeBase;
  const before = value.slice(0, cursor);
  const windows = windowsPath(view.cwd);
  const match = /(?:^|\s|[^\x00-\x7f](?=[@$/]))([@$\/])([^\s]*)$/.exec(before) ||
    (windows && !/\s$/.test(before) ? /(?:^|\s|[^\x00-\x7f](?=@))(@)([^@\r\n]*)$/.exec(before) : null);
  const query = match?.[2] || "";
  const start = match ? cursor - query.length - 1 : cursor;
  const selected = references?.some(ref=>ref.start===start);
  const trigger = (match?.[1] === "@" && (view.fileRead === false || selected)) ||
    (match?.[1] === "/" && !commands) ? undefined : match?.[1];
  const [skills, setSkills] = useState<Skill[]>([]);
  const [entries, setEntries] = useState<Entry[]>([]);
  const [more, setMore] = useState(false);
  const [page, setPage] = useState(0);
  const [loading, setLoading] = useState(false);
  const [truncated, setTruncated] = useState(false);
  const [error, setError] = useState(false);
  const pathQuery = windows ? slash(query) : query;
  const split = pathQuery.lastIndexOf("/");
  const folder = split < 0 ? "" : pathQuery.slice(0, split + 1);
  const needle = trigger === "@" ? (split < 0 ? query : pathQuery.slice(split + 1)) : "";
  const directory = windows ? windowsTarget(view.cwd!, folder) :
    (folder.startsWith("/") ? folder : [view.cwd, folder].join("/"))
      .replace(/\/+/g, "/")
      .replace(/\/$/, "") || "/";
  useEffect(() => {
    setPage(0);
  }, [trigger, directory, needle]);
  useEffect(() => {
    if (trigger !== "@" && trigger !== "$" && !(trigger === "/" && initialCli === "claude")) return;
    if (trigger === "@" && (!directory || (remote && !inWorkspace(view.cwd,directory)) || (windows && initialCli && (!initial?.rootId || !initial.directoryId)))) {
      setError(true);
      setEntries([]);
      setMore(false);
      setLoading(false);
      return;
    }
    const c = new AbortController();
    setError(false);
    setLoading(true);
    setTruncated(false);
    setMore(false);
    if (trigger === "@") setEntries([]);
    else setSkills([]);
    const base = remoteId ? "/api/jmux/codex-remote/" + encodeURIComponent(remoteId) + "/initial" :
      initialCli ? "/api/providers/initial" : view.claudeBase ?? taskBase(view);
    const timer = setTimeout(
      async () => {
        try {
          const body = {
            revision: view.remote?.revision,
            expectedRoot: view.cwd,
            cli: initialCli,
            rootId: initial?.rootId,
            directoryId: initial?.directoryId,
            ...(trigger === "@" ? {
              page,
              query: needle || undefined,
              ...(view.claudeBase
                ? { path: directory }
                : { attachment: view.attachment, directory }),
            } : {}),
          };
          const response = await fetch(
            base + (trigger === "@" ? "/files" : "/skills"),
            {
              signal: AbortSignal.any([c.signal, AbortSignal.timeout(remoteId ? 20000 : 10000)]),
              cache: "no-store",
              redirect: "error",
              headers: {
                "Content-Type": "application/json",
                ...view.remote?.headers,
                ...(server ? headers(server) : {}),
                ...(view.attachment ? { "X-JMux-View": view.attachment } : {}),
              },
              ...(trigger === "@" || initialCli
                ? { method: "POST", body: JSON.stringify(body) }
                : {}),
            },
          );
          if (response.status === 401 && !c.signal.aborted) window.dispatchEvent(new Event("jmux:revoked"));
          if (!response.ok) throw Error();
          const data = await response.json();
          if (c.signal.aborted) return;
          if (trigger === "@") {
            setEntries(data.entries || []);
            setMore(!!data.hasMore);
            setTruncated(!!data.truncated);
          } else {
            const rows:Skill[]=data.skills || [];
            const names = new Set<string>();
            setSkills(rows.filter(skill=>{
              if(initialCli==="claude" && names.has(skill.name)) return false;
              names.add(skill.name);
              return true;
            }));
          }
        } catch {
          if (!c.signal.aborted) setError(true);
        } finally {
          if (!c.signal.aborted) setLoading(false);
        }
      },
      trigger === "@" && needle ? 140 : 0,
    );
    return () => {
      clearTimeout(timer);
      c.abort();
    };
  }, [
    trigger,
    directory,
    page,
    needle,
    view.id,
    view.attachment,
    view.cwd,
    view.claudeBase,
    initialCli,
    remoteId,
    remote,
    windows,
    initial?.rootId,
    initial?.directoryId,
    server,
  ]);
  if (!trigger) return null;
  const items: Item[] =
    trigger === "$"
      ? skills
          .filter((s) => (!claude || /^[\w.:-]+$/.test(s.name)) && s.name.toLowerCase().includes(query.toLowerCase()))
          .map((s) => ({ label: s.name, value: "$" + s.name + " ", skill: s }))
      : trigger === "/"
        ? (initialCli
            ? claude ? [...new Set(["goal","review","help","cost", ...skills.map(s=>s.name).filter(n=>/^[\w.:-]+$/.test(n))])] : ["goal","review"]
            : ["goal", "compact", "review", ...(claude ? ["model","effort","help","cost"] : ["clear"])])
            .filter((s) => s.includes(query.toLowerCase()))
            .map((s) => ({ label: "/" + s, value: "/" + s + " ", command: s }))
        : entries
            .filter((e) => ["file", "directory"].includes(e.kind))
            .flatMap((e) => {
              if (!directory || !e.name) return [];
              const path = childPath(directory,e.path || e.name,view.cwd || "/",e.kind==="file");
              if (!path || (remote && !inWorkspace(view.cwd,path))) return [];
              const label = e.path ? (windows ? slash(e.path) : e.path) : windows ? e.name : path.slice(1);
              return [{
                label: label + (e.kind === "directory" ? "/" : ""),
                value: "@" + path + " ",
                directory: e.kind === "directory",
              }];
            });
  return (
    <div
      className="suggestions"
      role="listbox"
      aria-label={t("输入建议", "Suggestions")}
    >
      {loading && trigger !== "/" && (
        <span role="status">{t("检索中…", "Searching…")}</span>
      )}
      {trigger !== "/" && error && (
        <span role="alert">{t("加载建议失败", "Suggestions unavailable")}</span>
      )}
      {!loading && !error && !items.length && (
        <span>{t("没有匹配项", "No matches")}</span>
      )}
      {items.map((item) => (
        <button
          type="button"
          role="option"
          aria-selected="false"
          key={item.label}
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => pick(start, cursor, item)}
        >
          {item.label}
          {item.skill?.description && <small>{item.skill.description}</small>}
        </button>
      ))}
      {trigger === "@" && truncated && (
        <small>
          {t(
            "仅显示部分结果，可输入子目录缩小范围",
            "Partial results; narrow by directory",
          )}
        </small>
      )}
      {trigger === "@" && (
        <div className="suggestion-pages">
          {page > 0 && (
            <button
              type="button"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => setPage(page - 1)}
            >
              {t("上一页", "Previous")}
            </button>
          )}
          {more && (
            <button
              type="button"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => setPage(page + 1)}
            >
              {t("下一页", "Next")}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
