import {
  isValidElement,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import Markdown from "react-markdown";
import gfm from "remark-gfm";
import { Icon, Panel } from "../design/kit";
import type { Translate } from "../app/shell";
import type { Message } from "../transport/task";
import { read } from "../transport/read";
export type Turn = {
  id: string;
  role: string;
  kind: string;
  content: string;
  toolName?: string;
  toolSummary?: string;
  toolInput?: string;
  toolResult?: {content?: string; isError?: boolean};
  toolId?: string;
  userImages?: ImageRef[];
  toolImages?: ImageRef[];
  truncated?: boolean;
};
type ImageRef = { index: number; kind?: string };
export type Entry = {
  key: string;
  body: string;
  user?: boolean;
  tool?: string;
  error?: boolean;
  pictures?: string[];
  truncated?: boolean;
  agents?: {id: string; name: string; status?: string}[];
};
function clip(s: string) {
  return s.length > 256 ? s.slice(0, 256) + "…" : s;
}
export function unwrapClaudePaste(value: string): string {
  const match = value.match(/^\s*<pasted_content id="([a-f0-9]+)">\r?\n([\s\S]*?)\r?\n<\/pasted_content id="\1">\s*$/i);
  return match ? match[2] : value;
}
export function claudeUserText(row: Turn): string {
  const text = unwrapClaudePaste(row.content);
  return row.userImages?.length ? text.replace(/^(?:\[Image #\d+\]\s*)+/, "") : text;
}
export function transcript(rows: Turn[], base: string, includeToolDetails = false): Entry[] {
  return rows
    .filter((m, index) => ["text", "error", "notice", "tool"].includes(m.kind) && !(m.role === "user" && /^\[Image: source: [^\r\n]+\]$/.test(m.content.trim()) && rows[index - 1]?.userImages?.length))
    .map((m) => {
      const tool = m.kind === "tool";
      const id = tool ? m.toolId : m.id;
      return {
        key: m.id,
        user: m.role === "user",
        body: tool ? (includeToolDetails ? [m.toolInput || m.toolSummary, m.toolResult?.content].filter(Boolean).join("\n\n") : clip(m.toolSummary || "")) : m.role === "user" ? claudeUserText(m) : m.content,
        tool: tool ? clip(m.toolName || "Tool") : undefined,
        truncated: m.truncated,
        error: m.kind === "error" || !!m.toolResult?.isError,
        pictures: ((tool ? m.toolImages : m.userImages) ?? [])
          .filter(
            (x) =>
              id &&
              /^[\w.:-]+$/.test(id) &&
              id !== "." &&
              id !== ".." &&
              Number.isSafeInteger(x.index) &&
              x.index >= 0,
          )
          .map(
            (x) =>
              `${base}/${tool ? "tool" : "message"}-images/${encodeURIComponent(id!)}/${x.index}`,
          ),
      };
    });
}
function displayReply(text: string): string {
  const match = text.trim().match(/^<send_user_message_question_reply>\s*([\s\S]*?)\s*<\/send_user_message_question_reply>$/);
  if (!match) return text;
  try {
    const data: unknown = JSON.parse(match[1]);
    if (!Array.isArray(data) || !data.every(item => item && typeof item.question === "string" && typeof item.answer === "string")) return text;
    return data.map(item => `${item.question}\n回答：${item.answer}`).join("\n\n");
  } catch { return text; }
}
export function taskRows(rows: Message[], base: string): Entry[] {
  return rows
    .filter((m) =>
      [
        "userMessage",
        "agentMessage",
        "commandExecution",
        "fileChange",
        "collabAgentToolCall",
        "subAgentActivity",
        "imageView",
        "imageGeneration",
        "mcpToolCall",
        "dynamicToolCall",
        "error",
      ].includes(m.type),
    )
    .map((m) => {
      const tool = !["userMessage", "agentMessage", "error", "imageView", "imageGeneration"].includes(m.type);
      return {
        key: JSON.stringify([m.turnId, m.id]),
        user: m.type === "userMessage",
        tool: tool ? (m.type === "commandExecution" ? (m.command ? `命令 · ${clip(m.command)}` : "命令执行") : m.type === "fileChange" ? "文件变更" : m.type === "collabAgentToolCall" || m.type === "subAgentActivity" ? "子智能体" : clip(m.name || m.type)) : undefined,
        agents: [...new Set([...(m.receiverThreadIds || []), ...(m.agentThreadId ? [m.agentThreadId] : [])])].filter(id => /^[0-9a-f-]{36}$/i.test(id)).map(id => ({ id, name: m.agentPath || id, status: m.agentsStates?.[id]?.status })),
        body: tool
          ? (m.type === "commandExecution" ? [m.command, m.commandStatus ? `状态: ${m.commandStatus}${m.exitCode == null ? "" : ` · 退出码 ${m.exitCode}`}` : "", m.output].filter(Boolean).join("\n\n") : m.type === "fileChange" ? (m.changes || []).map(c => `${c.path} · ${typeof c.kind === "string" ? c.kind : JSON.stringify(c.kind)}\n${c.diff || ""}`).join("\n\n") : m.type === "collabAgentToolCall" ? (m.agentTool || "") : m.type === "subAgentActivity" ? (m.agentKind || "") : "")
          : displayReply(m.text ?? m.content?.map((p) => p.text).join("\n") ?? ""),
        error: m.type === "error",
        pictures: (m.images ?? [])
          .filter(
            (x) =>
              ["recorded", "tool", "user", "user-recorded", "markdown"].includes(x.kind) &&
              Number.isSafeInteger(x.index) &&
              x.index >= 0,
          )
          .map(
            (x) =>
              base +
              "/item-image?" +
              new URLSearchParams({
                item: m.turnId + "/" + m.id,
                kind: x.kind,
                index: String(x.index),
              }),
          ),
      };
    });
}
function Picture({
  url,
  attachment,
  t,
}: {
  url: string;
  attachment?: string;
  t: Translate;
}) {
  const [src, set] = useState("");
  const [expanded, expand] = useState(false);
  useEffect(() => {
    const c = new AbortController();
    let object = "";
    set("");
    (async () => {
      const res = await fetch(url, {
        signal: c.signal,
        redirect: "error",
        cache: "no-store",
        headers: attachment ? { "X-JMux-View": attachment } : {},
      });
      if (
        !res.ok ||
        !/^image\/(png|jpeg|webp|gif)$/.test(
          res.headers.get("content-type") ?? "",
        )
      )
        throw Error();
      const blob = await res.blob();
      if (!c.signal.aborted) {
        object = URL.createObjectURL(blob);
        set(object);
      }
    })().catch(() => {
      if (!c.signal.aborted) set("error");
    });
    return () => {
      c.abort();
      if (object) URL.revokeObjectURL(object);
    };
  }, [url, attachment]);
  return src === "error" ? (
    <small>{t("图片不可用", "Image unavailable")}</small>
  ) : src ? (
    <><button type="button" className="image-preview" onClick={() => expand(true)} aria-label={t("放大图片", "Enlarge image")}><img src={src} onError={() => set("error")} alt={t("会话图片", "Attachment")} /></button>{expanded && <div className="image-viewer" role="dialog" aria-label={t("图片预览", "Image preview")}><button type="button" onClick={() => expand(false)}>{t("关闭", "Close")}</button><img src={src} alt={t("会话图片", "Attachment")} /></div>}</>
  ) : null;
}
function Block({ children, t }: { children: ReactNode; t: Translate }) {
  const ref = useRef<HTMLPreElement>(null);
  const [state, set] = useState(0);
  return (
    <div className="snippet">
      <small>
        {isValidElement<{ className?: string }>(children)
          ? children.props.className?.replace(/^language-/, "")
          : null}
      </small>
      <button
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(ref.current?.textContent ?? "");
            set(1);
          } catch {
            set(2);
          }
        }}
      >
        {
          [
            t("复制", "Copy"),
            t("已复制", "Copied"),
            t("复制失败", "Copy failed"),
          ][state]
        }
      </button>
      <pre ref={ref}>{children}</pre>
    </div>
  );
}
function localPath(href: string, base: string): string | undefined {
  if (!href || /^[?#]/.test(href) || href.startsWith("//") || /^[a-z][a-z\d+.-]*:/i.test(href)) return;
  try {
    const url = new URL(href, "http://jmux.local" + encodeURI(base.replace(/\/$/, "") + "/"));
    if (url.origin !== "http://jmux.local") return;
    const path = decodeURIComponent(url.pathname).replace(/:\d+(?::\d+)?$/, "");
    if (!path.startsWith("/") || /[\x00-\x1f\x7f\\]/.test(path)) return;
    return path;
  } catch { return; }
}
function DocumentViewer({ id, attachment, cwd, path, open, close, t }: {
  id:string; attachment:string; cwd:string; path:string; open:(path:string)=>void; close:()=>void; t:Translate;
}) {
  const [content, setContent] = useState<string>();
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    const controller = new AbortController();
    setContent(undefined); setFailed(false);
    fetch(`/api/jmux/codex-tasks/${encodeURIComponent(id)}/file`, {method:"POST", signal:controller.signal, cache:"no-store", redirect:"error", headers:{"Content-Type":"application/json"}, body:JSON.stringify({attachment,expectedRoot:cwd,path})})
      .then(response => {if (!response.ok) throw Error(); return response.json();})
      .then(data => {if (typeof data.content !== "string") throw Error(); setContent(data.content);})
      .catch(() => {if (!controller.signal.aborted) setFailed(true);});
    return () => controller.abort();
  }, [id, attachment, cwd, path]);
  const parent = path.slice(0,path.lastIndexOf("/")) || "/";
  return <Panel label={t("文档预览", "Document preview")} close={close} sheet>
    <div className="document-viewer">
      <header><strong title={path}>{path.split("/").pop()}</strong><button type="button" onClick={close}>{t("关闭", "Close")}</button></header>
      <small className="document-path">{path}</small>
      {failed ? <p role="alert">{t("无法打开文档：文件可能不存在，或不是 1 MiB 以内的文本文件。", "Cannot open the document. It may be missing or not a text file of at most 1 MiB.")}</p> : content === undefined ? <p>{t("加载中…", "Loading…")}</p> : /\.(md|markdown|mdx)$/i.test(path) ? <div className="markdown document-content"><Markdown skipHtml remarkPlugins={[gfm]} components={{img:()=>null, pre:({children})=><Block t={t}>{children}</Block>, a:({href,children}) => {
        if (href && /^https?:\/\//i.test(href)) return <a href={href} target="_blank" rel="noopener noreferrer">{children}</a>;
        const target = href && localPath(href,parent);
        return target ? <button type="button" className="document-link" onClick={() => open(target)}>{children}</button> : <>{children}</>;
      }}}>{content}</Markdown></div> : <pre className="document-content document-text">{content}</pre>}
    </div>
  </Panel>;
}
function Body({
  row,
  t,
  attachment,
  provider,
  openDocument,
  cwd,
}: {
  row: Entry;
  t: Translate;
  attachment?: string;
  provider: string;
  openDocument?: (path:string) => void;
  cwd?: string;
}) {
  const [copied, note] = useState<boolean>();
  const pictures = row.pictures?.map((url) => (
    <Picture key={url} url={url} attachment={attachment} t={t} />
  ));
  return (
    <article data-entry={row.key} className={row.user ? "mine" : "reply"}>
      {row.tool ? (
        <details>
          <summary><span>{row.tool}</span></summary>
          {row.body && <pre className="tool-output">{row.body}</pre>}
          {row.agents?.map(agent => <a className="agent-link" key={agent.id} href={"/#/codex-task/" + encodeURIComponent(agent.id)}>{agent.name}{agent.status ? ` · ${agent.status}` : ""} →</a>)}
          {pictures}
        </details>
      ) : (
        <>
          {!row.user && (
            <b>
              <Icon name="code" size={15} />
              {row.error ? t("错误", "Error") : provider}
              {row.body && (
                <button
                  className="copy-message"
                  onClick={async () => {
                    try {
                      await navigator.clipboard.writeText(row.body);
                      note(true);
                    } catch {
                      note(false);
                    }
                  }}
                >
                  {copied === undefined
                    ? t("复制消息", "Copy message")
                    : copied
                      ? t("已复制", "Copied")
                      : t("复制失败", "Copy failed")}
                </button>
              )}
            </b>
          )}
          {row.user ? (
            <p>{row.body}</p>
          ) : (
            <div className="markdown">
              <Markdown
                skipHtml
                remarkPlugins={[gfm]}
                components={{
                  img: () => null,
                  a: ({ href, children }) => {
                    if (href && /^https?:\/\//i.test(href)) return (
                      <a href={href} target="_blank" rel="noopener noreferrer">
                        {children}
                      </a>
                    );
                    const target = href && cwd && localPath(href,cwd);
                    return target && openDocument ? <button type="button" className="document-link" onClick={() => openDocument(target)}>{children}</button> : <>{children}</>;
                  },
                  pre: ({ children }) => <Block t={t}>{children}</Block>,
                }}
              >
                {row.body}
              </Markdown>
            </div>
          )}
          {pictures}
        </>
      )}
      {row.truncated && <small>{t("已截断", "Truncated")}</small>}
    </article>
  );
}
export function Timeline({
  rows,
  t,
  provider,
  attachment,
  earlier,
  hidden = false,
  documentContext,
}: {
  rows: Entry[];
  t: Translate;
  provider: string;
  attachment?: string;
  earlier?: () => Promise<void>;
  hidden?: boolean;
  documentContext?: {id:string; attachment:string; cwd:string};
}) {
  const main = useRef<HTMLElement>(null),
    anchor = useRef<{ key: string; y: number } | null>(null),
    last = useRef(""),
    working = useRef(false);
  const [news, notify] = useState(false),
    [busy, setBusy] = useState(false),
    [failed, fail] = useState(false);
  const [documentPath, setDocumentPath] = useState("");
  const restored = useRef(-1);
  function remember() {
    const el = main.current;
    if (!el?.clientHeight) return;
    if (el.scrollTop === restored.current) return;
    restored.current = -1;
    if (el.scrollHeight - el.scrollTop - el.clientHeight < 24) {
      anchor.current = null;
      notify(false);
      return;
    }
    const top = el.getBoundingClientRect().top;
    const item = Array.from(
      el.querySelectorAll<HTMLElement>("[data-entry]"),
    ).find((row) => row.getBoundingClientRect().bottom > top);
    if (item)
      anchor.current = {
        key: item.dataset.entry!,
        y: item.getBoundingClientRect().top - top,
      };
  }
  function restore() {
    const el = main.current;
    if (!el?.clientHeight) return;
    const a = anchor.current;
    if (!a) {
      el.scrollTop = el.scrollHeight;
      restored.current = el.scrollTop;
      return;
    }
    const row = Array.from(
      el.querySelectorAll<HTMLElement>("[data-entry]"),
    ).find((r) => r.dataset.entry === a.key);
    if (row)
      el.scrollTop +=
        row.getBoundingClientRect().top - el.getBoundingClientRect().top - a.y;
    restored.current = el.scrollTop;
  }
  useLayoutEffect(() => {
    restore();
    const tail = rows.at(-1);
    const key = tail ? tail.key + ":" + tail.body.length : "";
    if (last.current && key !== last.current && anchor.current) notify(true);
    last.current = key;
  });
  useLayoutEffect(() => {
    const el = main.current!;
    const obs = new ResizeObserver(restore);
    obs.observe(el);
    obs.observe(el.firstElementChild!);
    return () => obs.disconnect();
  }, []);
  return (
    <>
      <main hidden={hidden} ref={main} className="timeline" onScroll={remember}>
        <div>
          {earlier && (
            <button
              disabled={busy}
              className="older"
              onClick={async () => {
                if (working.current) return;
                remember();
                working.current = true;
                setBusy(true);
                fail(false);
                try {
                  await earlier();
                } catch {
                  fail(true);
                } finally {
                  setBusy(false);
                  working.current = false;
                }
              }}
            >
              {failed ? t("加载失败，重试", "Retry") : t("更早消息", "Earlier")}
            </button>
          )}
          {rows.map((row) => (
            <Body
              key={row.key}
              row={row}
              t={t}
              provider={provider}
              attachment={attachment}
              cwd={documentContext?.cwd}
              openDocument={documentContext ? setDocumentPath : undefined}
            />
          ))}
        </div>
      </main>
      {documentContext && documentPath && <DocumentViewer {...documentContext} path={documentPath} open={setDocumentPath} close={() => setDocumentPath("")} t={t} />}
      {!hidden && news && (
        <button
          className="latest"
          onClick={() => {
            anchor.current = null;
            restore();
            notify(false);
          }}
        >
          {t("有新消息 ↓", "New messages ↓")}
        </button>
      )}
    </>
  );
}
export function TaskHistory({
  messages,
  attachment,
  id,
  next,
  t,
  cwd,
}: {
  messages: Message[];
  attachment: string;
  id: string;
  next?: string | null;
  t: Translate;
  cwd?: string;
}) {
  const [older, set] = useState<{
    messages: Message[];
    nextCursor?: string | null;
  }>();
  const cursor = older ? older.nextCursor : next;
  const base = "/api/jmux/codex-tasks/" + encodeURIComponent(id);
  const [c] = useState(() => new AbortController());
  useEffect(() => () => c.abort(), [c]);
  const items = new Map(
    taskRows([...(older?.messages ?? []), ...messages], base).map((row) => [
      row.key,
      row,
    ]),
  );
  return (
    <Timeline
      t={t}
      provider="Codex"
      rows={[...items.values()]}
      attachment={attachment}
      documentContext={cwd ? {id, attachment, cwd} : undefined}
      earlier={
        cursor
          ? async () => {
              const data = await read<{
                messages: Message[];
                nextCursor?: string | null;
              }>(
                base +
                  "/history?" +
                  new URLSearchParams({ cursor, attachment }),
                c.signal,
              );
              set({
                messages: [...data.messages, ...(older?.messages ?? [])],
                nextCursor: data.nextCursor,
              });
            }
          : undefined
      }
    />
  );
}
