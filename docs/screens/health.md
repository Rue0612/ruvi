# What doesn't work (`:checkhealth`)

A read-only tab that says what doesn't work in Ruvi and how to fix it. Pictures: Ruvi 0.4.0, the `catppuccin-mocha` theme, 100×28 cells, in a terminal window frame.

## What it is for

To find out why something is missing, such as colors or completion, without knowing which part of Ruvi does it.

## States

### Something to fix

How many problems there are, then each one, errors before warnings: what is wrong, what you go without, and the command that fixes it. What works is folded below, one line for each part.

![A server that stopped and a missing program](https://raw.githubusercontent.com/Rue0612/ruvi-media/7772e43430a13f13cecd91bc528b7e824dd01443/ruvi/health/problems.png)

### A part opened

![The programs Ruvi uses](https://raw.githubusercontent.com/Rue0612/ruvi-media/7772e43430a13f13cecd91bc528b7e824dd01443/ruvi/health/part-open.png)

A missing `gpgv` (checks signatures) or `codelldb` (the debugger) is a warning too:

![Warnings of missing programs](https://raw.githubusercontent.com/Rue0612/ruvi-media/ce38df80c0ee456fa45d5a664a15d40419ad27c6/ruvi/stitch-round-2026-12-31/586-checkhealth-antes-depois.png)

The language of an open file that isn't installed is one too ([decision 0147](../decisions/0147-a-missing-language-is-said-with-its-command.md)):

![A language that isn't installed](https://raw.githubusercontent.com/Rue0612/ruvi-media/20a40c270f650459481c3ac82a611064267d8c37/ruvi/missing-language/checkhealth.png)

With nothing to fix, the first line is `No problems found` and only the parts follow.

## Actions

The keys of any read-only file. `za` opens and closes a part, and so does a click on its arrow. The view shows the moment it was opened: `:checkhealth` again looks again.

## Colors

| Part | Theme key |
| --- | --- |
| `✗` of an error | `tag_error` |
| `▲` of a warning | `type` |
| `✓` | `string` |
| Commands | `raw` |
| `All good` | `heading` |
| Details | `punctuation` |

## Idea or terminal

**Keep:** problems first, each with its fix; a mark besides the color; details in one column.

**Only the terminal:** the parts are folds of a text.

## Choices

- Problems first, not one list by part: Rue picked it from two drawings.
- It starts no program and uses no network, so it is quick and safe in any project. It can't see a program that is there but broken.
- It doesn't name the system's package manager: Ruvi can't know which one you use.

## Not built yet

- Checks of plugins' own needs. A plugin only says whether it runs.
