import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import type { Translate } from "../app/shell";
import { read, type Server } from "../transport/read";
import { headers } from "../transport/task";
import { compatible } from "../transport/version";
import { Icon, Panel } from "../design/kit";
import { KeyboardAssist } from "../features/KeyboardAssist";
import { TaskHistory } from "../features/Timeline";
import { ReloadButton } from "./StartupNotice";

type Timeline = {
  messages: { id?: string; turnId?: string; role: "user" | "assistant"; text: string }[];
  hasMore: boolean;
  nextCursor?: string | null;
};
export function messages(data: Timeline) {
  if (
    !Array.isArray(data.messages) ||
    !data.messages.every(
      (m) =>
        ["user", "assistant"].includes(m.role) && typeof m.text === "string",
    ) ||
    (data.nextCursor != null && typeof data.nextCursor !== "string") ||
    typeof data.hasMore !== "boolean"
  )
    throw Error();
  return data;
}

function textRows(data: Timeline, cursor = "") {
  // 只投影远端文本。旧服务可能缺少消息标识，回退键只在当前页内使用。
  return data.messages.map((message, index) => ({
    type: message.role === "user" ? "userMessage" : "agentMessage",
    id: nonempty(message.id) ? message.id : JSON.stringify(["remote",cursor,index]),
    turnId: nonempty(message.turnId) ? message.turnId : "remote",
    text: message.text,
  }));
}

export function RemoteMessages({ data, id, t, detail }: {
  data: Timeline; id: string; t: Translate; detail?: string;
}) {
  async function readPage(cursor: string, signal: AbortSignal) {
    if (!detail) throw Error();
    const path = detail + (detail.includes("?") ? "&" : "?") + new URLSearchParams({cursor});
    const page = messages(await read<Timeline>(path,signal));
    return {messages:textRows(page,cursor), nextCursor:page.nextCursor};
  }
  const rows = textRows(data);
  const next = detail ? data.nextCursor : undefined;
  return (
    <>
      {data.hasMore && !next && <small className="remote-range">
        {t("仅展示最近的消息。", "Showing recent messages only.")}
      </small>}
      {rows.length || next ? (
        <TaskHistory messages={rows} attachment="" fileRead={false} id={id} t={t}
          next={next} readPage={detail ? readPage : undefined} />
      ) : <main className="remote-empty"><p>{t("暂无消息", "No messages yet")}</p></main>}
    </>
  );
}

type Question = {
  id: string;
  question: string;
  multiSelect?: boolean;
  isOther?: boolean;
  isSecret?: boolean;
  options?: { label: string; description?: string }[];
};
type Prompt = {
  token: string;
  kind: string;
  description?: string;
  choices?: string[];
  questions?: Question[];
};
type Snapshot = Timeline & {
  attachment: string;
  revision: number;
  activeTurnId: string | null;
  lastStoredTurnId: string | null;
  status: string;
  prompts: Prompt[];
  canSend: boolean;
  canInterrupt: boolean;
};
type Write =
  | { action: "send"; text: string }
  | { action: "interrupt" }
  | { action: "answer"; token: string; answer: unknown };
type Issue = "version" | "denied" | "unknown" | "refresh" | "attach";
const nonempty = (s: unknown): s is string =>
  typeof s === "string" && s.length > 0;
const optionalText = (s: unknown) => s == null || typeof s === "string";
function snapshot(data: Snapshot, previous?: Snapshot) {
  messages(data);
  if (
    !nonempty(data.attachment) ||
    !Number.isSafeInteger(data.revision) ||
    data.revision < 0 ||
    (previous &&
      (data.attachment !== previous.attachment ||
        data.revision < previous.revision)) ||
    !(data.activeTurnId === null || nonempty(data.activeTurnId)) ||
    !(data.lastStoredTurnId === null || nonempty(data.lastStoredTurnId)) ||
    !nonempty(data.status) ||
    typeof data.canSend !== "boolean" ||
    typeof data.canInterrupt !== "boolean" ||
    !Array.isArray(data.prompts) ||
    !data.prompts.every(
      (p) =>
        nonempty(p.token) && nonempty(p.kind) && optionalText(p.description),
    ) ||
    new Set(data.prompts.map((p) => p.token)).size !== data.prompts.length
  )
    throw Error();
  return data;
}

