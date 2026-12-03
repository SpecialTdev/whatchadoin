// Imports the legacy Workspace Markdown file into Kanban objects.
import { newId } from "./board";
import type {
  KanbanBoard,
  KanbanSubitem,
} from "./model";

const ROW_RE = /^#(?:\s+(.*))?$/;
const COLUMN_RE = /^##(?:\s+(.*))?$/;
const LIST_RE = /^(\s*)[-*]\s+(?:\[([ xX])\]\s*)?(.*)$/;
const FENCE_RE = /^\s*```/;
const DEFAULT_ROW_TITLE = "Tasks";

/** 배열 앞뒤의 빈 줄 제거 */
function trimBlankLines(lines: string[]): string[] {
  let start = 0;
  let end = lines.length;
  while (start < end && lines[start].trim() === "") start += 1;
  while (end > start && lines[end - 1].trim() === "") end -= 1;
  return lines.slice(start, end);
}

function normalizeTextLines(lines: string[]): string {
  return trimBlankLines(lines).join("\n");
}

function indentDepth(indent: string): number {
  const normalized = indent.replace(/\t/g, "  ");
  return Math.floor(normalized.length / 2);
}

interface PendingSubitem {
  id: string;
  text: string;
  done: boolean;
  children: PendingSubitem[];
}

interface PendingCard {
  id: string;
  text: string;
  done: boolean;
  children: PendingSubitem[];
}

interface PendingColumn {
  id: string;
  title: string;
  cards: PendingCard[];
  note: string[];
}

interface PendingRow {
  id: string;
  title: string;
  columns: PendingColumn[];
  preface: string[];
}

function createPendingRow(title = DEFAULT_ROW_TITLE): PendingRow {
  return { id: newId("row"), title, columns: [], preface: [] };
}

function createPendingColumn(title = "진행 중"): PendingColumn {
  return { id: newId("col"), title, cards: [], note: [] };
}

function toSubitem(item: PendingSubitem): KanbanSubitem {
  return {
    id: item.id,
    text: item.text,
    done: item.done,
    children: item.children.map(toSubitem),
  };
}

function resetStack(stack: Array<PendingCard | PendingSubitem | undefined>): void {
  stack.length = 0;
}

function ensureRow(rows: PendingRow[], current: PendingRow | null): PendingRow {
  if (current) return current;
  const row = createPendingRow();
  rows.push(row);
  return row;
}

function ensureColumn(row: PendingRow, current: PendingColumn | null): PendingColumn {
  if (current) return current;
  const col = createPendingColumn();
  row.columns.push(col);
  return col;
}

export function parseMarkdown(md: string): KanbanBoard {
  const lines = md.split("\n");
  const preamble: string[] = [];
  const rows: PendingRow[] = [];
  const stack: Array<PendingCard | PendingSubitem | undefined> = [];
  let curRow: PendingRow | null = null;
  let curCol: PendingColumn | null = null;
  let inFence = false;

  for (const raw of lines) {
    if (FENCE_RE.test(raw)) inFence = !inFence;

    if (!inFence) {
      const rowMatch = raw.match(ROW_RE);
      if (rowMatch && !raw.startsWith("##")) {
        curRow = createPendingRow((rowMatch[1] ?? "").trim());
        rows.push(curRow);
        curCol = null;
        resetStack(stack);
        continue;
      }

      const colMatch = raw.match(COLUMN_RE);
      if (colMatch) {
        curRow = ensureRow(rows, curRow);
        curCol = createPendingColumn((colMatch[1] ?? "").trim());
        curRow.columns.push(curCol);
        resetStack(stack);
        continue;
      }

      const listMatch = raw.match(LIST_RE);
      if (listMatch) {
        curRow = ensureRow(rows, curRow);
        curCol = ensureColumn(curRow, curCol);

        const depth = indentDepth(listMatch[1]);
        const item = {
          id: newId(depth === 0 ? "card" : "sub"),
          done: Boolean(listMatch[2] && listMatch[2].toLowerCase() === "x"),
          text: listMatch[3].trim(),
          children: [],
        };

        if (depth === 0) {
          curCol.cards.push(item);
          stack[0] = item;
          stack.length = 1;
          continue;
        }

        const parent = stack[depth - 1];
        if (!parent) {
          curCol.note.push(raw);
          continue;
        }

        parent.children.push(item);
        stack[depth] = item;
        stack.length = depth + 1;
        continue;
      }
    }

    resetStack(stack);
    if (curCol) {
      curCol.note.push(raw);
    } else if (curRow) {
      curRow.preface.push(raw);
    } else {
      preamble.push(raw);
    }
  }

  return {
    preamble: normalizeTextLines(preamble),
    rows: rows.map((row) => ({
      id: row.id,
      title: row.title,
      preface: normalizeTextLines(row.preface),
      columns: row.columns.map((col) => ({
        id: col.id,
        title: col.title,
        note: normalizeTextLines(col.note),
        cards: col.cards.map((card) => ({
          id: card.id,
          text: card.text,
          done: card.done,
          children: card.children.map(toSubitem),
        })),
      })),
    })),
  };
}
