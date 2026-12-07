import type { CommandResult } from "@desktop-asr/contract";

/**
 * Save → SaveLocationRequired ならパス入力へ進む（APP-06）。
 */
export async function runSaveFlow(options: {
  runSave: () => Promise<CommandResult>;
  askPath: () => Promise<string | null>;
  runSaveAs: (path: string) => Promise<CommandResult>;
}): Promise<CommandResult> {
  const first = await options.runSave();
  if (
    first.status !== "rejected" ||
    first.code !== "SaveLocationRequired"
  ) {
    return first;
  }
  const path = await options.askPath();
  if (!path) return first;
  return options.runSaveAs(path);
}
