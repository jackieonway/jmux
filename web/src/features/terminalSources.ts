import { read } from "../transport/read";
import type { Row } from "./filter";

type Result = { active?: number; limit?: number; sessions: (Row & { cwd?: string; archived?:boolean; generation?:unknown; codexThreadId?:string; claudeSessionId?:string; archiveOnly?:boolean })[]; discovery?: string; tmuxRuntime?: string };

export async function terminalSource(dedicated: boolean, signal: AbortSignal) {
  const path = dedicated ? "/api/providers/dedicated" : "/api/jmux/sessions";
  const result = await read<Result>(path, signal);
  if (!Array.isArray(result.sessions) || result.discovery === "unavailable") throw Error();
  return {
    capacity: result.active !== undefined && result.limit ? {active:result.active,limit:result.limit} : undefined,
    unavailable: result.tmuxRuntime === "unavailable",
    sessions: result.sessions.filter(row => !dedicated || !row.codexThreadId).map(row => ({
      ...row,
      projectPath: row.projectPath || row.cwd,
      kind: dedicated ? "dedicated" : "session",
    })),
  };
}

export type TerminalRow = Awaited<ReturnType<typeof terminalSource>>["sessions"][number];

export function terminalPath(row: TerminalRow, forceTerminal = false) {
  const id = encodeURIComponent(row.id);
  if (row.kind === "dedicated") {
    const standalone = row.provider === "codex" && !row.codexThreadId;
    return `dedicated/${id}${forceTerminal || standalone ? "/terminal" : ""}`;
  }
  return `${forceTerminal || row.provider === "codex" ? "terminal" : "session"}/${id}`;
}


export function terminalLimitMessage(t: import("../app/shell").Translate, {active,limit}:{active:number;limit:number}) {
  return t(`专用终端已达上限（${active}/${limit}）。请先结束一个终端，断开连接不会释放名额。`,
    `Dedicated terminal limit reached (${active}/${limit}). End a terminal to free a slot. Disconnecting keeps it running.`);
}

export function codexCliMissing(t: import("../app/shell").Translate) {
  return t("服务找不到 Codex CLI，请检查安装位置或配置 JMUX_CLI_PATH。", "Codex CLI not found. Check the installation or set JMUX_CLI_PATH.");
}
