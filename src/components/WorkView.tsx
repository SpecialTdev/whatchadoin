import { memo, useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import type { CheckInTaskOption } from "../lib/checkin";
import type { KanbanBoard as Board } from "../lib/kanban";
import KanbanBoard from "./KanbanBoard";

interface Props {
  board: Board;
  onBoardChange: (board: Board) => void;
  tasks: string[];
  taskOptions?: CheckInTaskOption[];
  activeTask: string | null;
  onTaskCheckIn?: (task: string) => Promise<void>;
  /** 값이 바뀌면(체크인 '직접 입력' 등) Kanban 입력에 포커스한다 */
  focusSignal?: number;
  footerAction?: ReactNode;
}

function WorkView({
  board,
  onBoardChange,
  tasks,
  taskOptions = tasks.map((task) => ({ kind: "parent", label: task, value: task })),
  activeTask,
  onTaskCheckIn,
  focusSignal,
  footerAction,
}: Props) {
  const [pendingTask, setPendingTask] = useState<string | null>(null);
  const [expandedTask, setExpandedTask] = useState<string | null>(null);

  const workspaceRef = useRef<HTMLDivElement>(null);

  async function handleTaskClick(task: string) {
    if (!onTaskCheckIn || pendingTask === task) return;
    setPendingTask(task);
    try {
      await onTaskCheckIn(task);
    } finally {
      setPendingTask(null);
    }
  }

  async function handleParentTaskClick(task: string, hasSubtasks: boolean) {
    setExpandedTask(hasSubtasks ? task : null);
    await handleTaskClick(task);
  }

  async function handleSubtaskClick(task: string, parentTask: string) {
    setExpandedTask(parentTask);
    await handleTaskClick(task);
  }

  useEffect(() => {
    if (!activeTask) return;
    const activeOption = taskOptions.find((option) => option.value === activeTask);
    if (activeOption?.kind === "subitem" && activeOption.parentValue) {
      setExpandedTask(activeOption.parentValue);
    }
  }, [activeTask, taskOptions]);

  useEffect(() => {
    if (!focusSignal) return;
    const workspace = workspaceRef.current;
    (workspace?.querySelector<HTMLButtonElement>(".kanban-add-card")
      ?? workspace?.querySelector<HTMLButtonElement>(".kanban-add-row"))?.focus();
  }, [focusSignal]);

  return (
    <div className="work-view" ref={workspaceRef}>
      <div className="editor-toolbar">
        <span className="editor-title">Kanban</span>
      </div>

      {tasks.length > 0 && (
        <div className="task-bar">
          {tasks.map((task) => {
            const subtasks = taskOptions.filter(
              (option) => option.kind === "subitem" && option.parentValue === task,
            );
            const isExpanded = expandedTask === task;
            return (
              <span className="task-chip-group" key={task}>
                <button
                  className={[
                    "task-chip",
                    task === activeTask ? "active" : "",
                    pendingTask === task ? "pending" : "",
                    subtasks.length > 0 ? "has-subtasks" : "",
                  ]
                    .filter(Boolean)
                    .join(" ")}
                  type="button"
                  disabled={pendingTask === task}
                  onClick={() => handleParentTaskClick(task, subtasks.length > 0)}
                  aria-pressed={task === activeTask}
                  aria-expanded={subtasks.length > 0 ? isExpanded : undefined}
                >
                  <span>{task}</span>
                  {subtasks.length > 0 && (
                    <span className="task-chip-count">{subtasks.length}</span>
                  )}
                </button>
                {isExpanded &&
                  subtasks.map((subtask) => (
                    <button
                      key={subtask.value}
                      className={[
                        "task-chip",
                        "subtask",
                        subtask.value === activeTask ? "active" : "",
                        pendingTask === subtask.value ? "pending" : "",
                      ]
                        .filter(Boolean)
                        .join(" ")}
                      type="button"
                      disabled={pendingTask === subtask.value}
                      onClick={() => handleSubtaskClick(subtask.value, task)}
                      aria-pressed={subtask.value === activeTask}
                      title={subtask.value}
                    >
                      {subtask.label}
                    </button>
                  ))}
              </span>
            );
          })}
        </div>
      )}

      <div className="workspace-split">
        <section className="workspace-pane kanban-pane">
          <KanbanBoard board={board} onChange={onBoardChange} />
        </section>
      </div>

      {footerAction && <div className="editor-footer">{footerAction}</div>}
    </div>
  );
}

export default memo(WorkView);
