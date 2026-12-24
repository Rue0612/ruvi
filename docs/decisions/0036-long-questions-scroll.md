# 0036. Long questions scroll, and are answered after their last line

Accepted, 2026-12-24

**Decision:** a question that doesn't fit in Ruvi's dialog scrolls with the keys that move, one line at a time, and says which lines are on the screen.
- **No answer works until every line was on the screen.** The answers are dimmed until then. Cancelling always works.
- Only lines a frame drew count, so keys typed faster than the screen can't skip any. A new width wraps the question again, so it starts over.
- A window with no room for one line of the question and every answer says so, and takes no answer.
- It's the same for every dialog: folder trust, reviews and plugins.

**Why:** you should be able to read all of what you allow, on any window size.

**Rejected:**
- Only mark the question as cut: you could still allow something you didn't read.
- Block only the answers that allow something: a plugin names its answers, so Ruvi can't tell which ones do.
- A key of its own for scrolling: the keys that move already do nothing useful before the answers work.
