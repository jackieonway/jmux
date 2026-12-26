import { ReferenceTags, useDraftReferences } from "./references";
import { useRef, useState } from "react";
import type { Translate } from "../app/shell";
import type { ToolView } from "./Tools";
import { Icon } from "../design/kit";
import { Suggestions } from "./Suggestions";
export type Goal = {
  objective: string;
  status: string;
  timeUsedSeconds: number;
  event?: string;
};
export function GoalBar({
  goal,
  view,
  t,
  readOnly = false,
  goalBusy,
  changeGoal,
}: {
  goal: Goal;
  view: ToolView;
  t: Translate;
  readOnly?: boolean;
  goalBusy: boolean;
  changeGoal: (
    command: string,
    objective?: string,
  ) => Promise<boolean | undefined>;
}) {
  const [goalDraft, setGoalDraft] = useState<string | null>(null);
  const references=useDraftReferences(goalDraft ?? "");
  const [goalCursor, setGoalCursor] = useState(0);
  const goalEditor = useRef<HTMLTextAreaElement>(null);
  const goalPaused = goal?.status === "paused";
  const toggleGoalLabel = goalPaused ? t("继续", "Resume") : t("暂停", "Pause");
  return (
    <>
      {goal && (
        <div className="goal-bar" role="status">
          <span className="goal-text" title={goal.objective}>
            {(
              {
                waiting: t("等待确认", "Waiting for approval"),
                active: t("进行中的目标", "Active goal"),
                paused: t("已暂停的目标", "Paused goal"),
                blocked: t("受阻的目标", "Blocked goal"),
                usageLimited: t("额度受限的目标", "Usage-limited goal"),
                budgetLimited: t("预算受限的目标", "Budget-limited goal"),
                complete: t("已完成的目标", "Completed goal"),
              } as Record<string, string>
            )[goal.status] || goal.status}{" "}
            · {goal.objective}
          </span>
          {Number.isFinite(goal.timeUsedSeconds) && goal.timeUsedSeconds >= 0 && <small>
            {Math.floor(goal.timeUsedSeconds / 3600)}h{" "}
            {Math.floor((goal.timeUsedSeconds % 3600) / 60)}m{" "}
            {goal.timeUsedSeconds % 60}s
          </small>}
          {readOnly ? <small>{t("只读", "Read only")}</small> : <>
          <button
            type="button"
            disabled={goalBusy}
            aria-label={t("删除", "Delete")}
            title={t("删除", "Delete")}
            onClick={() => {
              if (confirm(t("删除当前目标？", "Delete this goal?")))
                void changeGoal("goal_delete");
            }}
          >
            <Icon name="trash" />
          </button>
          <button
            type="button"
            disabled={goalBusy || goal.status === "complete"}
            aria-label={toggleGoalLabel}
            title={toggleGoalLabel}
            onClick={() =>
              void changeGoal(goalPaused ? "goal_resume" : "goal_pause")
            }
          >
            <Icon name={goalPaused ? "resume" : "pause"} />
          </button>
          <button
            type="button"
            disabled={goalBusy}
            aria-label={t("编辑", "Edit")}
            title={t("编辑", "Edit")}
            onClick={() => {
              references.setRefs([]);
              setGoalDraft(goal.objective);
              setGoalCursor(goal.objective.length);
            }}
          >
            <Icon name="edit" />
          </button>
          </> }
        </div>
      )}
      {!readOnly && goalDraft !== null && view && (
        <div className="goal-editor">
          <label>
            {t("修改目标", "Edit goal")}
            <textarea
              maxLength={4000}
              ref={goalEditor}
              value={goalDraft}
              onSelect={(e) => setGoalCursor(e.currentTarget.selectionStart)}
              onChange={(e) => {
                references.edit(e.target.value);
                setGoalDraft(e.target.value);
                setGoalCursor(e.target.selectionStart);
              }}
            />
          </label>
          <ReferenceTags refs={references.refs} text={goalDraft} label={t("移除引用","Remove reference")} disabled={goalBusy} remove={next=>{
            references.setRefs(next.refs);setGoalDraft(next.text);setGoalCursor(next.cursor);
          }}/>
          <Suggestions references={references.refs}
            view={view}
            t={t}
            value={goalDraft}
            cursor={goalCursor}
            pick={(start, end, item) => {
              const next=references.select(start,end,item.value,item.directory);
              setGoalDraft(next.text);
              const pos = next.cursor;
              setGoalCursor(pos);
              requestAnimationFrame(() => {
                goalEditor.current?.focus();
                goalEditor.current?.setSelectionRange(pos, pos);
              });
            }}
          />
          <button
            type="button"
            disabled={goalBusy || !goalDraft.trim() || references.expanded.length>4000}
            onClick={async () => {
              if (await changeGoal("goal", references.expanded)) setGoalDraft(null);
            }}
          >
            {t("保存目标", "Save goal")}
          </button>
          <button
            type="button"
            disabled={goalBusy}
            onClick={() => setGoalDraft(null)}
          >
            {t("取消", "Cancel")}
          </button>
        </div>
      )}
    </>
  );
}
