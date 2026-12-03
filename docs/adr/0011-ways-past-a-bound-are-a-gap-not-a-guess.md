---
status: accepted
---

# Ways past a bound are an evidence gap, not a guess

A surface judges a name at its entry file, found on each way the name came through re-exports, and a way passes no module twice. Modules that re-export each other densely make the ways grow as the factorial of their number, so `check` never finished on a 1.5k-file Rust workspace ([#263](https://github.com/mokevnin/easement/issues/263)). No exact bounded search is known for "some way passes a third component and enters by an open file", so listing stops at a bound:

1. **Prune first.** A module from which no chain of internal dependencies reaches the file of the name is never followed. This is exact and fixes the reported repro.
2. **List within a fixed bound.** Listing the ways of one written name takes at most 10,000 steps. The bound is a constant, not a config key, and it counts steps, not time, so a verdict is the same on every machine.
3. **Past the bound, judge nothing and say so.** The dependency keeps no ways, so no surface closes it by a re-export, and `check` reports an `unlisted_ways` evidence gap at the import when its ends are different components. The gap leaves a rule unjudged and hides no dependency. A violation of the dependency is still raised, with the lines easement knows.
4. **The gap cannot be accepted.** It is a limit of easement, not a decision about the code (ADR-0010). Untangling the re-exports removes it.

## Considered options

- **Approximate past the bound with a graph of re-export lines** (#264's fallback). Rejected because a way through a cycle is no way: it can add a third component the name never needs, or stop a way that goes on. A gate that raises a violation that is not there sends an agent to fix code that is right, and one that hides a real violation gives a clean verdict over it. A gap tells the agent what was not judged.
- **No bound.** Rejected because `check` does not finish, and `--cache-only` does not help: the ways are listed on every run.
- **A configurable bound.** Rejected because raising it until `check` hangs again is the only thing it allows.
