import { newCard, newColumn, newRow } from "./board";
import type { CheckInTaskOption } from "../checkin";
import type { KanbanBoard, KanbanSubitem } from "./model";

const TASK_PATH_SEPARATOR = " › ";

// 보드에서 체크인 후보를 뽑는다: 미완료·비어있지 않은 항목, 중복 제거.
export function extractOpenTasks(board: KanbanBoard): string[] {
  const seen = new Set<string>();
  const out: string[] = [];

  for (const row of board.rows) {
    for (const col of row.columns) {
      for (const card of col.cards) {
        const task = card.text.trim();
        if (!card.done && task && !seen.has(task)) {
          seen.add(task);
          out.push(task);
        }
      }
    }
  }

  return out;
}

function pushTaskOption(
  out: CheckInTaskOption[],
  seen: Set<string>,
  option: CheckInTaskOption,
) {
  if (!option.value || seen.has(option.value)) return;
  seen.add(option.value);
  out.push(option);
}

function collectSubitemOptions(
  items: KanbanSubitem[],
  parentPath: string[],
  out: CheckInTaskOption[],
  seen: Set<string>,
  context: Pick<CheckInTaskOption, "rowTitle" | "columnTitle">,
  includeCompleted: boolean,
) {
  for (const item of items) {
    const label = item.text.trim();
    const path = label ? [...parentPath, label] : parentPath;
    if ((includeCompleted || !item.done) && label) {
      pushTaskOption(out, seen, {
        kind: "subitem",
        label,
        parentValue: parentPath[0],
        value: path.join(TASK_PATH_SEPARATOR),
        ...context,
      });
      collectSubitemOptions(item.children, path, out, seen, context, includeCompleted);
    }
  }
}

// 체크인 전용 후보: parent task와 사용자가 펼쳐 볼 subitem 후보를 함께 만든다.
export function extractOpenTaskOptions(board: KanbanBoard, includeCompleted = false): CheckInTaskOption[] {
  const seen = new Set<string>();
  const out: CheckInTaskOption[] = [];

  for (const row of board.rows) {
    for (const col of row.columns) {
      for (const card of col.cards) {
        const task = card.text.trim();
        if ((!includeCompleted && card.done) || !task) continue;
        const context = { rowTitle: row.title, columnTitle: col.title };
        pushTaskOption(out, seen, { kind: "parent", label: task, value: task, ...context });
        collectSubitemOptions(card.children, [task], out, seen, context, includeCompleted);
      }
    }
  }

  return out;
}

// Add a new check-in task without replacing existing objects or their IDs.
export function appendTaskToProgress(board: KanbanBoard, task: string): KanbanBoard {
  const rows = board.rows.length ? board.rows : [newRow()];
  const target = rows.flatMap((row) => row.columns).find((col) => col.title.includes("진행"));
  const card = newCard(task);
  if (!target) {
    const [first, ...rest] = rows;
    const column = { ...newColumn("진행 중"), cards: [card] };
    return { ...board, rows: [{ ...first, columns: [...first.columns, column] }, ...rest] };
  }
  return {
    ...board,
    rows: rows.map((row) => row.columns.includes(target) ? {
      ...row,
      columns: row.columns.map((column) => column === target
        ? { ...column, cards: [...column.cards, card] }
        : column),
    } : row),
  };
}
