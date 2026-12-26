import { useEffect, useRef, useState } from "react";
import { Panel } from "../design/kit";
import type { Overlay } from "./Tools";
import type { Translate } from "../app/shell";
import { binding, headers, mutate, type View } from "../transport/task";
import type { Server } from "../transport/read";
type Option = { label: string; description?: string };
type Question = {
  id: string;
  question: string;
  isSecret?: boolean;
  isOther?: boolean;
  multiSelect?: boolean;
  options?: Option[];
};
type Prompt = {
  token: string;
  kind: string;
  description?: string;
  choices?: string[];
  questions?: Question[];
};
function Card({
  p,
  view,
  t,
  enabled,
  reply,
}: {
  p: Prompt;
  view: View;
  t: Translate;
  enabled: boolean;
  reply: (answer: unknown) => void;
}) {
  const decisions = new Map([
    ["accept", t("同意", "Accept")],
    ["decline", t("拒绝", "Decline")],
    ["cancel", t("取消请求", "Cancel request")],
  ]);
  const [values, set] = useState<Map<string, string[]>>(() => new Map());
  const [other, write] = useState<Map<string, string>>(() => new Map());
  const questions = p.kind === "questions" ? (p.questions ?? []) : [];
  const answers = (q: Question) => {
    const selected = values.get(q.id) ?? [],
      text = other.get(q.id)?.trim();
    return text ? [...selected, text] : selected;
  };
  const supported =
    questions.every((q) => !q.isSecret && q.question && q.id) &&
    new Set(questions.map((q) => q.id)).size === questions.length;
  return (
    <section className="approval">
      <strong>
        {t("目标线程", "Thread")} · {view.title || view.id}
      </strong>
      <code>{view.id}</code>
      {p.description && <pre>{p.description}</pre>}
      <div className="decisions">
        {["approval", "permissions"].includes(p.kind) &&
          p.description &&
          p.choices
            ?.filter((x) => decisions.has(x))
            .map((x) => (
              <button
                data-choice={x}
                key={x}
                disabled={!enabled}
                onClick={() => reply(x)}
              >
                {decisions.get(x)}
              </button>
            ))}
      </div>
      {p.kind === "unsupported" && (
        <p>{t("请在原端处理", "Resolve on the original client")}</p>
      )}
      {supported && questions.length > 0 && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (enabled && questions.every((q) => answers(q).length))
              reply(
                Object.fromEntries(
                  questions.map((q) => [
                    q.id,
                    q.multiSelect === true && q.options
                      ? answers(q)
                      : answers(q)[0],
                  ]),
                ),
              );
          }}
        >
          {questions.map((q) => {
            const multi = q.multiSelect === true;
            const selected = values.get(q.id) ?? [];
            return (
              <fieldset disabled={!enabled} key={q.id}>
                <legend>{q.question}</legend>
                {q.options?.map((o) => (
                  <label key={o.label}>
                    <input
                      name={q.id}
                      type={multi ? "checkbox" : "radio"}
                      checked={selected.includes(o.label)}
                      onChange={(e) => {
                        const next = multi
                          ? e.target.checked
                            ? [...selected, o.label]
                            : selected.filter((v) => v !== o.label)
                          : [o.label];
                        set(new Map(values).set(q.id, next));
                        if (!multi) write(new Map(other).set(q.id, ""));
                      }}
                    />
                    {o.label} <small>{o.description}</small>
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
                        write(new Map(other).set(q.id, e.target.value));
                        if (!multi && e.target.value.trim())
                          set(new Map(values).set(q.id, []));
                      }}
                    />
                  </label>
                )}
              </fieldset>
            );
          })}
          <button
            className="primary"
            disabled={!enabled || questions.some((q) => !answers(q).length)}
          >
            {t("提交回答", "Submit answers")}
          </button>
        </form>
      )}
    </section>
  );
}
export function Prompts({
  view,
  server,
  live,
  menu,
  t,
  canAnswer,
  canSend,
}: {
  view: View;
  server: Server;
  live: boolean;
  menu: Overlay;
  t: Translate;
  canAnswer: () => boolean;
  canSend: boolean;
}) {
  const prompts = (view.prompts as Prompt[]).filter(
    (p) => typeof p.token === "string" && /^[\w-]+$/.test(p.token),
  );
  const asyncQuestion = view.asyncQuestion as Prompt | undefined;
  if (asyncQuestion && !prompts.length) prompts.push(asyncQuestion);
  const permitted = (p: Prompt) => p === asyncQuestion ? canSend : !!server.capabilities.approval;
  const open = menu.panel === "approval";
  const [target, bind] = useState("");
  const sent = useRef(new Set<string>());
  const [notice, report] = useState("");
  const shown = useRef(new Set<string>());
  const [controller] = useState(() => new AbortController());
  useEffect(() => () => controller.abort(), [controller]);
  const version = binding(view);
  const questionTokens = JSON.stringify(
    prompts
      .filter((p) => p.kind === "questions")
      .map((p) => p.token)
      .sort(),
  );
  useEffect(() => {
    if (open && live && (version !== target || !prompts.length)) menu.back();
  }, [open, live, version, target, prompts.length]);
  useEffect(() => {
    if (!live) return;
    const tokens: string[] = JSON.parse(questionTokens);
    const previous = shown.current;
    shown.current = new Set(tokens.filter((token) => previous.has(token)));
    if (open && target === version) {
      shown.current = new Set(tokens);
    } else if (
      !menu.panel &&
      tokens.some((token) => !shown.current.has(token))
    ) {
      bind(version);
      menu.open("approval");
    }
  }, [live, version, questionTokens, menu.panel, open, target]);
  if (!prompts.length) return null;
  async function reply(p: Prompt, answer: unknown) {
    if (
      !canAnswer() ||
      !permitted(p) ||
      !live ||
      document.hidden ||
      target !== version ||
      sent.current.has(p.token)
    )
      return;
    sent.current.add(p.token);
    report(t("等待服务确认", "Awaiting confirmation"));
    try {
      if (p === asyncQuestion) {
        const replies = p.questions!.map(q => ({
          question: q.question,
          answer: (answer as Record<string, string>)[q.id],
        }));
        const text = `<send_user_message_question_reply>
${JSON.stringify(replies)}
</send_user_message_question_reply>`;
        await mutate(server, view, false, text, controller.signal, {questionToken: p.token});
        report(t("已受理，等待同步", "Accepted · awaiting sync"));
        return;
      }
      const response = await fetch(
        `/api/jmux/codex-tasks/${encodeURIComponent(view.id)}/prompts/${encodeURIComponent(p.token)}`,
        {
          method: "POST",
          headers: headers(server),
          cache: "no-store",
          redirect: "error",
          signal: controller.signal,
          body: JSON.stringify({
            answer,
            expectedTurnId: view.activeTurnId,
            lastStoredTurnId: view.lastStoredTurnId,
            attachment: view.attachment,
            operationId: crypto.randomUUID(),
          }),
        },
      );
      if (response.status === 401)
        window.dispatchEvent(new Event("jmux:revoked"));
      if (response.status !== 204) throw Error();
      report(t("已受理，等待同步", "Accepted · awaiting sync"));
    } catch {
      report(t("结果待核对，请检查原端", "Check outcome on original client"));
    }
  }
  return (
    <>
      <button
        className="pending"
        disabled={!live}
        onClick={() => {
          bind(version);
          menu.open("approval");
        }}
      >
        {t("查看待处理", "Review requests")} · {prompts.length}
      </button>
      {open && target === version && (
        <Panel
          label={t("审批与提问", "Requests")}
          close={menu.back}
          className="prompt-panel"
          sheet
        >
          <button onClick={menu.back}>{t("关闭", "Close")}</button>
          <p role="status">{notice}</p>
          {prompts.some(p => !permitted(p)) && <p>{t("当前权限无法回答部分请求，请在原客户端处理。", "Some requests require a reply on the original client.")}</p>}
          {prompts.map((p) => (
            <Card
              key={p.token}
              t={t}
              p={p}
              view={view}
              enabled={
                permitted(p) &&
                live &&
                !sent.current.has(p.token)
              }
              reply={(a) => reply(p, a)}
            />
          ))}
        </Panel>
      )}
    </>
  );
}
