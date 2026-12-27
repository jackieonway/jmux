import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Translate } from "../app/shell";
import type { Server } from "../transport/read";
import { headers } from "../transport/task";
import { compatible } from "../transport/version";
import { Badge } from "../design/kit";
import { label, status } from "../features/filter";
import { ReloadButton } from "./StartupNotice";

type Timeline = {
  messages: { role: "user" | "assistant"; text: string }[];
  hasMore: boolean;
};
export function messages(data: Timeline) {
  if (
    !Array.isArray(data.messages) ||
    !data.messages.every(
      (m) =>
        ["user", "assistant"].includes(m.role) && typeof m.text === "string",
    ) ||
    typeof data.hasMore !== "boolean"
  )
    throw Error();
  return data;
}

export function RemoteMessages({ data, t }: { data: Timeline; t: Translate }) {
  return (
    <>
      {data.hasMore && (
        <p className="sub">
          {t("仅展示最近的消息。", "Showing recent messages only.")}
        </p>
      )}
      {!data.messages.length && <p>{t("暂无消息", "No messages yet")}</p>}
      {data.messages.map((message, i) => (
        <article key={i} className="card">
          <strong>{message.role === "user" ? t("你", "You") : "Codex"}</strong>
          <p dir="auto">{message.text}</p>
        </article>
      ))}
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
  server,
  t,
  exit,
}: {
  url: string;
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
  const history = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  useLayoutEffect(() => {
    if (history.current && follow.current)
      history.current.scrollTop = history.current.scrollHeight;
  }, [view]);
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

  useEffect(() => {
    // 只有点击接入才会挂载。切换时若接入仍在途中，也要释放迟到的视图。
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
        })
        .catch((err) => fail(err, "attach"));
    else warn("attach");
    return () => {
      alive.current = false;
      if (attachment.current) release(attachment.current);
    };
  }, []);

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
      (!view.canSend || view.prompts.length || !write.text.trim())
    )
      return;
    if (
      write?.action === "answer" &&
      (server.capabilities.approval !== true ||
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
      fail(error, unknown || issue === "unknown" ? "unknown" : "refresh");
    } finally {
      locked.current = false;
      if (alive.current) busy("");
    }
  }
  useEffect(() => {
    if (!view || issue || pending) return;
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

  const state = view?.prompts.length ? "wait" : status(view?.status);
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
      "接入未确认，请退出后检查原会话。",
      "Attach not confirmed. Leave control mode and check the original session.",
    ),
    unknown: t(
      "操作结果未知，不会自动重发。请手动刷新并核对原会话。",
      "Outcome unknown. Refresh and verify the original session. Nothing will be resent.",
    ),
    refresh: t("状态未同步，请手动刷新。", "Out of sync. Refresh to continue."),
  };
  return (
    <div className="remote-control">
      <div className="remote-actions">
        {view ? (
          <Badge state={state}>
            {awaitingApproval
              ? t("等待审批", "Approval pending")
              : label(t)[state]}
          </Badge>
        ) : (
          !issue && <small>{t("接入中…", "Attaching…")}</small>
        )}
        {view && (
          <button
            type="button"
            onClick={() => void update()}
            disabled={pending}
          >
            {t("刷新", "Refresh")}
          </button>
        )}
        <button type="button" onClick={exit}>
          {t("退出控制", "Leave control")}
        </button>
      </div>
      {issue && <p role="alert">{notices[issue]}</p>}
      {issue === "version" && <ReloadButton t={t} warnDraft={!!draft} />}
      {view && (
        <>
          <div
            className="remote-messages"
            onScroll={(event) => {
              const el = event.currentTarget;
              follow.current =
                el.scrollHeight - el.scrollTop - el.clientHeight < 32;
            }}
            ref={history}
          >
            <RemoteMessages data={view} t={t} />
          </div>
          {view.prompts.map((p) => (
            <fieldset key={p.token} disabled={frozen}>
              <RemotePrompt
                t={t}
                p={p}
                enabled={server.capabilities.approval === true}
                pending={pending}
                answer={(answer) =>
                  void update({ action: "answer", token: p.token, answer })
                }
              />
            </fieldset>
          ))}
          <div className="remote-composer">
            <textarea
              aria-label={t("消息", "Message")}
              rows={2}
              maxLength={12000}
              readOnly={frozen}
              value={draft}
              onChange={(e) => edit(e.target.value)}
              placeholder={t("输入远程消息…", "Message this remote session…")}
            />
            <div>
              {view.canInterrupt && view.activeTurnId && (
                <button
                  type="button"
                  disabled={pending || !!issue}
                  onClick={() => void update({ action: "interrupt" })}
                >
                  {t("停止", "Stop")}
                </button>
              )}
              <button
                className="primary"
                type="button"
                disabled={
                  pending ||
                  !!issue ||
                  !view.canSend ||
                  !!view.prompts.length ||
                  !draft.trim()
                }
                onClick={() => void update({ action: "send", text: draft })}
              >
                {view.activeTurnId ? t("追加", "Steer") : t("发送", "Send")}
              </button>
            </div>
          </div>
        </>
      )}
    </div>
  );
}
