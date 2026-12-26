import { Segments } from "../design/sessionControls";
import { TerminalPane } from "../features/Terminal";
import { useRef, useEffect, useState } from "react";
import { Timeline, transcript, type Turn } from "../features/Timeline";
import { Icon } from "../design/kit";
import type { Translate } from "../app/shell";
import { read, type Server } from "../transport/read";
export type Mirror = {
  id: string;
  title: string;
  provider: string;
  tmux?: object;
  source?: "windows";
  generation: { pid: number; startedAtMs: number };
  transcript: string;
  transcriptAvailable: boolean;
  pendingPrompt?: object;
};
type Detail = {
  session: Mirror;
  messages: Turn[];
  cursorLost: boolean;
  hasMore: boolean;
  cliOutput?: string;
};
export function Session({
  server,
  id,
  t,
  back,
  terminal,
}: {
  server: Server;
  id: string;
  t: Translate;
  back: () => void;
  terminal: boolean;
}) {
  const [requestedTerminal, toggle] = useState(terminal),
    [data, show] = useState<Detail>(),
    [error, fail] = useState(false);
  const identity = useRef("");
  const busy = useRef(false);
  const base = "/api/jmux/sessions/" + encodeURIComponent(id);
  const [c] = useState(() => new AbortController());
  async function load(before?: string) {
    if (busy.current) return;
    busy.current = true;
    try {
      const page = await read<Detail>(
        base +
          "/detail?limit=100" +
          (before ? "&before=" + encodeURIComponent(before) : ""),
        c.signal,
      );
      const s = page.session;
      if (!s || s.id !== id || !s.generation || (!s.tmux && s.source !== "windows") || page.cursorLost)
        throw Error();
      const target = JSON.stringify([s.generation, s.tmux, s.source]);
      if (identity.current && identity.current !== target) {
        show(undefined);
        throw Error();
      }
      identity.current = target;
      show((old) => {
        if (!old) return page;
        const verified = s.transcript === "verified" && s.transcriptAvailable;
        if (!verified) return { ...page, messages: [] };
        const rows = before
          ? [...page.messages, ...old.messages]
          : [...old.messages, ...page.messages];
        return {
          ...(before ? old : page),
          messages: [...new Map(rows.map((row) => [row.id, row])).values()],
          hasMore: before ? page.hasMore : old.hasMore,
        };
      });
      fail(false);
    } catch {
      if (!c.signal.aborted) fail(true);
      if (before) throw Error();
    } finally {
      busy.current = false;
    }
  }
  useEffect(() => {
    void load();
    const timer = setInterval(() => {
      if (!document.hidden) void load();
    }, 5000);
    return () => {
      clearInterval(timer);
      c.abort();
    };
  }, [id]);
  const s = data?.session;
  const verified = s?.transcript === "verified" && s.transcriptAvailable;
  const terminalOnly = s?.provider === "codex" || s?.source === "windows";
  const screen = terminalOnly || requestedTerminal;
  return (
    <section className="detail conversation">
      <header className="top compact">
        <button aria-label={t("返回", "Back")} onClick={back}>
          <Icon name="back" />
        </button>
        <h1 className="truncate flex-1">
          {s?.title || t("共享会话", "Shared session")}
        </h1>
      </header>
      {s && !terminalOnly && <div className="detail-modes"><Segments label={t("会话视图", "Session view")}
        options={[t("对话", "Chat"), t("终端", "Terminal")]}
        selected={screen ? 1 : 0} select={index => toggle(index === 1)} /></div>}
      <small className="session-readonly">{s?.provider} · {t("只读镜像", "Read-only mirror")}</small>
      {!data && !error && <p role="status">{t("正在核对终端…", "Checking terminal…")}</p>}
      {s?.pendingPrompt && (
        <p className="pending">
          {t("请回原终端处理请求", "Respond in the original terminal")}
        </p>
      )}
      {error && (
        <button role="alert" onClick={() => load()}>
          {t("无法核对目标，重试", "Target unavailable. Retry")}
        </button>
      )}
      {!error && data && s && (
        <>
          {screen && <TerminalPane mirror={s} server={server} t={t} />}
          {!screen && !verified ? (
            <p>{t("无可验证转录", "No verified transcript")}</p>
          ) : !screen && !data.messages.length ? (
            <p>{t("暂无消息", "No messages")}</p>
          ) : null}
          {!terminalOnly && verified && (
            <Timeline
              provider={s.provider}
              hidden={screen}
              t={t}
              rows={transcript(data.messages, base)}
              earlier={
                data.hasMore && data.messages.length
                  ? () => load(data.messages[0].id)
                  : undefined
              }
            />
          )}
        </>
      )}
    </section>
  );
}
