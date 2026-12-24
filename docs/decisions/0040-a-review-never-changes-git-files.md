# 0040. A review never changes Git's own files

Accepted, 2026-12-24

**Decision:** `review/propose` refuses, with `-32010`, any change to a `.git` or to a file inside a Git directory. One such change refuses the whole review, so no tab opens.
- **By path or by buffer:** links and `..` are followed first, and the path of an open buffer is checked too, even when the change names another path.
- **Every spelling, on every system:** upper and lower case, Windows endings and short names (`.git.`, `git~1`), and the characters macOS ignores.
- **Other names:** a folder that Git would take for a repository counts under any name, such as a bare one. A worktree kept inside one doesn't count.
- **Links that lead nowhere** are refused, since saving could create their target.

**Why:** settings and hooks in a Git directory name programs that Git runs at the next command, and no review of code needs to change them.

**Rejected:**
- Ask before applying, as for a build script (decision 0038): those files are part of a project, and these are not.
- Drop only those changes: the plugin would believe that all of its proposal is under review.
- Check only for the name `.git`: links, other systems' spellings and separate Git directories pass.
