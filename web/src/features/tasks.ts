import { useEffect, useRef, useState } from "react";
import { read } from "../transport/read";
import { status, type Row } from "./filter";
export type Task = Row & {
  cwd?: string;
  activeFlags?: string[] | null;
  projectId?: string;
  archiveRevision?: string;
  updatedAt?: number;
  parentThreadId?: string;
  agentNickname?: string;
  agentRole?: string;
};
type Page = { tasks: Task[]; nextCursor?: string | null };
export function useSource(path: string | null) {
  const [rows, save] = useState<Task[]>([]),
    [failed, error] = useState(false),
    [busy, setBusy] = useState(true);
  const request = useRef<AbortController | null>(null);
  async function load() {
    if (!path) return;
    request.current?.abort();
    const controller = new AbortController();
    request.current = controller;
    setBusy(true);
    error(false);
    const seen = new Set<string>();
    const tasks: Task[] = [];
    let after: string | undefined;
    try {
      // 两个来源各自走完游标。首屏先展示，后续批量合并，避免每页重排项目。
      for (;;) {
        const page: Page = await read<Page>(
          path + (after ? (path.includes("?") ? "&" : "?") + new URLSearchParams({ cursor: after }) : ""),
          controller.signal,
        );
        if (controller.signal.aborted) return;
        if (
          !Array.isArray(page.tasks) ||
          page.tasks.some((r) => !r || typeof r.id !== "string" || !r.id)
        ) throw Error();
        tasks.push(...page.tasks);
        if (!page.nextCursor) break;
        if (typeof page.nextCursor !== "string" || seen.has(page.nextCursor)) throw Error();
        if (!after) save(tasks.slice());
        seen.add(page.nextCursor);
        after = page.nextCursor;
      }
      save(tasks);
    } catch {
      if (!controller.signal.aborted) {
        // 授权范围可能已缩小，首屏失败时不能继续展示上次的项目。
        save(tasks);
        error(true);
      }
    } finally {
      if (!controller.signal.aborted) setBusy(false);
    }
  }
  useEffect(() => {
    if (!path) { save([]); error(false); setBusy(false); }
    void load();
    return () => request.current?.abort();
  }, [path]);
  return { rows, failed, busy, load };
}
const priority = { wait: 0, run: 1, ready: 2, error: 3, unknown: 4 };
function projectKey(path: string) {
  // 只合并盘符和分隔符的等价写法，不折叠启用了大小写敏感的子目录。
  return /^[a-z]:[\\/]/i.test(path)
    ? path[0].toUpperCase() + path.slice(1).replaceAll("\\", "/").replace(/\/+$/, "")
    : path;
}
export function mergeTasks(active: Task[], saved: Task[]) {
  const catalog = new Map(saved.map((row) => [row.id, row]));
  const live = new Map(active.map((row) => [row.id, row]));
  return [...new Set([...live.keys(), ...catalog.keys()])]
    .map((id) => {
      const a = live.get(id),
        b = catalog.get(id),
        row = (a ?? b)!;
      const projectId = projectKey(a?.projectId || b?.projectId || a?.cwd || b?.cwd || "");
      return {
        ...row,
        status: row.status === "active" && row.activeFlags?.length ? "waiting" : row.status,
        title: row.title || b?.title,
        projectId,
        projectPath: row.cwd || b?.cwd,
        alias: projectId,
        stored: !a,
        updatedAt: row.updatedAt ?? b?.updatedAt,
      };
    })
    .sort(
      (a, b) =>
        priority[status(a.status)] - priority[status(b.status)] ||
        (b.updatedAt ?? -Infinity) - (a.updatedAt ?? -Infinity) ||
        0,
    );
}
