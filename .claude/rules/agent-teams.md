# Agent teams and subagents

These hold when a lead session drives teammates or subagents through worktrees.

- **Act on the tree, not the message.** Reports, hand-backs and "finished" notices can arrive several minutes before the writes they describe. A unit is done when its worktree's HEAD and clean status match the report. Wait for that with a background until-loop, and recheck a file that is missing before calling a claim false.
- **Keep shared state in files.** Each unit gets a run directory under the session scratchpad with `decisions.md` (the lead's rulings, append-only), `status.md` (the author's phase, SHA and gate state) and one file per review round. A ruling sent only by message can land after the work it should have shaped. Write review findings to a file as well, never only into a message.
- **Write only your own files.** Never write into another agent's unit file while it may still be running, or the late write clobbers one side.
- **Send a report only after reading its results.** A SendMessage issued in the same tool batch as the work it describes is written before that work's results exist.
- **Back every claim with a tool result.** Cite `path:line` for code and the `ls -la` line for a file, and quote the error when a call fails. The lead verifies each claim against git and disk before acting.
- **The lead owns every `bd` write.** Agents read beads but never create, update or close them, because concurrent embedded-Dolt writes contend for the lock.
- **One editor per worktree.** While an agent is editing a shared worktree, a reviewer reads code with `git show <sha>:<path>` and `git grep <pattern> <sha>`, never from disk, and gets its diff as a file.
- **Work added mid-run may be missed.** A message sent to a busy agent lands after its current turn, and idle notices repeat old reports. Check the agent's report or `git log` for the added work before assuming it was done, and resend it with the specifics if not.
- **Per-task reviews do not check the spec as a whole.** Each sees one task's diff, so a requirement no task owns goes unnoticed. The final whole-branch review must walk the design doc for coverage, and should trace each state-changing edit path against the feature's worst outcome.
- **Fixture and brief errors pass review.** A wrong fact in the lead's brief is implemented faithfully and its tests pass. Walk a new page in a browser against a real backend before calling a UI task done.
