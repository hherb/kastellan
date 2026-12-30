---
name: nextsession
description: instructions what to do when resuming or starting a session
allowed-tools: Bash(git *), Bash(cargo test *), Bash(cargo build *), Bash(cargo clippy *), Bash(cargo fmt *), Bash(cargo run *), Bash(cargo doc *), Bash(cargo publish *), Bash(cargo install *), Bash(cargo uninstall *), Bash(cargo update *), Bash(cargo clean *), Bash(cargo new *), Bash(cargo init *), Bash(cargo check *), Bash(cargo search *)
---
read docs/devel/handovers/HANDOVER.md and follow the instructions. Ask me if you have any questions. Remember our general coding rules:
1. preference for pure functions in reusable modules over complex code
2. test driven development paradigm
3. understandable inline documentation even for junior contributors mandatory
4. Aiming at keeping code files under 500 lines of code wherever feasible; consider refactoring where possible when files getting too large
5. Avoid technical debt - if you find an error, fix it when possible, else lodge it as issue on github
6. all tests must pass before committing, unless explicit permission is given by me
7. Before you start working, make sure that HANDOVER.md and ROADMAP.md represent the current state of progress and are up to date. If not, update them before you start working.
8. Before every PR, update HANDOVER.md and ROADMAP.md, and prune HANDOVER.md in the same commit to under 60 KB (`wc -c`; 500 lines is not the measure, its lines run to 3 KB). Keep the newest session's section, `## Next TODO`, the newest test baseline row for each host and the warnings that still bind. Move the rest, whole, into an `archive/` snapshot and leave one line that names it. The header lists the last five PRs. Focus on what still needs to be done. If you are not sure how to do this, ask me.
9. when the task is completed, commit all, push, and open a PR to the main branch. Make sure to link the PR to the relevant issue on github if applicable and include a clear description of the changes made and any relevant context for reviewers. If you are not sure how to do this, ask me.
