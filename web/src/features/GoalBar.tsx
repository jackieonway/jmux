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
  goalBusy,
  changeGoal,
}: {
  goal: Goal;
  view: ToolView;
  t: Translate;
  goalBusy: boolean;
  changeGoal: (
    command: string,
    objective?: string,
  ) => Promise<boolean | undefined>;
}) {
  const [goalDraft, setGoalDraft] = useState<string | null>(null);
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
          <small>
            {Math.floor(goal.timeUsedSeconds / 3600)}h{" "}
            {Math.floor((goal.timeUsedSeconds % 3600) / 60)}m{" "}
            {goal.timeUsedSeconds % 60}s
          </small>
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
              setGoalDraft(goal.objective);
              setGoalCursor(goal.objective.length);
            }}
          >
            <Icon name="edit" />
          </button>
        </div>
      )}
      {goalDraft !== null && view && (
        <div className="goal-editor">
          <label>
            {t("修改目标", "Edit goal")}
            <textarea
              maxLength={4000}
              ref={goalEditor}
              value={goalDraft}
              onSelect={(e) => setGoalCursor(e.currentTarget.selectionStart)}
              onChange={(e) => {
                setGoalDraft(e.target.value);
                setGoalCursor(e.target.selectionStart);
              }}
            />
          </label>
          <Suggestions
            view={view}
            t={t}
            value={goalDraft}
            cursor={goalCursor}
            pick={(start, end, item) => {
              setGoalDraft(
                goalDraft.slice(0, start) + item.value + goalDraft.slice(end),
              );
              const pos = start + item.value.length;
              setGoalCursor(pos);
              requestAnimationFrame(() => {
                goalEditor.current?.focus();
                goalEditor.current?.setSelectionRange(pos, pos);
              });
            }}
          />
          <button
            type="button"
            disabled={goalBusy || !goalDraft.trim()}
            onClick={async () => {
              if (await changeGoal("goal", goalDraft)) setGoalDraft(null);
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
