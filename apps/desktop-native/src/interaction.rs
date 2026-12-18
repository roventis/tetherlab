//! Pure keyboard-interaction logic for the native desktop: command-palette
//! filtering/selection, modal focus-trap ordering, global-shortcut gating,
//! and compile-time development-tool gating.
//!
//! Slint 1.19.1 limitations that shape this module (documented, not hidden):
//! - There is no API to query or restore the previously focused element, and
//!   no focus stack. The UI therefore tracks the last focused control by a
//!   stable `focus-id` string in a Slint global and asks the matching
//!   control to focus itself on modal close (see `ui/app.slint`).
//! - There is no `dialog` accessible role in Slint 1.19.1's
//!   `AccessibleRole` enum, so modals use the `groupbox` role with an
//!   accessible label/description instead of claiming dialog semantics.
//! - Tab traversal is not containable declaratively; each modal intercepts
//!   Tab/Backtab in a `capture-key-pressed` handler and cycles focus among
//!   its enumerated, enabled controls. [`focus_trap_next`] is the tested
//!   model of that cycle and must be kept in sync with the Slint handlers.

/// Development-only surfaces (seeded local accounts, local-dev-auth badge,
/// `npm run dev:api` hint, simulate-verified-test-webhook control, evidence
/// fixtures) exist only in debug builds or when the explicit, default-off
/// `dev-tools` cargo feature is enabled. A plain release build therefore
/// cannot expose seeded credentials or test payment approval, and the
/// dev-only strings below are not compiled into it at all.
pub const DEV_TOOLS_ENABLED: bool = cfg!(any(debug_assertions, feature = "dev-tools"));

#[cfg(any(debug_assertions, feature = "dev-tools"))]
pub mod dev_strings {
    pub const SEEDED_CARD_TITLE: &str = "Local development accounts";
    pub const SEEDED_DEMO_LINE: &str = "user@tetherlab.local";
    pub const SEEDED_ADMIN_LINE: &str = "admin@tetherlab.local";
    pub const SEEDED_CARD_NOTE: &str = "Seeded development accounts. Their passwords are set by the dev seed configuration (SEED_ADMIN_PASSWORD and friends) — use the values configured for your local API.";
    pub const LOCAL_AUTH_LABEL: &str = "Local dev auth";
    pub const CONFIG_ERROR_HINT: &str = " Start the local API (npm run dev:api) and reload.";
    pub const SIMULATE_WEBHOOK_LABEL: &str = "Run verified test webhook";
    pub const SUPPORT_LOCAL_NOTE: &str = "Opens your mail client (local build)";
    pub const VERSION_FALLBACK: &str = "Local development";
}

#[cfg(not(any(debug_assertions, feature = "dev-tools")))]
pub mod dev_strings {
    pub const SEEDED_CARD_TITLE: &str = "";
    pub const SEEDED_DEMO_LINE: &str = "";
    pub const SEEDED_ADMIN_LINE: &str = "";
    pub const SEEDED_CARD_NOTE: &str = "";
    pub const LOCAL_AUTH_LABEL: &str = "Local account";
    pub const CONFIG_ERROR_HINT: &str =
        " Check that the TETHERLAB service is running, then reload.";
    pub const SIMULATE_WEBHOOK_LABEL: &str = "";
    pub const SUPPORT_LOCAL_NOTE: &str = "Compose a message to support";
    pub const VERSION_FALLBACK: &str = "";
}

/// Indices of `labels` matching `query` (trimmed, case-insensitive substring),
/// preserving declaration order. An empty query matches everything.
pub fn palette_filter(labels: &[&str], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    labels
        .iter()
        .enumerate()
        .filter(|(_, label)| query.is_empty() || label.to_lowercase().contains(&query))
        .map(|(index, _)| index)
        .collect()
}

/// Selection index after the filtered list changes. Keeps the previously
/// selected route selected when it is still present; otherwise clamps the
/// previous index into range. Returns -1 when nothing matches, so Enter on
/// an empty palette is a no-op rather than activating a stale row.
pub fn palette_selection_after_filter(
    previous_selected_id: Option<&str>,
    previous_index: i32,
    filtered_ids: &[&str],
) -> i32 {
    if filtered_ids.is_empty() {
        return -1;
    }
    if let Some(id) = previous_selected_id {
        if let Some(position) = filtered_ids.iter().position(|candidate| *candidate == id) {
            return position as i32;
        }
    }
    previous_index.clamp(0, filtered_ids.len() as i32 - 1)
}

/// Move the palette selection by `delta`, wrapping at both ends. Returns -1
/// for an empty list; a stale/out-of-range current index is normalised first.
pub fn palette_move_selection(current: i32, len: usize, delta: i32) -> i32 {
    if len == 0 {
        return -1;
    }
    let len = len as i32;
    let current = if (0..len).contains(&current) {
        current
    } else if delta < 0 {
        0
    } else {
        -1
    };
    (current + delta).rem_euclid(len)
}

/// First/last selection for Home/End. Returns -1 for an empty list.
pub fn palette_edge_selection(len: usize, last: bool) -> i32 {
    if len == 0 {
        -1
    } else if last {
        len as i32 - 1
    } else {
        0
    }
}

