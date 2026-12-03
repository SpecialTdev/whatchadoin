import { expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { loadWorkspace } from "./workspace";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), isTauri: () => true }));

it("imports a legacy workspace once and reopens the saved objects with stable IDs", async () => {
  const ipc = vi.mocked(invoke);
  ipc.mockResolvedValueOnce({
    kind: "legacy",
    data: "# Work\n## 진행 중\n- [x] Parent\n  - [ ] Child",
  }).mockResolvedValueOnce(undefined);
  const [board, sameBoard] = await Promise.all([loadWorkspace(), loadWorkspace()]);
  expect(sameBoard).toBe(board);
  expect(ipc.mock.calls).toEqual([
    ["load_workspace"],
    ["save_workspace", { board }],
  ]);
  const card = board.rows[0].columns[0].cards[0];
  expect(card).toMatchObject({ text: "Parent", done: true, children: [{ text: "Child", done: false }] });
  expect(card.id).not.toBe(card.children[0].id);

  ipc.mockClear().mockResolvedValueOnce({ kind: "board", data: JSON.parse(JSON.stringify(board)) });
  expect(await loadWorkspace()).toEqual(board);
  expect(ipc.mock.calls).toEqual([["load_workspace"]]);
});
