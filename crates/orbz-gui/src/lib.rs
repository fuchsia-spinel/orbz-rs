//! The Orbz GUI: control tree (stored in the interpreter's object table), profiles, layout,
//! software rendering and the `GuiControl` / `GuiCanvas` console API.

pub mod ctl;
pub mod display;
pub mod layout;
pub mod profile;
pub mod render;
pub mod res;
pub mod state;
pub mod text;

pub use state::Gui;
pub mod canvas;
pub mod input;
pub mod mltext;
pub mod widgets;
pub mod natives;

pub use natives::install;

/// Register the drawing routine for engine-side controls (see `Inner::custom`).
pub fn set_custom_draw(it: &torquescript::Interp, f: std::rc::Rc<dyn Fn(&torquescript::Interp, &mut orbz_gfx::Surface, &mut state::Inner, torquescript::ObjId, orbz_gfx::Rect)>) {
    if let Some(g) = it.ext_get::<Gui>() {
        g.0.borrow_mut().custom = Some(f);
    }
}
