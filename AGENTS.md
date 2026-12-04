# Elvora project instructions

## Multi-agent workflow

Every task must use multiple subagents. The main agent still owns the final result, the final diff and the final verification.

### Roles and the agents that fill them

The Elvora roles are defined as briefs in `.cursor/agents/`. A runtime may expose them as named subagents directly; this runtime exposes only `freebuff-projects-subagent`, `researcher-web` and `freebuff-auditor`, so each role is filled by the closest one of those, briefed with the matching file.

| Role | Agent used here | Role brief |
| --- | --- | --- |
| Plan | `freebuff-projects-subagent` | `.cursor/agents/task-planner.md` |
| Explore | `freebuff-projects-subagent` | `.cursor/agents/codebase-explorer.md` |
| Implement (Swift / general) | `freebuff-projects-subagent` | `.cursor/agents/swift-implementer.md` |
| Rust unlocker and its Swift bridge | `freebuff-projects-subagent`, then a `freebuff-auditor` pass | `.cursor/agents/rust-backend-reviewer.md` |
| Verify: focused builds and tests | `freebuff-projects-subagent` | `.cursor/agents/test-runner.md` |
| Verify: bundle, signing, resources, launch | `freebuff-projects-subagent` | `.cursor/agents/launcher-verifier.md` |
| Review the final diff | `freebuff-auditor` | `.cursor/agents/change-reviewer.md` |
| Clean up (only when asked) | `freebuff-projects-subagent` | `.cursor/agents/build-cleaner.md` |
| External docs and API research | `researcher-web` | — |

Default pipeline: plan + explore → implement → verify → review, then cleanup only when asked.

1. **Plan and explore first.** Run the Plan and Explore roles in parallel at the start of every task, each with its brief path in the prompt.
2. **Split the work.** One agent per independent implementation workstream, with explicit files and expected output, and never two agents editing the same file. Add the Rust unlocker pass for changes under `elvora-launcher/rust/unlocker` or `RustUnlocker.swift`.
3. **Verify after edits.** Run the focused build or tests and check the reported commands and exit statuses; use the bundle verification role when the app bundle, signing, resources or launch flow changed.
4. **Review before finishing.** Run the Review role on the final diff.
5. **Clean up only when asked.** Use the cleanup role for stale build artifacts or when cleanup is part of the task.

Scale the number of agents to the task, but never use fewer than two. For a question, use Plan and Explore; for a code change, add implementation, verification and review. Run independent agents in parallel and give each one a focused prompt with explicit files, scope and expected output.

Do not skip verification because a role's named agent is unavailable: fill the role with the closest agent in the table above and keep the planning, implementation, verification and review separation.

Subagents must never modify game dumps, `.Elvora` stores, saves, profiles or unrelated user data. The main agent must independently check the result; a subagent report is evidence, not a substitute for verification.
