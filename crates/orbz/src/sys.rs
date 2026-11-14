//! Platform / product functions of the original executable that the scripts query at start-up.

use torquescript::{Interp, Value};

pub const SCREEN: (i32, i32) = (1024, 768);

pub fn register(it: &mut Interp) {
    // This port is not a demo / retail-activation build: the scripts take their normal path.
    it.register_fn("isproductregistered", |_, _| Value::from(true));
    it.register_fn("isregistrationsupported", |_, _| Value::from(false));
    it.register_fn("getpublisherstring", |_, _| Value::from("21-6"));
    it.register_fn("getvideodrivers", |_, _| Value::from("OpenGL"));
    // brightness and vertical sync do what they say (see `display`)
    crate::display::register(it);
    // the scripts ask for "windows" on every platform: it keeps the options that are Windows-only in the original visible
    it.set_global("platform", "windows");
}
