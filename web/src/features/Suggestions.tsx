import { useEffect, useState } from "react";
import type { Translate } from "../app/shell";
import type { View } from "../transport/task";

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
  value,
  cursor,
  t,
  pick,
}: {
  view: Pick<View, "id" | "cwd"> & { attachment?: string; claudeBase?: string };
  value: string;
  cursor: number;
  t: Translate;
  pick: (start: number, end: number, item: Item) => void;
}) {
  const before = value.slice(0, cursor);
  const match = /(?:^|\s|[^\x00-\x7f](?=@))([@$\/])([^\s]*)$/.exec(before);
  const trigger =
      view.claudeBase && match?.[1] !== "@" ? undefined : match?.[1],
    query = match?.[2] || "";
  const start = match ? cursor - query.length - 1 : cursor;
  const [skills, setSkills] = useState<Skill[]>([]);
  const [entries, setEntries] = useState<Entry[]>([]);
  const [more, setMore] = useState(false);
  const [page, setPage] = useState(0);
  const [loading, setLoading] = useState(false);
  const [truncated, setTruncated] = useState(false);
  const [error, setError] = useState(false);
  const slash = query.lastIndexOf("/");
  const folder = slash < 0 ? "" : query.slice(0, slash + 1);
  const needle = slash < 0 ? query : query.slice(slash + 1);
  const directory =
    (folder.startsWith("/") ? folder : [view.cwd, folder].join("/"))
      .replace(/\/+/g, "/")
      .replace(/\/$/, "") || "/";
  useEffect(() => {
    setPage(0);
  }, [trigger, directory, needle]);
  useEffect(() => {
    if (trigger !== "@" && trigger !== "$") return;
    const c = new AbortController();
    setError(false);
    setLoading(true);
    setTruncated(false);
    setMore(false);
    if (trigger === "@") setEntries([]);
    else setSkills([]);
    const base =
      view.claudeBase ?? `/api/jmux/codex-tasks/${encodeURIComponent(view.id)}`;
    const timer = setTimeout(
      async () => {
        try {
          const body = {
            expectedRoot: view.cwd,
            page,
            query: needle || undefined,
            ...(view.claudeBase
              ? { path: directory }
              : { attachment: view.attachment, directory }),
          };
          const response = await fetch(
            base + (trigger === "@" ? "/files" : "/skills"),
            {
              signal: AbortSignal.any([c.signal, AbortSignal.timeout(10000)]),
              cache: "no-store",
              headers: {
                "Content-Type": "application/json",
                ...(view.attachment ? { "X-JMux-View": view.attachment } : {}),
              },
              ...(trigger === "@"
                ? { method: "POST", body: JSON.stringify(body) }
                : {}),
            },
          );
          if (!response.ok) throw Error();
          const data = await response.json();
          if (c.signal.aborted) return;
          if (trigger === "@") {
            setEntries(data.entries || []);
            setMore(!!data.hasMore);
            setTruncated(!!data.truncated);
          } else setSkills(data.skills || []);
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
  ]);
  if (!trigger) return null;
  const items: Item[] =
    trigger === "$"
      ? skills
          .filter((s) => s.name.toLowerCase().includes(query.toLowerCase()))
          .map((s) => ({ label: s.name, value: "$" + s.name + " ", skill: s }))
      : trigger === "/"
        ? ["goal", "compact", "review", "clear"]
            .filter((s) => s.includes(query.toLowerCase()))
            .map((s) => ({ label: "/" + s, value: "/" + s + " ", command: s }))
        : entries
            .filter((e) => ["file", "directory"].includes(e.kind))
            .map((e) => {
              const relative = e.path || e.name;
              const path = relative.startsWith("/")
                ? relative
                : `${directory === "/" ? "" : directory}/${relative}`;
              return {
                label:
                  (e.path || path.slice(1)) +
                  (e.kind === "directory" ? "/" : ""),
                value: "@" + path + " ",
                directory: e.kind === "directory",
              };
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
