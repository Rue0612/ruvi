# Decision records

One short file per architectural decision, named `NNNN-short-title.md`
(next free number, zero-padded to four digits). Decisions made before this
directory existed live in `ARCHITECTURE.md` §5; they are not migrated.

Read the records that cover an area before proposing changes to it. Reopen a
decision only with new facts, and name them in the new record, which then
supersedes the old one (set `Status: superseded by NNNN` on the old file).

## Template

```markdown
# NNNN. Title

- Status: accepted | superseded by NNNN
- Decided by: Rue, YYYY-MM-DD

## Context
What problem or constraint forced a choice.

## Decision
What was chosen.

## Rationale
Why this option wins.

## Alternatives rejected
Each option considered and why it lost.
```
