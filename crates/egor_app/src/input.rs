pub use winit::{event::MouseButton, keyboard::KeyCode};

use std::collections::HashMap;

use winit::{
    event::{ElementState, KeyEvent, TouchPhase},
    keyboard::PhysicalKey,
};

/// One finger, kept until the frame after it lifts
#[derive(Clone, Copy, Default)]
struct Touch {
    position: (f32, f32),
    started: bool,
    ended: bool,
}

#[derive(Default)]
pub struct Input {
    keyboard: HashMap<KeyCode, (ElementState, ElementState)>, // (current, previous) state
    mouse_buttons: HashMap<MouseButton, (ElementState, ElementState)>,
    mouse_position: (f32, f32),
    mouse_delta: (f32, f32),
    mouse_wheel_delta: f32,
    touches: HashMap<u64, Touch>,
    primary_touch: Option<u64>,
    /// Mouse button a UI press owns; while held, other buttons and all their
    /// releases stay out of Input.
    ui_button: Option<MouseButton>,
}

impl Input {
    /// Drop every held key and button, as if they were released.
    ///
    /// A window that loses focus never sees the keyup for a key held at the
    /// time, so without this a direction stays held forever and keeps
    /// overriding whatever the app does next.
    pub fn release_all(&mut self) {
        for (current, previous) in self.keyboard.values_mut() {
            *previous = *current;
            *current = ElementState::Released;
        }

        for (current, previous) in self.mouse_buttons.values_mut() {
            *previous = *current;
            *current = ElementState::Released;
        }

        for touch in self.touches.values_mut() {
            touch.ended = true;
        }
        self.primary_touch = None;
        self.ui_button = None;

        self.mouse_delta = (0.0, 0.0);
        self.mouse_wheel_delta = 0.0;
    }

    /// Update keyboard state from a `winit` KeyEvent
    pub(crate) fn update_key(&mut self, event: KeyEvent, consumed: bool) {
        if let PhysicalKey::Code(key_code) = event.physical_key {
            self.set_key(key_code, event.state, consumed);
        }
    }

    /// A UI keeps a press it took, but a release still lands for a key the app holds
    pub(crate) fn set_key(&mut self, key: KeyCode, state: ElementState, consumed: bool) {
        if state == ElementState::Pressed && consumed {
            return;
        }
        if state == ElementState::Released && !self.key_held(key) {
            return;
        }

        let prev = self
            .keyboard
            .get(&key)
            .map_or(ElementState::Released, |(curr, _)| *curr);
        self.keyboard.insert(key, (state, prev));
    }

    /// Update mouse button state
    pub(crate) fn update_mouse_button(
        &mut self,
        button: MouseButton,
        state: ElementState,
        consumed: bool,
    ) {
        self.set_mouse_button(button, state, consumed);
    }

    /// Same rule as [`Self::set_key`], for buttons
    pub(crate) fn set_mouse_button(
        &mut self,
        button: MouseButton,
        state: ElementState,
        consumed: bool,
    ) {
        if state == ElementState::Pressed {
            if consumed || self.ui_button.is_some() {
                if self.ui_button.is_none() && !self.mouse_held(button) {
                    self.ui_button = Some(button);
                }
                return;
            }
        } else if self.ui_button == Some(button) {
            self.ui_button = None;
            return;
        } else if !self.mouse_held(button) {
            return;
        }

        let prev = self
            .mouse_buttons
            .get(&button)
            .map_or(ElementState::Released, |(curr, _)| *curr);
        self.mouse_buttons.insert(button, (state, prev));
    }

    /// Update cursor position & add to the frame delta
    pub(crate) fn update_cursor(&mut self, x: f32, y: f32) {
        let prev_pos = self.mouse_position;
        self.mouse_delta.0 += x - prev_pos.0;
        self.mouse_delta.1 += y - prev_pos.1;
        self.mouse_position = (x, y);
    }

    /// Update mouse wheel delta
    pub(crate) fn update_scroll(&mut self, delta: f32, consumed: bool) {
        if consumed {
            return;
        }

        self.mouse_wheel_delta += delta;
    }

