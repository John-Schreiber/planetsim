//! Unified keyboard text input for UI fields (save scenario form, knob value
//! edits, field-guide search).
//!
//! Each editable field owns a [`TextInput`] component. One shared `PreUpdate`
//! system ([`drive_text_inputs`]) drains `KeyboardInput` events into whichever
//! `TextInput` currently has `focused == true` and resets `ButtonInput<KeyCode>`
//! so single-letter hotkeys and camera keys never fire while typing.

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;

/// Character filter applied to typed input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TextFilter {
    /// Any printable (non-control) character, including spaces and unit symbols.
    #[default]
    Any,
    /// Printable filename-safe characters (rejects path separators and reserved
    /// filename characters).
    Filename,
    /// Pure numeric / scientific-notation characters (`0-9`, `.`, `-`, `+`, `e`, `E`).
    #[allow(dead_code)]
    Number,
}

impl TextFilter {
    pub(crate) fn allows(self, c: char) -> bool {
        if c.is_control() {
            return false;
        }
        match self {
            TextFilter::Any => true,
            TextFilter::Filename => !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'),
            TextFilter::Number => c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'),
        }
    }
}

/// Editable text field state driven by [`drive_text_inputs`].
#[derive(Component, Clone, Debug, Default)]
pub(crate) struct TextInput {
    pub(crate) text: String,
    pub(crate) focused: bool,
    pub(crate) filter: TextFilter,
    pub(crate) max_len: Option<usize>,
    /// True on the frame Enter was pressed while focused.
    pub(crate) submitted: bool,
    /// True on the frame Escape was pressed while focused.
    pub(crate) cancelled: bool,
    /// True on the frame Tab was pressed while focused.
    pub(crate) tabbed: bool,
    /// True on the frame `text` changed due to typing or Backspace.
    pub(crate) changed: bool,
}

impl TextInput {
    pub(crate) fn new(filter: TextFilter, max_len: Option<usize>) -> Self {
        Self { filter, max_len, ..default() }
    }

    /// Clear text and per-frame edge flags (does not change `focused`).
    pub(crate) fn clear(&mut self) {
        self.text.clear();
        self.clear_flags();
    }

    /// Replace the buffer and clear per-frame edge flags.
    pub(crate) fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.clear_flags();
    }

    /// Remove focus and clear per-frame edge flags.
    pub(crate) fn blur(&mut self) {
        self.focused = false;
        self.clear_flags();
    }

    fn clear_flags(&mut self) {
        self.submitted = false;
        self.cancelled = false;
        self.tabbed = false;
        self.changed = false;
    }

    fn can_push(&self) -> bool {
        self.max_len.is_none_or(|max| self.text.chars().count() < max)
    }

    /// Apply one logical key press while focused.
    pub(crate) fn handle_key(&mut self, key: &Key) {
        match key {
            Key::Character(s) => {
                for ch in s.chars().filter(|&c| self.filter.allows(c)) {
                    if self.can_push() {
                        self.text.push(ch);
                        self.changed = true;
                    }
                }
            }
            Key::Space => {
                if self.filter.allows(' ') && self.can_push() {
                    self.text.push(' ');
                    self.changed = true;
                }
            }
            Key::Backspace => {
                if self.text.pop().is_some() {
                    self.changed = true;
                }
            }
            Key::Enter => {
                self.submitted = true;
                self.focused = false;
            }
            Key::Escape => {
                self.cancelled = true;
                self.focused = false;
            }
            Key::Tab => {
                self.tabbed = true;
            }
            _ => {}
        }
    }

    /// Render the text with a trailing caret when focused.
    pub(crate) fn with_caret(&self, caret: &str) -> String {
        if self.focused { format!("{}{caret}", self.text) } else { self.text.clone() }
    }

    /// Render the text with a caret when focused, or `placeholder` when unfocused.
    pub(crate) fn display_or_placeholder(&self, caret: &str, placeholder: &str) -> String {
        if self.focused { format!("{}{caret}", self.text) } else { placeholder.to_string() }
    }
}

