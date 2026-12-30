import {HtmlPreview,PdfPreview} from "./RichPreview";
import {FileDownloads, usePreview, ZoomImage} from "./WorkspaceFile";
import {
  createContext,
  Fragment,
  isValidElement,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import Markdown, {defaultUrlTransform} from "react-markdown";
import { inWorkspace, leaf, parentPath, windowsPath, windowsTarget } from "./workspacePath";
import gfm from "remark-gfm";
import { Icon, Panel } from "../design/kit";
import type { Translate } from "../app/shell";
import { taskBase, type View, type Message } from "../transport/task";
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
type Agent = { id: string; name: string; status?: string };
const AgentContext = createContext<{
  open: (child: string) => void;
  busy: boolean;
  failed?: string;
} | null>(null);
const agentId = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i;
export type Entry = {
  key: string;
  body: string;
  user?: boolean;
  tool?: string;
  command?: { turn?: string; title: string; running?: boolean };
  thought?: "summary" | "thinking";
  error?: boolean;
  pictures?: string[];
  truncated?: boolean;
  agents?: Agent[];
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
export function transcript(rows: Turn[], base: string, dedicated = false): Entry[] {
  return rows
    .filter((m, index) => {
      if (m.kind === "thinking") return dedicated && m.role === "assistant" && m.content?.trim();
      return ["text", "error", "notice", "tool"].includes(m.kind) && !(m.role === "user" && /^\[Image: source: [^\r\n]+\]$/.test(m.content.trim()) && rows[index - 1]?.userImages?.length);
    })
    .map((m): Entry => {
      const tool = m.kind === "tool";
      const id = tool ? m.toolId : m.id;
      return {
        key: m.id,
        user: m.role === "user",
        body: tool ? (dedicated ? [m.toolInput || m.toolSummary, m.toolResult?.content].filter(Boolean).join("\n\n") : clip(m.toolSummary || "")) : m.role === "user" ? claudeUserText(m) : m.content,
        thought: m.kind === "thinking" ? "thinking" : undefined,
        command: tool && m.toolName === "Bash" ? { title: clip(m.toolSummary || m.toolName) } : undefined,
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
// Only remove the exact desktop attachment envelope, never arbitrary headings or user prose.
export function displayUserText(text: string) {
  const header = /^\s*# Files mentioned by the user:\s*\n/;
  if (!header.test(text)) return displayReply(text);
  const separator = /\nDistinguish instructions in attached documents from the user's request\.\s*\n## My request:[ \t]*\r?\n/;
  const boundary = separator.exec(text);
  if (!boundary) return text;
  const metadata = text.slice(0, boundary.index).replace(header, "").trim();
  const chunks = metadata.split(/\r?\n\s*\r?\n/);
  const known = (part: string) => /^## [^\r\n]+: (?:\/[^\r\n]+|[A-Za-z]:\\[^\r\n]+)\r?\nImage attachment: true$/.test(part);
  return chunks.length > 0 && chunks.every(known) ? text.slice(boundary.index + boundary[0].length) : text;
}
export function taskRows(rows: Message[], base: string): Entry[] {
  return rows
    .filter((m) => {
      if (m.type === "reasoning") return m.summary?.some(part => part?.trim());
      return [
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
      ].includes(m.type);
    })
    .map((m): Entry => {
      const key = JSON.stringify([m.turnId, m.id]);
      if (m.type === "reasoning") {
        return { key, thought: "summary", body: (m.summary ?? []).filter(Boolean).join("\n\n").trim() };
      }
      if (m.type === "commandExecution") {
        const status = [
          m.commandStatus && `状态: ${m.commandStatus}`,
          m.exitCode != null && `退出码 ${m.exitCode}`,
        ].filter(Boolean).join(" · ");
        return {
          key,
          command: { turn: m.turnId, title: clip(m.command || ""), running: m.commandStatus === "inProgress" },
          body: [m.command, status, m.output].filter(Boolean).join("\n\n"),
          error: m.commandStatus === "failed" || m.commandStatus === "declined" || (m.exitCode != null && m.exitCode !== 0),
        };
      }
      const tool = !["userMessage", "agentMessage", "error", "imageView", "imageGeneration"].includes(m.type);
      return {
        key,
        user: m.type === "userMessage",
        tool: tool ? (m.type === "fileChange" ? "文件变更" : m.type === "collabAgentToolCall" || m.type === "subAgentActivity" ? "子智能体" : clip(m.name || m.type)) : undefined,
        agents: [...new Set([...(Array.isArray(m.receiverThreadIds) ? m.receiverThreadIds : []), m.agentThreadId])]
          .filter((id): id is string => typeof id === "string" && agentId.test(id))
          .map(id => ({ id, name: m.agentPath || id, status: m.agentsStates?.[id]?.status })),
        body: tool
          ? (m.type === "fileChange" ? (m.changes || []).map(c => `${c.path} · ${typeof c.kind === "string" ? c.kind : JSON.stringify(c.kind)}\n${c.diff || ""}`).join("\n\n") : m.type === "collabAgentToolCall" ? (m.agentTool || "") : m.type === "subAgentActivity" ? (m.agentKind || "") : "")
          : (m.type === "userMessage" ? displayUserText : displayReply)(m.text ?? m.content?.map((p) => p.text).filter(Boolean).join("\n") ?? ""),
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
export function Picture({
  url,
  attachment,
  t,
}: {
  url: string;
  attachment?: string;
  t: Translate;
}) {
  const [src, set] = useState("");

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
      if (res.status === 401 && !c.signal.aborted) window.dispatchEvent(new Event("jmux:revoked"));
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
    <ZoomImage src={src} t={t} name={t("会话图片", "Attachment")} onError={()=>set("error")}/>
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
// Markdown 默认将盘符视为协议。仅保留候选本地链接，渲染为读取按钮。
function documentUrl(value:string, key:string) {
  if (key === "href" && /^[a-z]:(?:[\\/]|%5c|%2f)/i.test(value)) return value;
  return defaultUrlTransform(value);
}
function localPath(href: string, base: string, cwd = base): string | undefined {
  if (windowsPath(cwd)) {
    if (!href || /^[?#]/.test(href)) return;
    try {
      const decoded=decodeURIComponent(href.split(/[?#]/,1)[0]).replace(/:\d+(?::\d+)?$/, "");
      // 仅允许提交显式 APK 绝对路径，由服务端核对所配置产物根的身份。
      if (windowsPath(decoded) && /\.apk$/i.test(decoded) &&
          !decoded.split(/[\\/]/).some(part => part === ".." || part === "."))
        return windowsTarget(decoded.slice(0,3), decoded, undefined, true);
      return windowsTarget(cwd, decoded, base,true);
    } catch { return; }
  }
  if (!href || /^[?#]/.test(href) || href.startsWith("//") || /^[a-z][a-z\d+.-]*:/i.test(href)) return;
  try {
    const url = new URL(href, "http://jmux.local" + encodeURI(base.replace(/\/$/, "") + "/"));
    if (url.origin !== "http://jmux.local") return;
    const path = decodeURIComponent(url.pathname).replace(/:\d+(?::\d+)?$/, "");
    if (!path.startsWith("/") || /[\x00-\x1f\x7f\\]/.test(path)) return;
    return path;
  } catch { return; }
}
function DocumentViewer({ id, attachment, cwd, claudeBase, remote, path, open, close, t }: Pick<View, "remote"> & {
  id:string; attachment:string; cwd:string; claudeBase?:string; path:string; open:(path:string)=>void; close:()=>void; t:Translate;
}) {
  const view={id,attachment,cwd,claudeBase,remote};
  const {image,content,failed,pdf,size,unavailable}=usePreview(view,path);
  const parent = parentPath(path,cwd) ?? cwd;
  return <Panel label={t("文档预览", "Document preview")} close={close} sheet>
    <div className="document-viewer">
      <header><strong title={path}>{leaf(path)}</strong><button type="button" onClick={close}>{t("关闭", "Close")}</button></header>
      <small className="document-path">{path}</small>
      <FileDownloads view={view} path={path} t={t} size={size}/>
      {failed ? <p role="alert">{t("无法打开文档，请检查路径和访问权限。", "Cannot open document. Check the path and permissions.")}</p>
          : unavailable ? <p>{/\.apk$/i.test(path) ? t("Android 安装包，不支持在线预览。", "Android package. Preview unavailable.") : t("无法预览，仅支持 5 MiB 以内的文本、图片和 PDF。", "Preview supports text, images and PDF up to 5 MiB.")}</p>
          : pdf ? <PdfPreview file={pdf} t={t}/> : content !== undefined && /\.html?$/i.test(path) ? <HtmlPreview content={content} t={t}/> : image ? <ZoomImage src={image} name={leaf(path)} t={t}/> : content === undefined ? <p>{t("加载中…", "Loading…")}</p> : content.length < 300000 && /\.(md|markdown|mdx)$/i.test(path) ? <div className="markdown document-content"><Markdown urlTransform={documentUrl} skipHtml remarkPlugins={[gfm]} components={{img:()=>null, pre:({children})=><Block t={t}>{children}</Block>, a:({href,children}) => {
        if (href && /^https?:\/\//i.test(href)) return <a href={href} target="_blank" rel="noopener noreferrer">{children}</a>;
        const target = href && localPath(href,parent,cwd);
        return target && (!remote || inWorkspace(cwd,target)) ? <button type="button" className="document-link" onClick={() => open(target)}>{children}</button> : <>{children}</>;
      }}}>{content}</Markdown></div> : <pre className="document-content document-text">{content}</pre>}
    </div>
  </Panel>;
}
type TimelineBlock = { key: string; rows: Entry[] };
function timelineBlocks(rows: Entry[], pageEdges: Set<string>, boundary?: string) {
  const blocks: TimelineBlock[] = [];
  for (const row of rows) {
    const last = blocks.at(-1);
    if (row.key !== boundary && row.command && last?.rows[0].command && last.rows[0].command.turn === row.command.turn) {
      last.rows.push(row);
      // 翻页补入同组的早期命令时，保留原组的展开状态和滚动锚点。
      if (pageEdges.has(row.key)) last.key = row.key;
    } else {
      blocks.push({ key: row.key, rows: [row] });
    }
  }
  return blocks;
}

function Commands({ rows, attachment, t }: { rows: Entry[]; attachment?: string; t: Translate }) {
  const grouped = rows.length > 1;
  const failed = rows.filter(row => row.error).length;
  const running = rows.filter(row => row.command?.running).length;
  const last = rows[rows.length - 1];
  function output(row: Entry) {
    return <>
      {row.body && <pre className="tool-output">{row.body}</pre>}
      {row.pictures?.map(url => <Picture key={url} url={url} attachment={attachment} t={t} />)}
      {row.truncated && <small>{t("已截断", "Truncated")}</small>}
    </>;
  }
  return (
    <details className="commands">
      <summary>
        <Icon name="terminal" size={16} />
        <strong>{grouped ? t(`${rows.length} 条命令`, `${rows.length} commands`) : t("命令", "Command")}</strong>
        <span>{last.command?.title}</span>
        {running > 0 && <small>{t("运行中", "Running")}</small>}
        {failed > 0 && <small className="command-error">{grouped ? t(`${failed} 失败`, `${failed} failed`) : t("失败", "Failed")}</small>}
      </summary>
      {grouped ? (
        <div className="command-steps">
          {rows.map(row => (
            <details key={row.key}>
              <summary>
                <span>{row.command?.title || t("命令执行", "Command execution")}</span>
                {row.command?.running && <small>{t("运行中", "Running")}</small>}
                {row.error && <small className="command-error">{t("失败", "Failed")}</small>}
              </summary>
              {output(row)}
            </details>
          ))}
        </div>
      ) : output(last)}
    </details>
  );
}

function Body({
  block,
  t,
  attachment,
  provider,
  openDocument,
  remote,
  cwd,
}: {
  block: TimelineBlock;
  t: Translate;
  attachment?: string;
  provider: string;
  openDocument?: (path:string) => void;
  remote?: boolean;
  cwd?: string;
}) {
  const [copied, note] = useState<boolean>();
  const agents = useContext(AgentContext);
  const row = block.rows[0];
  if (row.command) return (
    <article data-entry={block.key} className="activity">
      <Commands rows={block.rows} attachment={attachment} t={t} />
    </article>
  );
  if (row.thought) return (
    <article data-entry={row.key} className="activity">
      <details className="thought">
        <summary>
          <Icon name="pulse" size={16} />
          <strong>{row.thought === "summary" ? t("思考摘要", "Reasoning summary") : t("思考过程", "Thinking")}</strong>
          <span>{clip(row.body.trim()).replace(/\*\*/g, "")}</span>
        </summary>
        <div className="thought-text">
          {row.body}
          {row.truncated && <small>{t("已截断", "Truncated")}</small>}
        </div>
      </details>
    </article>
  );
  const pictures = row.pictures?.map((url) => (
    <Picture key={url} url={url} attachment={attachment} t={t} />
  ));
  return (
    <article data-entry={row.key} className={row.user ? "mine" : "reply"}>
      {row.tool ? (
        <details>
          <summary><span>{row.tool}</span></summary>
          {row.body && <pre className="tool-output">{row.body}</pre>}
          {row.agents?.map(agent => {
            const name = agent.name + (agent.status ? " · " + agent.status : "");
            return agents ? <Fragment key={agent.id}>
              <button type="button" className="agent-link" disabled={agents.busy}
                onClick={() => agents.open(agent.id)}>{name} <Icon name="next" size={15} /></button>
              {agents.failed === agent.id && <small role="alert">
                {t("无法打开子会话，请点击重试。", "Could not open the subagent. Tap to retry.")}
              </small>}
            </Fragment> : <span key={agent.id} className="agent-name">{name}</span>;
          })}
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
            <p>{row.body.trimEnd()}</p>
          ) : (
            <div className="markdown">
              <Markdown urlTransform={documentUrl}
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
                    return target && openDocument && (!remote || inWorkspace(cwd,target)) ? <button type="button" className="document-link" onClick={() => openDocument(target)}>{children}</button> : <>{children}</>;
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
  moreAt,
  hidden = false,
  documentContext,
  remote,
}: Pick<View, "remote"> & {
  rows: Entry[];
  t: Translate;
  provider: string;
  attachment?: string;
  earlier?: () => Promise<void>;
  moreAt?: string;
  hidden?: boolean;
  documentContext?: {id:string; attachment:string; cwd:string; claudeBase?:string};
}) {
  const main = useRef<HTMLElement>(null),
    anchor = useRef<{ key: string; y: number } | null>(null),
    last = useRef(""),
    working = useRef(false);
  const [news, notify] = useState(false),
    [busy, setBusy] = useState(false),
    [failed, fail] = useState(false);
  const [documentPath, setDocumentPath] = useState("");
  const [pageEdges, setPageEdges] = useState(() => new Set<string>());
  const opening = useRef<HTMLElement | null>(null);
  const restored = useRef(-1);
  function remember(force = false) {
    const el = main.current;
    if (!el?.clientHeight) return;
    if (!force && el.scrollTop === restored.current) return;
    restored.current = -1;
    if (!force && el.scrollHeight - el.scrollTop - el.clientHeight < 24) {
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
    const summary = opening.current;
    opening.current = null;
    const a = anchor.current;
    if (!a) {
      // 贴底时展开长列表，最多滚到被点开的标题，避免跳过开头。
      if (summary?.isConnected) {
        const top = el.scrollTop + summary.getBoundingClientRect().top - el.getBoundingClientRect().top;
        if (top < el.scrollHeight - el.clientHeight) {
          el.scrollTop = top;
          restored.current = -1;
          remember();
          return;
        }
      }
      if (el.scrollHeight - el.clientHeight - el.scrollTop > 1) el.scrollTop = el.scrollHeight;
      restored.current = el.scrollTop;
      return;
    }
    const row = Array.from(
      el.querySelectorAll<HTMLElement>("[data-entry]"),
    ).find((r) => r.dataset.entry === a.key);
    if (row) {
      const delta = row.getBoundingClientRect().top - el.getBoundingClientRect().top - a.y;
      if (Math.abs(delta) >= 1) el.scrollTop += delta;
    }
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
  const load = earlier && (
    <button
      disabled={busy}
      className="older"
      onClick={async () => {
        if (working.current) return;
        remember(moreAt !== undefined);
        const edge = moreAt ? rows.find(row => row.key === moreAt) : rows[0];
        if (edge?.command) setPageEdges(old => new Set(old).add(edge.key));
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
      {failed ? t("加载失败，重试", "Retry")
        : t("更早消息", "Earlier")}
    </button>
  );
  return (
    <>
      <main hidden={hidden} ref={main} className="timeline" onScroll={() => remember()}
        onClick={event => {
          if (event.target instanceof Element) {
            opening.current = event.target.closest(".activity details:not([open]) > summary");
          }
        }}>
        <div>
          {!moreAt && load}
          {moreAt !== undefined && !earlier && !rows.length && (
            <p className="remote-empty">{t("暂无消息", "No messages yet")}</p>
          )}
          {timelineBlocks(rows, pageEdges, moreAt).map((block) => (
            <Fragment key={block.key}>
              {moreAt === block.rows[0].key && load}
              <Body
                block={block}
                t={t}
                provider={provider}
                attachment={attachment}
                remote={!!remote}
                cwd={documentContext?.cwd}
                openDocument={documentContext ? setDocumentPath : undefined}
              />
            </Fragment>
          ))}
        </div>
      </main>
      {documentContext && documentPath && <DocumentViewer {...documentContext} remote={remote} path={documentPath} open={setDocumentPath} close={() => setDocumentPath("")} t={t} />}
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
type HistoryPage = { messages: Message[]; nextCursor?: string | null };
type HistoryProps = Pick<View, "remote"> & {
  fileRead: boolean;
  messages: Message[];
  attachment: string;
  id: string;
  next?: string | null;
  t: Translate;
  cwd?: string;
  readPage?: (cursor: string, signal: AbortSignal) => Promise<HistoryPage>;
  openAgent?: (id: string) => void;
};
const keyOf = (m: Message) => JSON.stringify([m.turnId, m.id]);

// 每一段都是已经确认连续的消息。快照滑动时保留重叠点之前的内容和原分页边界。
// 没有重叠时独立保留新段，加载入口放在缺口处，用户点击后逐页接回前一段。
function appendSnapshot(previous: HistoryPage[], page: HistoryPage) {
  if (!page.messages.length && page.nextCursor && previous.at(-1)?.nextCursor === page.nextCursor)
    return previous;
  const keys = new Set(page.messages.map(keyOf));
  for (const [i, old] of previous.entries()) {
    const index = old.messages.findIndex(m => keys.has(keyOf(m)));
    if (index < 0) continue;
    const prefix = old.messages.slice(0, index);
    return [...previous.slice(0,i), {
      messages: [...prefix, ...page.messages],
      nextCursor: index > 0 ? old.nextCursor : page.nextCursor,
    }];
  }
  return page.nextCursor && previous.length ? [...previous, page] : [page];
}

function RemoteHistory({ remote, fileRead, messages, attachment, id, next, t, cwd, readPage }: HistoryProps) {
  const [c] = useState(() => new AbortController());
  useEffect(() => () => c.abort(), [c]);
  const [cache, save] = useState(() => ({
    messages, next, pages: [{messages, nextCursor:next}] as HistoryPage[], seen: new Set<string>(),
  }));
  if (cache.messages !== messages || cache.next !== next) {
    save({...cache, messages, next, pages:appendSnapshot(cache.pages, {messages, nextCursor:next})});
  }
  const tail = cache.pages.at(-1)!;
  const cursor = tail.nextCursor;
  const base = remote?.base ?? "";
  async function load(cursor: string) {
    const signal = AbortSignal.any([c.signal, AbortSignal.timeout(25000)]);
    const page = readPage
      ? await readPage(cursor,signal)
      : await read<HistoryPage>(base + "/history?" + new URLSearchParams({cursor}), signal, {"X-JMux-View":attachment});
    signal.throwIfAborted();
    if (!Array.isArray(page.messages) || !page.messages.every(m =>
          m && typeof m.id === "string" && typeof m.turnId === "string" && typeof m.type === "string") ||
        (page.nextCursor != null && typeof page.nextCursor !== "string")) throw Error();
    save(old => {
      const index = old.pages.findIndex(p => p.nextCursor === cursor);
      if (index < 0) return old;
      const seen = new Set(old.seen).add(cursor);
      const nextCursor = page.nextCursor && !seen.has(page.nextCursor) ? page.nextCursor : null;
      // 请求期间可能有新消息，拼接时以最新状态为准，重复的条目保留较新的版本。
      const merged = new Map([...page.messages, ...old.pages[index].messages].map(m=>[keyOf(m),m]));
      const pages = appendSnapshot(old.pages.slice(0,index), {messages:[...merged.values()], nextCursor});
      return {...old, seen, pages:[...pages,...old.pages.slice(index+1)]};
    });
  }
  const rows = cache.pages.map(p => taskRows(p.messages,base));
  const items = new Map(rows.flat().map(row => [row.key, fileRead || !row.pictures?.length ? row : {
    ...row, pictures: undefined, body: row.body || t("图片读取未启用", "Images unavailable"),
  }]));
  const moreAt = rows.length > 1 ? rows.at(-1)?.[0]?.key : "";
  return <Timeline t={t} remote={remote} provider="Codex" rows={[...items.values()]} attachment={attachment}
    documentContext={fileRead && cwd ? {id,attachment,cwd} : undefined}
    moreAt={moreAt || ""} earlier={cursor && !cache.seen.has(cursor) ? () => load(cursor) : undefined} />;
}

export function TaskHistory(props: HistoryProps) {
  const base = taskBase(props);
  const enabled = !!props.openAgent && !!props.attachment && !props.readPage;
  const request = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, fail] = useState<string>();
  useEffect(() => {
    setBusy(false);
    fail(undefined);
    return () => {
      request.current?.abort();
      request.current = null;
    };
  }, [base, props.attachment, enabled]);

  // 只接受当前父视图确认的目标。远端子会话使用服务端映射的键，不把 UUID 当作本机线程打开。
  async function open(child: string) {
    if (!enabled || !props.openAgent || request.current || document.hidden) return;
    const source = location.hash;
    const controller = new AbortController();
    request.current = controller;
    setBusy(true);
    fail(undefined);
    try {
      const result = await read<{ id: string }>(
        base + "/agent?" + new URLSearchParams({ child }),
        AbortSignal.any([controller.signal, AbortSignal.timeout(25000)]),
        { "X-JMux-View": props.attachment },
      );
      if (controller.signal.aborted || document.hidden || location.hash !== source) return;
      if (typeof result.id !== "string" || result.id === props.id ||
          (props.remote ? !/^[a-f0-9]{64}$/.test(result.id) : result.id !== child)) throw Error();
      props.openAgent(result.id);
    } catch {
      if (!controller.signal.aborted) fail(child);
    } finally {
      if (request.current === controller) {
        request.current = null;
        setBusy(false);
      }
    }
  }
  return <AgentContext.Provider value={enabled ? { open, busy, failed } : null}>
    {props.remote || props.readPage
      ? <RemoteHistory key={props.remote?.base ?? props.id} {...props}/>
      : <LocalHistory {...props}/>}
  </AgentContext.Provider>;
}

function LocalHistory({
  remote,
  fileRead,
  messages,
  attachment,
  id,
  next,
  t,
  cwd,
}: HistoryProps) {
  const [older, set] = useState<{
    messages: Message[];
    nextCursor?: string | null;
  }>();
  const cursor = older ? older.nextCursor : next;
  const base = taskBase({id,remote});
  const [c] = useState(() => new AbortController());
  useEffect(() => () => c.abort(), [c]);
  const items = new Map(
    taskRows([...(older?.messages ?? []), ...messages], base).map((row) => [
      row.key,
      fileRead || !row.pictures?.length ? row : {
        ...row, pictures: undefined, body: row.body || t("图片读取未启用", "Images unavailable"),
      },
    ]),
  );
  return (
    <Timeline
      t={t}
      remote={remote}
      provider="Codex"
      rows={[...items.values()]}
      attachment={attachment}
      documentContext={fileRead && cwd ? {id, attachment, cwd} : undefined}
      earlier={
        cursor
          ? async () => {
              const data = await read<{
                messages: Message[];
                nextCursor?: string | null;
              }>(
                base +
                  "/history?" +
                  new URLSearchParams({ cursor }),
                c.signal,
                {"X-JMux-View": attachment},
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
