//! Real-time text streams for plugins: `editor/stream/open`, `write` and
//! `close` (see `:help plugin-api`, decision 0003).
//!
//! A stream owns a range of a buffer, tracked by an extmark, so it keeps its
//! place while the user (or another plugin) edits elsewhere: a write needs
//! no buffer version and never fails because the text moved. Writes are
//! queued and applied by [`Streams::flush`], once per screen update, as one
//! insertion per stream. All writes of a stream join one undo step, so a
//! single `u` removes the whole answer.

use std::collections::BTreeMap;

use ruvi_core::coords::ByteIdx;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::extmarks::{ExtmarkId, NamespaceId};
use ruvi_core::tx::{ChangeSet, Edit, Gravity, TxOrigin, UndoGroupId};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    StreamCloseParams, StreamOpenParams, StreamOpenResult, StreamRef, StreamWriteParams,
};

use super::editor;

/// Extmark namespace of stream ranges. Nothing draws it.
const STREAM_NAMESPACE: NamespaceId = NamespaceId(0x5354_524d);

/// Most streams one plugin may have open at once.
pub const MAX_STREAMS_PER_PLUGIN: usize = 16;

/// One open stream.
#[derive(Debug)]
struct Stream {
    plugin: String,
    buffer: BufferId,
    /// Range the stream wrote: start sticks left, end follows each write.
    mark: ExtmarkId,
    group: UndoGroupId,
    /// Text written since the last flush.
    pending: String,
}

/// The open streams of every plugin.
#[derive(Debug, Default)]
pub struct Streams {
    open: BTreeMap<StreamRef, Stream>,
    next: u64,
}

fn invalid(message: impl Into<String>) -> ResponseError {
    ResponseError::new(error_codes::INVALID_PARAMS, message)
}

fn gone(stream: StreamRef) -> ResponseError {
    invalid(format!(
        "no stream {}: it was closed, its buffer was closed, or the plugin restarted",
        stream.0
    ))
}

impl Streams {
    /// Whether no stream is open.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    /// Whether some stream has text waiting for [`Streams::flush`].
    #[must_use]
    pub fn has_pending(&self) -> bool {
        self.open.values().any(|s| !s.pending.is_empty())
    }

    /// `editor/stream/open`.
    ///
    /// # Errors
    /// `INVALID_PARAMS` for an unknown buffer, a position outside the text,
    /// or too many open streams.
    pub fn open(
        &mut self,
        editor: &mut EditorState,
        plugin: &str,
        params: StreamOpenParams,
    ) -> Result<StreamOpenResult, ResponseError> {
        let owned = self.open.values().filter(|s| s.plugin == plugin).count();
        if owned >= MAX_STREAMS_PER_PLUGIN {
            return Err(invalid(format!(
                "at most {MAX_STREAMS_PER_PLUGIN} open streams per plugin"
            )));
        }
        let buffer = BufferId(params.buffer.0);
        let buf = editor
            .buffer_mut(buffer)
            .ok_or_else(|| invalid(format!("no buffer {}", params.buffer.0)))?;
        let at = editor::byte_at(buf, params.at).map_err(invalid)?;
        let mark = buf.extmarks_mut().add(
            STREAM_NAMESPACE,
            ByteIdx(at),
            Some(ByteIdx(at)),
            Gravity::Left,
            Gravity::Right,
            None,
            None,
        );
        let group = buf.next_undo_group_id();
        self.next += 1;
        let stream = StreamRef(self.next);
        self.open.insert(
            stream,
            Stream {
                plugin: plugin.to_owned(),
                buffer,
                mark,
                group,
                pending: String::new(),
            },
        );
        Ok(StreamOpenResult { stream })
    }

    /// `editor/stream/write`: queues `text` for the next [`Streams::flush`].
    ///
    /// # Errors
    /// `INVALID_PARAMS` when the stream is not open or is another plugin's.
    pub fn write(&mut self, plugin: &str, params: &StreamWriteParams) -> Result<(), ResponseError> {
        let stream = self.owned(plugin, params.stream)?;
        stream.pending.push_str(&params.text);
        Ok(())
    }

    /// `editor/stream/close`: writes what is still queued, then ends the
    /// stream. With `cancel`, removes everything the stream wrote (in the
    /// same undo step, so the buffer's history shows no trace of it).
    ///
    /// # Errors
    /// `INVALID_PARAMS` when the stream is not open or is another plugin's;
    /// `REQUEST_FAILED` when the buffer refuses the change.
    pub fn close(
        &mut self,
        editor: &mut EditorState,
        plugin: &str,
        params: StreamCloseParams,
    ) -> Result<(), ResponseError> {
        self.owned(plugin, params.stream)?;
        let result = self.flush_one(editor, params.stream);
        let Some(stream) = self.open.remove(&params.stream) else {
            return result;
        };
        result?;
        let range = editor.buffer_mut(stream.buffer).and_then(|buf| {
            let mark = buf.extmarks_mut().remove(stream.mark)?;
            Some((mark.start, mark.end.unwrap_or(mark.start)))
        });
        if params.cancel
            && let Some((start, end)) = range
            && start < end
        {
            let changes = editor
                .buffer(stream.buffer)
                .and_then(|buf| ChangeSet::single(Edit::new(start, end, ""), buf.rope()).ok())
                .ok_or_else(|| gone(params.stream))?;
            editor::commit_with(
                editor,
                stream.buffer,
                changes,
                (TxOrigin::InsertGroup, Some(stream.group)),
                EditorState::commit_scratch,
            )?;
        }
        Ok(())
    }

