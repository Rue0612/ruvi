# 0081. Ruvi writes its own log

Accepted, 2026-12-28.

**Decision:**
- The code logs with the `log` macros. `ruvi/src/config/log_file.rs` writes `ruvi.log`; only that file knows where it goes.
- One record is one line: the time in UTC, the level, the target and the text. What a record holds is written inside that text, not in fields of its own.
- Every character `visible_text::is_invisible` names is written as its code, in the target and the text.
- Only records of Ruvi's own targets are written, so a library can't log what the user types or copies.
- `RUVI_LOG` takes levels and targets.

**Why:** Ruvi used `tracing` without spans, only to write lines to a file. `log` was already in the build for other libraries, so `tracing`, `tracing-subscriber` and the packages under them leave it.

**Limits:** `RUVI_LOG` no longer filters by span or field, and Ruvi records neither.

**Rejected:**
- Keep `tracing` and `tracing-subscriber`: eight more packages for spans Ruvi doesn't use.
- `env_logger`, `flexi_logger` or `simplelog`: one more library for one short file.
