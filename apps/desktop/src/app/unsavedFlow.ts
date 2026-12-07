import type { Command, CommandResult } from "@desktop-asr/contract";

export type UnsavedDecision = "cancel" | "discard";

/**
 * `UnsavedChanges` のとき確認し、破棄なら `discardUnsaved: true` で再送する。
 */
export async function runWithUnsavedConfirm(
  command: Command,
  run: (command: Command) => Promise<CommandResult>,
  confirm: () => Promise<UnsavedDecision>,
): Promise<CommandResult> {
  const first = await run(command);
  if (first.status !== "rejected" || first.code !== "UnsavedChanges") {
    return first;
  }
  const decision = await confirm();
  if (decision === "cancel") return first;
  return run({ ...command, discardUnsaved: true } as Command);
}