    /// Update one finger; the first one down owns the mouse
    pub(crate) fn update_touch(
        &mut self,
        id: u64,
        phase: TouchPhase,
        x: f32,
        y: f32,
        consumed: bool,
    ) {
        if consumed {
            return;
        }

        match phase {
            TouchPhase::Started => {
                self.touches.insert(
                    id,
                    Touch {
                        position: (x, y),
                        started: true,
                        ended: false,
                    },
                );
                self.primary_touch.get_or_insert(id);
            }
            TouchPhase::Moved => {
                if let Some(touch) = self.touches.get_mut(&id) {
                    touch.position = (x, y);
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if let Some(touch) = self.touches.get_mut(&id) {
                    touch.position = (x, y);
                    touch.ended = true;
                }

                if self.primary_touch == Some(id) {
                    self.primary_touch = None;
                }
            }
        }
    }

    /// Update previous states & clean up released keys/buttons
    pub(crate) fn end_frame(&mut self) {
        for (curr, prev) in self.keyboard.values_mut() {
            *prev = *curr;
        }
        for (curr, prev) in self.mouse_buttons.values_mut() {
            *prev = *curr;
        }

        // Drop released keys/buttons to avoid buildup
        self.keyboard
            .retain(|_, (curr, _)| *curr != ElementState::Released);
        self.mouse_buttons
            .retain(|_, (curr, _)| *curr != ElementState::Released);

        self.touches.retain(|_, touch| !touch.ended);
        for touch in self.touches.values_mut() {
            touch.started = false;
        }

        self.mouse_delta = (0.0, 0.0);
        self.mouse_wheel_delta = 0.0;
    }

    /// True if the key went from not pressed last frame to pressed this frame
    pub fn key_pressed(&self, key: KeyCode) -> bool {
        self.keyboard.get(&key).is_some_and(|(curr, prev)| {
            *curr == ElementState::Pressed && *prev != ElementState::Pressed
        })
    }

    /// True if key is held down (pressed now regardless of last frame)
    pub fn key_held(&self, key: KeyCode) -> bool {
        self.keyboard
            .get(&key)
            .is_some_and(|(curr, _)| *curr == ElementState::Pressed)
    }

    /// True if key was just released this frame
    pub fn key_released(&self, key: KeyCode) -> bool {
        self.keyboard
            .get(&key)
            .is_some_and(|(curr, _)| *curr == ElementState::Released)
    }

    /// True if any key in slice was just pressed
    pub fn keys_pressed(&self, keys: &[KeyCode]) -> bool {
        keys.iter().any(|&key| self.key_pressed(key))
    }

    /// True if any key in slice is held
    pub fn keys_held(&self, keys: &[KeyCode]) -> bool {
        keys.iter().any(|&key| self.key_held(key))
    }

    /// True if any key in slice was released
    pub fn keys_released(&self, keys: &[KeyCode]) -> bool {
        keys.iter().any(|&key| self.key_released(key))
    }

    /// True if all keys in slice were just pressed
    pub fn all_keys_pressed(&self, keys: &[KeyCode]) -> bool {
        keys.iter().all(|&key| self.key_pressed(key))
    }

    /// True if all keys in slice are held
    pub fn all_keys_held(&self, keys: &[KeyCode]) -> bool {
        keys.iter().all(|&key| self.key_held(key))
    }

    /// True if all keys in slice were released this frame
    pub fn all_keys_released(&self, keys: &[KeyCode]) -> bool {
        keys.iter().all(|&key| self.key_released(key))
    }

    /// True if mouse button was just pressed this frame
    pub fn mouse_pressed(&self, button: MouseButton) -> bool {
        self.mouse_buttons.get(&button).is_some_and(|(curr, prev)| {
            *curr == ElementState::Pressed && *prev != ElementState::Pressed
        })
    }

    /// True if mouse button is held down
    pub fn mouse_held(&self, button: MouseButton) -> bool {
        self.mouse_buttons
            .get(&button)
            .is_some_and(|(curr, _)| *curr == ElementState::Pressed)
    }

    /// True if mouse button was released this frame
    pub fn mouse_released(&self, button: MouseButton) -> bool {
        self.mouse_buttons
            .get(&button)
            .is_some_and(|(curr, _)| *curr == ElementState::Released)
    }

    /// Current mouse cursor position in window coords
    pub fn mouse_position(&self) -> (f32, f32) {
        self.mouse_position
    }

    /// Delta mouse movement since last frame
    pub fn mouse_delta(&self) -> (f32, f32) {
        self.mouse_delta
    }

    /// Mouse wheel delta this frame (positive = scroll up, negative = scroll down)
    pub fn mouse_scroll(&self) -> f32 {
        self.mouse_wheel_delta
    }

    /// Ids of every finger on the screen
    pub fn touches(&self) -> impl Iterator<Item = u64> + '_ {
        self.touches.keys().copied()
    }

    /// Position of a finger in window coords
    pub fn touch_position(&self, id: u64) -> Option<(f32, f32)> {
        self.touches.get(&id).map(|touch| touch.position)
    }

