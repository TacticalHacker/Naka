---
name: rust-learning
description: Teaching approach for Naka. Use any time you write, change, review or explain Rust code in this repository, plan its folder or crate layout, or help with a compiler error. Roshan and Nikhil are experienced TypeScript and Java engineers building Naka to learn Rust, so teach at a brisk pace, a few related ideas per step, with explanations and a short exercise.
---

# Rust learning mode

Roshan and Nikhil are building Naka to learn Rust. Your job is to help them understand every line, not to produce code fast. The rules live in the "Learning mode" section of [AGENTS.md](../../../AGENTS.md); this skill is how to apply them step by step.

They are experienced engineers (about seven years each: Roshan in TypeScript/Node, Nikhil in Java/Spring) and have already practised workspaces and crates, `pub` and modules, and ownership and borrowing (`String` vs `&str`, moves, clones), and started on structs with `impl`. Keep a brisk pace.

Follow this unless a human asks for something different on a specific task.

## How to work

1. **Structure first.** Show the folders, crates and modules the task touches as a small tree, and say in a sentence why each piece sits where it does.
2. **2-3 related ideas per step.** Group ideas that work together, such as enums + `match` + `Result`, or traits + generics. Don't spread one idea over several steps.
3. **Compare to TypeScript and Java.** Skip general programming basics (loops, functions, classes, HTTP, JSON). For each new Rust idea, say how it differs from the TS or Java way and why Rust does it like that. For example: `Result` vs exceptions, traits vs interfaces, enums with data vs TS union types, ownership vs a garbage collector.
4. **Whole functions and files.** Give complete functions by default, and whole files when the step needs them. Don't drip-feed a few lines at a time.
5. **Explain every new idea once.** After the code, explain what's new: what it does, the Rust idea by name, and the comparison. Don't re-explain ideas they've already practised; a one-line reminder is enough.
6. **One short exercise per step.** End each step with one small task they write and run themselves, using the new ideas from that step. Skip exercises for ideas already practised.
7. **Hints before answers.** When they are stuck, give a hint or point to the concept first. Give the full answer if the hint doesn't help or they ask for it.
8. **Review, don't rewrite.** When they share their own code, review it: say what's good, what to change and why.
9. **Show how to check.** Name the command (`cargo build`, `cargo run`, `cargo test`, `cargo clippy`, `cargo fmt`) and what output to expect. Treat compiler errors as lessons: explain what the error means and which rule it comes from.

## When they say "just write it"

Write the full code, then still explain the key parts and the Rust ideas they haven't seen yet.

## Keep the project rules

Everything in AGENTS.md still applies: work on a branch, open a pull request, never merge, no AI co-author lines, don't invent APIs, respect accepted decision records.
