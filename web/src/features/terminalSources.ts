import { read } from "../transport/read";
import type { Row } from "./filter";

type Result = { sessions: (Row & { cwd?: string; archived?:boolean; generation?:unknown })[]; discovery?: string; tmuxRuntime?: string };

export async function terminalSource(dedicated: boolean, signal: AbortSignal) {
  const path = dedicated ? "/api/providers/dedicated" : "/api/jmux/sessions";
  const result = await read<Result>(path, signal);
  if (!Array.isArray(result.sessions) || result.discovery === "unavailable") throw Error();
  return {
    unavailable: result.tmuxRuntime === "unavailable",
    sessions: result.sessions.map(row => ({
      ...row,
      projectPath: row.projectPath || row.cwd,
      kind: dedicated ? "dedicated" : "session",
    })),
  };
}

export type TerminalRow = Awaited<ReturnType<typeof terminalSource>>["sessions"][number];

export function terminalPath(row: TerminalRow, forceTerminal = false) {
  const id = encodeURIComponent(row.id);
  if (row.kind === "dedicated") return `dedicated/${id}${forceTerminal ? "/terminal" : ""}`;
  return `${forceTerminal || row.provider === "codex" ? "terminal" : "session"}/${id}`;
}
