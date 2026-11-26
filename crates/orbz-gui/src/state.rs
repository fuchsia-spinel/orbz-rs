//! Shared GUI state: resource caches, the canvas, per-control run-time state.

use crate::ctl::Pt;
use crate::res::Resources;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use torquescript::{Interp, ObjId};

#[derive(Clone, Copy, Debug)]
pub struct AlphaAnim {
    pub from: f32,
    pub target: f32,
    pub start: u64,
    pub duration: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct MoveAnim {
    pub from: Pt,
    pub to: Pt,
    pub start: u64,
    pub duration: u64,
    pub resize: bool,
}

/// Frame ranges of the five states of an animated button (idle, hover-in, hover, press-in, pressed).
#[derive(Clone, Debug, Default)]
pub struct ButtonAnim {
    pub starts: [i32; 5],
    pub ends: [i32; 5],
    pub state: usize,
    pub frame: i32,
    pub step: i32,
    pub last: u64,
    pub ready: bool,
}

/// Playback state of a `GuiAnimatedBitmapCtrl`.
#[derive(Clone, Debug, Default)]
pub struct AnimBmp {
    pub playing: bool,
    pub frame: i32,
    pub dir: i32,
    pub last: u64,
    /// time not yet turned into frames, in thousandths of a frame (elapsed ms * frames per second): carried from one screen
    /// frame to the next so the animation runs at its own rate whatever the screen's frame rate is
    pub acc: u64,
}

/// A `GuiClockHud`: counts down from `total_ms` or up from zero, shown as mm:ss.
#[derive(Clone, Debug, Default)]
pub struct Clock {
    pub running: bool,
    pub countdown: bool,
    pub start: u64,
    pub total_ms: u64,
    /// last value shown, returned once stopped
    pub shown: i32,
}

#[derive(Default, Debug)]
pub struct Node {
    pub clock: Clock,
    pub awake: bool,
    pub alpha_anim: Option<AlphaAnim>,
    pub pos_anim: Option<MoveAnim>,
    pub ext_anim: Option<MoveAnim>,
    pub hover: bool,
    pub down: bool,
    pub on: bool,
    pub btn: ButtonAnim,
    pub abm: AnimBmp,
    pub cursor: usize,
    pub scroll: Pt,
    pub rows: Vec<Row>,
    pub selected: Option<usize>,
    pub popup: Vec<(i32, String)>,
    pub popup_selected: i32,
    pub mltext: String,
    pub drag: Option<Pt>,
    pub ml: Option<(String, Rc<crate::mltext::Layout>)>,
    pub bars: crate::widgets::Bars,
    /// dragging a scroll thumb: (vertical, grab offset inside the thumb)
    pub bar_drag: Option<(bool, i32)>,
}

#[derive(Clone, Debug, Default)]
pub struct Row {
    pub id: i32,
    pub text: String,
    pub active: bool,
}

pub struct Inner {
    pub res: Resources,
    pub screen: Pt,
    pub canvas: Option<ObjId>,
    pub content: Option<ObjId>,
    /// (control, layer), bottom to top
    pub dialogs: Vec<(ObjId, i32)>,
    pub cursor_on: bool,
    /// draw the pointer into the frame (false when the window layer shows a real OS cursor instead)
    pub soft_cursor: bool,
    /// set by a custom-drawn control that painted every pixel of the canvas this frame (the 3D view)
    pub covered: bool,
    pub covered_last: bool,
    pub cursor_pos: Pt,
    pub nodes: HashMap<ObjId, Node>,
    pub focus: Option<ObjId>,
    pub hover: Option<ObjId>,
    pub captured: Option<ObjId>,
    pub repaint: bool,
    /// drawing of engine-side controls (3D view, radar, clock...): called before the control's children
    pub custom: Option<Rc<dyn Fn(&Interp, &mut orbz_gfx::Surface, &mut Inner, ObjId, orbz_gfx::Rect)>>,
}

pub struct Gui(pub RefCell<Inner>);

impl Gui {
    pub fn new(screen: Pt) -> Gui {
        Gui(RefCell::new(Inner {
            res: Resources::new(),
            screen,
            canvas: None,
            content: None,
            dialogs: Vec::new(),
            cursor_on: true,
            soft_cursor: true,
            covered: false,
            covered_last: false,
            cursor_pos: (screen.0 / 2, screen.1 / 2),
            nodes: HashMap::new(),
            focus: None,
            hover: None,
            captured: None,
            repaint: true,
            custom: None,
        }))
    }
}

impl Inner {
    pub fn node(&mut self, id: ObjId) -> &mut Node {
        self.nodes.entry(id).or_default()
    }
}