    /// Applies every stream's queued text, one insertion per stream.
    /// Returns, per stream that had text, whether it was written.
    pub fn flush(
        &mut self,
        editor: &mut EditorState,
    ) -> BTreeMap<StreamRef, Result<(), ResponseError>> {
        let waiting: Vec<StreamRef> = self
            .open
            .iter()
            .filter(|(_, s)| !s.pending.is_empty())
            .map(|(id, _)| *id)
            .collect();
        waiting
            .into_iter()
            .map(|id| (id, self.flush_one(editor, id)))
            .collect()
    }

    /// Ends the streams whose buffer is closed or whose plugin is no longer
    /// running (`running` says which are). Their text stays.
    pub fn retain(&mut self, editor: &mut EditorState, running: impl Fn(&str) -> bool) {
        self.open.retain(|_, stream| {
            let Some(buf) = editor.buffer_mut(stream.buffer) else {
                return false;
            };
            if running(&stream.plugin) {
                return true;
            }
            buf.extmarks_mut().remove(stream.mark);
            false
        });
    }

    fn owned(&mut self, plugin: &str, id: StreamRef) -> Result<&mut Stream, ResponseError> {
        match self.open.get_mut(&id) {
            Some(stream) if stream.plugin == plugin => Ok(stream),
            _ => Err(gone(id)),
        }
    }