function RemotePrompt({
  p,
  t,
  enabled,
  pending,
  answer,
}: {
  p: Prompt;
  t: Translate;
  enabled: boolean;
  pending: boolean;
  answer: (value: unknown) => void;
}) {
  const [chosen, setChosen] = useState(new Map<string, string[]>());
  const [other, setOther] = useState(new Map<string, string>());
  const choices = new Map([
    ["accept", t("同意", "Accept")],
    ["decline", t("拒绝", "Decline")],
    ["cancel", t("取消请求", "Cancel request")],
  ]);
  const decisions =
    ["approval", "permissions"].includes(p.kind) &&
    p.description &&
    Array.isArray(p.choices)
      ? [...new Set(p.choices.filter((x) => choices.has(x)))]
      : [];
  const qs =
    p.kind === "questions" && Array.isArray(p.questions) ? p.questions : [];
  const supported =
    qs.length > 0 &&
    qs.length <= 16 &&
    qs.every(
      (q) =>
        q &&
        nonempty(q.id) &&
        nonempty(q.question) &&
        !q.isSecret &&
        (q.options == null ||
          (Array.isArray(q.options) &&
            q.options.every(
              (o) => o && nonempty(o.label) && optionalText(o.description),
            ) &&
            new Set(q.options.map((o) => o.label)).size === q.options.length)),
    ) &&
    new Set(qs.map((q) => q.id)).size === qs.length;
  const values = (q: Question) => {
    const selected = chosen.get(q.id) ?? [];
    const custom = other.get(q.id)?.trim();
    return custom ? [...selected, custom] : selected;
  };
  const complete = supported && qs.every((q) => values(q).length > 0);
  return (
    <section className="approval">
      {p.description && <pre>{p.description}</pre>}
      {!enabled || (!decisions.length && !supported) ? (
        <p>{t("请在原端处理。", "Resolve on the original client.")}</p>
      ) : decisions.length ? (
        <div className="decisions">
          {decisions.map((choice) => (
            <button
              type="button"
              key={choice}
              data-choice={choice}
              disabled={pending}
              onClick={() => answer(choice)}
            >
              {choices.get(choice)}
            </button>
          ))}
        </div>
      ) : (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            if (complete)
              answer(
                Object.fromEntries(
                  qs.map((q) => [
                    q.id,
                    q.multiSelect === true && q.options
                      ? values(q)
                      : values(q)[0],
                  ]),
                ),
              );
          }}
        >
          {qs.map((q, i) => {
            const multi = q.multiSelect === true;
            const selected = chosen.get(q.id) ?? [];
            return (
              <fieldset key={q.id}>
                <legend>{q.question}</legend>
                {q.options?.map((o) => (
                  <label key={o.label}>
                    <input
                      type={multi ? "checkbox" : "radio"}
                      name={"q" + i}
                      checked={selected.includes(o.label)}
                      onChange={(e) => {
                        const next = !multi
                          ? [o.label]
                          : e.target.checked
                            ? [...selected, o.label]
                            : selected.filter((v) => v !== o.label);
                        setChosen(new Map(chosen).set(q.id, next));
                        if (!multi) setOther(new Map(other).set(q.id, ""));
                      }}
                    />
                    <span>
                      {o.label} <small>{o.description}</small>
                    </span>
                  </label>
                ))}
                {(!q.options || q.isOther === true) && (
                  <label className="prompt-text">
                    <span>
                      {q.options
                        ? t("其他回答", "Other answer")
                        : t("输入回答", "Type an answer")}
                    </span>
                    <input
                      type="text"
                      aria-label={q.question}
                      maxLength={16000}
                      value={other.get(q.id) ?? ""}
                      onChange={(e) => {
                        setOther(new Map(other).set(q.id, e.target.value));
                        if (!multi && e.target.value.trim())
                          setChosen(new Map(chosen).set(q.id, []));
                      }}
                    />
                  </label>
                )}
              </fieldset>
            );
          })}
          <button
            type="submit"
            className="primary"
            disabled={pending || !complete}
          >
            {t("提交回答", "Submit answers")}
          </button>
        </form>
      )}
    </section>
  );
}

