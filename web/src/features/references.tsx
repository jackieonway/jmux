import { useState } from "react";
import { leaf, windowsPath } from "./workspacePath";
import { Icon } from "../design/kit";
export type Reference = {
  start: number;
  label: string;
  value: string;
  directory?: boolean;
};

// 用户可能在下一帧前继续输入，不能再用旧选项的位置覆盖当前光标。
export function restoreCursor(
  input: HTMLTextAreaElement | null,
  next: { text: string; cursor: number },
  focus = false,
) {
  requestAnimationFrame(() => {
    if (!input?.isConnected || input.value !== next.text || input.selectionStart !== input.selectionEnd) return;
    if (focus) input.focus({ preventScroll: true });
    input.setSelectionRange(next.cursor, next.cursor);
  });
}

export function rebaseReferences(
  before: string,
  after: string,
  refs: Reference[] = [],
): Reference[] {
  if (before === after || !refs.length) return refs;
  let start = 0,
    tail = 0;
  while (
    start < Math.min(before.length, after.length) &&
    before[start] === after[start]
  )
    start++;
  while (
    tail < Math.min(before.length, after.length) - start &&
    before.at(-1 - tail) === after.at(-1 - tail)
  )
    tail++;
  const end = before.length - tail,
    shift = after.length - before.length;
  return refs.flatMap((r) =>
    r.start + r.label.length <= start
      ? [r]
      : r.start >= end
        ? [{ ...r, start: r.start + shift }]
        : [],
  );
}

export function insertReference(
  text: string,
  start: number,
  end: number,
  value: string,
  refs: Reference[] = [],
  directory = false,
) {
  const path = value.trimEnd().slice(1).replace(/\/$/, "");
  const label = "@" + leaf(path);
  const next = text.slice(0, start) + label + " " + text.slice(end);
  const kept = refs.flatMap((r) =>
    r.start + r.label.length <= start
      ? [r]
      : r.start >= end
        ? [{ ...r, start: r.start + next.length - text.length }]
        : [],
  );
  return {
    text: next,
    refs: [...kept, { start, label, value: value.trimEnd(), directory }].sort(
      (a, b) => a.start - b.start,
    ),
    cursor: start + label.length + 1,
  };
}

export function expandReferences(text: string, refs: Reference[] = []) {
  return refs
    .slice()
    .reverse()
    .reduce(
      (value, r) =>
        value.slice(r.start, r.start + r.label.length) === r.label
          ? value.slice(0, r.start) +
            r.value +
            value.slice(r.start + r.label.length)
          : value,
      text,
    );
}

export function ReferenceTags({
  refs,
  text,
  remove,
  label,
  disabled,
}: {
  refs?: Reference[];
  text: string;
  remove: (next: { text: string; refs: Reference[]; cursor: number }) => void;
  label: string;
  disabled: boolean;
}) {
  function discard(r: Reference) {
    const end = r.start + r.label.length;
    if (text.slice(r.start, end) !== r.label) return;
    const offset = end + Number(text[end] === " ") - r.start;
    remove({
      text: text.slice(0, r.start) + text.slice(r.start + offset),
      cursor: r.start,
      refs: (refs || [])
        .filter((x) => x !== r)
        .map((x) =>
          x.start > r.start ? { ...x, start: x.start - offset } : x,
        ),
    });
  }
  return refs?.length ? (
    <div className="reference-tags">
      {refs.map((r) => (
        <span key={r.start} title={r.value.slice(1)}>
          <Icon name={r.directory ? "folder" : "code"} size={14} />
          {r.label.slice(1)}
          <button
            type="button"
            disabled={disabled}
            aria-label={`${label} ${r.value}`}
            onClick={() => discard(r)}
          >
            ×
          </button>
        </span>
      ))}
    </div>
  ) : null;
}

// 远程和盘符路径用短名草稿，发送时展开，并在切换目录时移除。
export function useDraftReferences(text:string, remote = false) {
  const [refs, setRefs] = useState<Reference[]>([]);
  function edit(next:string) { setRefs(rebaseReferences(text,next,refs)); }
  function select(start:number,end:number,value:string,directory=false) {
    if (value.startsWith("@") && (remote || windowsPath(value.slice(1)))) {
      const next=insertReference(text,start,end,value,refs,directory);
      setRefs(next.refs);
      return next;
    }
    const next=text.slice(0,start)+value+text.slice(end);
    edit(next);
    return {text:next,cursor:start+value.length};
  }
  return {refs, setRefs, edit, select, expanded:expandReferences(text,refs)};
}
