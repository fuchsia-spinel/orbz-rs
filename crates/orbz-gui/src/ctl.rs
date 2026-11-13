//! Typed access to the fields of GUI objects (they live in the interpreter's object table).

use torquescript::{Interp, ObjId, Value};

pub type Pt = (i32, i32);

pub fn field(it: &Interp, id: ObjId, k: &str) -> String {
    it.get_field(id, k).as_string()
}

pub fn ints(s: &str) -> Vec<i32> {
    s.split_whitespace().filter_map(|t| t.parse::<f64>().ok()).map(|f| f as i32).collect()
}

pub fn pair(it: &Interp, id: ObjId, k: &str, default: Pt) -> Pt {
    let v = ints(&field(it, id, k));
    if v.len() >= 2 {
        (v[0], v[1])
    } else {
        default
    }
}

pub fn set_pair(it: &mut Interp, id: ObjId, k: &str, p: Pt) {
    it.set_field(id, k, format!("{} {}", p.0, p.1));
}

pub fn flag(it: &Interp, id: ObjId, k: &str, default: bool) -> bool {
    let v = it.get_field(id, k);
    if v.is_empty_str() {
        default
    } else {
        v.as_num() != 0.0 || matches!(v.as_string().to_ascii_lowercase().as_str(), "true")
    }
}

pub fn position(it: &Interp, id: ObjId) -> Pt {
    pair(it, id, "position", (0, 0))
}
pub fn extent(it: &Interp, id: ObjId) -> Pt {
    pair(it, id, "extent", (64, 64))
}
pub fn min_extent(it: &Interp, id: ObjId) -> Pt {
    pair(it, id, "minextent", (8, 8))
}
pub fn visible(it: &Interp, id: ObjId) -> bool {
    flag(it, id, "visible", true)
}
pub fn active(it: &Interp, id: ObjId) -> bool {
    flag(it, id, "active", true)
}
pub fn alpha(it: &Interp, id: ObjId) -> f32 {
    let v = it.get_field(id, "alpha");
    if v.is_empty_str() {
        1.0
    } else {
        (v.as_num() as f32).clamp(0.0, 1.0)
    }
}

pub fn parent(it: &Interp, id: ObjId) -> Option<ObjId> {
    it.objects.get(&id).and_then(|o| o.group)
}

/// Child GUI controls (the group also holds non-GUI helper objects).
pub fn children(it: &Interp, id: ObjId) -> Vec<ObjId> {
    it.group_children(id).into_iter().filter(|c| is_gui(it, *c)).collect()
}

pub fn is_gui(it: &Interp, id: ObjId) -> bool {
    it.objects.get(&id).map(|o| o.class.to_ascii_lowercase().starts_with("gui") && !o.class.eq_ignore_ascii_case("guicontrolprofile") && !o.class.eq_ignore_ascii_case("guicursor")).unwrap_or(false)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Control,
    Canvas,
    Bitmap,
    Text,
    Button,
    AnimButton,
    AnimBitmap,
    Clock,
    BitmapFont,
    Window,
    TextEdit,
    MlText,
    Scroll,
    TextList,
    PopUp,
    Check,
    Progress,
    Other,
}

pub fn kind(it: &Interp, id: ObjId) -> Kind {
    let Some(o) = it.objects.get(&id) else { return Kind::Other };
    let chain = it.engine_chain(&o.class);
    for c in &chain {
        match c.as_str() {
            "guicanvas" => return Kind::Canvas,
            "guianimatedbuttonctrl" => return Kind::AnimButton,
            "guianimatedbitmapctrl" => return Kind::AnimBitmap,
            "guiclockhud" => return Kind::Clock,
            "guibitmapfontctrl" => return Kind::BitmapFont,
            "guiwindowctrl" => return Kind::Window,
            "guitexteditctrl" => return Kind::TextEdit,
            "guicheckboxctrl" | "guiradioctrl" => return Kind::Check,
            "guibuttonctrl" | "guibuttonbasectrl" => return Kind::Button,
            "guipopupmenuctrl" => return Kind::PopUp,
            "guitextctrl" => return Kind::Text,
            "guibitmapctrl" => return Kind::Bitmap,
            "guimltextctrl" => return Kind::MlText,
            "guiscrollctrl" => return Kind::Scroll,
            "guiarrayctrl" => return Kind::TextList,
            "guiprogressctrl" => return Kind::Progress,
            "guicontrol" => return Kind::Control,
            _ => {}
        }
    }
    Kind::Other
}

pub fn is_class(it: &Interp, id: ObjId, class: &str) -> bool {
    it.objects.get(&id).map(|o| it.engine_chain(&o.class).iter().any(|c| c == class)).unwrap_or(false)
}

pub fn val(s: impl Into<Value>) -> Value {
    s.into()
}
