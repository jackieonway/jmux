import { useState } from "react";
import { Maximize2, Minimize2 } from "lucide-react";
import { Icon, Panel } from "./kit";
import type { Translate } from "../app/shell";

export function ComposerExpand({ t, expanded, toggle }: {
  t: Translate; expanded: boolean; toggle: () => void;
}) {
  return <button type="button" className="composer-expand"
    aria-label={expanded ? t("收起输入框", "Collapse input") : t("展开输入框", "Expand input")}
    aria-pressed={expanded}
    onPointerDown={event => { if (event.pointerType === "touch") event.preventDefault(); }}
    onClick={toggle}>
    {expanded ? <Minimize2 size={17} aria-hidden /> : <Maximize2 size={17} aria-hidden />}
  </button>;
}

export function Segments({ label, options, selected, select, disabled }: {
  label: string; options: readonly string[]; selected: number;
  select: (index: number) => void; disabled?: boolean;
}) {
  return <div className="segments" role="group" aria-label={label}>
    {options.map((option, index) => <button key={index} type="button" aria-pressed={selected === index}
      disabled={disabled} onClick={() => select(index)}>{option}</button>)}
  </div>;
}

type Action = { label: string; icon: "archive" | "restore" | "trash" | "terminal"; run: () => void; confirm?: string };
export function SessionActions({ title, subtitle, actions, close, t }: {
  title: string; subtitle: string; actions: Action[]; close: () => void; t: Translate;
}) {
  const [pending, setPending] = useState<Action>();
  return <Panel label={pending ? t("确认删除", "Confirm deletion") : t("会话操作", "Session actions")}
    className="session-actions" sheet close={close}>
    <h2>{title}</h2>
    <p className="sub">{subtitle}</p>
    {pending ? <div className="session-confirm">
      <p>{pending.confirm}</p>
      <button type="button" className="session-danger" onClick={() => pending.run()}>{t("确认删除", "Confirm deletion")}</button>
      <button type="button" autoFocus onClick={() => setPending(undefined)}>{t("取消", "Cancel")}</button>
    </div> : <>
      <div className="session-commands">{actions.map(action => <button type="button" key={action.label}
        className={action.confirm ? "session-danger" : undefined}
        onClick={() => action.confirm ? setPending(action) : action.run()}>
        <Icon name={action.icon} size={18} />{action.label}
      </button>)}</div>
      <button type="button" className="session-cancel" onClick={close}>{t("关闭", "Close")}</button>
    </>}
  </Panel>;
}
