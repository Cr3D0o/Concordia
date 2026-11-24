# Concordia project instructions

## Multi-agent workflow

Every task must use multiple subagents. The main agent still owns the final result, the final diff and the final verification.

Default pipeline:

1. **Plan and explore first.** Spawn `task-planner` and `codebase-explorer` in parallel at the start of every task.
2. **Split the work.** Give each independent implementation workstream its own `swift-implementer`. Use `rust-backend-reviewer` for changes under `concordia-launcher/rust/unlocker` and its Swift bridge.
3. **Verify after edits.** Spawn `test-runner` for focused builds and tests. Use `launcher-verifier` when the app bundle, signing, resources or launch flow changed.
4. **Review before finishing.** Spawn `change-reviewer` to inspect the final diff for correctness, regressions, concurrency, data safety and missing tests.
5. **Clean up only when asked.** Use `build-cleaner` for stale build artifacts or when cleanup is part of the task.

Scale the number of agents to the task, but never use fewer than two. For a question, use the planner and explorer; for a code change, add implementation, verification and review. Run independent agents in parallel and give each one a focused prompt with explicit files, scope and expected output.

If a named project subagent is not exposed by the current runtime, use the closest available agent for that role and keep the same separation of planning, implementation, verification and review. Do not skip verification because a named agent is unavailable.

Subagents must never modify game dumps, `.Concordia` stores, saves, profiles or unrelated user data. The main agent must independently check the result; a subagent report is evidence, not a substitute for verification.