/// Whether any [`TextInput`] currently has keyboard focus (also true on the
/// frame an input was just dismissed with Enter/Escape so hotkeys stay muted).
#[derive(Resource, Default)]
pub(crate) struct TextInputFocus {
    pub(crate) active: bool,
}

/// Focus `target` and blur every other [`TextInput`].
pub(crate) fn focus_only(inputs: &mut Query<(Entity, &mut TextInput)>, target: Entity) {
    for (e, mut input) in inputs.iter_mut() {
        if e == target {
            input.focused = true;
        } else if input.focused {
            input.blur();
        }
    }
}

/// Whether any [`TextInput`] is focused.
#[allow(dead_code)]
pub(crate) fn any_text_input_focused(inputs: &Query<&TextInput>) -> bool {
    inputs.iter().any(|i| i.focused)
}

/// Registers the shared [`drive_text_inputs`] `PreUpdate` system.
pub(crate) struct TextInputPlugin;

impl Plugin for TextInputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TextInputFocus>()
            .add_systems(PreUpdate, drive_text_inputs.after(bevy::input::InputSystems));
    }
}

/// Drain keyboard events into whichever [`TextInput`] is focused and swallow
/// key presses (`ButtonInput::reset_all`) while typing.
pub(crate) fn drive_text_inputs(
    mut typed: ResMut<Messages<KeyboardInput>>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut focus: ResMut<TextInputFocus>,
    mut inputs: Query<&mut TextInput>,
) {
    let mut active_found = false;
    for mut input in &mut inputs {
        input.clear_flags();
        if input.focused {
            if !active_found {
                active_found = true;
            } else {
                // Enforce a single focused text input at a time.
                input.focused = false;
            }
        }
    }
    if !active_found {
        focus.active = false;
        return;
    }
    focus.active = true;
    for ev in typed.drain() {
        if ev.state != ButtonState::Pressed {
            continue;
        }
        let Some(mut input) = inputs.iter_mut().find(|i| i.focused) else {
            break;
        };
        input.handle_key(&ev.logical_key);
    }
    keys.reset_all();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_accept_and_reject_expected_chars() {
        assert!(TextFilter::Any.allows('µ'));
        assert!(TextFilter::Any.allows(' '));
        assert!(!TextFilter::Any.allows('\n'));

        assert!(TextFilter::Filename.allows('a'));
        assert!(TextFilter::Filename.allows(' '));
        assert!(TextFilter::Filename.allows('-'));
        assert!(!TextFilter::Filename.allows('/'));
        assert!(!TextFilter::Filename.allows('\\'));
        assert!(!TextFilter::Filename.allows(':'));

        for c in ['0', '9', '.', '-', '+', 'e', 'E'] {
            assert!(TextFilter::Number.allows(c), "{c:?}");
        }
        assert!(!TextFilter::Number.allows(' '));
        assert!(!TextFilter::Number.allows('a'));
    }

    #[test]
    fn handles_typing_backspace_max_len_enter_escape_tab() {
        let mut inp = TextInput::new(TextFilter::Filename, Some(5));
        inp.focused = true;
        inp.handle_key(&Key::Character("ab/c".into()));
        assert_eq!(inp.text, "abc");
        assert!(inp.changed);
        inp.handle_key(&Key::Space);
        inp.handle_key(&Key::Character("def".into()));
        assert_eq!(inp.text, "abc d");
        assert_eq!(inp.with_caret("▏"), "abc d▏");

        inp.handle_key(&Key::Backspace);
        assert_eq!(inp.text, "abc ");

        inp.handle_key(&Key::Tab);
        assert!(inp.tabbed);
        assert!(inp.focused);

        inp.handle_key(&Key::Enter);
        assert!(inp.submitted);
        assert!(!inp.focused);
        assert_eq!(inp.with_caret("▏"), "abc ");

        inp.focused = true;
        inp.clear_flags();
        inp.handle_key(&Key::Escape);
        assert!(inp.cancelled);
        assert!(!inp.focused);
    }
}
