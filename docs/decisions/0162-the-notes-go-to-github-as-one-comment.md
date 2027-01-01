# 0162. The notes go to GitHub as one comment

Accepted, 2026-12-28. Adds to [0090](./0090-read-a-pull-request-on-the-map.md) and [0161](./0161-a-plugin-opens-the-pull-request.md).

**Decision:** at the end of reading a pull request, the user can send their notes as one comment. The plugin with `pull-requests` sends it.
- **Only a comment.** Ruvi has no message that approves, asks for changes or merges, and the answers of a reading never leave as one. `y` and `n` stay notes.
- **All of it shows first.** A question has the repository, the number, the plugin and every line of the comment, and starts on going back. What the user saw is what the plugin gets.
- **`pull-request/comment`,** with the repository, the number and the text. The permission is the one of 0161, and two plugins with it mean that nobody sends. The plugin gets no code, but now it learns the notes, and the paths and lines in them.
- **The same notes don't go twice** while Ruvi is open. After an error they can, and the message says to look at the page first, because a late answer can be a comment that arrived.
- **Ruvi makes the address** of the comment from the repository, the number and the id.
- **A path is always code in the comment.** The author of the pull request chose it, so it could hold a link or a mention.
- **Nothing is kept on disk.**

**Why:** the user reads many pull requests a day, and copied the notes by hand into a page. The sign-in stays in the plugin's sandbox.

**Limits:**
- A plugin that lies can say that it sent the comment, or change it. It could do so with any pull request since 0161.
- GitHub's permission to write a pull request also lets a token approve one. Ruvi never asks for it, and the plugin has no such call.
- The comment is on the whole pull request, not beside the lines.

**Rejected:**
- A review with comments beside the lines: it uses the call that also approves, and a line that moved refuses all of it.
- Send each note when it is written: the user couldn't change their mind, and the author would get many messages.
- Send at once, without the question: a comment is public and others get an e-mail of it.
