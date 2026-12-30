import { ComposerExpand } from "../design/sessionControls";
import { codexCliMissing, terminalLimitMessage } from "../features/terminalSources";
import { GoalBar, type Goal } from "../features/GoalBar";
import { ModelPicker } from "../features/ModelPicker";
import { restoreCursor, ReferenceTags, expandReferences, insertReference, rebaseReferences, type Reference } from "../features/references";
import { ReloadButton } from "./StartupNotice";
import { KeyboardAssist } from "../features/KeyboardAssist";
import { Prompts } from "../features/Prompts";
import { Suggestions } from "../features/Suggestions";
import { blockedTaskCommand, prepare, Rejected, type Extras } from "../features/input";
import { AttachmentPicker, Selection, Tools, resource, type ModelOptions, type Overlay } from "../features/Tools";
import { TaskHistory } from "../features/Timeline";
import { TaskWorkspace } from "../features/TaskWorkspace";
import { canStartTask, hasTerminal } from "../transport/read";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { followRemote } from "../transport/remoteTask";
import type { Server } from "../transport/read";
import {
  binding,
  headers,
  follow,
  mutate,
  taskPost,
  type Phase,
  type View,
} from "../transport/task";
import { Icon } from "../design/kit";
import type { Translate } from "../app/shell";
export type Draft = Extras & { text: string; target: string; unknown: boolean; modelStale?:boolean; refs?: Reference[] };
export function Conversation({
  id,
  t,
  server,
  back,
  drafts,
  menu,
  go,
  remote,
}: {
  remote?: { workspace: string; platform?: string; host: string; label: string; scope: (cwd?: string) => ReactNode; fromAgent?: boolean };
  id: string;
  t: Translate;
  server: Server;
  back: () => void;
  menu: Overlay;
  go: (path: string, replace?: boolean, terminalCwd?: string) => void;
  drafts: Map<string, Draft>;
}) {
  const { codexControl, fileRead, notifications } = server.capabilities;
  const draftKey = remote ? JSON.stringify([remote.workspace,id]) : id;
  const [view, show] = useState<View>(),
    [phase, set] = useState<Phase>("sync"),
    [draft, edit] = useState<Draft>(
      () => drafts.get(draftKey) ?? { text: "", target: "", unknown: false },
    );
  // 外部进程的运行证据仅供展示。详情仍可阅读及起草，不能据此接管或派发。
  const windows = remote?.platform === "unknown" ? /^[a-z]:[\\/]/i.test(view?.cwd ?? "") : (remote ? remote.platform : server.platform) === "windows";
  const externalRunning = view?.externalRunning === true;
  const taskWrite = !externalRunning && server.capabilities.taskWrite === true;
  const taskModels = !externalRunning && server.capabilities.taskModels;
  const taskTerminal = !remote && !externalRunning && server.capabilities.taskTerminal;
  const taskGoal = !externalRunning && server.capabilities.taskGoal;
  const storedGoal = windows && view?.status === "notLoaded";
  const canReadGoal = server.capabilities.taskGoal && (windows || view?.status !== "notLoaded");
  const approval = !externalRunning && server.capabilities.approval;
  const [acked, setAcked] = useState("");
  const [modelOptions, setModelOptions] = useState<ModelOptions>();
  const [modelNotice, setModelNotice] = useState("");
  const blockedCommand = blockedTaskCommand(draft.text, taskGoal);
  useEffect(() => {
    if (!view || !taskModels) { setModelOptions(undefined); return; }
    const c = new AbortController();
    setModelOptions(prev => ({...prev, models:prev?.models ?? [], loading:true}));
    resource("models", view, c.signal).then(result => {if(!c.signal.aborted) setModelOptions(result);}).catch(() => { if (!c.signal.aborted) setModelOptions(undefined); });
    return () => c.abort();
  }, [taskModels, view?.attachment, menu.panel === "model-picker"]);
  const [goalRecord, setGoal] = useState<{key: string; value: Goal} | null>(null);
  const goalKey = view && canReadGoal && phase !== "lost" && phase !== "changed"
    ? JSON.stringify([view.id, view.attachment, storedGoal, externalRunning]) : "";
  const goal = goalKey && goalRecord?.key === goalKey ? goalRecord.value : null;
  const [goalError, setGoalError] = useState("");
  const [goalBusy, setGoalBusy] = useState(false);
  const [cursor, setCursor] = useState(0);
  useEffect(() => {
    setGoal(null);
    setGoalError("");
  }, [goalKey]);
  useEffect(() => {
    if (!view || !goalKey || phase !== "live") return;
    let pending: AbortController | undefined;
    let timer: number | undefined;
    const refresh = async () => {
      clearTimeout(timer);
      pending?.abort();
      const c = new AbortController();
      pending = c;
      try {
        const signal = AbortSignal.any([c.signal, AbortSignal.timeout(15000)]);
        const { goal } = await resource("goal", view, signal);
        if (c.signal.aborted) return;
        const valid = typeof goal?.objective === "string" && goal.objective.trim() &&
          typeof goal.status === "string" && (!goal.threadId || goal.threadId === view.id);
        setGoal(valid ? {key: goalKey, value: goal} : null);
      } catch {
        if (!c.signal.aborted) setGoal(null);
      } finally {
        if (!c.signal.aborted) timer = window.setTimeout(refresh, 5000);
      }
    };
    void refresh();
    window.addEventListener("jmux:goal-changed", refresh);
    return () => {
      pending?.abort();
      clearTimeout(timer);
      window.removeEventListener("jmux:goal-changed", refresh);
    };
  }, [goalKey, phase]);
  async function changeGoal(command:string, objective?:string) {
    if (!taskGoal || !taskWrite || !view || goalBusy || phase !== "live") return;
    setGoalBusy(true); setGoalError("");
    try {
      const response = await taskPost(server, view, "/commands", {
        command, objective, expectedTurnId:view.activeTurnId, lastStoredTurnId:view.lastStoredTurnId,
      });
      if (!response.ok) throw Error();
      const { result } = await response.json();
      const saved = result?.goal;
      if (command === "goal_delete"
        ? !(result?.cleared === true || saved === null)
        : !saved || (saved.threadId && saved.threadId !== view.id)
          || (command === "goal" && saved.objective !== objective?.trim())
          || (command === "goal_pause" && saved.status !== "paused")
          || (command === "goal_resume" && saved.status !== "active")) throw Error();
      window.dispatchEvent(new Event("jmux:goal-changed"));
      return true;
    } catch { setGoalError(t("目标操作未确认，请重试。", "Goal operation was not confirmed.")); return false; }
    finally { setGoalBusy(false); }
  }
  const defaultModel = modelOptions?.models.find(m => m.default);
  const currentModel = modelOptions?.currentModel || defaultModel?.model;
  const shownModel = draft.model || currentModel;
  const shownEffort = draft.effort || modelOptions?.currentEffort || modelOptions?.models.find(m => m.model === shownModel)?.defaultEffort;
  const [result, report] = useState<"pending" | "accepted" | "stopping" | "">(
    "",
  );
  const composing = useRef(false),
    lock = useRef(true),
    flight = useRef<AbortController | null>(null);

  useEffect(() => {
    if (remote ? !server.capabilities.remoteCodex || !server.capabilities.taskWrite : !codexControl) {
      show(undefined);
      set("changed");
      return;
    }
    const publish = (next: Phase, v?: View | null) => {
      lock.current = next !== "live";
      set(next);
      if (v !== undefined) show(v ?? undefined);
    };
    const stop = remote
      ? followRemote(server, remote.workspace, id, path => go(path, true), publish)
      : follow(server, id, publish);
    return () => {
      stop();
      flight.current?.abort();
    };
  }, [server, id, remote?.workspace]);
  const previousTurn = useRef<{attachment:string; turn:string} | null>(null);
  useEffect(() => {
    if (remote || phase !== "live" || !view) return;
    const previous = previousTurn.current;
    if (previous && previous.attachment === view.attachment && !view.activeTurnId && view.lastStoredTurnId === previous.turn) {
      let enabled = false;
      try { enabled = localStorage.getItem("jmux.ui.local-notifications") === "1"; } catch {}
      if (!view.interruption && notifications && enabled && typeof Notification !== "undefined" && Notification.permission === "granted" && "serviceWorker" in navigator) {
        void fetch("/api/settings/notification-preferences", {cache:"no-store"}).then(r => r.ok ? r.json() : null).then(async data => {
          if (data?.preferences?.events?.stop) await (await navigator.serviceWorker.ready).showNotification("JMux", {body:t("当前会话的这一轮已结束", "The current conversation turn has ended"), tag:`jmux-turn-${id}`,data:{path:`/#/codex-task/${encodeURIComponent(id)}`}});
        }).catch(() => {});
      }
      previousTurn.current = null;
    }
    if (view.activeTurnId) previousTurn.current = {attachment:view.attachment, turn:view.activeTurnId};
  }, [phase, view?.attachment, view?.activeTurnId, view?.lastStoredTurnId]);
  const editor = useRef<HTMLTextAreaElement>(null);
  const [expanded, expand] = useState(false);
  const [warning, warn] = useState(false);
  const current = useRef(view);
  current.current = view;
  useEffect(() => {
    const el = editor.current;
    if (el) {
      el.style.height = "auto";
      el.style.height =
        Math.max(
          expanded ? Math.min(180, (window.visualViewport?.height || window.innerHeight) * 0.35) : 44,
          Math.min(
            el.scrollHeight,
            (window.visualViewport?.height || window.innerHeight) * (expanded ? 0.44 : 0.18),
          ),
        ) + "px";
    }
  }, [draft.text, expanded]);
  const live = phase === "live" && !!view;
  const running = !!view?.activeTurnId;
  const hasInput = !!(
    draft.text.trim() ||
    draft.files?.length ||
    draft.skills?.length
  );
  const currentBinding = view ? binding(view) : "";
  const stale =
    !!(hasInput || draft.model) &&
    !!view &&
    draft.target !== currentBinding &&
    acked !== currentBinding;
  const allowed =
    live &&
    taskWrite &&
    view.actions?.includes("send") &&
    !view.prompts?.length &&
    !view.activeFlags?.length &&
    view.interruption !== "requested" &&
    !draft.unknown &&
    result !== "pending" &&
    !(result === "stopping" && running) &&
    ((["idle", "completed", "notLoaded"].includes(view.status) && !running) ||
      (["active", "inProgress"].includes(view.status) &&
        running &&
        view.activeTurnId === view.lastStoredTurnId));
  function save(value: Draft) {
    drafts.set(draftKey, value);
    edit(value);
  }
  const frozen = result === "pending" || draft.unknown;
  function change(part: Partial<Draft>) {
    if (frozen) return;
    setAcked("");
    warn(false);
    report("");
    save({
      ...draft,
      ...part,
      modelStale: part.model !== undefined || part.effort !== undefined ? false : draft.modelStale,
      refs: part.refs ?? (part.text === undefined ? draft.refs : rebaseReferences(draft.text, part.text, draft.refs)),
      target:
        draft.text || draft.files?.length || draft.skills?.length || draft.model
          ? draft.target
          : view && live
            ? binding(view)
            : "",
    });
  }
  async function act(stop: boolean) {
    if (
      !view ||
      !allowed ||
      flight.current ||
      lock.current ||
      composing.current ||
      document.hidden
    )
      return;
    if (stop) {
      if (
        !running ||
        !confirm(
          t("中断指定轮次？", "Interrupt turn?") +
            " " +
            (remote ? remote.host + " · " + remote.label + " / " + id : id) +
            " / " +
            view.activeTurnId,
        )
      )
        return;
    } else if (!hasInput || stale || draft.modelStale || blockedCommand || (running && !!draft.model)) return;
    const c = new AbortController();
    flight.current = c;
    report("pending");
    drafts.set(draftKey, { ...draft, unknown: true });
    try {
      const extra = stop ? {} : await prepare(draft);
      if (
        lock.current ||
        !current.current ||
        binding(current.current) !== binding(view) ||
        document.hidden ||
        c.signal.aborted
      )
        throw new Rejected();
      await mutate(server, view, stop, expandReferences(draft.text, draft.refs), c.signal, extra);
      if (c.signal.aborted) return;
      if (!stop && draft.model) {
        setModelNotice(t("模型切换请求已受理", "Model change accepted") + `: ${currentModel || t("未知", "unknown")} → ${draft.model}`);
        setModelOptions(previous => previous ? {...previous, currentModel: draft.model, currentEffort: draft.effort || previous.models.find(m => m.model === draft.model)?.defaultEffort} : previous);
      }
      save(stop ? draft : { text: "", target: "", unknown: false });
      report(stop ? "stopping" : "accepted");
    } catch (err) {
      if (!c.signal.aborted) {
        if (err instanceof Rejected) {
          const modelStale = err.message === "MODEL_UNAVAILABLE";
          save({...draft, modelStale});
          report("");
          warn(!modelStale);
          return;
        }
        save({ ...draft, unknown: true });
        report("");
      }
    } finally {
      flight.current = null;
    }
  }
  const [opening, setOpening] = useState(false);
  const [terminalError, setTerminalError] = useState("");
  const workspaceReference = useRef(false);
  useEffect(() => {
    if (menu.panel || !workspaceReference.current) return;
    workspaceReference.current = false;
    editor.current?.focus();
  }, [menu.panel]);
  const terminalRequest = useRef<AbortController | null>(null);
  useEffect(() => () => terminalRequest.current?.abort(), [id]);
  async function openTerminal() {
    if (!taskTerminal || !view || terminalRequest.current) return;
    if (!server.capabilities.terminalWrite) {
      setTerminalError(t("未启用终端控制", "Terminal control disabled")); return;
    }
    const c = new AbortController(); terminalRequest.current = c;
    setOpening(true); setTerminalError("");
    try {
      const response = await fetch(`/api/jmux/codex-tasks/${encodeURIComponent(id)}/terminal`, {
        method:"POST",headers:headers(server),signal:AbortSignal.any([c.signal,AbortSignal.timeout(20000)]),
        body:JSON.stringify({attachment:view.attachment,expectedRoot:view.cwd,operationId:crypto.randomUUID()})
      });
      const target = await response.json();
      if (target.code === "CODEX_CLI_NOT_FOUND") { setTerminalError(codexCliMissing(t)); return; }
      if (target.code === "PTY_LIMIT_REACHED") { setTerminalError(terminalLimitMessage(t,target)); return; }
      if (!response.ok) throw Error();
      if (!target.id || target.threadId !== id) throw Error();
      if (!c.signal.aborted) go(`dedicated/${encodeURIComponent(target.id)}/terminal`);
    } catch { if (!c.signal.aborted) setTerminalError(t("无法连接当前会话的终端，请刷新后重试。", "Could not attach to this thread. Refresh and retry.")); }
    finally { terminalRequest.current = null; if (!c.signal.aborted) setOpening(false); }
  }
  const connection = {
    sync: t("同步中", "Syncing"),
    live: externalRunning ? t("外部运行中", "Running externally") : view?.status === "notLoaded" ? t("已保存", "Saved") : t("已同步", "Live"),
    lost: t("断线重取", "Reconnecting"),
    changed: t("请刷新页面", "Refresh required"),
  }[phase];
  function insertWorkspaceReference(value: string, directory: boolean, close: () => void) {
    const el = editor.current;
    if (!el) return;
    const next = insertReference(draft.text, el.selectionStart, el.selectionEnd, value, draft.refs, directory);
    change(next);
    setCursor(next.cursor);
    workspaceReference.current = true;
    close();
  }
  const canChooseProject = !!server.capabilities.remoteCodex ||
    (!!server.capabilities.terminalWrite && (canStartTask(server) || hasTerminal(server, "codex")));
  return (
    <section className={"detail conversation" + (remote ? " remote-detail" : "")} data-phase={phase}>
      <header className="top compact">
        <button aria-label={remote?.fromAgent ? t("返回父会话", "Back to parent session")
          : remote ? t("返回会话列表", "Back to sessions") : t("返回", "Back")} onClick={back}>
          <Icon name="back" size={18} />
        </button>
        <span className="logo">
          <Icon name="code" size={16} />
        </span>
        {remote ? <div className="min-w-0 flex-1">
          <h1 className="truncate">{view?.title || remote.label}</h1>
          {!view?.cwd && <div className="scope-label">{remote.scope()}</div>}
        </div> : <h1 className="truncate flex-1">{view?.title || id}</h1>}
        {taskTerminal && <button type="button" aria-label={t("打开终端", "Open terminal")} disabled={opening || phase !== "live" || !view} onClick={() => void openTerminal()}><Icon name="terminal" size={18} /></button>}
      </header>
      {view?.cwd && <TaskWorkspace key={JSON.stringify([view.attachment, view.cwd])}
        t={t} view={{...view, cwd:view.cwd}} menu={menu} live={live}
        project={remote?.scope(view.cwd)} host={remote ? undefined : t("本机", "Local")}
        git={!!server.capabilities.gitChanges} fileRead={!!fileRead}
        terminal={!!taskTerminal} terminalDisabled={opening || !live || !server.capabilities.terminalWrite}
        terminalError={terminalError} terminalOpening={opening}
        openTerminal={() => void openTerminal()}
        newProject={canChooseProject ? () => go("new") : undefined}
        insert={taskWrite && !frozen ? insertWorkspaceReference : undefined}
        draftFiles={draft.files} />}
      {opening && <small role="status">{t("正在连接当前会话的终端…", "Connecting to this thread…")}</small>}
      {terminalError && <small role="alert">{terminalError}</small>}
      {phase === "changed" && <div className="task-reload">
        <strong role="status">{t("会话连接已失效", "Session connection expired")}</strong>
        <ReloadButton t={t} warnDraft={hasInput || !!draft.model || draft.unknown} />
      </div>}
      {view ? (
        <TaskHistory
          key={view.attachment}
          remote={view.remote}
          messages={view.messages}
          attachment={view.attachment}
          id={id}
          cwd={view.cwd}
          fileRead={!!fileRead}
          next={view.nextCursor}
          openAgent={live && (!remote || view.remote) ? child => go(
            remote ? "codex-remote/" + encodeURIComponent(remote.workspace) + "/" + child
              : "codex-task/" + encodeURIComponent(child),
          ) : undefined}
          t={t}
        />
      ) : (
        <main />
      )}
      <KeyboardAssist t={t} />
      <footer>
        {externalRunning && !remote && (
          <small role="status">{t(
            "这轮任务由独立桌面运行。等本轮结束后可在手机继续。下次请从 JMux 的「会话 → 打开共享桌面」启动 Codex。",
            "This turn is running outside JMux. Continue here when it finishes. Next time, launch Codex from Sessions → Open shared desktop in JMux.",
          )}</small>
        )}
        {view && (approval || taskGoal) && (
          <Prompts
            t={t}
            view={view}
            live={live}
            menu={menu}
            server={server}
            canSend={!!allowed && !flight.current}
            canAnswer={() => !lock.current && !flight.current && current.current === view}
          />
        )}
        {view?.activeFlags?.some(f => f === "waitingOnUserInput" || f === "waitingOnApproval") && !view.prompts?.length && <p role="status">{t("原客户端有待处理的提问或审批，请在原客户端处理。", "A question or approval is pending on the original client. Please respond there.")}</p>}
        {draft.unknown ? (
          <div role="alert">
            {t(
              "结果未知。请先核对原线程，不会自动重发。",
              "Unknown result. Check the thread. No automatic retry.",
            )}
            <button
              id="discard-draft"
              disabled={!view}
              onClick={() => { setAcked(currentBinding); save({ text: "", target: "", unknown: false }); }}
            >
              {t("已核对，丢弃旧稿", "Checked · discard draft")}
            </button>
          </div>
        ) : taskWrite && acked && acked === currentBinding ? (
          <div className="review" role="status">
            {t("已核对旧稿，可发送", "Draft reviewed. Ready to send.")}
          </div>
        ) : taskWrite && stale && view ? (
          <div className="review">
            {t("轮次或视图变化，请核对旧稿", "Context changed. Review draft.")}
            <button
              id="keep-draft"
              disabled={!view}
              onClick={() => { setAcked(currentBinding); save({ ...draft, target: currentBinding }); }}
            >
              {t("确认沿用", "Keep draft")}
            </button>
          </div>
        ) : null}
        {running && (
          <div className="running">
            {t("正在运行…", "Running…")}
            <button
              id="interrupt"
              disabled={!allowed}
              onClick={() => act(true)}
            >
              {t("停止", "Stop")}
            </button>
          </div>
        )}
        {blockedCommand && <small role="alert">{t("当前服务未启用这条命令。","This command is disabled on the server.")}</small>}
        {draft.modelStale && <small role="alert">
          {t("模型或强度已失效，草稿已保留。请重新选择。","Model or effort unavailable. Draft kept. Choose again.")}
          <button type="button" onClick={()=>change({model:"",effort:""})}>{t("沿用当前模型","Use current model")}</button>
        </small>}
        {warning && (
          <small role="alert">
            {t(
              "未发送。请检查文件、技能与大小限制，草稿已保留。",
              "Not sent. Check files, skills and size. Draft kept.",
            )}
          </small>
        )}
        {modelNotice && <p className="model-notice" role="status">{modelNotice}</p>}
        {view && taskModels && <button className="model-summary" type="button" disabled={frozen || !live || !taskWrite} aria-expanded={menu.panel === "model-picker"} onClick={() => menu.panel === "model-picker" ? menu.back() : menu.open("model-picker")}>
          <span>{t("模型", "Model")} · {shownModel || t("未知", "Unknown")}{!modelOptions?.currentModel && !draft.model && currentModel ? t("（默认）", " (default)") : ""}</span>
          <span>{t("思考强度", "Reasoning")} · {shownEffort || t("未知", "Unknown")}</span>
          {draft.model && <small>{running ? t("本轮不切换 · 下一轮生效", "Applies on the next turn") : t("发送后生效", "Applies on send")}</small>}
        </button>}
        {view && goal && <GoalBar key={goalKey} readOnly={externalRunning} goal={goal} view={{...view, fileRead}} t={t} goalBusy={goalBusy || !taskWrite || !live} changeGoal={changeGoal}/>}
        {goalError && <small role="alert">{goalError}</small>}
        <Selection t={t} extra={draft} change={change} disabled={frozen} />
        {view && taskWrite && !frozen && <Suggestions references={draft.refs} commands={!!taskGoal} view={{...view, fileRead}} t={t} value={draft.text} cursor={cursor} pick={(start,end,item) => {
          if (item.command) { change({text:draft.text.slice(0,start) + draft.text.slice(end)}); menu.open("commands:" + item.command); return; }
          const skills = draft.skills ?? [];
          if (item.skill && !skills.some(s => s.id === item.skill!.id) && skills.length >= 8) { warn(true); return; }
          if (item.value.startsWith("@")) {
            const next = insertReference(draft.text, start, end, item.value, draft.refs, !!item.directory);
            change(next); setCursor(next.cursor);
            editor.current?.focus({preventScroll:true});
            restoreCursor(editor.current,next);
            return;
          }
          const text = draft.text.slice(0,start) + item.value + draft.text.slice(end);
          change({text, ...(item.skill && !skills.some(s => s.id === item.skill!.id) ? {skills:[...skills,{id:item.skill.id,name:item.skill.name}]} : {})});
          const pos = start + item.value.length; setCursor(pos); restoreCursor(editor.current,{text,cursor:pos},true);
        }} />}
        <div id="task-palette" />
        {taskModels && menu.panel === "model-picker" && !frozen && live && taskWrite &&
          <ModelPicker t={t} options={modelOptions} model={draft.model} effort={draft.effort} running={running}
            select={change} close={menu.back} />}
        <div className="composer">
          <ReferenceTags refs={draft.refs} text={draft.text} disabled={frozen} label={t("移除引用","Remove reference")} remove={next=>{change(next);setCursor(next.cursor);restoreCursor(editor.current,next);}} />
          <div className="composer-input">
            <textarea
              id="msg"
              rows={1}
              maxLength={12000}
              inputMode="text"
              placeholder={taskWrite ? t("发消息给 Codex…", "Message Codex…") : t("只读 · 可在此起草", "Read only · Draft here")}
              value={draft.text}
              readOnly={result === "pending" || draft.unknown}
              onCompositionStart={() => (composing.current = true)}
              onCompositionEnd={() => (composing.current = false)}
              ref={editor}
              aria-label={t("消息", "Message")}
              onSelect={(e) => setCursor(e.currentTarget.selectionStart)}
              onChange={(e) => { setCursor(e.target.selectionStart); change({ text: e.target.value }); }}
              onKeyDown={(e) => {
                if (
                  e.key === "Enter" &&
                  !e.shiftKey &&
                  !e.nativeEvent.isComposing &&
                  !composing.current &&
                  !matchMedia("(pointer:coarse)").matches
                ) {
                  e.preventDefault();
                  void act(false);
                }
              }}
            />
            <ComposerExpand t={t} expanded={expanded} toggle={() => expand(!expanded)} />
          </div>
          <div className="composer-actions">
            <div className="toolrow">
              {view && taskWrite && server.capabilities.upload && (
                <AttachmentPicker t={t} extra={draft} change={change} disabled={frozen} />
              )}
              {view && taskWrite && (
                <Tools
                  key={view.attachment}
                  t={t}
                  view={{...view, fileRead}}
                  extra={draft}
                  menu={menu}
                  change={change}
                  disabled={frozen || !live}
                  server={server}
                  fileShortcut={!server.capabilities.gitChanges}
                  insert={(value,directory) => {
                    const el = editor.current!;
                    const next = insertReference(draft.text, el.selectionStart, el.selectionEnd, value, draft.refs, directory);
                    change(next); setCursor(next.cursor);
                    menu.back();
                    requestAnimationFrame(() => el.focus());
                  }}
                />
              )}
            </div>
            <small role="status">
              {connection} ·{" "}
              {view?.interruption === "interrupted"
                ? t("已停止", "Stopped")
                : result === "pending"
                  ? t("提交中", "Submitting")
                  : result === "accepted"
                    ? t("已受理", "Accepted")
                    : result === "stopping"
                      ? t("请求停止", "Stop requested")
                      : taskWrite
                        ? t("文本", "Text")
                        : t("只读", "Read only")}
            </small>
            <button
              id="send"
              className="primary"
              disabled={
                !allowed || stale || draft.modelStale || blockedCommand || !hasInput || (running && !!draft.model)
              }
              onClick={() => act(false)}
            >
              {t("发送", "Send")}
            </button>
          </div>
        </div>
      </footer>
    </section>
  );
}
