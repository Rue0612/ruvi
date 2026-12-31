//! Serves the `ui/input/*` calls of plugins (decisions 0022 and 0141).

use ruvi_core::editor::EditorState;
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{
    UiInputOpenParams, UiInputRefParams, UiInputRestoreParams, UiInputStatusParams,
    UiInputSubjectParams, methods,
};
use serde_json::Value;

use super::host_ui::PluginUi;
use super::{take_params, to_value};

impl PluginUi {
    /// Serves `method`, one of the calls about a text box.
    pub(super) fn serve_input(
        &mut self,
        plugin: &str,
        method: &str,
        params: Value,
        editor: &mut EditorState,
    ) -> Result<Value, ResponseError> {
        match method {
            methods::UI_INPUT_OPEN => {
                let params = take_params::<UiInputOpenParams>(params)?;
                return self
                    .open_input(editor, plugin, params)
                    .map(|opened| to_value(&opened));
            }
            methods::UI_INPUT_RESTORE => {
                let params = take_params::<UiInputRestoreParams>(params)?;
                self.docked.restore(plugin, &params)?;
            }
            methods::UI_INPUT_SUBJECT => {
                let params = take_params::<UiInputSubjectParams>(params)?;
                self.docked.set_subject(editor, plugin, params)?;
            }
            methods::UI_INPUT_STATUS => {
                let params = take_params::<UiInputStatusParams>(params)?;
                self.docked.set_status(plugin, params)?;
            }
            _ => {
                let params = take_params::<UiInputRefParams>(params)?;
                self.docked.close(editor, plugin, params.input)?;
            }
        }
        Ok(Value::Null)
    }
}