    fn flush_one(&mut self, editor: &mut EditorState, id: StreamRef) -> Result<(), ResponseError> {
        let Some(stream) = self.open.get_mut(&id) else {
            return Err(gone(id));
        };
        if stream.pending.is_empty() {
            return Ok(());
        }
        let text = std::mem::take(&mut stream.pending);
        let (buffer, group) = (stream.buffer, stream.group);
        let changes = editor.buffer(buffer).and_then(|buf| {
            let mark = buf.extmarks().get(stream.mark)?;
            let end = mark.end.unwrap_or(mark.start);
            ChangeSet::single(Edit::new(end, end, text), buf.rope()).ok()
        });
        let Some(changes) = changes else {
            self.open.remove(&id);
            return Err(gone(id));
        };
        editor::commit_with(
            editor,
            buffer,
            changes,
            (TxOrigin::InsertGroup, Some(group)),
            EditorState::commit_scratch,
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruvi_protocols::plugin::{BufferRef, Position};

    fn open_buffer(text: &str) -> (EditorState, BufferId) {
        let mut editor = EditorState::new();
        let id = editor.open_text(text, None);
        editor.switch_buffer(id);
        (editor, id)
    }

    fn content(editor: &EditorState, id: BufferId) -> String {
        editor.buffer(id).unwrap().rope().to_string()
    }

    fn start(streams: &mut Streams, editor: &mut EditorState, id: BufferId) -> StreamRef {
        streams
            .open(
                editor,
                "ai",
                StreamOpenParams {
                    buffer: BufferRef(id.0),
                    at: Position { line: 1, col: 0 },
                },
            )
            .unwrap()
            .stream
    }

    fn write(streams: &mut Streams, stream: StreamRef, text: &str) {
        streams
            .write(
                "ai",
                &StreamWriteParams {
                    stream,
                    text: text.to_owned(),
                },
            )
            .unwrap();
    }

    fn close(streams: &mut Streams, editor: &mut EditorState, stream: StreamRef, cancel: bool) {
        streams
            .close(editor, "ai", StreamCloseParams { stream, cancel })
            .unwrap();
    }

    // Why: writes are queued and land together, once per screen update.
    #[test]
    fn writes_wait_for_the_flush_and_land_in_order() {
        let (mut editor, id) = open_buffer("a\nb\n");
        let mut streams = Streams::default();
        let s = start(&mut streams, &mut editor, id);
        write(&mut streams, s, "fn ");
        write(&mut streams, s, "x()\n");
        assert_eq!(content(&editor, id), "a\nb\n", "nothing before the flush");
        assert!(streams.has_pending());
        let results = streams.flush(&mut editor);
        assert!(results[&s].is_ok());
        assert_eq!(content(&editor, id), "a\nfn x()\nb\n");
        assert!(!streams.has_pending());
    }

    // Why: the stream must keep its place while the user types elsewhere,
    // and need no version: this is what makes concurrent agents safe.
    #[test]
    fn the_stream_follows_edits_made_before_it() {
        let (mut editor, id) = open_buffer("a\nb\n");
        let mut streams = Streams::default();
        let s = start(&mut streams, &mut editor, id);
        write(&mut streams, s, "1");
        streams.flush(&mut editor);
        // The user types at the start of the buffer.
        let rope = editor.buffer(id).unwrap().rope().clone();
        let changes = ChangeSet::single(Edit::new(ByteIdx(0), ByteIdx(0), "zz"), &rope).unwrap();
        editor::commit(&mut editor, id, changes, TxOrigin::User, None).unwrap();
        write(&mut streams, s, "2");
        streams.flush(&mut editor);
        assert_eq!(content(&editor, id), "zza\n12b\n");
    }

    // Why: the whole answer is one undo step, however many writes it took.
    #[test]
    fn one_undo_removes_the_whole_stream() {
        let (mut editor, id) = open_buffer("a\nb\n");
        let mut streams = Streams::default();
        let s = start(&mut streams, &mut editor, id);
        for piece in ["one ", "two ", "three\n"] {
            write(&mut streams, s, piece);
            streams.flush(&mut editor);
        }
        close(&mut streams, &mut editor, s, false);
        assert_eq!(content(&editor, id), "a\none two three\nb\n");
        editor.undo_active().unwrap();
        assert_eq!(content(&editor, id), "a\nb\n");
    }

    // Why: close writes what is still queued; cancel removes it all.
    #[test]
    fn close_flushes_and_cancel_removes_everything() {
        let (mut editor, id) = open_buffer("a\nb\n");
        let mut streams = Streams::default();
        let s = start(&mut streams, &mut editor, id);
        write(&mut streams, s, "kept");
        close(&mut streams, &mut editor, s, false);
        assert_eq!(content(&editor, id), "a\nkeptb\n");

        let s = start(&mut streams, &mut editor, id);
        write(&mut streams, s, "x");
        streams.flush(&mut editor);
        write(&mut streams, s, "y");
        close(&mut streams, &mut editor, s, true);
        assert_eq!(content(&editor, id), "a\nkeptb\n");
        assert!(streams.is_empty());
    }

    // Why: two agents writing at once must not mix their text.
    #[test]
    fn two_streams_write_side_by_side() {
        let (mut editor, id) = open_buffer("a\nb\n");
        let mut streams = Streams::default();
        let first = start(&mut streams, &mut editor, id);
        let second = streams
            .open(
                &mut editor,
                "ai",
                StreamOpenParams {
                    buffer: BufferRef(id.0),
                    at: Position { line: 2, col: 0 },
                },
            )
            .unwrap()
            .stream;
        for _ in 0..3 {
            write(&mut streams, first, "1");
            write(&mut streams, second, "2");
            streams.flush(&mut editor);
        }
        assert_eq!(content(&editor, id), "a\n111b\n222");
    }

    // Why: a plugin may only touch its own streams.
    #[test]
    fn another_plugin_cannot_write_or_close_a_stream() {
        let (mut editor, id) = open_buffer("a\n");
        let mut streams = Streams::default();
        let s = start(&mut streams, &mut editor, id);
        let write = StreamWriteParams {
            stream: s,
            text: "x".to_owned(),
        };
        assert!(streams.write("other", &write).is_err());
        let close = StreamCloseParams {
            stream: s,
            cancel: true,
        };
        assert!(streams.close(&mut editor, "other", close).is_err());
        assert!(!streams.is_empty());
    }

    // Why: a crashed plugin or a closed buffer ends the stream; later writes
    // get a clear error instead of landing somewhere unexpected.
    #[test]
    fn streams_end_with_their_plugin_or_buffer() {
        let (mut editor, id) = open_buffer("a\n");
        let mut streams = Streams::default();
        let s = start(&mut streams, &mut editor, id);
        streams.retain(&mut editor, |_| true);
        assert!(!streams.is_empty());
        streams.retain(&mut editor, |_| false);
        assert!(streams.is_empty());
        let err = streams
            .write(
                "ai",
                &StreamWriteParams {
                    stream: s,
                    text: "x".to_owned(),
                },
            )
            .unwrap_err();
        assert_eq!(err.code, error_codes::INVALID_PARAMS);
    }

    // Why: a plugin that forgets to close streams cannot pile up marks.
    #[test]
    fn open_streams_per_plugin_are_capped() {
        let (mut editor, id) = open_buffer("a\nb\n");
        let mut streams = Streams::default();
        for _ in 0..MAX_STREAMS_PER_PLUGIN {
            start(&mut streams, &mut editor, id);
        }
        let more = streams.open(
            &mut editor,
            "ai",
            StreamOpenParams {
                buffer: BufferRef(id.0),
                at: Position { line: 0, col: 0 },
            },
        );
        assert!(more.is_err());
    }
}