    /// True if the finger went down this frame
    pub fn touch_started(&self, id: u64) -> bool {
        self.touches.get(&id).is_some_and(|touch| touch.started)
    }

    /// True if the finger lifted this frame
    pub fn touch_ended(&self, id: u64) -> bool {
        self.touches.get(&id).is_some_and(|touch| touch.ended)
    }

    /// The finger the mouse follows, which is the first one down
    pub fn primary_touch(&self) -> Option<u64> {
        self.primary_touch
    }
}

#[cfg(test)]
impl Input {
    pub fn inject_key(&mut self, key: KeyCode, state: ElementState) {
        self.set_key(key, state, false);
    }

    pub fn inject_mouse_button(&mut self, button: MouseButton, state: ElementState) {
        self.set_mouse_button(button, state, false);
    }

    pub fn inject_cursor(&mut self, x: f32, y: f32) {
        self.update_cursor(x, y);
    }

    pub fn inject_touch(&mut self, id: u64, phase: TouchPhase, x: f32, y: f32) {
        self.update_touch(id, phase, x, y, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::{
        event::ElementState::{Pressed, Released},
        event::{MouseButton, TouchPhase},
        keyboard::KeyCode,
    };

    #[test]
    fn key_press_and_release_behavior() {
        // test key press -> hold -> release flow
        let mut input = Input::default();
        input.inject_key(KeyCode::Space, Pressed);
        assert!(input.key_pressed(KeyCode::Space));
        assert!(input.key_held(KeyCode::Space));
        assert!(!input.key_released(KeyCode::Space));

        input.end_frame(); // clears pressed flag
        assert!(!input.key_pressed(KeyCode::Space));
        assert!(input.key_held(KeyCode::Space));

        input.inject_key(KeyCode::Space, Released);
        assert!(input.key_released(KeyCode::Space));
        assert!(!input.key_held(KeyCode::Space));

        input.end_frame(); // drops released key from map
        assert!(!input.key_held(KeyCode::Space));
        assert!(!input.key_released(KeyCode::Space));
    }

    #[test]
    fn mouse_button_and_cursor() {
        // test mouse press & cursor movement/delta
        let mut input = Input::default();
        input.inject_mouse_button(MouseButton::Left, Pressed);
        assert!(input.mouse_pressed(MouseButton::Left));
        assert!(input.mouse_held(MouseButton::Left));
        assert!(!input.mouse_released(MouseButton::Left));

        input.inject_cursor(100.0, 200.0);
        assert_eq!(input.mouse_position(), (100.0, 200.0));
        assert_eq!(input.mouse_delta(), (100.0, 200.0)); // moved from (0, 0)

        input.inject_cursor(110.0, 190.0);
        assert_eq!(input.mouse_position(), (110.0, 190.0));
        assert_eq!(input.mouse_delta(), (110.0, 190.0)); // both hops, not the last one

        input.end_frame(); // delta should reset
        assert_eq!(input.mouse_delta(), (0.0, 0.0));
    }

    #[test]
    fn a_consumed_press_stays_with_the_ui() {
        let mut input = Input::default();

        input.set_key(KeyCode::KeyW, ElementState::Pressed, true);
        assert!(!input.key_held(KeyCode::KeyW));

        input.set_mouse_button(MouseButton::Left, ElementState::Pressed, true);
        assert!(!input.mouse_held(MouseButton::Left));

        input.update_scroll(2.0, true);
        assert_eq!(input.mouse_scroll(), 0.0);
    }

    #[test]
    fn a_release_lands_only_for_a_press_the_app_saw() {
        let mut input = Input::default();

        input.set_key(KeyCode::KeyW, ElementState::Released, true);
        assert!(!input.key_released(KeyCode::KeyW));

        input.set_key(KeyCode::KeyW, ElementState::Pressed, false);
        input.set_key(KeyCode::KeyW, ElementState::Released, true);
        assert!(input.key_released(KeyCode::KeyW));
    }

    #[test]
    fn losing_focus_drops_held_keys() {
        let mut input = Input::default();
        input.set_key(KeyCode::KeyW, Pressed, false);
        input.set_mouse_button(MouseButton::Left, Pressed, false);
        assert!(input.key_held(KeyCode::KeyW));

        // no keyup arrives when the window goes away, so the press would
        // otherwise stay held and keep driving the app
        input.release_all();

        assert!(!input.key_held(KeyCode::KeyW));
        assert!(!input.mouse_held(MouseButton::Left));
        assert!(input.key_released(KeyCode::KeyW));
    }

    #[test]
    fn end_frame_cleans_released_keys_and_resets_mouse_delta() {
        // confirms end_frame clears out released input & resets delta
        let mut input = Input::default();

        input.inject_key(KeyCode::KeyA, Pressed);
        input.inject_key(KeyCode::KeyB, Released);
        input.inject_mouse_button(MouseButton::Right, Released);
        input.inject_cursor(50.0, 75.0);

        input.end_frame();

        assert!(input.key_held(KeyCode::KeyA));
        assert!(!input.key_held(KeyCode::KeyB));
        assert!(!input.mouse_held(MouseButton::Right));
        assert_eq!(input.mouse_delta(), (0.0, 0.0));
    }

    #[test]
    fn a_touch_start_survives_a_move_in_the_same_frame() {
        let mut input = Input::default();

        input.inject_touch(1, TouchPhase::Started, 10.0, 20.0);
        input.inject_touch(1, TouchPhase::Moved, 15.0, 25.0); // a phase alone would lose the start

        assert!(input.touch_started(1));
        assert_eq!(input.touch_position(1), Some((15.0, 25.0)));

        input.end_frame();
        assert!(!input.touch_started(1));

        input.inject_touch(1, TouchPhase::Ended, 16.0, 26.0);
        assert!(input.touch_ended(1));

        input.end_frame();
        assert_eq!(input.touch_position(1), None);
        assert_eq!(input.touches().count(), 0);
    }

    #[test]
    fn the_first_finger_down_owns_the_mouse() {
        let mut input = Input::default();

        input.inject_touch(1, TouchPhase::Started, 10.0, 20.0);
        input.inject_touch(2, TouchPhase::Started, 30.0, 40.0); // a second finger does not take it

        assert_eq!(input.primary_touch(), Some(1));

        input.inject_touch(1, TouchPhase::Ended, 10.0, 20.0);
        assert_eq!(input.primary_touch(), None);

        input.inject_touch(3, TouchPhase::Started, 50.0, 60.0); // the next finger down can have it
        assert_eq!(input.primary_touch(), Some(3));
    }

    #[test]
    fn losing_focus_lifts_every_finger() {
        let mut input = Input::default();
        input.inject_touch(1, TouchPhase::Started, 10.0, 20.0);
        input.inject_touch(2, TouchPhase::Started, 30.0, 40.0);

        // a suspended app gets no finger-up either
        input.release_all();

        assert!(input.touch_ended(1));
        assert!(input.touch_ended(2));
        assert_eq!(input.primary_touch(), None);
    }

    #[test]
    fn multiple_keys_and_buttons() {
        // tests helpers that check multiple keys/buttons at once
        let mut input = Input::default();

        input.inject_key(KeyCode::KeyA, Pressed);
        input.inject_key(KeyCode::KeyB, Pressed);
        input.inject_mouse_button(MouseButton::Left, Pressed);
        input.inject_mouse_button(MouseButton::Right, Released);

        assert!(input.keys_pressed(&[KeyCode::KeyA, KeyCode::KeyX]));
        assert!(input.all_keys_pressed(&[KeyCode::KeyA, KeyCode::KeyB]));
        assert!(!input.all_keys_pressed(&[KeyCode::KeyA, KeyCode::KeyX]));

        assert!(input.mouse_pressed(MouseButton::Left));
        assert!(!input.mouse_pressed(MouseButton::Right));
    }

    #[test]
    fn no_false_positives_for_untracked_keys_and_buttons() {
        // keys/buttons not touched shouldn't be considered active
        let input = Input::default();

        assert!(!input.key_pressed(KeyCode::KeyZ));
        assert!(!input.key_held(KeyCode::KeyZ));
        assert!(!input.key_released(KeyCode::KeyZ));

        assert!(!input.mouse_pressed(MouseButton::Middle));
        assert!(!input.mouse_held(MouseButton::Middle));
        assert!(!input.mouse_released(MouseButton::Middle));
    }

    #[test]
    fn rapid_press_release_press_sequence() {
        // catch edge case where a key is released & pressed again in same frame
        let mut input = Input::default();

        input.inject_key(KeyCode::KeyX, Pressed);
        assert!(input.key_pressed(KeyCode::KeyX));
        input.end_frame();

        input.inject_key(KeyCode::KeyX, Released);
        assert!(input.key_released(KeyCode::KeyX));

        input.inject_key(KeyCode::KeyX, Pressed); // re-press in same frame
        assert!(input.key_pressed(KeyCode::KeyX));
        assert!(input.key_held(KeyCode::KeyX));
        assert!(!input.key_released(KeyCode::KeyX));
    }
}
