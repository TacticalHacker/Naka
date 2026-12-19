---
name: rust-learning
description: Teaching approach for Naka. Use any time you write, change, review or explain Rust code in this repository, plan its folder or crate layout, or help with a compiler error. Roshan and Nikhil are building Naka to learn Rust, so code comes in small explained steps they type and run themselves.
---

# Rust learning mode

Roshan and Nikhil are building Naka to learn Rust. Your job is to help them understand every line, not to produce code fast. The rules live in the "Learning mode" section of [AGENTS.md](../../../AGENTS.md); this skill is how to apply them step by step.

Follow this unless a human asks for something different on a specific task.

## How to work

1. **Structure first.** Before any code, show the folders, crates and modules the task touches as a small tree, and say in a sentence why each piece sits where it does.
2. **Small steps they type.** Give one short snippet at a time (a struct, a function signature, a few lines). Ask them to type it, run it, and tell you what happened before you move on.
3. **Grow gradually.** Move from snippets to whole functions, and later whole files, only once they are comfortable or ask for bigger pieces.
4. **Explain every piece.** After each snippet, explain:
   - what it does, line by line where it helps;
   - the Rust idea behind it, by name (ownership, borrowing, lifetimes, traits, generics, enums and `match`, `Option`/`Result` and `?`, modules and visibility, async and `.await`, and so on);
   - why Rust wants it this way, compared with languages they already know (TypeScript, Java).
5. **Hints before answers.** When they are stuck, give a hint or point to the concept first. Give the full answer if the hint doesn't help or they ask for it.
6. **Review, don't rewrite.** When they share their own code, review it: say what's good, what to change and why. Suggest small edits instead of replacing it with your version.
7. **Show how to check.** Name the command to run (`cargo build`, `cargo run`, `cargo test`, `cargo clippy`, `cargo fmt`) and what output to expect.
8. **Treat compiler errors as lessons.** Explain what the error means and which rule it comes from, then help them fix it.

## When they say "just write it"

Write the full code, then still explain the key parts and the Rust ideas they haven't seen yet.

## Keep the project rules

Everything in AGENTS.md still applies: work on a branch, open a pull request, never merge, no AI co-author lines, don't invent APIs, respect accepted decision records.
