import { ReferenceTags, expandReferences, insertReference, rebaseReferences, type Reference } from "../features/references";
import { ClaudeQuestion, readClaudeQuestion, answerQuestion, type QuestionScreen } from "../features/ClaudeQuestion";
import { Suggestions } from "../features/Suggestions";
import { KeyboardAssist } from "../features/KeyboardAssist";
import { useEffect, useRef, useState } from "react";
import { TerminalPane, loadTerminal, terminalProblem, problemText, type TerminalProblem } from "../features/Terminal";
import { useClaudeModels, waitForGoal } from "../features/ClaudeTools";
import { Icon } from "../design/kit";
import { GoalBar, type Goal } from "../features/GoalBar";
import { ModelPicker } from "../features/ModelPicker";
import { AttachmentPicker, Selection, Tools, type ToolView } from "../features/Tools";
import { Timeline, transcript, claudeUserText, type Turn } from "../features/Timeline";
import { read, type Server } from "../transport/read";
import { headers } from "../transport/task";
import { prepare, payload, validFiles, type Extras } from "../features/input";
import type { Translate } from "../app/shell";
import type { Menu } from "./New";

type Choice = {number:number; label:string; selected:boolean; row:number};
function choicesOnScreen(lines:string[]): Choice[] {
  const footer = lines.slice(-6).some(line => /(?:enter to confirm|esc to cancel|enter.*select)/i.test(line));
  if (!footer || lines.some(line => /(?:space to select|select multiple|多选|空格选择)/i.test(line))) return [];
  const choices = lines.slice(-16).flatMap((line, index) => {
    const match = line.match(/^\s*([❯›])?\s*(\d{1,2})[.)]\s+(.+?)\s*$/);
    return match ? [{number:Number(match[2]), label:match[3], selected:!!match[1], row:Math.max(0, lines.length - 16) + index}] : [];
  });
  return choices.length >= 2 && choices.length <= 9 && choices.filter(c => c.selected).length === 1 && new Set(choices.map(c => c.number)).size === choices.length ? choices : [];
}
type Pending = {text:string; seen:string[]; imageOnly:boolean; preserveDraft?:boolean; previousEvent?:string};
export type ClaudeDraft = Extras & {text:string; files:File[]; pending:Pending | null; refs?: Reference[]};
type Detail = { settingReceipt?:{event:string;command:string}; goal?:Goal|null; session: { id: string; title: string; provider: string; model?: string; effort?:string; cwd:string }; messages: Turn[]; hasMore: boolean; cursorLost: boolean };
export function DedicatedSession({ id, server, t, menu, drafts, back, terminal: initialTerminal }: { id: string; server: Server; t: Translate; menu: Menu; drafts:Map<string, ClaudeDraft>; back:()=>void; terminal?:boolean }) {
  const [fallback,setFallback] = useState(false);
  const [screen, setScreen] = useState<"loading" | "chat" | "terminal">(initialTerminal ? "terminal" : "loading");
  const [detail, setDetail] = useState<Detail>();
  const [title, setTitle] = useState("");
  const [error, setError] = useState("");
  const [actionError, setActionError] = useState("");
  const sendLock = useRef(false);
  const [modelNotice, setModelNotice] = useState("");
  useEffect(() => {
    if (!modelNotice) return;
    const timer = window.setTimeout(() => setModelNotice(""), 4500);
    return () => window.clearTimeout(timer);
  }, [modelNotice]);
  const [goalBusy,setGoalBusy]=useState(false);
  const goalLock=useRef(false);
  const [goalError,setGoalError]=useState("");
  const [goalSeed,setGoalSeed]=useState("");
  const [skills,setSkills]=useState<NonNullable<Extras["skills"]>>(()=>drafts.get(id)?.skills||[]);
  const [staged,setStaged]=useState<Extras>({});
  const modelOpen=menu.panel==="model-picker";
  const modelOptions=useClaudeModels(modelOpen,detail?.session.model,detail?.session.effort);
  const runningRef=useRef(false);
  const [running,setRunning]=useState(false);
  const goal=detail?.goal;
  const ctl=useRef(new AbortController());
  useEffect(()=>{const c=new AbortController();ctl.current=c;return ()=>c.abort();},[id]);
  const [disconnected, setDisconnected] = useState(false);
  const [problem, setProblem] = useState<TerminalProblem>();
  const [rawPrompt, setRawPrompt] = useState(false);
  const [promptText, setPromptText] = useState("");
  const [connected, setConnected] = useState(false);
  const [inputReady, setInputReady] = useState(false);
  const emulator = useRef<HTMLDivElement>(null);
  const inputReadyRef = useRef(false);
  const questionRef = useRef<QuestionScreen | undefined>(undefined);
  const [question, setQuestion] = useState<QuestionScreen>();
  const choicesRef = useRef<Choice[]>([]);
  const promptSignature = useRef("");
  const painting = useRef(false);
  const rawRef = useRef(false);
  rawRef.current = rawPrompt;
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
  const retries = useRef(0);
  const [attempt, setAttempt] = useState(0);
  const [expanded, setExpanded] = useState(false);
  const composing = useRef(false);
  const editor = useRef<HTMLTextAreaElement>(null);
  const [cursor, setCursor] = useState(0);
  const [draft, setDraft] = useState(() => drafts.get(id)?.text || "");
  const [refs, setRefs] = useState<Reference[]>(() => drafts.get(id)?.refs || []);
  const [pending, setPending] = useState<Pending | null>(() => drafts.get(id)?.pending || null);
  const [files, setFiles] = useState<File[]>(() => drafts.get(id)?.files || []);
  useEffect(() => { drafts.set(id, {text:draft, files, pending, refs, skills}); }, [draft, files, pending, refs, skills, id, drafts]);
  const [uploading, setUploading] = useState(false);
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
      const supported = server.capabilities.claudeHistory === true && entry?.provider === "claude" && entry.claudeSessionId === id;
      setFallback(!supported && entry?.provider === "claude");
      setChatAvailable(supported);
      setScreen(supported && !initialTerminal ? "chat" : "terminal");
    }).catch(() => { if (!c.signal.aborted) setScreen("terminal"); });
    return () => c.abort();
  }, [id, initialTerminal,server.capabilities.claudeHistory]);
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
        if (pending && (pending.preserveDraft ?
          !!page.settingReceipt?.event && page.settingReceipt.event !== pending.previousEvent && page.settingReceipt.command === pending.text :
          page.messages.some(m => m.role === "user" && !pending.seen.includes(m.id) && (pending.imageOnly ? !!m.userImages?.length : claudeUserText(m).trim() === pending.text.trim())))) {
          if (!pending.preserveDraft) { setDraft(""); setRefs([]); setFiles([]); setSkills([]); }
          else setModelNotice("");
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
    if (screen !== "chat" || !server.capabilities.claudeChat || !server.capabilities.terminalWrite || !emulator.current) return;
    setDisconnected(false);
    setProblem(undefined);
    let cancelled = false;
    let ws: WebSocket | undefined;
    let term: InstanceType<Awaited<ReturnType<typeof loadTerminal>>> | undefined;
    setInputReady(false); inputReadyRef.current = false;
    let timer: number | undefined;
    function retry() {
      window.clearTimeout(timer);
      if (!cancelled && !document.hidden && navigator.onLine) setAttempt(n => n + 1);
    }
    function resume() {
      if (cancelled || document.hidden || !ws) return;
      if (ws.readyState !== WebSocket.OPEN) return retry();
      window.clearTimeout(timer);
      timer = window.setTimeout(retry, 5000);
      ws.send(JSON.stringify({type:"probe"}));
    }
    function detach() { ws?.close(); }
    document.addEventListener("visibilitychange", resume);
    window.addEventListener("online", resume);
    window.addEventListener("pageshow", resume);
    window.addEventListener("pagehide", detach);
    let frame = 0;
    loadTerminal().then(Term => {
      if (cancelled || !emulator.current) return;
      term = new Term({cols:80, rows:24, scrollback:0, disableStdin:true, allowProposedApi:true});
      term.open(emulator.current);
      const x = term;
      terminal.current = x;
      x.onData(data => { if ((rawRef.current || !promptSignature.current) && new TextEncoder().encode(data).length <= 16384) promptKey(data); });
      ws = new WebSocket(new URL("/shell", location.href.replace(/^http/, "ws")));
      ws.binaryType = "arraybuffer";
      socket.current = ws;
      const active = ws;
      timer = window.setTimeout(() => active.close(), 12000);
      active.onopen = () => active.send(JSON.stringify({ type: "init", mode: "dedicated", purpose: "claude", shellProtocolVersion: 2, bootId: server.bootId, assetRevision: server.assetRevision, sessionId: id }));
      active.onmessage = event => {
        if (cancelled || socket.current !== active) return;
        if (event.data instanceof ArrayBuffer) {
          setInputReady(false); inputReadyRef.current = false;
          painting.current = true;
          const revision = ++frame;
          x.write(new Uint8Array(event.data), () => {
            if (cancelled || revision !== frame) return;
            painting.current = false;
            const buffer = x.buffer.active;
            const lines = Array.from({length:x.rows}, (_, i) => buffer.getLine(buffer.baseY + i)?.translateToString(true) || "");
            const ask = readClaudeQuestion(lines);
            questionRef.current = ask;
            setQuestion(ask);
            const currentChoices = ask ? [] : choicesOnScreen(lines);
            const first = currentChoices[0];
            const title = first ? lines.slice(0, first.row).join("\n").trim() : "";
            setPromptText(title);
            choicesRef.current = currentChoices; setChoices(currentChoices);
            const signature = ask?.key || (first ? JSON.stringify([title,currentChoices.map(c=>[c.number,c.label])]) : "");
            if (signature && signature !== promptSignature.current) { setRawPrompt(false); setPromptOpen(true); }
            promptSignature.current = signature;
            // Claude replaces the shortcuts hint with a mode indicator in plan mode.
            const prompt = lines.map(line => /^\s*❯/.test(line)).lastIndexOf(true);
            const footer = lines.slice(prompt + 1).join("\n");
            runningRef.current=/esc to interrupt/i.test(footer) && !currentChoices.length;
            setRunning(runningRef.current);
            inputReadyRef.current = prompt >= 0 && /^\s*❯\s*$/.test(lines[prompt]) &&
              !ask && !currentChoices.length && !/esc to (?:interrupt|cancel)|enter to confirm/i.test(footer) &&
              /\? for shortcuts|\(shift\+tab to cycle\)/i.test(footer);
            setInputReady(inputReadyRef.current);
          });
          return;
        }
        try {
          const data = JSON.parse(event.data);
          const failure = data.type === "error" ? terminalProblem(data.code) : undefined;
          if (failure || (data.type === "error" && data.code === "TRANSCRIPT_UNAVAILABLE")) {
            if (failure) setProblem(failure);
            else setError(t("转录绑定已失效，请切换到原终端。","Transcript changed. Open the original terminal."));
            window.clearTimeout(timer);
            ++frame;
            cancelled = true;
            setPromptOpen(false);
            active.onclose = null;
            active.close();
            setConnected(false); setInputReady(false); inputReadyRef.current=false;
            return;
          }
          if (data.type === "alive") window.clearTimeout(timer);
          if (data.type === "ready" && data.sessionId === id) {
            window.clearTimeout(timer);
            retries.current = 0;
            setConnected(true);
            active.send(JSON.stringify({type:"resize", cols:80, rows:24}));
          }
        } catch {}
      };
      active.onclose = () => {
        if (cancelled || socket.current !== active) return;
        ++frame;
        inputReadyRef.current = false;
        setDisconnected(true); setPromptOpen(false); setConnected(false); setInputReady(false);
        window.clearTimeout(timer);
        timer = window.setTimeout(retry, Math.min(15000, 1000 * 2 ** retries.current++));
      };
      active.onerror = () => active.close();
    }).catch(() => { if (!cancelled) setError(t("终端组件加载失败", "Could not load terminal")); });
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", resume);
      window.removeEventListener("online", resume);
      window.removeEventListener("pageshow", resume);
      window.removeEventListener("pagehide", detach);
      painting.current=false;
      questionRef.current = undefined; setQuestion(undefined);
      setPromptOpen(false); socket.current = undefined; setConnected(false); setInputReady(false); choicesRef.current = []; promptSignature.current = ""; setChoices([]); ws?.close(); term?.dispose(); terminal.current = undefined; };
  }, [screen, attempt, id, server]);
  function promptKey(data:string) {
    const ws = socket.current;
    const signature=promptSignature.current;
    if (selecting.current || painting.current) return;
    keyQueue.current = keyQueue.current.then(async () => {
      if (socket.current !== ws || ws?.readyState !== WebSocket.OPEN || !promptOpenRef.current || document.hidden || painting.current || promptSignature.current!==signature) return;
      ws.send(JSON.stringify({type:"input",data}));
      await new Promise(resolve => setTimeout(resolve, 150));
    });
  }
  async function answerAsk(selected:number[], text:string) {
    const ws=socket.current;
    if(!ws || !question || selecting.current) throw Error();
    selecting.current = true;
    const current = () => socket.current===ws && ws.readyState===WebSocket.OPEN &&
      !painting.current && !document.hidden && promptOpenRef.current ? questionRef.current : undefined;
    try {
      await answerQuestion(question,selected,text,current,data=>{
        if(current()?.key!==question.key) throw Error();
        ws.send(JSON.stringify({type:"input",data}));
      });
    } finally { selecting.current=false; }
  }
  async function selectChoice(number:number) {
    const ws = socket.current, initial = choicesRef.current;
    const target = initial.findIndex(c => c.number === number), selected = initial.findIndex(c => c.selected);
    if (selecting.current || !promptOpenRef.current || !ws || ws.readyState !== WebSocket.OPEN || target < 0 || selected < 0) return;
    const signature = promptSignature.current;
    const same = () => signature && promptSignature.current === signature && socket.current === ws &&
      ws.readyState === WebSocket.OPEN && !painting.current && promptOpenRef.current && !document.hidden;
    selecting.current = true;
    try {
      let current = selected;
      while (current !== target) {
        if (!same() || !choicesRef.current[current]?.selected) throw Error();
        const step = target > current ? 1 : -1;
        ws.send(JSON.stringify({type:"input",data:step > 0 ? "\x1b[B" : "\x1b[A"}));
        const expected = current + step;
        let confirmed = false;
        for (let n = 0; n < 20; n++) {
          await new Promise(resolve => setTimeout(resolve, 50));
          const now = choicesRef.current;
          if (!same()) throw Error();
          if (now[expected]?.selected) { confirmed = true; break; }
        }
        if (!confirmed) throw Error();
        current = expected;
      }
      const now = choicesRef.current;
      if (!same() || !now[target]?.selected) throw Error();
      ws.send(JSON.stringify({type:"input",data:"\r"}));
    } catch { setActionError(t("提示内容已变化，请重新选择。", "The prompt changed; choose again.")); }
    finally { selecting.current = false; }
  }
  function maySubmit(ws:WebSocket) {
    return socket.current === ws && ws.readyState === WebSocket.OPEN && !painting.current &&
      !document.hidden && !choicesRef.current.length && !questionRef.current && !runningRef.current;
  }
  async function command(text:string) {
    const ws=socket.current;
    if(!ws || !inputReadyRef.current || !maySubmit(ws) || pending || uploading || sendLock.current || /[\x00-\x09\x0b-\x1f\x7f]/.test(text) || new TextEncoder().encode(text).length>12000)throw Error();
    inputReadyRef.current=false;setInputReady(false);
    ws.send(JSON.stringify({type:"input",data:`\x1b[200~${text}\x1b[201~`}));
    await new Promise(resolve=>setTimeout(resolve,150));
    if(!maySubmit(ws))throw Error();
    ws.send(JSON.stringify({type:"input",data:"\r"}));
  }
  async function changeGoal(action:string, value?:string){
    if(goalLock.current || !connected || !server.capabilities.terminalWrite)return false;
    if(action==="goal" && goal?.status==="paused" && !confirm(t("保存后将重新启动此目标，继续吗？","Saving will restart this goal. Continue?")))return false;
    const connection=socket.current;
    goalLock.current=true;setGoalBusy(true);setGoalError("");
    const signal=ctl.current.signal;
    try {
      const latest=await read<Detail>(base+"/history",signal);
      if(signal.aborted || latest.session.id!==id || socket.current!==connection || choicesRef.current.length || latest.goal?.event!==goal?.event || latest.goal?.status!==goal?.status)throw Error();
      const stop=action==="goal_pause" || action==="goal_delete";
      const objective=action==="goal_resume" ? goal?.objective : value?.trim();
      if(!stop && (!objective || objective.length>4000 || /^clear$/i.test(objective)))throw Error();
      if(goal?.status==="active" && runningRef.current && stop && !choicesRef.current.length){
        const ws=socket.current;
        if(!ws || ws.readyState!==WebSocket.OPEN)throw Error();
        ws.send(JSON.stringify({type:"input",data:"\x1b"}));
        for(let i=0;i<35 && !inputReadyRef.current;i++)await new Promise(resolve=>setTimeout(resolve,100));
        if(socket.current!==ws || !inputReadyRef.current)throw Error();
      }
      if(stop){
        if(!goal?.event)throw Error();
        let confirmed=goal;
        if(goal.status==="active"){
          await command("/goal clear");
          confirmed=await waitForGoal(base,goal,undefined,signal);
        }
        const response=await fetch(base+"/goal",{method:"POST",redirect:"error",signal,headers:headers(server),body:JSON.stringify({event:confirmed.event,status:action==="goal_pause"?"paused":"deleted"})});
        if(!response.ok)throw Error();
      }else{
        await command(`/goal ${objective}`);
        await waitForGoal(base,goal,objective,signal);
      }
      const page=await read<Detail>(base+"/history",signal);
      if(page.session.id!==id || socket.current!==connection)throw Error();
      setDetail(old=>old?{...old,goal:page.goal}:old);
      return true;
    }catch{setGoalError(t("目标操作未确认，请检查终端和当前任务状态。","Goal not confirmed. Check the terminal."));return false;}
    finally{goalLock.current=false;setGoalBusy(false);}
  }
  const view:ToolView={id,fileRead:server.capabilities.fileRead,cwd:detail?.session.cwd,attachment:id,activeTurnId:null,lastStoredTurnId:null,claudeBase:base,objective:goalSeed,
    execute:async(name,value)=>{
      if(name==="goal"){if(!await changeGoal("goal",value))throw Error();if(/^\/goal(?:\s|$)/.test(draft.trim())){setDraft("");setRefs([]);}return;}
      if(!["compact","review","cost","help"].includes(name))throw Error();
      await command(name==="review"?"请只读审查当前工作区未提交的改动，报告问题和对应文件位置，不要修改文件。":"/"+name);
    }};
  function change(extra:Extras){
    if(extra.skills)setSkills(extra.skills);
    if(extra.files)setFiles(extra.files);
  }
  function openCommand(name:string,seed=""){
    setGoalSeed(seed);menu.open(["model","effort"].includes(name)?"model-picker":"commands:"+name);
  }
  async function switchModel(selection:Extras){
    if(!selection.model){setStaged({});return;}
    if(selection.effort && selection.model!==modelOptions.currentModel){
      setModelNotice(t("请先应用并确认模型，再选择思考强度。","Apply and confirm the model before selecting effort."));
      setStaged({model:selection.model});menu.back();return;
    }
    if(!inputReadyRef.current){setStaged(selection);return;}
    const option=modelOptions.models.find(m=>m.model===selection.model);
    if(!option || (selection.effort && !option.efforts.includes(selection.effort)))return;
    const text=selection.effort?`/effort ${selection.effort}`:`/model ${option.gatewayModel || selection.model}`;
    try{
      await command(text);setStaged({});
      setPending({text,seen:detail?.messages.map(m=>m.id)||[],imageOnly:false,preserveDraft:true,previousEvent:detail?.settingReceipt?.event});
      setModelNotice(selection.effort?t("请核对终端，强度可能同时改变 Claude 默认设置。","Check terminal; effort may change Claude defaults."):t("请核对 Claude 的设置结果。","Check Claude's response."));
      if(modelOpen)menu.back();
    }catch{setActionError(t("设置未确认，请检查终端。","Check terminal for setting status."));}
  }
  async function earlier() {
    const first = detail?.messages[0];
    if (!first) return;
    const page = await read<Detail>(`${base}/history?before=${encodeURIComponent(first.id)}`, new AbortController().signal);
    if (page.session.id !== id || page.cursorLost) throw Error();
    setDetail(old => old ? { ...old, messages: [...new Map([...page.messages, ...old.messages].map(row => [row.id, row])).values()], hasMore: page.hasMore } : page);
  }
  async function send() {
    if(goalLock.current)return;
    const raw=expandReferences(draft,refs).trim();
    const builtIn=raw.match(/^\/(goal|clear|compact|review|help|cost|effort|model)(?:\s+([\s\S]+))?$/);
    if(/^\/clear(?:\s|$)/i.test(raw)){setActionError(t("请新建 Claude 会话，原会话将保留。","Start a new Claude session to preserve this thread."));return;}
    if(/^\/goal\s+clear$/i.test(raw)){if(goal && confirm(t("删除当前目标？","Delete this goal?")) && await changeGoal("goal_delete")){setDraft("");setRefs([]);}return;}
    if(builtIn && (!builtIn[2] || builtIn[1]==="goal")) {openCommand(builtIn[1],builtIn[2]);return;}
    if(staged.model){await switchModel(staged);return;}
    const selected=skills.filter(s=>/^[\w.:-]+$/.test(s.name));
    const prefix=selected.length===1 && !/^(clear|goal|model|effort|compact|help|cost|review)$/i.test(selected[0].name) ? `/${selected[0].name}` : selected.length ? `请使用以下技能：${selected.map(s=>"/"+s.name).join("、")}` : "";
    const ws = socket.current, text = [prefix,raw].filter(Boolean).join(" ");
    if (sendLock.current || !connected || !inputReadyRef.current || !ws || ws.readyState !== WebSocket.OPEN || pending || uploading || (!text && !files.length) || /[\x00-\x08\x0b-\x1f\x7f]/.test(text) || new TextEncoder().encode(text).length > 12000 || !validFiles(files)) return;
    sendLock.current = true;
    setUploading(true); setActionError("");
    try {
      let images: string[] = [], attachments: {name:string;path:string}[] = [];
      if (files.length) {
        const data = await prepare({files});
        const upload = async (body:object) => {
          const response = await fetch(`${base}/attachments`, {method:"POST", headers:headers(server), body:payload(body), redirect:"error"});
          if (!response.ok) throw Error();
          return response.json();
        };
        let stored = await upload({...data, operationId:crypto.randomUUID()});
        if (stored.stageId) {
          if (!maySubmit(ws) || !inputReadyRef.current) {
            await upload({stageId:stored.stageId, action:"cancel"});
            throw Error();
          }
          stored = await upload({stageId:stored.stageId, action:"dispatch"});
        }
        images = stored.images; attachments = stored.attachments;
        if (!Array.isArray(images) || !Array.isArray(attachments)) throw Error();
      }
      if (!maySubmit(ws) || !inputReadyRef.current) throw Error();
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
      if (!maySubmit(ws)) throw Error();
      ws.send(JSON.stringify({type:"input", data:"\r"}));
    } catch { setActionError(t("发送未确认，请检查终端；草稿和附件已保留。", "Send was not confirmed; check the terminal. Draft and attachments were kept.")); }
    finally { sendLock.current = false; setUploading(false); }
  }
  const chat = screen === "chat";
  const locked = uploading || !!pending || goalBusy;
  const choosing = promptOpen && (!!question || choices.length > 0) && !rawPrompt;
  const binaryApproval = choices.length === 2 && choices[0].label === "Yes" && choices[1].label === "No" && /Do you want to proceed\?/i.test(promptText);
  const status = !server.capabilities.terminalWrite ? t("只读", "Read only")
    : disconnected || problem ? t("已断开", "Offline") : !connected ? t("连接中", "Connecting")
    : choosing ? t("等待确认", "Review") : uploading ? t("发送中", "Sending")
    : pending ? t("等待回执", "Pending") : !inputReady ? t("处理中", "Busy") : t("已同步 · 文本", "Live · Text");
  const header = <header className="top compact">
    <button aria-label={t("返回", "Back")} onClick={back}><Icon name="back" size={18} /></button>
    {chatAvailable && <span className="logo"><Icon name="claude" size={18} /></span>}
    <h1 className="truncate flex-1">{detail?.session.title || title || (chatAvailable ? "Claude" : t("专用终端", "Dedicated"))}</h1>
    {chatAvailable ? <button type="button" aria-label={chat ? t("打开终端", "Open terminal") : t("对话", "Conversation")}
      onClick={() => { setScreen(chat ? "terminal" : "chat"); }}>
      {chat ? <Icon name="terminal" size={18} /> : t("对话", "Chat")}
    </button> : <button type="button" aria-label={t("详情", "Details")} onClick={() => menu.open("info")}><Icon name="more" size={19} /></button>}
  </header>;
  if (screen === "loading") return <>{header}<main>{t("加载中…", "Loading…")}</main></>;
  if (!chat) return <>{header}<TerminalPane autoConnect={initialTerminal || fallback} id={id} server={server} t={t} menu={menu} /></>;
  if (!server.capabilities.claudeChat) return <div className="dedicated-chat conversation" data-phase="offline">
    {header}
    <small className="px-4">{t("对话记录 · 只读", "History · Read only")}</small>
    {error && <p role="alert">{error}</p>}
    {!error && !detail && <p>{t("正在读取对话…", "Loading conversation…")}</p>}
    {detail && <Timeline provider="Claude" t={t} rows={transcript(detail.messages, base, true).map(row=>({...row,pictures:[]}))} earlier={detail.hasMore ? earlier : undefined} />}
  </div>;
  return <div className="dedicated-chat conversation" data-phase={connected ? "live" : "offline"}>
    {header}
    {connected && <span className="sr-only">{t("已连接 Claude", "Connected to Claude")}</span>}
    {error && <p role="alert">{error}</p>}
    {actionError && <p role="alert">{actionError}</p>}
    {detail && <Timeline documentContext={server.capabilities.fileRead && detail.session.cwd ? {id,attachment:id,cwd:detail.session.cwd,claudeBase:base} : undefined} provider="Claude" t={t} rows={transcript(detail.messages, base, true).map(row=>server.capabilities.fileRead ? row : {...row,pictures:[]})} earlier={detail.hasMore ? earlier : undefined} />}
    {!detail && !error && <p>{t("正在读取对话…", "Loading conversation…")}</p>}
    <KeyboardAssist t={t} />
    <footer>
      {problem && <div role="alert" className="running">
        {problemText(problem, t)}
        {(problem === "busy" || problem === "unavailable") && <button type="button" onClick={() => setAttempt(n => n + 1)}>{t("重新连接", "Reconnect")}</button>}
      </div>}
      {disconnected && <div className="running">{t("连接已断开，等待自动重连", "Disconnected, waiting to reconnect")}<button type="button" onClick={() => setAttempt(n => n + 1)}>{t("重新连接", "Reconnect")}</button></div>}
      {connected && !inputReady && <div className="running">
        <button type="button" aria-expanded={promptOpen} onClick={() => setPromptOpen(!promptOpen)}>{promptOpen ? t("收起提示", "Hide prompt") : t("查看并处理 Claude 提示", "Show Claude prompt")}</button>
        {rawPrompt && (question || choices.length > 0) && <button type="button" onClick={() => setRawPrompt(false)}>{t("返回选项", "Choices")}</button>}
        {!promptOpen && <button type="button" onClick={() => { if (confirm(t("向 Claude 发送停止信号？", "Send a stop signal to Claude?")) && socket.current?.readyState === WebSocket.OPEN) socket.current.send(JSON.stringify({type:"input",data:"\x1b"})); }}>{t("停止", "Stop")}</button>}
      </div>}
      {choosing && question && <ClaudeQuestion key={question.key} screen={question} t={t}
        close={()=>setPromptOpen(false)} raw={()=>setRawPrompt(true)} answer={answerAsk} />}
      {choosing && !question && <section className="prompt-choices" aria-live="polite">
        <div className="choice-title">
          <strong>{t("Claude 需要你的选择", "Claude needs your choice")}</strong>
          <button type="button" onClick={() => setRawPrompt(true)}>{t("原始提示", "Raw prompt")}</button>
        </div>
        {promptText && <pre dir="auto">{promptText}</pre>}
        <div className={binaryApproval ? "choice-actions binary" : "choice-actions"}>
          {(binaryApproval ? [...choices].reverse() : choices).map(choice => <button type="button" key={choice.number}
            aria-pressed={choice.selected} onClick={() => void selectChoice(choice.number)}>
            {binaryApproval ? (choice.label === "Yes" ? t("允许一次", "Allow once") : t("拒绝", "Deny")) : `${choice.number}. ${choice.label}`}
          </button>)}
        </div>
      </section>}
      <div className={"chat-terminal-screen" + (promptOpen && !choosing ? " is-visible" : "")} ref={emulator} aria-hidden={!promptOpen || choosing} />
      {promptOpen && !choosing && <div className="prompt-keys">{[["↑", "\x1b[A"], ["↓", "\x1b[B"], [t("确认", "Enter"), "\r"], ["Esc", "\x1b"], ["Tab", "\t"], [t("空格", "Space"), " "]].map(([label, data]) => <button key={label} type="button" onClick={() => promptKey(data)}>{label}</button>)}<button type="button" onClick={() => terminal.current?.focus()}>{t("输入", "Type")}</button></div>}
      {pending && !choosing && <small role="status">{pending.preserveDraft && !inputReady ? t("请查看 Claude 的切换提示并确认。", "Review and confirm Claude's model switch prompt.") : t("已发送，等待会话记录确认；如长时间未确认，请切换终端检查。", "Sent; waiting for transcript confirmation. Check the terminal if it remains pending.")} <button type="button" onClick={() => { if (confirm(t("确认已在终端核对结果？", "Have you checked the terminal?"))) setPending(null); }}>{t("已核对", "Checked")}</button></small>}
      {modelNotice && !choosing && <p className="model-notice" role="status">{modelNotice}</p>}
      {detail && <button type="button" className="model-summary" disabled={locked} aria-expanded={modelOpen} onClick={() => modelOpen ? menu.back() : menu.open("model-picker")}>
        <span>{t("模型", "Model")} · {detail.session.model || t("CLI 默认", "CLI default")}</span>
        <span>{t("思考强度", "Reasoning")} · {detail.session.effort || t("默认", "Default")}</span>
      </button>}
      {goal && goal.status!=="cleared" && <GoalBar t={t} view={view} goal={choices.length && goal.status==="active" ? {...goal,status:"waiting"}:goal} goalBusy={locked || !connected || !!choices.length} changeGoal={changeGoal}/>}
      {goalError && <small role="alert">{goalError}</small>}
      {staged.model && <button type="button" onClick={()=>setStaged({})}>{t("待应用", "Pending")} · {staged.model} {staged.effort} ×</button>}
      <Selection t={t} extra={{files,skills}} disabled={locked} change={change} />
      {detail && !locked && !menu.panel && <Suggestions references={refs} view={view} t={t} value={draft} cursor={cursor} pick={(start,end,item) => {
        if(item.command || item.skill){
          if(item.skill && !skills.some(s=>s.id===item.skill!.id)){
            if(skills.length>=8)return;
            setSkills([...skills,item.skill]);
          }
          const text=draft.slice(0,start)+draft.slice(end);
          setDraft(text);setRefs(rebaseReferences(draft,text,refs));setCursor(start);
          if(item.command)openCommand(item.command);
          return;
        }
        if (item.value.startsWith("@")) {
          const next = insertReference(draft,start,end,item.value,refs,!!item.directory);
          setDraft(next.text); setRefs(next.refs); setCursor(next.cursor);
          editor.current?.focus({preventScroll:true});
          requestAnimationFrame(() => editor.current?.setSelectionRange(next.cursor,next.cursor));
        } else {
          const text = draft.slice(0,start)+item.value+draft.slice(end);
          setRefs(rebaseReferences(draft,text,refs)); setDraft(text); setCursor(start+item.value.length);
        }
      }}/>}
      <div id="task-palette" />
      {modelOpen && !locked && <ModelPicker t={t} options={modelOptions} model={staged.model} effort={staged.effort} running={running} select={part=>void switchModel(part)} close={menu.back}/>}
      <div className="composer">
        <ReferenceTags refs={refs} text={draft} disabled={locked} label={t("移除引用","Remove reference")} remove={next=>{setDraft(next.text);setRefs(next.refs);setCursor(next.cursor);requestAnimationFrame(()=>editor.current?.setSelectionRange(next.cursor,next.cursor));}} />
        <textarea inputMode="text" aria-label={t("消息", "Message")} placeholder={t("发消息给 Claude…", "Message Claude…")} value={draft} readOnly={locked} style={{height:expanded ? "min(180px, 35vh)" : "44px"}} onCompositionStart={() => {composing.current = true;}} onCompositionEnd={() => {composing.current = false;}} onKeyDown={e => { if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing && !composing.current && !matchMedia("(pointer:coarse)").matches) {e.preventDefault(); void send();} }} ref={editor} onSelect={e => setCursor(e.currentTarget.selectionStart)} onChange={e => {setCursor(e.target.selectionStart);setRefs(rebaseReferences(draft,e.target.value,refs));setDraft(e.target.value);}} maxLength={12000} />
        <div className="dedicated-toolbar">
          <div className="toolrow">
            {server.capabilities.upload && <AttachmentPicker t={t} extra={{files}} change={value => setFiles(value.files ?? [])} disabled={uploading || !!pending} />}
            {detail && <Tools view={view} server={server} menu={{...menu,open:key=>{setGoalSeed("");menu.open(key);}}} t={t} extra={{files,skills}} change={change} disabled={locked || !server.capabilities.terminalWrite} insert={(value,directory)=>{
              const next=insertReference(draft,cursor,editor.current?.selectionEnd??cursor,value,refs,directory);
              setDraft(next.text);setRefs(next.refs);setCursor(next.cursor);menu.back();
              requestAnimationFrame(()=>{editor.current?.focus();editor.current?.setSelectionRange(next.cursor,next.cursor);});
            }}/>}
            <button type="button" onPointerDown={e => { if (e.pointerType === "touch") e.preventDefault(); }} aria-label={expanded ? t("收起输入框", "Collapse input") : t("展开输入框", "Expand input")} onClick={() => setExpanded(!expanded)}>{expanded ? t("收起", "Collapse") : t("展开", "Expand")}</button>
          </div>
          <small role="status">{status}</small>
          <button type="button" className="primary" disabled={!connected || !inputReady || !detail || locked || (!draft.trim() && !files.length && !skills.length && !staged.model)} onClick={() => void send()}>{staged.model?t("应用","Apply"):t("发送", "Send")}</button>
        </div>
      </div>
    </footer>
  </div>;
}