export function RemoteControl({
  url,
  id,
  heading,
  server,
  t,
  exit,
}: {
  url: string;
  id: string;
  heading: ReactNode;
  server: Server;
  t: Translate;
  exit: () => void;
}) {
  const [view, show] = useState<Snapshot>();
  const [draft, edit] = useState("");
  const [issue, warn] = useState<Issue>();
  const [operation, busy] = useState<"write" | "refresh" | "">("");
  const pending = operation !== "";
  // 轮询期间可继续输入，避免移动键盘每隔数秒失焦。
  const frozen = operation === "write" || !!issue;
  const [expanded, expand] = useState(false);
  const editor = useRef<HTMLTextAreaElement>(null);
  const composing = useRef(false);
  const [dismissed, dismiss] = useState("");
  const answered = useRef(new Set<string>());
  const [target, bind] = useState("");
  const turn = JSON.stringify([view?.activeTurnId, view?.lastStoredTurnId]);
  const stale = !!draft.trim() && target !== turn;
  const promptKey = JSON.stringify([turn, view?.prompts.map(p => p.token)]);
  useLayoutEffect(() => {
    const el = editor.current;
    if (!el) return;
    const height = window.visualViewport?.height || window.innerHeight;
    el.style.height = "auto";
    el.style.height = Math.max(
      expanded ? Math.min(180, height * 0.35) : 44,
      Math.min(el.scrollHeight, height * (expanded ? 0.44 : 0.18)),
    ) + "px";
  }, [draft, expanded]);
  const locked = useRef(false);
  const alive = useRef(false);
  const attachment = useRef("");
  const allowed =
    server.capabilities.taskWrite === true &&
    server.capabilities.remoteCodex === true;

  async function post(
    body: { action: string; [key: string]: unknown },
    release = false,
  ) {
    if (!compatible(server)) throw "version";
    const result = await fetch(url, {
      method: "POST",
      headers: headers(server),
      cache: "no-store",
      redirect: "error",
      body: JSON.stringify({ ...body, operationId: crypto.randomUUID() }),
      keepalive: release,
      signal: AbortSignal.timeout(25000),
    });
    if (result.status === 401) {
      if (alive.current) window.dispatchEvent(new Event("jmux:revoked"));
      throw "denied";
    }
    if (result.status === 403 || result.status === 404) throw "denied";
    const data = await result.json();
    if (result.status === 409 && data.code === "CLIENT_STALE") throw "version";
    if (result.status === 409 && data.code === "CODEX_STALE" && body.action === "refresh") throw "expired";
    if (!result.ok) throw Error();
    return data;
  }
  function release(id: string) {
    void post({ action: "release", attachment: id }, true).catch(() => {});
  }
  function fail(error: unknown, fallback: Issue) {
    if (!alive.current) return;
    if (error === "denied" || error === "version") {
      show(undefined);
      warn(error);
    } else warn(fallback);
  }

  const [attempt, reconnect] = useState(0);
  useEffect(() => {
    // 仅重新取得原会话视图，写入结果未知时仍需手动核对。
    alive.current = true;
    if (allowed && !document.hidden)
      void post({ action: "attach" })
        .then((data) => {
          if (!alive.current) {
            if (nonempty(data?.attachment)) release(data.attachment);
            return;
          }
          if (nonempty(data?.attachment)) attachment.current = data.attachment;
          show(snapshot(data));
          warn(undefined);
        })
        .catch((err) => fail(err, "attach"));
    else warn("attach");
    return () => {
      alive.current = false;
      if (attachment.current) release(attachment.current);
      attachment.current = "";
    };
  }, [attempt]);
  useEffect(() => {
    if (issue !== "attach" || !allowed) return;
    const timer = window.setInterval(() => {
      if (!document.hidden) {
        warn(undefined);
        reconnect(n => n+1);
      }
    }, 4000);
    return () => clearInterval(timer);
  }, [issue, allowed]);

  async function update(write?: Write) {
    if (
      !view ||
      !allowed ||
      !alive.current ||
      document.hidden ||
      locked.current ||
      (write && issue)
    )
      return;
    if (
      write?.action === "send" &&
      (!view.canSend || view.prompts.length || !write.text.trim() || stale || composing.current)
    )
      return;
    if (
      write?.action === "answer" &&
      (server.capabilities.approval !== true ||
        answered.current.has(write.token) ||
        !view.prompts.some((p) => p.token === write.token))
    )
      return;
    if (
      write?.action === "interrupt" &&
      (!view.canInterrupt ||
        !view.activeTurnId ||
        !confirm(t("停止当前远程轮次？", "Stop the current remote turn?")))
    )
      return;
    locked.current = true;
    busy(write ? "write" : "refresh");
    let unknown = !!write;
    try {
      if (write) {
        const response = await post({
          ...write,
          attachment: view.attachment,
          revision: view.revision,
          expectedTurnId: view.activeTurnId,
          lastStoredTurnId: view.lastStoredTurnId,
        });
        if (!alive.current) return;
        if (response.ok !== true) throw Error();
        unknown = false;
        if (write.action === "send") edit("");
        if (write.action === "answer") answered.current.add(write.token);
      }
      if (!document.hidden) {
        const next = await post({
          action: "refresh",
          attachment: view.attachment,
        });
        if (!alive.current) return;
        show(snapshot(next, view));
        warn(undefined);
      } else warn("refresh");
    } catch (error) {
      if (error === "expired" && !unknown && issue !== "unknown" && alive.current) {
        show(undefined);
        warn("attach");
      } else fail(error, unknown || issue === "unknown" ? "unknown" : "refresh");
    } finally {
      locked.current = false;
      if (alive.current) busy("");
    }
  }
  useEffect(() => {
    if (!view || (issue && issue !== "refresh") || pending) return;
    const refresh = () => {
      if (!document.hidden) void update();
    };
    const timer = window.setInterval(refresh, 4000);
    document.addEventListener("visibilitychange", refresh);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, [view, issue, pending]);

  const live = !!view && !issue;
  const actionable = !!view?.prompts.length && server.capabilities.approval === true;
  const panelOpen = actionable && dismissed !== promptKey;
  const running = !!view?.activeTurnId;
  const awaitingApproval = view?.prompts.some(
    (p) => p.kind === "approval" || p.kind === "permissions",
  );
  const notices: Record<Issue, string> = {
    version: t(
      "页面版本已变化，请重新加载。",
      "App version changed. Reload the page.",
    ),
    denied: t(
      "控制权限或会话已失效，请退出控制。",
      "Control unavailable. Leave control mode.",
    ),
    attach: t(
      "接入未确认，正在自动重连。",
      "Attach not confirmed. Reconnecting automatically.",
    ),
    unknown: t(
      "操作结果未知，不会自动重发。请手动刷新并核对原会话。",
      "Outcome unknown. Refresh and verify the original session. Nothing will be resent.",
    ),
    refresh: t("状态未同步，正在自动重试。", "Out of sync. Retrying automatically."),
  };
  // 失联时在弹层内核对状态，保留用户尚未提交的回答。
  const status = issue && (
    <div role="alert">
      {notices[issue]}
      <button type="button" disabled={pending} onClick={() => void update()}>
        {t("核对状态", "Check status")}
      </button>
    </div>
  );
  return (
    <section className="detail conversation remote-detail remote-control"
      data-phase={live ? "live" : issue ? "lost" : "sync"}>
      <header className="top compact">
        {heading}
        {view && <button type="button" aria-label={t("刷新", "Refresh")}
          onClick={() => void update()} disabled={pending}><Icon name="refresh" size={18}/></button>}
      </header>
      {view ? <RemoteMessages data={view} id={id} t={t} /> : (
        <main className="remote-empty">
          {issue ? <>
            <p role="alert">{notices[issue]}</p>
            {issue === "version" && <ReloadButton t={t} warnDraft={!!draft}/>}
            <button type="button" onClick={exit}>{t("退出控制","Leave control")}</button>
          </> : <p role="status">{t("正在同步远程会话…", "Syncing remote session…")}</p>}
        </main>
      )}
      {view && <>
        <KeyboardAssist t={t}/>
        <footer>
          {!panelOpen && status}
          {!!view.prompts.length && (actionable
            ? <button type="button" className="pending" disabled={!live} onClick={()=>dismiss("")}>
                {t("查看待处理","Review requests")} · {view.prompts.length}
              </button>
            : <p className="pending" role="status">{t("请在原端处理。","Resolve on the original client.")}</p>)}
          {panelOpen && (
            <Panel label={t("审批与提问","Requests")} className="prompt-panel remote-prompts" sheet
              close={()=>dismiss(promptKey)}>
              <button type="button" onClick={()=>dismiss(promptKey)}>{t("关闭","Close")}</button>
              {status}
              <p role="status">{awaitingApproval?t("等待审批","Approval pending"):t("等待输入","Waiting for input")}</p>
              {view.prompts.map(p=><fieldset key={p.token} disabled={frozen || answered.current.has(p.token)}>
                <RemotePrompt t={t} p={p} enabled={actionable} pending={pending}
                  answer={answer=>void update({action:"answer", token:p.token, answer})}/>
              </fieldset>)}
            </Panel>
          )}
          {stale && !issue && <div className="review">
            {t("轮次已变化，请核对旧稿","Turn changed. Review draft.")}
            <button type="button" onClick={()=>bind(turn)}>{t("确认沿用","Keep draft")}</button>
          </div>}
          {running && !view.prompts.length && <div className="running">
            {t("正在运行…","Running…")}
            {view.canInterrupt && <button type="button" disabled={pending || !!issue}
              onClick={()=>void update({action:"interrupt"})}>{t("停止","Stop")}</button>}
          </div>}
          <div className="composer">
            <textarea aria-label={t("消息","Message")} rows={1} inputMode="text" maxLength={16000}
              ref={editor} readOnly={frozen} value={draft}
              onChange={event=>{
                if(!draft.trim())bind(turn);
                edit(event.target.value);
              }}
              onCompositionStart={()=>{composing.current=true;}}
              onCompositionEnd={()=>{composing.current=false;}}
              onKeyDown={event=>{
                if(event.key==="Enter" && !event.shiftKey && !event.nativeEvent.isComposing &&
                    !composing.current && !matchMedia("(pointer:coarse)").matches) {
                  event.preventDefault();
                  void update({action:"send",text:draft});
                }
              }}
              placeholder={t("发消息给 Codex…","Message Codex…")}/>
            <div>
              <div className="toolrow">
                <button type="button" onClick={exit}>{t("退出控制","Leave control")}</button>
                <button type="button" aria-label={expanded?t("收起输入框","Collapse input"):t("展开输入框","Expand input")}
                  aria-pressed={expanded} onPointerDown={event=>{if(event.pointerType==="touch")event.preventDefault();}}
                  onClick={()=>expand(!expanded)}>{expanded?t("收起","Collapse"):t("展开","Expand")}</button>
              </div>
              <small role="status">{issue?t("待核对","Check status"):operation==="write"
                ? t("提交中","Submitting"):t("已同步 · 文本","Live · Text")}</small>
              <button type="button" className="primary" disabled={pending || !!issue || stale ||
                  !view.canSend || !!view.prompts.length || !draft.trim()}
                onClick={()=>void update({action:"send",text:draft})}>
                {running?t("追加","Steer"):t("发送","Send")}
              </button>
            </div>
          </div>
        </footer>
      </>}
    </section>
  );
}
