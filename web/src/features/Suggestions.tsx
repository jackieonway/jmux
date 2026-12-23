import { useEffect, useState } from "react";
import type { Translate } from "../app/shell";
import type { View } from "../transport/task";

type Skill = { id: string; name: string; description?: string };
type Entry = { name: string; kind: string };
type Item = { label: string; value: string; skill?: Skill; command?: string; directory?: boolean };
export function Suggestions({ view, value, cursor, t, pick }: {
  view: View; value: string; cursor: number; t: Translate;
  pick: (start: number, end: number, item: Item) => void;
}) {
  const before = value.slice(0, cursor);
  const match = /(?:^|\s)([@$\/])([^\s]*)$/.exec(before);
  const trigger = match?.[1], query = match?.[2] || "";
  const start = match ? cursor - query.length - 1 : cursor;
  const [skills, setSkills] = useState<Skill[]>([]);
  const [entries, setEntries] = useState<Entry[]>([]);
  const [more, setMore] = useState(false);
  const [page, setPage] = useState(0);
  const [error, setError] = useState(false);
  const slash = query.lastIndexOf("/");
  const folder = slash < 0 ? "" : query.slice(0, slash + 1);
  const needle = slash < 0 ? query : query.slice(slash + 1);
  const directory = folder.startsWith("/") ? folder.replace(/\/$/, "") || "/" : (view.cwd || "") + (folder ? "/" + folder.replace(/\/$/, "") : "");
  useEffect(() => { setPage(0); }, [trigger, directory]);
  useEffect(() => {
    if (trigger !== "@" && trigger !== "$") return;
    const c = new AbortController();
    setError(false);
    if (trigger === "@") setEntries([]); else setSkills([]);
    const base = `/api/jmux/codex-tasks/${encodeURIComponent(view.id)}/`;
    fetch(base + (trigger === "@" ? "files" : "skills"), {
      signal:c.signal, cache:"no-store", headers:{"X-JMux-View":view.attachment,"Content-Type":"application/json"},
      ...(trigger === "@" ? {method:"POST",body:JSON.stringify({attachment:view.attachment,expectedRoot:view.cwd,directory,page})} : {})
    }).then(r => { if (!r.ok) throw Error(); return r.json(); }).then(data => {
      if (trigger === "@") { setEntries(data.entries || []); setMore(!!data.hasMore); }
      else setSkills(data.skills || []);
    }).catch(() => { if (!c.signal.aborted) setError(true); });
    return () => c.abort();
  }, [trigger, directory, page, view.id, view.attachment, view.cwd]);
  if (!trigger) return null;
  const items: Item[] = trigger === "$" ? skills.filter(s => s.name.toLowerCase().includes(query.toLowerCase())).map(s => ({label:s.name, value:"$" + s.name + " ", skill:s}))
    : trigger === "/" ? ["goal", "compact", "review", "clear"].filter(s => s.includes(query.toLowerCase())).map(s => ({label:"/" + s, value:"/" + s + " ", command:s}))
    : entries.filter(e => ["file", "directory"].includes(e.kind) && e.name.toLowerCase().includes(needle.toLowerCase())).map(e => ({label:e.name + (e.kind === "directory" ? "/" : ""),value:"@" + (directory === "/" ? "" : directory) + "/" + e.name + " ",directory:e.kind === "directory"}));
  return <div className="suggestions" role="listbox" aria-label={t("输入建议", "Suggestions")}>
    {error && <span role="alert">{t("加载建议失败", "Suggestions unavailable")}</span>}
    {!error && !items.length && <span>{t("没有匹配项", "No matches")}</span>}
    {items.map(item => <button type="button" role="option" aria-selected="false" key={item.label} onMouseDown={e => e.preventDefault()} onClick={() => pick(start,cursor,item)}>{item.label}{item.skill?.description && <small>{item.skill.description}</small>}</button>)}
    {trigger === "@" && <div className="suggestion-pages">{page > 0 && <button type="button" onMouseDown={e => e.preventDefault()} onClick={() => setPage(page - 1)}>{t("上一页", "Previous")}</button>}{more && <button type="button" onMouseDown={e => e.preventDefault()} onClick={() => setPage(page + 1)}>{t("下一页", "Next")}</button>}</div>}
  </div>;
}
