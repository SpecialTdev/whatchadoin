import { invoke, isTauri } from "@tauri-apps/api/core";
import { newColumn, newRow, parseMarkdown, type KanbanBoard } from "./kanban";

type WorkspaceSource =
  | { kind: "board"; data: KanbanBoard }
  | { kind: "legacy"; data: string }
  | { kind: "missing" };

let loading: Promise<KanbanBoard> | undefined;

export function loadWorkspace(): Promise<KanbanBoard> {
  loading ??= readWorkspace().finally(() => { loading = undefined; });
  return loading;
}

async function readWorkspace(): Promise<KanbanBoard> {
  if (!isTauri()) return createWorkspace();
  const source = await invoke<WorkspaceSource>("load_workspace");
  if (source.kind === "board") return source.data;
  const board = source.kind === "legacy" ? parseMarkdown(source.data) : createWorkspace();
  await saveWorkspace(board);
  return board;
}

function createWorkspace(): KanbanBoard {
  return { preamble: "", rows: [{ ...newRow(), columns: [newColumn("진행 중")] }] };
}

export async function saveWorkspace(board: KanbanBoard): Promise<void> {
  if (isTauri()) await invoke("save_workspace", { board });
}
