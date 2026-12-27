#!/bin/sh
# Runs the tests inside the sandbox of a ruvi-harness agent. There, some tests
# cannot pass, because the sandbox refuses what they exercise. This skips them
# by name and says so. CI never runs this script, so it still runs every test.
#
# Usage:
#   ./scripts/agent-test.sh                 The whole workspace
#   ./scripts/agent-test.sh -p ruvi-modal   Any `cargo test` selection or filter
#
# A test belongs here only if it passes outside the sandbox and fails inside it
# for one of the reasons below. Fix any other failure.
# Names match as substrings, so `exec_grant` and `project_grants` also skip three
# unit tests that would pass.

set -eu

[ "$#" -gt 0 ] || set -- --workspace

# No terminal can be opened.
terminal="
pty_boot_emits_dec2026_frame1_and_clean_quit_exits_zero
pty_cli_existing_colon_filename_opens_without_splitting_coords
pty_cli_file_line_col_plus_line_and_literal_colon_filename
pty_confirm_prompt_discard_cancel_and_cquit_exit_code
pty_default_statusline_is_modern_style
pty_dirty_quit_shows_e37_and_cquit_exits_with_code_1
pty_extended_theme_fields_and_splitright_config
pty_file_tree_dir_launch_toggle_and_open_file
pty_file_tree_disabled_in_config_stays_closed
pty_help_opens_split_and_reports_e149
pty_kitty_alternate_keys_super_rejection_and_modifier_non_timeout
pty_leader_shows_key_hints_and_escape_closes_them
pty_mouse_click_after_tab_uses_display_columns
pty_mouse_click_breakindent_wide_graphemes_and_nowrap_horizontal_scroll
pty_mouse_click_on_wrapped_line_continuation_after_line_zero
pty_persistence_undofile_and_state_across_runs
pty_piped_stdin_with_non_utf8_opens_readonly_and_force_quits
pty_scrollbind_mouse_wheel_scrolls_hovered_and_sibling_panes
pty_search_and_substitute_inccommand_split
pty_splits_mouse_click_focus_and_visual_exit
pty_tabline_click_switches_tabs_and_exits_visual
pty_theme_cycle_missing_parent_and_malformed_config_fall_back_gracefully
pty_theme_inheritance_config_override_and_secure_log_permissions
pty_watcher_autoread_clean_reload_and_dirty_warning
pty_watcher_theme_hot_reload
a_killed_ruvi_offers_the_unsaved_changes_back
"
# No sandbox can be started inside the sandbox.
nested_sandbox="
sandbox_error_stops_the_plugin
a_sandboxed_plugin_runs_and_a_missing_sandbox_is_told_once
a_real_plugin_runs_inside_the_sandbox
exec_grant
files_outside_the_policy_are_denied
git_dir_stays_read_only
git_write_handles_a_bogus_git_file_and_missing_git
git_write_keeps_code_git_runs_read_only
git_write_keeps_the_users_other_worktrees_read_only
git_write_runs_a_harness_worktree_flow
git_write_with_project_write_keeps_code_read_only_under_bubblewrap
no_user_namespaces_inside_bubblewrap
project_grants
kernel_tls_cannot_be_turned_on
namespaces_and_mounts_are_refused
only_common_socket_families_exist
ordinary_programs_still_work
rarely_used_kernel_features_look_absent
"
# No TCP port can be opened, not even on localhost.
local_network="
a_change_of_the_list_applies_to_new_connections
a_site_that_cannot_be_reached_is_a_bad_gateway
an_allowed_site_is_tunnelled_both_ways
dropping_the_filter_removes_its_socket
removing_a_site_closes_its_open_tunnels
the_rest_is_answered_with_an_error_and_never_connected
tcp_is_blocked
nothing_goes_around_the_filter
only_a_listed_site_gets_through_the_filter
without_sites_there_is_no_proxy
site_gate::tests::the_socket_is_the_users_alone
"
# The temporary folder's path is too long for a Unix socket.
long_socket_path="
listen_local_
unix_sockets_outside_are_unreachable
"
# Programs written to the temporary folder cannot run, `gpg` cannot start its
# agent, `/proc/mounts` is hidden and process numbers are private.
other="
cargo_does_not_start_in_the_open_folder
a_changed_file_is_refused_and_the_installed_one_stays
only_the_makers_key_counts
the_list_of_another_version_is_refused
the_newest_signed_version_is_installed_and_never_an_older_one
os_trash_backend_deletes_into_isolated_xdg_trash
recovery_copy_is_stale_when_its_process_number_is_another_program
"

skips=""
for name in $terminal $nested_sandbox $local_network $long_socket_path $other; do
  skips="$skips --skip $name"
done

# Grammar tests lock a file in the cache folder, and the home is read-only.
export XDG_CACHE_HOME="${TMPDIR:-/tmp}/ruvi-test-cache"

echo "agent-test: skipping the tests the sandbox cannot run (see $0). CI runs them." >&2
# shellcheck disable=SC2086 # One word per skip.
exec cargo test --locked --offline --no-fail-fast "$@" -- $skips
