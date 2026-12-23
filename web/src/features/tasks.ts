import { useEffect, useRef, useState } from "react";
import { read } from "../transport/read";
import { status, type Row } from "./filter";
export type Task = Row & {
  cwd?: string;
  projectId?: string;
  updatedAt?: number;
  parentThreadId?: string;
  agentNickname?: string;
  agentRole?: string;
};
type Page = { tasks: Task[]; nextCursor?: string | null };
export function useSource(path: string) {
  const [rows, save] = useState<Task[]>([]),
    [next, cursor] = useState<string>(),
    [failed, error] = useState(false),
    [busy, setBusy] = useState(false);
  const request = useRef<AbortController | null>(null),
    retry = useRef<string | undefined>(undefined);
  async function load(after?: string) {
    request.current?.abort();
    const controller = new AbortController();
    request.current = controller;
    setBusy(true);
    error(false);
    retry.current = after;
    try {
      const page = await read<Page>(
        path + (after ? "?" + new URLSearchParams({ cursor: after }) : ""),
        controller.signal,
      );
      if (
        !Array.isArray(page.tasks) ||
        page.tasks.some((r) => !r || typeof r.id !== "string" || !r.id)
      )
        throw Error();
      if (controller.signal.aborted) return;
      save((old) => (after ? [...old, ...page.tasks] : page.tasks));
      cursor(
        page.nextCursor && page.nextCursor !== after
          ? page.nextCursor
          : undefined,
      );
    } catch {
      if (!controller.signal.aborted) error(true);
    } finally {
      if (!controller.signal.aborted) setBusy(false);
    }
  }
  useEffect(() => {
    void load();
    return () => request.current?.abort();
  }, [path]);
  return { rows, next, failed, busy, load, retry: () => load(retry.current) };
}
const priority = { wait: 0, run: 1, ready: 2, error: 3, unknown: 4 };
export function mergeTasks(active: Task[], saved: Task[]) {
  const catalog = new Map(saved.map((row) => [row.id, row]));
  const live = new Map(active.map((row) => [row.id, row]));
  return [...new Set([...live.keys(), ...catalog.keys()])]
    .map((id) => {
      const a = live.get(id),
        b = catalog.get(id),
        row = (a ?? b)!;
      const projectId = a?.projectId || b?.projectId || a?.cwd || b?.cwd || "";
      return {
        ...row,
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
