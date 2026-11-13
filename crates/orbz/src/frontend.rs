//! Platform-independent translation of window events into engine input: the canvas gets the
//! pointer and keys while the cursor is shown (menus), the action maps get them while it is hidden
//! (in the game view).

use orbz_gui::input::Key;
use torquescript::Interp;

/// Windows virtual-key code to the engine's key name.
pub fn vk_name(vk: u32) -> Option<&'static str> {
    const LETTERS: [&str; 26] = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s", "t", "u", "v", "w", "x", "y", "z"];
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    const FKEYS: [&str; 12] = ["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12"];
    const NUMPAD: [&str; 10] = ["numpad0", "numpad1", "numpad2", "numpad3", "numpad4", "numpad5", "numpad6", "numpad7", "numpad8", "numpad9"];
    Some(match vk {
        0x41..=0x5A => LETTERS[(vk - 0x41) as usize],
        0x30..=0x39 => DIGITS[(vk - 0x30) as usize],
        0x70..=0x7B => FKEYS[(vk - 0x70) as usize],
        0x60..=0x69 => NUMPAD[(vk - 0x60) as usize],
        0x08 => "backspace",
        0x09 => "tab",
        0x0D => "return",
        0x10 => "shift",
        0x11 => "ctrl",
        0x12 => "alt",
        0x14 => "capslock",
        0x1B => "escape",
        0x20 => "space",
        0x21 => "pageup",
        0x22 => "pagedown",
        0x23 => "end",
        0x24 => "home",
        0x25 => "left",
        0x26 => "up",
        0x27 => "right",
        0x28 => "down",
        0x2D => "insert",
        0x2E => "delete",
        0xBA => "semicolon",
        0xBB => "equals",
        0xBC => "comma",
        0xBD => "minus",
        0xBE => "period",
        0xBF => "slash",
        0xC0 => "tilde",
        0xDB => "lbracket",
        0xDC => "backslash",
        0xDD => "rbracket",
        0xDE => "apostrophe",
        _ => return None,
    })
}

#[derive(Default)]
pub struct Frontend {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl Frontend {
    fn cursor_shown(it: &Interp) -> bool {
        orbz_gui::canvas::gui(it).0.borrow().cursor_on
    }

    /// Pointer moved: `abs` is the position in canvas pixels, `rel` the movement since the last event.
    pub fn mouse_move(&mut self, it: &mut Interp, abs: (i32, i32), rel: (i32, i32)) {
        if Self::cursor_shown(it) {
            orbz_gui::input::mouse_move(it, abs);
        } else {
            if rel.0 != 0 {
                orbz_game::input::event(it, "mouse", "xaxis", rel.0 as f64);
            }
            if rel.1 != 0 {
                orbz_game::input::event(it, "mouse", "yaxis", rel.1 as f64);
            }
        }
    }

    pub fn mouse_button(&mut self, it: &mut Interp, button: u32, down: bool) {
        if Self::cursor_shown(it) {
            if button == 0 {
                orbz_gui::input::mouse_button(it, down);
            }
        } else {
            orbz_game::input::event(it, "mouse", &format!("button{}", button), if down { 1.0 } else { 0.0 });
        }
    }

    pub fn wheel(&mut self, it: &mut Interp, delta: i32) {
        if Self::cursor_shown(it) {
            orbz_gui::input::wheel(it, delta);
        } else {
            orbz_game::input::event(it, "mouse", "zaxis", delta as f64);
        }
    }

    pub fn key(&mut self, it: &mut Interp, vk: u32, down: bool) {
        match vk {
            0x10 => self.shift = down,
            0x11 => self.ctrl = down,
            0x12 => self.alt = down,
            _ => {}
        }
        let Some(name) = vk_name(vk) else { return };
        let k = Key { name: name.to_string(), down, shift: self.shift, ctrl: self.ctrl, alt: self.alt, ch: None };
        let consumed = down && orbz_gui::input::key(it, &k);
        if !consumed {
            orbz_game::input::event(it, "keyboard", name, if down { 1.0 } else { 0.0 });
        }
    }

    /// Text typed (WM_CHAR).
    pub fn text(&mut self, it: &mut Interp, c: char) {
        let k = Key { name: String::new(), down: true, shift: self.shift, ctrl: self.ctrl, alt: self.alt, ch: Some(c) };
        orbz_gui::input::key(it, &k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(vk_name(0x57), Some("w"));
        assert_eq!(vk_name(0x1B), Some("escape"));
        assert_eq!(vk_name(0x71), Some("f2"));
        assert_eq!(vk_name(0x31), Some("1"));
        assert_eq!(vk_name(0xFF), None);
    }
}
