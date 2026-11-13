//! SDL key codes to Windows virtual-key codes, which is what the engine's key table (`frontend::vk_name`) is written in.

const SCANCODE_MASK: i32 = 1 << 30;

/// The virtual-key code for an SDL key code (`keysym.sym`), or 0 for keys the game has no name for.
pub fn sdl_to_vk(sym: i32) -> u32 {
    if sym & SCANCODE_MASK == 0 {
        return match sym {
            0x61..=0x7A => (sym - 0x61) as u32 + 0x41, // letters: SDL gives lower case
            0x30..=0x39 => sym as u32,                // digits
            8 => 0x08,
            9 => 0x09,
            13 => 0x0D,
            27 => 0x1B,
            32 => 0x20,
            127 => 0x2E,
            0x3B => 0xBA, // ;
            0x3D => 0xBB, // =
            0x2C => 0xBC, // ,
            0x2D => 0xBD, // -
            0x2E => 0xBE, // .
            0x2F => 0xBF, // /
            0x60 => 0xC0, // `
            0x5B => 0xDB, // [
            0x5C => 0xDC, // \
            0x5D => 0xDD, // ]
            0x27 => 0xDE, // '
            _ => 0,
        };
    }
    match sym & !SCANCODE_MASK {
        57 => 0x14,                              // caps lock
        58..=69 => (sym & !SCANCODE_MASK) as u32 - 58 + 0x70, // F1..F12
        73 => 0x2D,                              // insert
        74 => 0x24,                              // home
        75 => 0x21,                              // page up
        76 => 0x2E,                              // delete
        77 => 0x23,                              // end
        78 => 0x22,                              // page down
        79 => 0x27,                              // right
        80 => 0x25,                              // left
        81 => 0x28,                              // down
        82 => 0x26,                              // up
        89..=97 => (sym & !SCANCODE_MASK) as u32 - 89 + 0x61, // keypad 1..9
        98 => 0x60,                              // keypad 0
        224 | 228 => 0x11,                       // ctrl
        225 | 229 => 0x10,                       // shift
        226 | 230 => 0x12,                       // alt
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_digits_and_the_named_keys() {
        assert_eq!(sdl_to_vk('a' as i32), 0x41);
        assert_eq!(sdl_to_vk('w' as i32), 0x57);
        assert_eq!(sdl_to_vk('z' as i32), 0x5A);
        assert_eq!(sdl_to_vk('0' as i32), 0x30);
        assert_eq!(sdl_to_vk('9' as i32), 0x39);
        assert_eq!(sdl_to_vk(27), 0x1B);
        assert_eq!(sdl_to_vk(13), 0x0D);
        assert_eq!(sdl_to_vk(32), 0x20);
        assert_eq!(sdl_to_vk('`' as i32), 0xC0);
    }

    #[test]
    fn scancode_keys() {
        let sc = |n: i32| n | (1 << 30);
        assert_eq!(sdl_to_vk(sc(58)), 0x70); // F1
        assert_eq!(sdl_to_vk(sc(69)), 0x7B); // F12
        assert_eq!(sdl_to_vk(sc(82)), 0x26); // up
        assert_eq!(sdl_to_vk(sc(79)), 0x27); // right
        assert_eq!(sdl_to_vk(sc(225)), 0x10); // left shift
        assert_eq!(sdl_to_vk(sc(224)), 0x11); // left ctrl
        assert_eq!(sdl_to_vk(sc(226)), 0x12); // left alt
        assert_eq!(sdl_to_vk(sc(98)), 0x60); // keypad 0
        assert_eq!(sdl_to_vk(sc(89)), 0x61); // keypad 1
        assert_eq!(sdl_to_vk(sc(300)), 0);
    }
}