/// Next focusable index inside a modal, cycling and skipping disabled
/// controls. `current` is the index that currently has focus, if any of the
/// modal's controls does; when focus is outside the modal (or on a disabled
/// control), Tab enters at the first enabled control and Shift+Tab at the
/// last. Returns `None` when every control is disabled.
pub fn focus_trap_next(enabled: &[bool], current: Option<usize>, reverse: bool) -> Option<usize> {
    let len = enabled.len();
    if len == 0 || enabled.iter().all(|item| !item) {
        return None;
    }
    let start = match current {
        Some(index) if index < len && enabled[index] => index as i32,
        _ => {
            return if reverse {
                enabled.iter().rposition(|item| *item)
            } else {
                enabled.iter().position(|item| *item)
            }
        }
    };
    let step: i32 = if reverse { -1 } else { 1 };
    let mut candidate = start;
    loop {
        candidate = (candidate + step).rem_euclid(len as i32);
        if enabled[candidate as usize] {
            return Some(candidate as usize);
        }
    }
}

/// Global Ctrl/Cmd shortcuts (palette toggle, page navigation) must not fire
/// while the user is typing in an unrelated text field, nor while a modal
/// other than the palette itself is open. The palette's own filter field is
/// handled by the palette's capture handler before this gate is consulted.
pub fn global_shortcut_allowed(text_editing: bool, blocking_modal_open: bool) -> bool {
    !text_editing && !blocking_modal_open
}

#[cfg(test)]
mod tests {
    use super::*;

    const LABELS: [&str; 4] = ["Overview", "USDT", "Networks", "Notifications"];

    #[test]
    fn palette_filter_is_case_insensitive_and_ordered() {
        assert_eq!(palette_filter(&LABELS, ""), vec![0, 1, 2, 3]);
        assert_eq!(palette_filter(&LABELS, "  net "), vec![2]);
        assert_eq!(palette_filter(&LABELS, "N"), vec![2, 3]);
        assert!(palette_filter(&LABELS, "zzz").is_empty());
    }

    #[test]
    fn palette_selection_survives_filtering() {
        // Selected route still present: selection follows it.
        assert_eq!(
            palette_selection_after_filter(
                Some("notifications"),
                3,
                &["networks", "notifications"]
            ),
            1
        );
        // Selected route filtered out: index clamps into the shorter list.
        assert_eq!(
            palette_selection_after_filter(Some("notifications"), 3, &["networks"]),
            0
        );
        // No previous selection: first row.
        assert_eq!(palette_selection_after_filter(None, -1, &["overview"]), 0);
        // Empty list: no selection, Enter must be a no-op.
        assert_eq!(palette_selection_after_filter(Some("overview"), 0, &[]), -1);
    }

    #[test]
    fn palette_arrows_wrap_and_handle_empty() {
        assert_eq!(palette_move_selection(0, 4, 1), 1);
        assert_eq!(palette_move_selection(3, 4, 1), 0);
        assert_eq!(palette_move_selection(0, 4, -1), 3);
        assert_eq!(palette_move_selection(-1, 4, 1), 0);
        assert_eq!(palette_move_selection(9, 4, -1), 3);
        assert_eq!(palette_move_selection(0, 0, 1), -1);
        assert_eq!(palette_edge_selection(4, false), 0);
        assert_eq!(palette_edge_selection(4, true), 3);
        assert_eq!(palette_edge_selection(0, true), -1);
    }

    #[test]
    fn focus_trap_cycles_and_skips_disabled() {
        let enabled = [true, false, true];
        assert_eq!(focus_trap_next(&enabled, Some(0), false), Some(2));
        assert_eq!(focus_trap_next(&enabled, Some(2), false), Some(0));
        assert_eq!(focus_trap_next(&enabled, Some(0), true), Some(2));
        assert_eq!(focus_trap_next(&enabled, Some(2), true), Some(0));
    }

    #[test]
    fn focus_trap_enters_from_outside_and_handles_all_disabled() {
        let enabled = [false, true, true];
        assert_eq!(focus_trap_next(&enabled, None, false), Some(1));
        assert_eq!(focus_trap_next(&enabled, None, true), Some(2));
        // Focus reported on a disabled control is treated as outside.
        assert_eq!(focus_trap_next(&enabled, Some(0), false), Some(1));
        assert_eq!(focus_trap_next(&[false, false], Some(0), false), None);
        assert_eq!(focus_trap_next(&[], None, false), None);
        // Single enabled control traps onto itself.
        assert_eq!(focus_trap_next(&[true], Some(0), false), Some(0));
        assert_eq!(focus_trap_next(&[true], Some(0), true), Some(0));
    }

    #[test]
    fn global_shortcuts_blocked_while_typing_or_in_modal() {
        assert!(global_shortcut_allowed(false, false));
        assert!(!global_shortcut_allowed(true, false));
        assert!(!global_shortcut_allowed(false, true));
        assert!(!global_shortcut_allowed(true, true));
    }

    #[test]
    fn dev_tools_flag_matches_build_profile() {
        // In the test (debug) profile dev tools are on; a release build
        // without the feature must report off. This pins the cfg wiring.
        assert_eq!(
            DEV_TOOLS_ENABLED,
            cfg!(any(debug_assertions, feature = "dev-tools"))
        );
        if DEV_TOOLS_ENABLED {
            assert!(!dev_strings::SEEDED_DEMO_LINE.is_empty());
        } else {
            assert!(dev_strings::SEEDED_DEMO_LINE.is_empty());
            assert!(dev_strings::SIMULATE_WEBHOOK_LABEL.is_empty());
        }
    }
}
