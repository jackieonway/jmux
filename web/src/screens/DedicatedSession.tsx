import { Suggestions } from "../features/Suggestions";
import { KeyboardAssist } from "../features/KeyboardAssist";
import { useEffect, useRef, useState } from "react";
import { TerminalPane, loadTerminal } from "../features/Terminal";
import { ClaudeTools } from "../features/ClaudeTools";
import { Icon } from "../design/kit";
import { Selection } from "../features/Tools";
import { Timeline, transcript, claudeUserText, type Turn } from "../features/Timeline";
import { read, type Server } from "../transport/read";
import { headers } from "../transport/task";
import { prepare, payload, validFiles } from "../features/input";
import type { Translate } from "../app/shell";
import type { Menu } from "./New";

type Choice = {number:number; label:string; selected:boolean};
function choicesOnScreen(lines:string[]): Choice[] {
  const footer = lines.slice(-6).some(line => /(?:enter to confirm|esc to cancel|enter.*select)/i.test(line));
  if (!footer || lines.some(line => /(?:space to select|select multiple|多选|空格选择)/i.test(line))) return [];
  const choices = lines.slice(-16).flatMap(line => {
    const match = line.match(/^\s*([❯›])?\s*(\d{1,2})[.)]\s+(.+?)\s*$/);
    return match ? [{number:Number(match[2]), label:match[3], selected:!!match[1]}] : [];
  });
  return choices.length >= 2 && choices.length <= 9 && choices.filter(c => c.selected).length === 1 && new Set(choices.map(c => c.number)).size === choices.length ? choices : [];
}
type Pending = {text:string; seen:string[]; imageOnly:boolean; preserveDraft?:boolean};
export type ClaudeDraft = {text:string; files:File[]; pending:Pending | null};
type Detail = { session: { id: string; title: string; provider: string; model?: string; effort?:string; cwd:string }; messages: Turn[]; hasMore: boolean; cursorLost: boolean };
export function DedicatedSession({ id, server, t, menu, drafts, back, terminal: initialTerminal }: { id: string; server: Server; t: Translate; menu: Menu; drafts:Map<string, ClaudeDraft>; back:()=>void; terminal?:boolean }) {
  const [screen, setScreen] = useState<"loading" | "chat" | "terminal">(initialTerminal ? "terminal" : "loading");
  const [detail, setDetail] = useState<Detail>();
  const [title, setTitle] = useState("");
  const [error, setError] = useState("");
  const [actionError, setActionError] = useState("");
  const sendLock = useRef(false);
  const [modelNotice, setModelNotice] = useState("");
  const previousModel = useRef("");
  useEffect(() => {
    const next = detail?.session.model || "";
    if (previousModel.current && next && previousModel.current !== next) setModelNotice(t(`模型已从 ${previousModel.current} 切换为 ${next}`, `Model changed from ${previousModel.current} to ${next}`));
    if (next) previousModel.current = next;
  }, [detail?.session.model]);
  const [connected, setConnected] = useState(false);
  const [inputReady, setInputReady] = useState(false);
  const emulator = useRef<HTMLDivElement>(null);
  const inputReadyRef = useRef(false);
  const choicesRef = useRef<Choice[]>([]);
  const promptSignature = useRef("");
  const [choices, setChoices] = useState<Choice[]>([]);
  const selecting = useRef(false);
  const [promptOpen, setPromptOpen] = useState(false);
  const promptOpenRef = useRef(false);
  const terminal = useRef<InstanceType<Awaited<ReturnType<typeof loadTerminal>>> | undefined>(undefined);
  useEffect(() => {
    promptOpenRef.current = promptOpen;
    if (terminal.current) {
      terminal.current.options.disableStdin = !promptOpen;
      if (promptOpen) requestAnimationFrame(() => { const current = terminal.current; if (current) current.refresh(0, current.rows - 1); });
    }
  }, [promptOpen]);
  useEffect(() => { if (inputReady) setPromptOpen(false); }, [inputReady]);
  const [attempt, setAttempt] = useState(0);
  const [expanded, setExpanded] = useState(false);
  const composing = useRef(false);
  const editor = useRef<HTMLTextAreaElement>(null);
  const [cursor, setCursor] = useState(0);
  const [draft, setDraft] = useState(() => drafts.get(id)?.text || "");
  const [pending, setPending] = useState<Pending | null>(() => drafts.get(id)?.pending || null);
  const [files, setFiles] = useState<File[]>(() => drafts.get(id)?.files || []);
  useEffect(() => { drafts.set(id, {text:draft, files, pending}); }, [draft, files, pending, id, drafts]);
  const [uploading, setUploading] = useState(false);
  const fileInput = useRef<HTMLInputElement>(null);
  const keyQueue = useRef<Promise<void>>(Promise.resolve());
  const [chatAvailable, setChatAvailable] = useState(false);
  const socket = useRef<WebSocket | undefined>(undefined);
  const working = useRef(false);
  const base = `/api/providers/dedicated/${encodeURIComponent(id)}`;
  useEffect(() => {
    const c = new AbortController();
    read<{sessions:{id:string;title?:string;provider:string;claudeSessionId?:string}[]}>("/api/providers/dedicated", c.signal).then(result => {
      const entry = result.sessions.find(row => row.id === id);
      setTitle(entry?.title || "");
      const supported = entry?.provider === "claude" && entry.claudeSessionId === id;
      setChatAvailable(supported);
      setScreen(supported && !initialTerminal ? "chat" : "terminal");
    }).catch(() => { if (!c.signal.aborted) setScreen("terminal"); });
    return () => c.abort();
  }, [id, initialTerminal]);
  useEffect(() => {
    if (screen !== "chat") return;
    const c = new AbortController();
    async function refresh() {
      if (working.current) return;
      working.current = true;
      try {
        const page = await read<Detail>(base + "/history", c.signal);
        if (page.session.id !== id || page.cursorLost) throw Error();
        setDetail(old => old ? {...page, messages:[...new Map([...old.messages, ...page.messages].map(row => [row.id, row])).values()], hasMore:old.hasMore} : page); setError("");
        if (pending && page.messages.some(m => m.role === "user" && !pending.seen.includes(m.id) && (pending.imageOnly ? !!m.userImages?.length : claudeUserText(m).trim() === pending.text.trim()))) {
          if (!pending.preserveDraft) { setDraft(""); setFiles([]); }
          else setModelNotice(t("切换命令已提交，请以 Claude 返回的模型为准。", "Switch command sent; check the model reported by Claude."));
          setPending(null);
        }
      } catch { if (!c.signal.aborted) setError(t("对话记录暂时不可用", "Conversation unavailable")); }
      finally { working.current = false; }
    }
    void refresh();
    const timer = setInterval(() => { if (!document.hidden) void refresh(); }, 1500);
    return () => { c.abort(); clearInterval(timer); };
  }, [screen, id, pending]);
  useEffect(() => {
    if (screen !== "chat" || !server.capabilities.terminalWrite || !emulator.current) return;
    let cancelled = false;
    let ws: WebSocket | undefined;
    let term: InstanceType<Awaited<ReturnType<typeof loadTerminal>>> | undefined;
    setInputReady(false); inputReadyRef.current = false;
    let frame = 0;
    loadTerminal().then(Term => {
      if (cancelled || !emulator.current) return;
      term = new Term({cols:80, rows:24, scrollback:0, disableStdin:true, allowProposedApi:true});
      term.open(emulator.current);
      const x = term;
      terminal.current = x;
      x.onData(data => { if (new TextEncoder().encode(data).length <= 16384) promptKey(data); });
      ws = new WebSocket(new URL("/shell", location.href.replace(/^http/, "ws")));
      ws.binaryType = "arraybuffer";
      socket.current = ws;
      const active = ws;
      active.onopen = () => active.send(JSON.stringify({ type: "init", mode: "dedicated", shellProtocolVersion: 2, bootId: server.bootId, assetRevision: server.assetRevision, sessionId: id }));
      active.onmessage = event => {
        if (event.data instanceof ArrayBuffer) {
          setInputReady(false); inputReadyRef.current = false;
          const revision = ++frame;
          x.write(new Uint8Array(event.data), () => {
            if (cancelled || revision !== frame) return;
            const buffer = x.buffer.active;
            const lines = Array.from({length:x.rows}, (_, i) => buffer.getLine(buffer.baseY + i)?.translateToString(true) || "");
            const currentChoices = choicesOnScreen(lines);
            choicesRef.current = currentChoices; setChoices(currentChoices);
            const signature = currentChoices.map(choice => `${choice.number}:${choice.label}`).join("|");
            if (signature && signature !== promptSignature.current) setPromptOpen(true);
            promptSignature.current = signature;
            const hasEmptyPrompt = lines.some(line => /^\s*❯\s*$/.test(line));
            const footer = lines.some(line => /\? for shortcuts/i.test(line));
            inputReadyRef.current = hasEmptyPrompt && footer;
            setInputReady(inputReadyRef.current);
          });
          return;
        }
        try {
          const data = JSON.parse(event.data);
          if (data.type === "ready" && data.sessionId === id) {
            setConnected(true);
            active.send(JSON.stringify({type:"resize", cols:80, rows:24}));
          }
        } catch {}
      };
      active.onclose = () => { if (socket.current === active) { setConnected(false); setInputReady(false); } };
      active.onerror = () => active.close();
    }).catch(() => { if (!cancelled) setError(t("终端组件加载失败", "Could not load terminal")); });
    return () => { cancelled = true; socket.current = undefined; setConnected(false); setInputReady(false); choicesRef.current = []; promptSignature.current = ""; setChoices([]); ws?.close(); term?.dispose(); terminal.current = undefined; };
  }, [screen, attempt, id, server]);
  function promptKey(data:string) {
    const ws = socket.current;
    if (selecting.current) return;
    keyQueue.current = keyQueue.current.then(async () => {
      if (socket.current !== ws || ws?.readyState !== WebSocket.OPEN || !promptOpenRef.current) return;
      ws.send(JSON.stringify({type:"input",data}));
      await new Promise(resolve => setTimeout(resolve, 150));
    });
  }
  async function selectChoice(number:number) {
    const ws = socket.current, initial = choicesRef.current;
    const target = initial.findIndex(c => c.number === number), selected = initial.findIndex(c => c.selected);
    if (selecting.current || !promptOpenRef.current || !ws || ws.readyState !== WebSocket.OPEN || target < 0 || selected < 0) return;
    const signature = initial.map(c => `${c.number}:${c.label}`).join("|");
    selecting.current = true;
    try {
      let current = selected;
      while (current !== target) {
        const step = target > current ? 1 : -1;
        ws.send(JSON.stringify({type:"input",data:step > 0 ? "\x1b[B" : "\x1b[A"}));
        const expected = current + step;
        let confirmed = false;
        for (let n = 0; n < 20; n++) {
          await new Promise(resolve => setTimeout(resolve, 50));
          const now = choicesRef.current;
          if (socket.current !== ws || ws.readyState !== WebSocket.OPEN || now.map(c => `${c.number}:${c.label}`).join("|") !== signature) throw Error();
          if (now[expected]?.selected) { confirmed = true; break; }
        }
        if (!confirmed) throw Error();
        current = expected;
      }
      const now = choicesRef.current;
      if (now.map(c => `${c.number}:${c.label}`).join("|") !== signature || !now[target]?.selected) throw Error();
      ws.send(JSON.stringify({type:"input",data:"\r"}));
    } catch { setActionError(t("提示内容已变化，请重新选择。", "The prompt changed; choose again.")); }
    finally { selecting.current = false; }
  }
  async function switchModel(model:string) {
    const ws = socket.current;
    if (!/^[\w.:[\]-]+$/.test(model) || !inputReadyRef.current || !connected || pending || uploading || !detail || !ws || ws.readyState !== WebSocket.OPEN) return;
    const text = `/model ${model}`;
    inputReadyRef.current = false; setInputReady(false);
    setPending({text, seen:detail.messages.map(m => m.id), imageOnly:false, preserveDraft:true});
    setModelNotice(t("正在切换模型…", "Switching model…"));
    ws.send(JSON.stringify({type:"input", data:`\x1b[200~${text}\x1b[201~`}));
    await new Promise(resolve => setTimeout(resolve, 150));
    if (socket.current !== ws || ws.readyState !== WebSocket.OPEN) { setActionError(t("模型切换未确认，请检查终端。", "Model switch was not confirmed; check the terminal.")); return; }
    ws.send(JSON.stringify({type:"input", data:"\r"}));
  }
  async function earlier() {
    const first = detail?.messages[0];
    if (!first) return;
    const page = await read<Detail>(`${base}/history?before=${encodeURIComponent(first.id)}`, new AbortController().signal);
    if (page.cursorLost) throw Error();
    setDetail(old => old ? { ...old, messages: [...new Map([...page.messages, ...old.messages].map(row => [row.id, row])).values()], hasMore: page.hasMore } : page);
  }
  async function send() {
    const ws = socket.current, text = draft.trim();
    if (sendLock.current || !connected || !inputReadyRef.current || !ws || ws.readyState !== WebSocket.OPEN || pending || uploading || (!text && !files.length) || /[\x00-\x08\x0b-\x1f\x7f]/.test(text) || new TextEncoder().encode(text).length > 12000 || !validFiles(files)) return;
    sendLock.current = true;
    setUploading(true); setActionError("");
    try {
      let images: string[] = [], attachments: {name:string;path:string}[] = [];
      if (files.length) {
        const data = await prepare({files});
        const response = await fetch(`${base}/attachments`, {method:"POST", headers:headers(server), body:payload(data), redirect:"error"});
        if (!response.ok) throw Error();
        const stored = await response.json();
        images = stored.images; attachments = stored.attachments;
        if (!Array.isArray(images) || !Array.isArray(attachments)) throw Error();
      }
      if (socket.current !== ws || ws.readyState !== WebSocket.OPEN || !inputReadyRef.current) throw Error();
      const manifest = attachments.map(f => `${f.name}: ${f.path}`).join("\n");
      const finalText = [text, manifest && `用户上传的附件（请按需读取）：\n${manifest}`].filter(Boolean).join("\n\n");
      inputReadyRef.current = false; setInputReady(false);
      setPending({text:finalText, seen:detail?.messages.map(m => m.id) || [], imageOnly:!finalText});
      for (const path of images) {
        if (ws.readyState !== WebSocket.OPEN) throw Error();
        ws.send(JSON.stringify({type:"input", data:`\x1b[200~${path}\x1b[201~`}));
        await new Promise(resolve => setTimeout(resolve, 80));
      }
      if (ws.readyState !== WebSocket.OPEN) throw Error();
      if (finalText) {
        ws.send(JSON.stringify({type:"input", data:`\x1b[200~${finalText}\x1b[201~`}));
        await new Promise(resolve => setTimeout(resolve, 100));
      }
      if (socket.current !== ws || ws.readyState !== WebSocket.OPEN) throw Error();
      ws.send(JSON.stringify({type:"input", data:"\r"}));
    } catch { setActionError(t("发送未确认，请检查终端；草稿和附件已保留。", "Send was not confirmed; check the terminal. Draft and attachments were kept.")); }
    finally { sendLock.current = false; setUploading(false); }
  }
  const header = <header className="top compact">
    <button aria-label={t("返回", "Back")} onClick={back}><Icon name="back" /></button>
    <h1 className="truncate flex-1">{detail?.session.title || title || (chatAvailable ? "Claude" : t("专用终端", "Dedicated"))}</h1>
    {screen === "chat" && <button type="button" onClick={() => setScreen("terminal")}>{t("终端", "Terminal")}</button>}
    {screen === "terminal" && chatAvailable && <button type="button" onClick={() => setScreen("chat")}>{t("对话", "Conversation")}</button>}
    <button type="button" aria-label={t("详情", "Details")} onClick={() => menu.open("info")}>•••</button>
  </header>;
  if (screen === "loading") return <>{header}<main>{t("加载中…", "Loading…")}</main></>;
  if (screen === "terminal") return <>{header}<TerminalPane autoConnect={initialTerminal} id={id} server={server} t={t} menu={menu} /></>;
  return <>{header}<div className="dedicated-chat conversation">
    {connected && !inputReady && <button type="button" className="prompt-toggle" onClick={() => setPromptOpen(!promptOpen)}>{promptOpen ? t("收起 Claude 提示", "Hide Claude prompt") : t("查看并处理 Claude 提示", "Show Claude prompt")}</button>}
    {promptOpen && choices.length > 0 && <section className="prompt-choices" role="alert"><strong>{t("Claude 需要你的选择", "Claude needs your choice")}</strong>{choices.map(choice => <button type="button" key={choice.number} aria-pressed={choice.selected} onClick={() => void selectChoice(choice.number)}>{choice.number}. {choice.label}</button>)}</section>}
    <div className={"chat-terminal-screen" + (promptOpen ? " is-visible" : "")} ref={emulator} aria-hidden={!promptOpen} />
    {promptOpen && <div className="prompt-keys">{[["↑", "\x1b[A"], ["↓", "\x1b[B"], [t("确认", "Enter"), "\r"], ["Esc", "\x1b"], ["Tab", "\t"], [t("空格", "Space"), " "]].map(([label, data]) => <button key={label} type="button" onClick={() => promptKey(data)}>{label}</button>)}<button type="button" onClick={() => terminal.current?.focus()}>{t("输入", "Type")}</button></div>}
    {error && <p role="alert">{error}</p>}
    {actionError && <p role="alert">{actionError}</p>}
    {detail && <Timeline provider="claude" t={t} rows={transcript(detail.messages, base, true)} earlier={detail.hasMore ? earlier : undefined} />}
    {!detail && !error && <p>{t("正在读取对话…", "Loading conversation…")}</p>}
    <KeyboardAssist t={t} />
    <footer>
      <small role="status">{connected ? t("已连接 Claude", "Connected to Claude") : t("连接已断开或被其他设备占用", "Disconnected or controlled by another device")}{!connected && <button type="button" onClick={() => setAttempt(n => n + 1)}>{t("重新连接", "Reconnect")}</button>}</small>
      {connected && !inputReady && !promptOpen && <button type="button" onClick={() => { if (confirm(t("向 Claude 发送停止信号？", "Send a stop signal to Claude?")) && socket.current?.readyState === WebSocket.OPEN) socket.current.send(JSON.stringify({type:"input",data:"\x1b"})); }}>{t("停止", "Stop")}</button>}
      {connected && !inputReady && !pending && <small role="status">{t("Claude 尚未处于可输入状态，请切换终端处理提示或等待任务结束。", "Claude is not ready for input. Check the terminal or wait for the current turn.")}</small>}
      {pending && <small role="status">{pending.preserveDraft && !inputReady ? t("请查看 Claude 的模型切换提示并确认。", "Review and confirm Claude's model switch prompt.") : t("已发送，等待会话记录确认；如长时间未确认，请切换终端检查。", "Sent; waiting for transcript confirmation. Check the terminal if it remains pending.")} <button type="button" onClick={() => { if (confirm(t("确认已在终端核对结果？", "Have you checked the terminal?"))) setPending(null); }}>{t("已核对", "Checked")}</button></small>}
      {modelNotice && <small role="status">{modelNotice}</small>}
      {detail && <div className="claude-model">{t("模型", "Model")} · {detail.session.model || t("CLI 默认（尚未记录）", "CLI default (not yet recorded)")} · {t("思考强度", "Reasoning")} · {detail.session.effort || t("CLI 默认", "CLI default")}</div>}
      <Selection t={t} extra={{files}} disabled={uploading || !!pending} change={value => setFiles(value.files || [])} />
      {detail && !pending && !uploading && <Suggestions view={{id,cwd:detail.session.cwd,claudeBase:base}} t={t} value={draft} cursor={cursor} pick={(start,end,item) => {
        setDraft(draft.slice(0,start)+item.value+draft.slice(end));
        const pos=start+item.value.length; setCursor(pos);
        requestAnimationFrame(() => {editor.current?.focus(); editor.current?.setSelectionRange(pos,pos);});
      }}/>}
      <div className="composer">
        <textarea aria-label={t("消息", "Message")} placeholder={t("发消息给 Claude…", "Message Claude…")} value={draft} readOnly={!!pending || uploading} style={{height:expanded ? "min(180px, 35vh)" : "44px"}} onCompositionStart={() => {composing.current = true;}} onCompositionEnd={() => {composing.current = false;}} onKeyDown={e => { if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing && !composing.current && !matchMedia("(pointer:coarse)").matches) {e.preventDefault(); void send();} }} ref={editor} onSelect={e => setCursor(e.currentTarget.selectionStart)} onChange={e => {setCursor(e.target.selectionStart);setDraft(e.target.value);}} maxLength={12000} />
        <div className="dedicated-toolbar">
          <div className="toolrow">
            {detail && <ClaudeTools base={base} cwd={detail.session.cwd} model={detail.session.model} server={server} t={t} disabled={uploading || !!pending} canSwitch={connected && inputReady && !uploading && !pending} switchModel={switchModel} insert={value => setDraft(old => value + old)} />}
            {server.capabilities.upload && <><input ref={fileInput} type="file" multiple hidden onChange={e => { const next = [...files, ...Array.from(e.target.files || [])]; if (validFiles(next)) setFiles(next); else setActionError(t("最多选择 4 个文件，每个不超过 10 MiB。", "Select up to four files, each at most 10 MiB.")); e.currentTarget.value = ""; }} /><button type="button" aria-label={t("添加文件", "Add files")} disabled={uploading || !!pending} onClick={() => fileInput.current?.click()}>＋</button></>}
            <button type="button" onPointerDown={e => { if (e.pointerType === "touch") e.preventDefault(); }} aria-label={expanded ? t("收起输入框", "Collapse input") : t("展开输入框", "Expand input")} onClick={() => setExpanded(!expanded)}>{expanded ? t("收起", "Collapse") : t("展开", "Expand")}</button>
          </div>
          <button type="button" className="primary" disabled={!connected || !inputReady || !detail || !!pending || uploading || (!draft.trim() && !files.length)} onClick={() => void send()}>{t("发送", "Send")}</button>
        </div>
      </div>
    </footer>
  </div></>;
}
