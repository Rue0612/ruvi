# Screens

One page per screen of Ruvi, written so that the same screen can be built again in another front end, such as a graphical one. Today the terminal is the only one.

A page doesn't repeat what [`docs/decisions/`](../decisions/README.md) and `:help` say in full. It links to them and keeps what a front end needs: what is on the screen, its states, what you can do, and the colors.

| Screen | Page |
| --- | --- |
| Review of an agent's work | [review.md](review.md) |
| List of pull requests | [list-pull-requests.md](list-pull-requests.md) |
| Reading a pull request | [read-pull-request.md](read-pull-request.md) |

## What a page holds

1. **What it is for.**
2. **States,** each with a picture of the real screen.
3. **Actions,** by the name used in `config.toml`, with the default key.
4. **Colors,** by theme key. A front end never picks a color of its own.
5. **Idea or terminal.** What any front end must keep, and what only the terminal forces.
6. **Choices:** what was decided, and what was rejected, with links.
7. **Not built yet,** and known gaps.

## Keeping a page current

A pull request that changes a screen updates its page and replaces the pictures that changed. The pictures are in [`ruvi-media`](https://github.com/Rue0612/ruvi-media), like the ones of pull requests, linked by commit, so this repository doesn't grow with them.
