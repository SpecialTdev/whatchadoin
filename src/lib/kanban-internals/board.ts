import type { CardDropTarget, KanbanBoard, KanbanCard, KanbanColumn, KanbanRow } from "./model";

const DEFAULT_ROW_TITLE = "Tasks";

export function newId(prefix: string): string {
  return `${prefix}-${crypto.randomUUID()}`;
}

export function moveCard(
  board: KanbanBoard,
  cardId: string,
  from: { rowId: string; colId: string },
  to: CardDropTarget,
): KanbanBoard {
  if (to.beforeCardId === cardId) return board;

  let moved: KanbanCard | undefined;
  let inserted = false;

  const strippedRows = board.rows.map((row) => {
    if (row.id !== from.rowId) return row;
    return {
      ...row,
      columns: row.columns.map((col) => {
        if (col.id !== from.colId) return col;
        moved = col.cards.find((card) => card.id === cardId);
        return { ...col, cards: col.cards.filter((card) => card.id !== cardId) };
      }),
    };
  });

  if (!moved) return board;

  const rows = strippedRows.map((row) => {
    if (row.id !== to.rowId) return row;
    return {
      ...row,
      columns: row.columns.map((col) => {
        if (col.id !== to.colId) return col;
        const cards = [...col.cards];
        const idx =
          to.beforeCardId === null
            ? cards.length
            : cards.findIndex((card) => card.id === to.beforeCardId);
        cards.splice(idx === -1 ? cards.length : idx, 0, moved!);
        inserted = true;
        return { ...col, cards };
      }),
    };
  });

  return inserted ? { ...board, rows } : board;
}

/** 빈 카드/컬럼/row 생성 헬퍼 */
export function newCard(text = ""): KanbanCard {
  return { id: newId("card"), text, done: false, children: [] };
}

export function newColumn(title = "새 컬럼"): KanbanColumn {
  return { id: newId("col"), title, cards: [], note: "" };
}

export function newRow(title = DEFAULT_ROW_TITLE): KanbanRow {
  return { id: newId("row"), title, columns: [], preface: "" };
}
