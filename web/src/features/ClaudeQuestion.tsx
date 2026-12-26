import { useState } from "react";
import type { Translate } from "../app/shell";
import { Panel } from "../design/kit";

const otherLabel =
  /^(?:type something(?: else)?|other|其他|自行输入|输入其他内容)[.…]*$/i;
const numbered = /^\s*([❯›])?\s*(\d{1,2})[.)]\s+(?:\[([ ✔✓x])\]\s+)?(.+?)\s*$/;

export function readClaudeQuestion(lines: string[]) {
  const footer = lines.slice(-5).join(" ");
  if (
    !/esc to cancel/i.test(footer) ||
    !/to (?:navigate|select|toggle|submit|confirm)/i.test(footer)
  )
    return;
  const start = lines
    .map((line) => /^\s*Ask\s+(?:·|.+\s+Submit\s*$)/i.test(line))
    .lastIndexOf(true);
  const rows = lines.flatMap((line, index) => {
    const m = line.match(numbered);
    if (index <= start || !m) return [];
    return [
      {
        index,
        selected: !!m[1],
        number: Number(m[2]),
        check: m[3],
        label: m[4],
      },
    ];
  });
  const other = rows.at(-1);
  if (!other || rows.length < 2 || !rows.every((r, i) => r.number === i + 1))
    return;
  const multi = other.check !== undefined;
  const editing = /ctrl\+g to edit/i.test(footer);
  const submit = lines.findIndex(
    (line, i) =>
      i > other.index && /^\s*[❯›]?\s*(?:Submit|Next)\s*$/i.test(line),
  );
  if (
    !otherLabel.test(other.label) &&
    !(start >= 0 && (editing || (multi && submit >= 0)))
  )
    return;
  const onSubmit = submit >= 0 && /[❯›]/.test(lines[submit]);
  const cursor = onSubmit ? rows.length : rows.findIndex((r) => r.selected);
  if (cursor < 0) return;
  const title = lines
    .slice(
      start >= 0 ? start + 1 : Math.max(0, rows[0].index - 3),
      rows[0].index,
    )
    .join(" ")
    .trim();
  const choices = rows.slice(0, -1).map((row, i) => ({
    label: row.label,
    description: lines
      .slice(row.index + 1, rows[i + 1].index)
      .map((x) => x.trim())
      .join(" "),
    checked: !!row.check?.trim(),
  }));
  const key = JSON.stringify([
    title,
    multi,
    choices.map((c) => [c.label, c.description]),
  ]);
  const wrapped = lines.slice(other.index + 1, submit < 0 ? undefined : submit);
  const end = wrapped.findIndex(
    (line) => !line.trim() || /↑.*↓.*navigate/i.test(line),
  );
  const tail = wrapped
    .slice(0, end < 0 ? undefined : end)
    .map((line) => line.trim())
    .join("");
  return {
    key,
    title,
    choices,
    cursor,
    multi,
    editing,
    submit: submit >= 0,
    custom: otherLabel.test(other.label) ? "" : other.label.trim() + tail,
  };
}
export type QuestionScreen = NonNullable<ReturnType<typeof readClaudeQuestion>>;

// Only advance after the same live question acknowledges the previous key.
export async function answerQuestion(
  initial: QuestionScreen,
  selected: number[],
  text: string,
  current: () => QuestionScreen | undefined,
  input: (data: string) => void,
) {
  const read = () => {
    const screen = current();
    if (!screen || screen.key !== initial.key) throw Error();
    return screen;
  };
  const wait = async (check: (s: QuestionScreen) => boolean) => {
    for (let i = 0; i < 32; i++) {
      await new Promise((resolve) => setTimeout(resolve, 50));
      if (check(read())) return;
    }
    throw Error();
  };
  const move = async (target: number) => {
    for (let i = 0; i <= initial.choices.length; i++) {
      const pos = read().cursor;
      if (pos === target) return;
      const step = target > pos ? 1 : -1;
      input(step === 1 ? "\x1b[B" : "\x1b[A");
      await wait((s) => s.cursor === pos + step);
    }
    if (read().cursor !== target) throw Error();
  };
  if (initial.multi) {
    for (const i of initial.choices.keys()) {
      const checked = selected.includes(i);
      if (read().choices[i].checked === checked) continue;
      await move(i);
      input(" ");
      await wait((s) => s.choices[i].checked === checked);
    }
  } else if (!text) {
    await move(selected[0]);
  }
  if (text) {
    await move(initial.choices.length);
    const s = read();
    if (!s.editing || s.custom || /[\x00-\x1f\x7f]/.test(text)) throw Error();
    input("\x1b[200~" + text + "\x1b[201~");
    await wait(
      (s) =>
        s.editing &&
        s.cursor === initial.choices.length &&
        s.custom.replace(/\s/g, "") === text.replace(/\s/g, ""),
    );
  }
  if (initial.multi) {
    if (text) {
      input("\r");
      await wait((s) => s.cursor === initial.choices.length + 1);
    } else await move(initial.choices.length + 1);
    if (
      !read().submit ||
      read().choices.some((c, i) => c.checked !== selected.includes(i))
    )
      throw Error();
  }
  read();
  input("\r");
}

export function ClaudeQuestion({
  screen,
  t,
  close,
  raw,
  answer,
}: {
  screen: QuestionScreen;
  t: Translate;
  close: () => void;
  raw: () => void;
  answer: (selected: number[], text: string) => Promise<void>;
}) {
  const [selected, setSelected] = useState(() =>
    screen.choices.flatMap((c, i) => (c.checked ? [i] : [])),
  );
  const [text, edit] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, warn] = useState(false);
  const title = t("Claude 提问", "Claude question");
  return (
    <Panel sheet className="prompt-panel" label={title} close={close}>
      <div className="choice-title">
        <strong>{title}</strong>
        <button onClick={close}>{t("收起", "Hide")}</button>
      </div>
      <form
        className="approval"
        onSubmit={async (e) => {
          e.preventDefault();
          if (busy || (!selected.length && !text.trim())) return;
          setBusy(true);
          try {
            await answer(selected, text.trim());
          } catch {
            warn(true);
          } finally {
            setBusy(false);
          }
        }}
      >
        <fieldset disabled={busy || error}>
          <legend>{screen.title}</legend>
          {screen.choices.map((c, i) => (
            <label key={i}>
              <input
                type={screen.multi ? "checkbox" : "radio"}
                name="answer"
                checked={selected.includes(i)}
                onChange={(e) => {
                  setSelected(
                    screen.multi
                      ? e.target.checked
                        ? [...selected, i]
                        : selected.filter((v) => v !== i)
                      : [i],
                  );
                  if (!screen.multi) edit("");
                }}
              />
              <span>
                {c.label} <small>{c.description}</small>
              </span>
            </label>
          ))}
          <label className="prompt-text">
            {t("其他回答", "Other answer")}
            <input
              type="text"
              value={text}
              maxLength={1000}
              onChange={(e) => {
                edit(e.target.value);
                if (!screen.multi && e.target.value.trim()) setSelected([]);
              }}
            />
          </label>
        </fieldset>
        {error && (
          <p role="alert">
            {t(
              "未确认输入，请在原始提示中核对。",
              "Check the original prompt to confirm input.",
            )}
          </p>
        )}
        <button
          className="primary"
          disabled={busy || error || (!selected.length && !text.trim())}
        >
          {t("提交回答", "Submit answer")}
        </button>
        <button type="button" disabled={busy} onClick={raw}>
          {t("原始提示", "Raw prompt")}
        </button>
      </form>
    </Panel>
  );
}
